//! Unnamed, page-file backed memory for the test pair only. No global name,
//! file, persistent ACL changes, service, or association with a real endpoint.
use super::{Bus, KEY};
use std::{
    io::{Read, Write},
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::{Child, Command, Stdio},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE},
        System::{
            Memory::{
                CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE,
                MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
            },
            Threading::GetCurrentProcess,
        },
    },
};

pub(super) struct Mapping {
    handle: OwnedHandle,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

// A stream owns a reference to the mapping until it relinquishes its claim.
pub(super) struct StreamView(pub(super) std::rc::Rc<Mapping>);
impl std::borrow::Borrow<Bus> for StreamView {
    fn borrow(&self) -> &Bus {
        self.0.bus()
    }
}

impl Mapping {
    pub fn new() -> Self {
        Self::with_bus(Bus::new(KEY))
    }

    pub fn dsp_fixture() -> Self {
        Self::with_bus(Bus::unrestricted_dsp_fixture(KEY))
    }

    fn with_bus(bus: Bus) -> Self {
        // SAFETY: No file or mapping name. Windows owns the pages until the
        // last unmap/close. This parent initializes them before sharing.
        unsafe {
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size_of::<Bus>() as u32,
                PCWSTR::null(),
            )
            .unwrap();
            let map = Self::map(OwnedHandle::from_raw_handle(handle.0));
            map.view.Value.cast::<Bus>().write(bus);
            map
        }
    }

    fn map(handle: OwnedHandle) -> Self {
        let view = unsafe {
            MapViewOfFile(
                HANDLE(handle.as_raw_handle()),
                FILE_MAP_WRITE,
                0,
                0,
                size_of::<Bus>(),
            )
        };
        assert!(!view.Value.is_null() && view.Value.cast::<Bus>().is_aligned());
        Self { handle, view }
    }

    pub fn bus(&self) -> &Bus {
        // SAFETY: Parent initializes the aligned view before exposing it.
        // Both processes run the same test binary. Shared writes are atomic.
        unsafe { &*self.view.Value.cast::<Bus>() }
    }

    pub fn launch_publisher(&self) -> Child {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "publisher_process_exit", "--nocapture"])
            .env("SAMEHEAR_SYNTHETIC_WRITER", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut copy = HANDLE::default();
        // Give only this test's child the handle to our anonymous mapping.
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                HANDLE(self.handle.as_raw_handle()),
                HANDLE(child.as_raw_handle()),
                &mut copy,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
            .unwrap();
        }
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&(copy.0 as usize).to_ne_bytes())
            .unwrap();
        child
    }

    pub fn receive_from_parent() -> Self {
        let mut bytes = [0; size_of::<usize>()];
        std::io::stdin().read_exact(&mut bytes).unwrap();
        // SAFETY: The test parent just duplicated this handle into the child.
        Self::map(unsafe { OwnedHandle::from_raw_handle(usize::from_ne_bytes(bytes) as _) })
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: References cannot outlive this view.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
        }
    }
}
