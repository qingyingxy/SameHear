//! Private ABI preflight for a mono, 48 kHz float host. All property blocks,
//! media types, and device/session identities come from the harness. No DLL,
//! class factory, COM registration, service, or physical endpoint is involved.
use super::*;
use std::mem::ManuallyDrop;
use windows::{
    core::{Interface, Ref, Result, BOOL},
    Win32::{
        Foundation::{E_INVALIDARG, E_OUTOFMEMORY, E_POINTER},
        Media::{
            Audio::{Apo::*, WAVEFORMATEX},
            Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        },
        System::Com::{CoTaskMemAlloc, CoTaskMemFree},
    },
};

pub(super) const CLASS: GUID = GUID::from_u128(0xfae140a6_4813_4fe4_8888_6fafbf762b04);
const DESCRIPTOR: u32 = u32::from_be_bytes(*b"ACDS");
type Link = Rc<Cell<Option<SimulatedLink>>>;

impl IAudioSystemEffects_Impl for TestEffect_Impl {}

fn supported(media: &IAudioMediaType) -> Result<()> {
    let mut format = UNCOMPRESSEDAUDIOFORMAT::default();
    unsafe { media.GetUncompressedAudioFormat(&mut format)? };
    if format.guidFormatType != KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        || format.dwSamplesPerFrame != 1
        || format.dwBytesPerSampleContainer != 4
        || format.dwValidBitsPerSample != 32
        || format.fFramesPerSecond != RATE as f32
        || format.dwChannelMask != 4
    {
        return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
    }
    Ok(())
}

fn negotiate(
    opposite: Ref<IAudioMediaType>,
    requested: Ref<IAudioMediaType>,
) -> Result<IAudioMediaType> {
    if let Some(other) = opposite.as_ref() {
        supported(other)?;
    }
    let media = requested.ok()?;
    supported(media)?;
    Ok(media.clone())
}

impl IAudioProcessingObject_Impl for TestEffect_Impl {
    fn Initialize(&self, size: u32, bytes: *const u8) -> Result<()> {
        if self.mode.get().is_some() {
            return Err(APOERR_ALREADY_INITIALIZED.into());
        }
        if size as usize != size_of::<APOInitSystemEffects3>()
            || bytes.is_null()
            || !bytes.cast::<APOInitSystemEffects3>().is_aligned()
        {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: The only caller is initialize() below, with a live typed block.
        let init = unsafe { &*bytes.cast::<APOInitSystemEffects3>() };
        if init.APOInit.cbSize != size || init.APOInit.clsid != CLASS {
            return Err(E_INVALIDARG.into());
        }
        self.controls.initialize(init.AudioProcessingMode == COMM);
        let mode = if init.InitializeForDiscoveryOnly.as_bool() {
            Mode::Other
        } else {
            match init.AudioProcessingMode {
                COMM => Mode::Communications,
                RAW => Mode::Raw,
                DEFAULT => Mode::Default,
                _ => Mode::Other,
            }
        };
        self.mode.set(Some(mode));
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        self.disconnect();
        self.discard_pending_music();
        Ok(())
    }

    fn GetLatency(&self) -> Result<i64> {
        Ok(0)
    } // No delay added to the voice buffer.

    fn GetRegistrationProperties(&self) -> Result<*mut APO_REG_PROPERTIES> {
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
        for (out, unit) in props
            .szFriendlyName
            .iter_mut()
            .zip("SameHear offline test".encode_utf16())
        {
            *out = unit;
        }
        // SAFETY: COM transfers ownership of this plain data block to the caller.
        unsafe {
            let raw = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()).cast::<APO_REG_PROPERTIES>();
            if raw.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            raw.write(props);
            Ok(raw)
        }
    }

    fn IsInputFormatSupported(
        &self,
        other: Ref<IAudioMediaType>,
        request: Ref<IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        negotiate(other, request)
    }
    fn IsOutputFormatSupported(
        &self,
        other: Ref<IAudioMediaType>,
        request: Ref<IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        negotiate(other, request)
    }
    fn GetInputChannelCount(&self) -> Result<u32> {
        if self.capacity.get() == 0 {
            return Err(APOERR_NOT_INITIALIZED.into());
        }
        Ok(1)
    }
}

unsafe fn check_descriptor(array: *const *const APO_CONNECTION_DESCRIPTOR) -> Result<usize> {
    if array.is_null() {
        return Err(E_POINTER.into());
    }
    // SAFETY: Our caller supplies one descriptor with a live media object.
    let descriptor = unsafe { (*array).as_ref() }.ok_or(E_POINTER)?;
    let capacity = descriptor.u32MaxFrameCount as usize;
    if descriptor.u32Signature != DESCRIPTOR || capacity == 0 || capacity > BLOCK {
        return Err(E_INVALIDARG.into());
    }
    supported(descriptor.pFormat.as_ref().ok_or(E_POINTER)?)?;
    Ok(capacity)
}

impl IAudioProcessingObjectConfiguration_Impl for TestEffect_Impl {
    fn LockForProcess(
        &self,
        n_in: u32,
        inputs: *const *const APO_CONNECTION_DESCRIPTOR,
        n_out: u32,
        outputs: *const *const APO_CONNECTION_DESCRIPTOR,
    ) -> Result<()> {
        let mode = self.mode.get().ok_or(APOERR_NOT_INITIALIZED)?;
        let mode = if mode == Mode::Communications && !self.controls.enabled() {
            Mode::Other
        } else {
            mode
        };
        if self.capacity.get() != 0 {
            return Err(APOERR_APO_LOCKED.into());
        }
        if n_in != 1 || n_out != 1 {
            return Err(APOERR_NUM_CONNECTIONS_INVALID.into());
        }
        // SAFETY: Lock is only called from the single-threaded fixture here.
        let input = unsafe { check_descriptor(inputs)? };
        let output = unsafe { check_descriptor(outputs)? };
        if input != output {
            return Err(APOERR_INVALID_OUTPUT_MAXFRAMECOUNT.into());
        }
        let reader = Reader::new(mapping::StreamView(self.memory.clone()), KEY, mode, RATE, 1)
            .ok_or(APOERR_FORMAT_NOT_SUPPORTED)?;
        self.link.set(reader.simulate_sfx_link(CLIENT));
        self.reader.replace(Some(reader));
        self.capacity.set(input);
        Ok(())
    }

    fn UnlockForProcess(&self) -> Result<()> {
        if self.capacity.replace(0) == 0 {
            return Err(APOERR_ALREADY_UNLOCKED.into());
        }
        self.disconnect();
        self.reader.take();
        Ok(())
    }
}

// Simulated host media descriptor. The copy returned by GetUncompressedAudioFormat
// is the format exercised by the object, with no calls to an audio endpoint.
#[implement(IAudioMediaType)]
struct Media {
    wave: WAVEFORMATEX,
    format: UNCOMPRESSEDAUDIOFORMAT,
}

impl IAudioMediaType_Impl for Media_Impl {
    fn IsCompressedFormat(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn IsEqual(&self, other: Ref<IAudioMediaType>) -> Result<u32> {
        let mut format = UNCOMPRESSEDAUDIOFORMAT::default();
        unsafe { other.ok()?.GetUncompressedAudioFormat(&mut format)? };
        Ok(if self.format == format {
            AUDIOMEDIATYPE_EQUAL_FORMAT_TYPES
                | AUDIOMEDIATYPE_EQUAL_FORMAT_DATA
                | AUDIOMEDIATYPE_EQUAL_FORMAT_USER_DATA
        } else {
            0
        })
    }
    fn GetAudioFormat(&self) -> *mut WAVEFORMATEX {
        ptr::from_ref(&self.wave).cast_mut()
    }
    fn GetUncompressedAudioFormat(&self, out: *mut UNCOMPRESSEDAUDIOFORMAT) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { out.write(self.format) };
        Ok(())
    }
}

fn media(rate: u32) -> IAudioMediaType {
    Media {
        wave: WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 1,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: 4 * rate,
            nBlockAlign: 4,
            wBitsPerSample: 32,
            cbSize: 0,
        },
        format: UNCOMPRESSEDAUDIOFORMAT {
            guidFormatType: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            dwSamplesPerFrame: 1,
            dwBytesPerSampleContainer: 4,
            dwValidBitsPerSample: 32,
            fFramesPerSecond: rate as f32,
            dwChannelMask: 4,
        },
    }
    .into()
}

struct Descriptor(APO_CONNECTION_DESCRIPTOR);
impl Descriptor {
    fn new(rate: u32, frames: usize) -> Self {
        Self(APO_CONNECTION_DESCRIPTOR {
            Type: APO_CONNECTION_BUFFER_TYPE_ALLOCATED,
            pFormat: ManuallyDrop::new(Some(media(rate))),
            u32MaxFrameCount: frames as u32,
            u32Signature: DESCRIPTOR,
            ..Default::default()
        })
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: Exactly one owned COM reference from Descriptor::new.
        unsafe {
            ManuallyDrop::drop(&mut self.0.pFormat);
        }
    }
}

fn create(
    memory: &Rc<Mapping>,
    time: &Rc<Cell<u64>>,
    permission: Permission,
) -> (IAudioProcessingObject, Link) {
    let link = Rc::new(Cell::new(None));
    let effect = TestEffect {
        memory: memory.clone(),
        time: time.clone(),
        permission,
        mode: Cell::new(None),
        controls: controls::Controls::default(),
        capacity: Cell::new(0),
        reader: RefCell::new(None),
        link: link.clone(),
    };
    (effect.into(), link)
}

fn initialize(apo: &IAudioProcessingObject, info: &APOInitSystemEffects3) -> Result<()> {
    // Pass the actual C structure, avoiding a byte slice over struct padding.
    unsafe {
        (apo.vtable().Initialize)(
            apo.as_raw(),
            size_of::<APOInitSystemEffects3>() as u32,
            ptr::from_ref(info).cast(),
        )
        .ok()
    }
}

fn lock(
    config: &IAudioProcessingObjectConfiguration,
    input: &Descriptor,
    output: &Descriptor,
) -> Result<()> {
    unsafe { config.LockForProcess(&[&input.0], &[&output.0]) }
}

pub(super) fn configured(
    memory: &Rc<Mapping>,
    time: &Rc<Cell<u64>>,
    info: &APOInitSystemEffects3,
    permission: Permission,
) -> (IAudioProcessingObjectRT, Link) {
    let (apo, link) = create(memory, time, permission);
    initialize(&apo, info).unwrap();
    let config = apo.cast().unwrap();
    lock(
        &config,
        &Descriptor::new(RATE as u32, BLOCK),
        &Descriptor::new(RATE as u32, BLOCK),
    )
    .unwrap();
    (apo.cast().unwrap(), link)
}

#[test]
fn validates_init_format_connections_and_frame_capacity_before_processing() {
    let memory = Rc::new(Mapping::new());
    let time = Rc::new(Cell::new(0));
    let (apo, link) = create(&memory, &time, Permission::Confirmed);
    let config: IAudioProcessingObjectConfiguration = apo.cast().unwrap();
    let rt: IAudioProcessingObjectRT = apo.cast().unwrap();
    let _system: IAudioSystemEffects = apo.cast().unwrap();
    let mono = Descriptor::new(RATE as u32, BLOCK / 2);
    let out = Descriptor::new(RATE as u32, BLOCK / 2);
    assert_eq!(
        lock(&config, &mono, &out).unwrap_err().code(),
        APOERR_NOT_INITIALIZED
    );
    let mut invalid = init(COMM, false);
    invalid.APOInit.cbSize = 0;
    assert!(initialize(&apo, &invalid).is_err());
    let valid = init(COMM, false);
    initialize(&apo, &valid).unwrap();
    assert_eq!(
        initialize(&apo, &valid).unwrap_err().code(),
        APOERR_ALREADY_INITIALIZED
    );
    let format = media(RATE as u32);
    let unsupported = media(44_100);
    unsafe {
        let props = apo.GetRegistrationProperties().unwrap();
        let value = props.read();
        CoTaskMemFree(Some(props.cast()));
        assert_eq!(value.clsid, CLASS);
        assert_eq!(value.u32MaxInputConnections, 1);
        assert_eq!(value.u32MaxOutputConnections, 1);
        assert_eq!(apo.GetLatency().unwrap(), 0);
        apo.IsInputFormatSupported(None, &format).unwrap();
        apo.IsOutputFormatSupported(&format, &format).unwrap();
        assert!(apo.IsInputFormatSupported(&format, &unsupported).is_err());
        assert!(apo.IsOutputFormatSupported(&unsupported, &format).is_err());
        assert!(config.LockForProcess(&[], &[&out.0]).is_err());
    }
    assert!(lock(&config, &mono, &Descriptor::new(44_100, BLOCK / 2)).is_err());
    assert!(lock(&config, &mono, &Descriptor::new(RATE as u32, BLOCK)).is_err());
    assert!(link.get().is_none());
    lock(&config, &mono, &out).unwrap();
    assert_eq!(unsafe { apo.GetInputChannelCount().unwrap() }, 1);
    assert_eq!(
        lock(&config, &mono, &out).unwrap_err().code(),
        APOERR_APO_LOCKED
    );
    assert_eq!(
        invoke(&rt, true, BLOCK, BUFFER_VALID).0.u32BufferFlags,
        BUFFER_INVALID
    );
    let (prop, samples) = invoke(&rt, false, BLOCK / 2, BUFFER_VALID);
    assert_eq!(prop.u32ValidFrameCount as usize, BLOCK / 2);
    assert!(samples[..BLOCK / 2].iter().all(|&x| x == 0.125));
    assert!(samples[BLOCK / 2..].iter().all(|x| x.is_nan()));
    unsafe {
        config.UnlockForProcess().unwrap();
        assert_eq!(
            config.UnlockForProcess().unwrap_err().code(),
            APOERR_ALREADY_UNLOCKED
        );
    }
    assert!(link.get().is_none());
}

#[test]
fn reset_unlock_and_release_never_transfer_music_to_a_recreated_stream() {
    for event in 0..3 {
        let memory = Rc::new(Mapping::new());
        let time = Rc::new(Cell::new(0));
        let bus = memory.bus();
        let (rt, link) = configured(&memory, &time, &init(COMM, false), Permission::Confirmed);
        let mut monitor = bus.authorize_simulated(0, single(0), link.get()).unwrap();
        let mut tx = bus.start().unwrap();
        assert!(tx.push(0, &[[0.25; 2]; BLOCK * 3]));
        assert_eq!(invoke(&rt, true, BLOCK, BUFFER_VALID).1, [0.375; BLOCK]);
        match event {
            0 => unsafe {
                rt.cast::<IAudioProcessingObject>()
                    .unwrap()
                    .Reset()
                    .unwrap()
            },
            1 => unsafe {
                rt.cast::<IAudioProcessingObjectConfiguration>()
                    .unwrap()
                    .UnlockForProcess()
                    .unwrap()
            },
            _ => drop(rt),
        }
        assert!(link.get().is_none());
        assert!(monitor.refresh(1, single(1)).is_err());
        assert!(!tx.push(1, &[[0.25; 2]; BLOCK]));
        for mode in [DEFAULT, RAW, COMM] {
            let (next, link) =
                configured(&memory, &time, &init(mode, false), Permission::Confirmed);
            assert!(link.get().is_none());
            assert_eq!(invoke(&next, true, BLOCK, BUFFER_VALID).1, [0.125; BLOCK]);
        }
    }
}

#[test]
fn discovery_and_other_modes_do_not_claim_or_revoke_the_active_stream() {
    let memory = Rc::new(Mapping::new());
    let time = Rc::new(Cell::new(0));
    let bus = memory.bus();
    let (call, link) = configured(&memory, &time, &init(COMM, false), Permission::Confirmed);
    let _monitor = bus.authorize_simulated(0, single(0), link.get()).unwrap();
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &[[0.25; 2]; 2 * BLOCK]));
    for info in [
        init(COMM, true),
        init(RAW, false),
        init(DEFAULT, false),
        init(GUID::zeroed(), false),
    ] {
        let (pass, link) = configured(&memory, &time, &info, Permission::Confirmed);
        assert!(link.get().is_none());
        assert_eq!(invoke(&pass, true, BLOCK, BUFFER_VALID).1, [0.125; BLOCK]);
        assert_eq!(
            invoke(&pass, false, BLOCK, BUFFER_SILENT).0.u32BufferFlags,
            BUFFER_SILENT
        );
    }
    assert_eq!(invoke(&call, true, BLOCK, BUFFER_VALID).1, [0.375; BLOCK]);
}
