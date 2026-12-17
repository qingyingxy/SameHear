//! Standalone capture APO prototype. No self-registration, device activation,
//! named IPC, background threads, or audio endpoint access. Only the distinct
//! offline build can receive a private bus from a cooperating synthetic host.
#![cfg(windows)]
#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(feature = "offline-host")]
mod broker;
mod effect;
pub mod ids;
#[cfg(feature = "offline-host")]
mod offline;
#[cfg(feature = "offline-host")]
use transport::IOfflineController;
mod process;
#[cfg(feature = "offline-host")]
pub mod transport;

use std::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
};
use windows::{
    core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT},
    Win32::{
        Foundation::{
            CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_NOINTERFACE, E_POINTER,
            E_UNEXPECTED, S_FALSE, S_OK,
        },
        Media::Audio::Apo::*,
        System::Com::{IClassFactory, IClassFactory_Impl},
    },
};

#[cfg(feature = "offline-host")]
use ids::LAB_CLASS as CLASS;
#[cfg(not(feature = "offline-host"))]
use ids::PASS_CLASS as CLASS;

static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCKS: AtomicUsize = AtomicUsize::new(0);

struct Lifetime;
impl Lifetime {
    fn acquire() -> Self {
        OBJECTS.fetch_add(1, SeqCst);
        Self
    }
}
impl Drop for Lifetime {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, SeqCst);
    }
}

#[cfg_attr(feature = "offline-host", implement(IClassFactory, IOfflineController))]
#[cfg_attr(not(feature = "offline-host"), implement(IClassFactory))]
struct Factory {
    _lifetime: Lifetime,
}

unsafe fn request(iid: *const GUID, out: *mut *mut c_void) -> Result<GUID> {
    if out.is_null() || !out.is_aligned() {
        return Err(E_POINTER.into());
    }
    // SAFETY: COM requires a writable out pointer and a readable IID.
    unsafe { out.write(ptr::null_mut()) };
    if iid.is_null() || !iid.is_aligned() {
        return Err(E_POINTER.into());
    }
    Ok(unsafe { iid.read() })
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        let iid = unsafe { request(iid, out)? };
        if outer.as_ref().is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if !matches!(
            iid,
            IUnknown::IID
                | IAudioProcessingObject::IID
                | IAudioProcessingObjectConfiguration::IID
                | IAudioProcessingObjectRT::IID
                | IAudioSystemEffects::IID
                | IAudioSystemEffects2::IID
                | IAudioSystemEffects3::IID
        ) {
            return Err(E_NOINTERFACE.into());
        }
        let object: effect::IProcessingAbi = effect::Effect::new().into();
        // SAFETY: Only normal public COM interfaces reach QueryInterface.
        unsafe { object.query(&iid, out).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        LOCKS
            .fetch_update(SeqCst, SeqCst, |n| {
                if lock.as_bool() {
                    n.checked_add(1)
                } else {
                    n.checked_sub(1)
                }
            })
            .map(|_| ())
            .map_err(|_| E_UNEXPECTED.into())
    }
}

/// # Safety
/// The caller follows the Windows DllGetClassObject pointer contract.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let iid = match unsafe { request(iid, out) } {
        Ok(value) => value,
        Err(e) => return e.code(),
    };
    if class.is_null() || !class.is_aligned() {
        return E_POINTER;
    }
    if unsafe { class.read() } != CLASS {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    if !matches!(iid, IUnknown::IID | IClassFactory::IID) {
        return E_NOINTERFACE;
    }
    let factory: IClassFactory = Factory {
        _lifetime: Lifetime::acquire(),
    }
    .into();
    unsafe { factory.query(&iid, out) }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(SeqCst) == 0 && LOCKS.load(SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
