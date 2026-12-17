//! Binary layout shared by the two matching offline binaries. The mapping is
//! anonymous and only the paired host can pass a valid local handle.
//! This private class factory interface does not exist in the normal build.
use samehear_apo_lab::{Bus, Key};
use std::{
    borrow::Borrow,
    mem::size_of,
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr::NonNull,
    sync::atomic::{AtomicU64, Ordering::SeqCst},
};
use windows::{
    core::{interface, IUnknown, IUnknown_Vtbl, Result, GUID, HRESULT},
    Win32::{
        Foundation::{E_INVALIDARG, HANDLE},
        System::{
            Memory::{
                MapViewOfFile, UnmapViewOfFile, VirtualLock, VirtualUnlock, FILE_MAP_WRITE,
                MEMORY_MAPPED_VIEW_ADDRESS,
            },
            SystemInformation::GetTickCount64,
        },
    },
};

const VERSION: u64 = u64::from_le_bytes(*b"SHAPO001");
pub const CURRENT_STREAM: GUID = GUID::from_u128(0xa80b9e54_e862_43f7_8b10_2dd82fc87315);

/// The test controller runs inside the synthetic audio host. Only the music
/// producer runs in a different process. This is NOT a Windows audio service.
#[interface("6e3df11b-4b79-4361-bbe5-5b7b024645d3")]
pub unsafe trait IOfflineController: IUnknown {
    pub fn offer(&self, device: *const u16, units: u32, token: *mut GUID) -> HRESULT;
    pub fn start(
        &self,
        token: *const GUID,
        scope: *const GUID,
        section: HANDLE,
        key: *const Key,
    ) -> HRESULT;
    pub fn stop(&self, token: *const GUID) -> HRESULT;
}

#[repr(C, align(64))]
pub struct Channel {
    version: u64,
    bytes: u64,
    pub key: Key,
    clock: u64,
    tick: AtomicU64,
    pub bus: Bus,
}

impl Channel {
    pub fn new(key: Key, real_clock: bool) -> Self {
        Self {
            version: VERSION,
            bytes: size_of::<Self>() as u64,
            key,
            clock: u64::from(real_clock),
            tick: AtomicU64::new(0),
            bus: Bus::new(key),
        }
    }

    pub fn now(&self) -> u64 {
        if self.clock == 1 {
            unsafe { GetTickCount64() }
        } else {
            self.tick.load(SeqCst)
        }
    }

    pub fn advance_to(&self, ms: u64) {
        self.tick.store(ms, SeqCst);
    }
}

pub struct Mapping {
    pub handle: OwnedHandle,
    data: NonNull<Channel>,
    pinned: bool,
}

// SAFETY: The initialization happens before sharing. Immutable fields never
// change, and both x64 peers use the same aligned 64-bit atomics for all
// mutable data. The owned view remains mapped until its last borrow ends.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    fn view(handle: OwnedHandle) -> Result<Self> {
        let view = unsafe {
            MapViewOfFile(
                HANDLE(handle.as_raw_handle()),
                FILE_MAP_WRITE,
                0,
                0,
                size_of::<Channel>(),
            )
        };
        let data = NonNull::new(view.Value.cast::<Channel>())
            .ok_or_else(windows::core::Error::from_thread)?;
        let mapping = Self {
            handle,
            data,
            pinned: false,
        };
        if !mapping.data.as_ptr().is_aligned() {
            return Err(E_INVALIDARG.into());
        }
        Ok(mapping)
    }

    /// # Safety
    /// The caller exclusively owns a fresh, empty section.
    pub unsafe fn initialize(handle: OwnedHandle, channel: Channel) -> Result<Self> {
        let map = Self::view(handle)?;
        unsafe {
            map.data.as_ptr().write(channel);
        }
        Ok(map)
    }

    /// # Safety
    /// Only the matching host's private controller (or the test parent)
    /// may supply this fully initialized section. This is not an untrusted IPC
    /// parser. No production DLL contains this interface.
    pub unsafe fn receive(handle: OwnedHandle, expected: Key, pin: bool) -> Result<Self> {
        let mut map = Self::view(handle)?;
        let data = map.channel();
        if data.version != VERSION
            || data.bytes != size_of::<Channel>() as u64
            || data.key != expected
            || data.clock > 1
            || expected.device == 0
            || expected.logon == 0
            || expected.generation == 0
        {
            return Err(E_INVALIDARG.into());
        }
        if pin {
            unsafe {
                VirtualLock(map.data.as_ptr().cast(), size_of::<Channel>())?;
            }
            map.pinned = true;
        }
        Ok(map)
    }

    pub fn channel(&self) -> &Channel {
        // SAFETY: Only initialized, non-null, owned views escape constructors.
        unsafe { self.data.as_ref() }
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        let p = self.data.as_ptr().cast();
        unsafe {
            if self.pinned {
                let _ = VirtualUnlock(p, size_of::<Channel>());
            }
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: p });
        }
    }
}

pub struct StreamView(pub std::sync::Arc<Mapping>);
impl Borrow<Bus> for StreamView {
    fn borrow(&self) -> &Bus {
        &self.0.channel().bus
    }
}
