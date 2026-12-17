use crate::transport::{Channel, IOfflineController, Mapping, CURRENT_STREAM};
use samehear_apo_lab::{
    receiver::{Identity, Owner, Scan, Snapshot},
    Key,
};
use std::{
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{
        atomic::{AtomicU64, Ordering::SeqCst},
        Arc,
    },
};
use windows::{
    core::{Interface, Result, GUID, PCWSTR},
    Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
        System::{
            Com::IClassFactory,
            Memory::{CreateFileMappingW, PAGE_READWRITE},
        },
    },
};

pub const OWNER: Identity = Identity {
    pid: 7,
    process_start: 11,
    session_instance: 23,
};

pub fn scan(map: &Mapping, started_ms: u64) -> Snapshot<'static> {
    Snapshot {
        started_ms,
        key: map.channel().key,
        scan: Scan::Stable,
        active: &[Owner::Single(OWNER)],
        muted: Some(false),
    }
}

pub fn channel(real: bool) -> Arc<Mapping> {
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    let key = Key {
        device: 1,
        logon: 2,
        generation: GENERATION.fetch_add(1, SeqCst),
    };
    unsafe {
        let handle = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            None,
            PAGE_READWRITE,
            0,
            size_of::<Channel>() as u32,
            PCWSTR::null(),
        )
        .unwrap();
        Arc::new(
            Mapping::initialize(
                OwnedHandle::from_raw_handle(handle.0),
                Channel::new(key, real),
            )
            .unwrap(),
        )
    }
}

pub struct Controller(IOfflineController);
impl Controller {
    pub fn new(factory: &IClassFactory) -> Self {
        Self(factory.cast().unwrap())
    }
    pub fn offer(&self) -> Result<GUID> {
        self.for_input(&[])
    }
    pub fn for_input(&self, endpoint: &[u16]) -> Result<GUID> {
        let mut id = GUID::zeroed();
        unsafe {
            self.0
                .offer(endpoint.as_ptr(), endpoint.len() as u32, &mut id)
                .ok()?;
        }
        assert_ne!(id, GUID::zeroed());
        Ok(id)
    }
    pub fn submit(&self, id: GUID, scope: GUID, map: &Mapping, key: Key) -> Result<()> {
        unsafe {
            self.0
                .start(&id, &scope, HANDLE(map.handle.as_raw_handle()), &key)
                .ok()
        }
    }
    pub fn start(&self, map: &Mapping) -> GUID {
        let id = self.offer().unwrap();
        self.submit(id, CURRENT_STREAM, map, map.channel().key)
            .unwrap();
        id
    }
    pub fn stop(&self, id: GUID) -> Result<()> {
        unsafe { self.0.stop(&id).ok() }
    }
}
