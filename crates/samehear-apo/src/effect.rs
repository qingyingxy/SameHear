use crate::{ids::DESC, Lifetime, CLASS};
use std::{
    ffi::c_void,
    mem::size_of,
    ptr,
    sync::{
        atomic::{AtomicU64, Ordering::SeqCst},
        Mutex, OnceLock,
    },
};
#[cfg(not(feature = "offline-host"))]
use windows::{core::GUID, Win32::Foundation::HANDLE};
use windows::{
    core::{implement, interface, IUnknown, IUnknown_Vtbl, Interface, Result, HRESULT},
    Win32::{
        Foundation::{E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, E_UNEXPECTED},
        Media::{Audio::Apo::*, Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT},
        System::Com::CoTaskMemAlloc,
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Format {
    pub rate: u32,
    pub channels: u32,
    mask: u32,
}

fn format(media: &IAudioMediaType) -> Result<Format> {
    let mut f = UNCOMPRESSEDAUDIOFORMAT::default();
    unsafe {
        if media.IsCompressedFormat()?.as_bool() {
            return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
        }
        media.GetUncompressedAudioFormat(&mut f)?;
    }
    let rate = f.fFramesPerSecond as u32;
    if f.guidFormatType != KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        || !matches!(
            (f.dwSamplesPerFrame, f.dwChannelMask),
            (1, 0 | 4) | (2, 0 | 3)
        )
        || f.dwBytesPerSampleContainer != 4
        || f.dwValidBitsPerSample != 32
        || f.fFramesPerSecond != rate as f32
        || !matches!(rate, 16_000 | 32_000 | 44_100 | 48_000 | 96_000)
    {
        return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
    }
    Ok(Format {
        rate,
        channels: f.dwSamplesPerFrame,
        mask: f.dwChannelMask,
    })
}

// The high-level Rust projection unconditionally writes supported and other
// out parameters after success. Windows allows a null supported pointer when
// callers only want a yes/no answer. Spell out the SDK vtable, in SDK order,
// so that this case and invalid mandatory pointers are handled explicitly.
#[interface("fd7f2b29-24d0-4b5c-b177-592c39f9ca10")]
pub(crate) unsafe trait IProcessingAbi: IUnknown {
    fn reset(&self) -> HRESULT;
    fn latency(&self, value: *mut i64) -> HRESULT;
    fn registration(&self, props: *mut *mut APO_REG_PROPERTIES) -> HRESULT;
    fn initialize(&self, size: u32, bytes: *const u8) -> HRESULT;
    fn input(&self, other: *mut c_void, media: *mut c_void, supported: *mut *mut c_void)
        -> HRESULT;
    fn output(
        &self,
        other: *mut c_void,
        media: *mut c_void,
        supported: *mut *mut c_void,
    ) -> HRESULT;
    fn channels(&self, value: *mut u32) -> HRESULT;
}

const _: () = assert!(size_of::<IProcessingAbi_Vtbl>() == size_of::<IAudioProcessingObject_Vtbl>());

unsafe fn negotiate(
    other: *mut c_void,
    media: *mut c_void,
    supported: *mut *mut c_void,
) -> Result<()> {
    if !supported.is_null() {
        if !supported.is_aligned() {
            return Err(E_POINTER.into());
        }
        unsafe {
            supported.write(ptr::null_mut());
        }
    }
    // SAFETY: The caller must keep both borrowed COM references alive.
    let media = unsafe { IAudioMediaType::from_raw_borrowed(&media) }.ok_or(E_POINTER)?;
    let requested = format(media)?;
    if let Some(opposite) = unsafe { IAudioMediaType::from_raw_borrowed(&other) } {
        if format(opposite)? != requested {
            return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
        }
    }
    if !supported.is_null() {
        unsafe {
            supported.write(media.clone().into_raw());
        }
    }
    Ok(())
}

unsafe fn descriptor(array: *const *const APO_CONNECTION_DESCRIPTOR) -> Result<(Format, u32)> {
    if array.is_null() || !array.is_aligned() {
        return Err(E_POINTER.into());
    }
    let p = unsafe { array.read() };
    if p.is_null() || !p.is_aligned() {
        return Err(E_POINTER.into());
    }
    // SAFETY: The caller provides one live descriptor and an owned media type.
    let item = unsafe { &*p };
    if item.u32Signature != DESC
        || item.u32MaxFrameCount == 0
        || !matches!(
            item.Type,
            APO_CONNECTION_BUFFER_TYPE_ALLOCATED
                | APO_CONNECTION_BUFFER_TYPE_EXTERNAL
                | APO_CONNECTION_BUFFER_TYPE_DEPENDANT
        )
    {
        return Err(E_INVALIDARG.into());
    }
    let f = format(item.pFormat.as_ref().ok_or(E_POINTER)?)?;
    if item.u32MaxFrameCount > f.rate / 50 {
        return Err(E_INVALIDARG.into());
    }
    Ok((f, item.u32MaxFrameCount))
}

#[derive(Default)]
pub(crate) struct Control {
    #[cfg(feature = "offline-host")]
    pub(crate) events: crate::offline::Events,
}

pub(crate) struct Settings {
    #[cfg(feature = "offline-host")]
    pub(crate) link: Option<std::sync::Arc<crate::offline::Link>>,
}

#[cfg_attr(
    feature = "offline-host",
    implement(
        IProcessingAbi,
        IAudioProcessingObjectConfiguration,
        IAudioProcessingObjectRT,
        IAudioSystemEffects3
    )
)]
#[cfg_attr(
    not(feature = "offline-host"),
    implement(
        IProcessingAbi,
        IAudioProcessingObjectConfiguration,
        IAudioProcessingObjectRT,
        IAudioSystemEffects2
    )
)]
pub(crate) struct Effect {
    pub(crate) settings: OnceLock<Settings>,
    pub(crate) control: Mutex<Control>,
    // One atomic snapshot for both capacity and channel count. Zero = unlocked.
    pub(crate) shape: AtomicU64,
    _lifetime: Lifetime,
}

impl Effect {
    pub fn new() -> Self {
        fn assert_free_threaded<T: Send + Sync>() {}
        assert_free_threaded::<Self>();
        Self {
            settings: OnceLock::new(),
            control: Mutex::default(),
            shape: AtomicU64::new(0),
            _lifetime: Lifetime::acquire(),
        }
    }

    pub(crate) fn settings(&self) -> Result<&Settings> {
        self.settings.get().ok_or(APOERR_NOT_INITIALIZED.into())
    }

    pub(crate) fn control(&self) -> Result<std::sync::MutexGuard<'_, Control>> {
        self.control.lock().map_err(|_| E_UNEXPECTED.into())
    }
}

impl IAudioSystemEffects_Impl for Effect_Impl {}
#[cfg(not(feature = "offline-host"))]
impl IAudioSystemEffects2_Impl for Effect_Impl {
    fn GetEffectsList(&self, out: *mut *mut GUID, count: *mut u32, _: HANDLE) -> Result<()> {
        if out.is_null() || count.is_null() {
            return Err(E_POINTER.into());
        }
        // No switchable effects in the pass-through build.
        unsafe {
            out.write(ptr::null_mut());
            count.write(0);
        }
        self.settings()?;
        Ok(())
    }
}

impl Effect {
    fn initialize_data(&self, size: u32, bytes: *const u8) -> Result<()> {
        if self.settings.get().is_some() {
            return Err(APOERR_ALREADY_INITIALIZED.into());
        }
        let p = bytes.cast::<APOInitSystemEffects3>();
        if size as usize != size_of::<APOInitSystemEffects3>() || p.is_null() || !p.is_aligned() {
            return Err(E_INVALIDARG.into());
        }
        // V2 and V3 share the header, size, mode and discovery offsets. The
        // pass-through class never dereferences a device or service pointer.
        let header = unsafe { &*p.cast::<APOInitBaseStruct>() };
        if header.cbSize != size || header.clsid != CLASS {
            return Err(E_INVALIDARG.into());
        }
        let settings = Settings {
            #[cfg(feature = "offline-host")]
            link: crate::offline::Link::from_host(unsafe { &*p }),
        };
        self.settings
            .set(settings)
            .map_err(|_| APOERR_ALREADY_INITIALIZED.into())
    }

    fn reset_state(&self) -> Result<()> {
        self.settings()?;
        #[cfg(feature = "offline-host")]
        if let Some(link) = &self.settings()?.link {
            link.cancel()?;
        }
        Ok(())
    }
    fn properties(&self) -> Result<*mut APO_REG_PROPERTIES> {
        let mut props = APO_REG_PROPERTIES {
            clsid: CLASS,
            Flags: APO_FLAG(APO_FLAG_DEFAULT.0 | APO_FLAG_INPLACE.0),
            u32MajorVersion: 1,
            u32MinInputConnections: 1,
            u32MaxInputConnections: 1,
            u32MinOutputConnections: 1,
            u32MaxOutputConnections: 1,
            u32MaxInstances: u32::MAX,
            u32NumAPOInterfaces: 1,
            iidAPOInterfaceList: [IAudioProcessingObject::IID],
            ..Default::default()
        };
        let label = if cfg!(feature = "offline-host") {
            "SameHear Offline Mix"
        } else {
            "SameHear Pass Through"
        };
        for (dst, src) in props.szFriendlyName.iter_mut().zip(label.encode_utf16()) {
            *dst = src;
        }
        // SAFETY: Caller releases this plain data block with CoTaskMemFree.
        unsafe {
            let p = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()).cast::<APO_REG_PROPERTIES>();
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            p.write(props);
            Ok(p)
        }
    }
}

impl IProcessingAbi_Impl for Effect_Impl {
    unsafe fn initialize(&self, size: u32, bytes: *const u8) -> HRESULT {
        self.initialize_data(size, bytes).into()
    }
    unsafe fn reset(&self) -> HRESULT {
        self.reset_state().into()
    }
    unsafe fn latency(&self, value: *mut i64) -> HRESULT {
        if value.is_null() || !value.is_aligned() {
            return E_POINTER;
        }
        unsafe {
            value.write(0);
        }
        HRESULT(0)
    }
    unsafe fn registration(&self, props: *mut *mut APO_REG_PROPERTIES) -> HRESULT {
        if props.is_null() || !props.is_aligned() {
            return E_POINTER;
        }
        unsafe {
            props.write(ptr::null_mut());
        }
        self.properties().map(|p| unsafe { props.write(p) }).into()
    }
    unsafe fn input(
        &self,
        other: *mut c_void,
        media: *mut c_void,
        supported: *mut *mut c_void,
    ) -> HRESULT {
        unsafe { negotiate(other, media, supported).into() }
    }
    unsafe fn output(
        &self,
        other: *mut c_void,
        media: *mut c_void,
        supported: *mut *mut c_void,
    ) -> HRESULT {
        unsafe { negotiate(other, media, supported).into() }
    }
    unsafe fn channels(&self, value: *mut u32) -> HRESULT {
        if value.is_null() || !value.is_aligned() {
            return E_POINTER;
        }
        let channels = self.shape.load(SeqCst) as u32;
        unsafe {
            value.write(channels);
        }
        if channels == 0 {
            APOERR_NOT_INITIALIZED
        } else {
            HRESULT(0)
        }
    }
}

impl IAudioProcessingObjectConfiguration_Impl for Effect_Impl {
    fn LockForProcess(
        &self,
        ni: u32,
        ins: *const *const APO_CONNECTION_DESCRIPTOR,
        no: u32,
        outs: *const *const APO_CONNECTION_DESCRIPTOR,
    ) -> Result<()> {
        self.settings()?;
        if ni != 1 || no != 1 {
            return Err(APOERR_NUM_CONNECTIONS_INVALID.into());
        }
        // No external COM calls while holding the state mutex.
        let (input, max) = unsafe { descriptor(ins)? };
        let (output, out_max) = unsafe { descriptor(outs)? };
        if input != output {
            return Err(APOERR_INVALID_CONNECTION_FORMAT.into());
        }
        if max != out_max {
            return Err(APOERR_INVALID_OUTPUT_MAXFRAMECOUNT.into());
        }
        let _guard = self.control()?;
        if self.shape.load(SeqCst) != 0 {
            return Err(APOERR_APO_LOCKED.into());
        }
        #[cfg(feature = "offline-host")]
        if let Some(link) = &self.settings()?.link {
            link.prepare(input)?;
        }
        self.shape
            .store((u64::from(max) << 32) | u64::from(input.channels), SeqCst);
        Ok(())
    }
    fn UnlockForProcess(&self) -> Result<()> {
        let _guard = self.control()?;
        if self.shape.load(SeqCst) == 0 {
            return Err(APOERR_ALREADY_UNLOCKED.into());
        }
        #[cfg(feature = "offline-host")]
        if let Some(link) = &self.settings()?.link {
            link.release();
        }
        self.shape.store(0, SeqCst);
        Ok(())
    }
}

#[cfg(feature = "offline-host")]
impl Drop for Effect {
    fn drop(&mut self) {
        if let Some(link) = self.settings.get().and_then(|s| s.link.as_ref()) {
            link.release();
        }
    }
}
