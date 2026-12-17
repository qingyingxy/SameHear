//! A communication stream can exist before the controller or publisher.
//! No private services or playback buffers are passed to APO initialization.
use crate::{
    effect::Effect_Impl,
    ids::EFFECT,
    transport::{Mapping, StreamView},
};
use samehear_apo_lab::{Action, Flag, Permission, Reader};
use std::{
    cell::UnsafeCell,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
    sync::{
        atomic::{
            AtomicBool,
            Ordering::{Acquire, Release, SeqCst},
        },
        Arc,
    },
};
use windows::{
    core::{Interface, Result, GUID},
    Win32::{
        Foundation::{
            DuplicateHandle, DUPLICATE_HANDLE_OPTIONS, E_INVALIDARG, E_OUTOFMEMORY, E_POINTER,
            HANDLE,
        },
        Media::{
            Audio::{eCapture, Apo::*, IMMDeviceCollection, IMMEndpoint},
            KernelStreaming::AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS,
        },
        System::{
            Com::{CoTaskMemAlloc, CoTaskMemFree},
            Threading::{GetCurrentProcess, SetEvent, EVENT_MODIFY_STATE},
        },
    },
};

// No mutex or waiting on the audio thread. The only mutable RT state is
// the single reader. A conflicting callback or unlock can never borrow it.
struct Slot<T> {
    busy: AtomicBool,
    state: UnsafeCell<T>,
}
// SAFETY: A single acquire/release exchange grants exclusive access to T.
// No references escape the closure; dropping Slot requires exclusive ownership.
unsafe impl<T: Send> Sync for Slot<T> {}
impl<T: Default> Default for Slot<T> {
    fn default() -> Self {
        Self {
            busy: AtomicBool::new(false),
            state: UnsafeCell::default(),
        }
    }
}
impl<T> Slot<T> {
    fn try_with<R>(&self, op: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.busy
            .compare_exchange(false, true, Acquire, Acquire)
            .ok()?;
        struct Guard<'a>(&'a AtomicBool);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Release);
            }
        }
        let _guard = Guard(&self.busy);
        Some(op(unsafe { &mut *self.state.get() }))
    }
}

struct Input {
    map: Arc<Mapping>,
    reader: Reader<StreamView>,
}

// The SDK specifies the endpoint is the last device in the initialization
// collection. Check capture direction and copy its exact opaque ID. No audio
// client, property changes, parsing, name matching or stream activation.
fn endpoint(collection: &IMMDeviceCollection) -> Option<Vec<u16>> {
    unsafe {
        let last = collection.GetCount().ok()?.checked_sub(1)?;
        let device = collection.Item(last).ok()?;
        let endpoint = device.cast::<IMMEndpoint>().ok()?;
        if endpoint.GetDataFlow().ok()? != eCapture {
            return None;
        }
        let id = device.GetId().ok()?;
        if id.is_null() {
            return None;
        }
        let value = id.as_wide().to_vec();
        CoTaskMemFree(Some(id.0.cast()));
        (!value.is_empty()).then_some(value)
    }
}

pub(crate) struct Link {
    // Empty represents only the isolated, device-free fixture, never a wildcard.
    pub(crate) endpoint: Vec<u16>,
    reader: Slot<Option<Input>>,
    enabled: AtomicBool, // Host permits the effect. Never grants a share.
    bound: AtomicBool,   // A fresh, explicit controller request has succeeded.
}

impl Link {
    pub fn from_host(init: &APOInitSystemEffects3) -> Option<Arc<Self>> {
        if init.InitializeForDiscoveryOnly.as_bool()
            || init.AudioProcessingMode != AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS
            || init.pAPOEndpointProperties.is_some()
            || init.pServiceProvider.is_some()
            || init.nSoftwareIoDeviceInCollection != 0
            || init.nSoftwareIoConnectorIndex != 0
        {
            return None;
        }
        let endpoint = match init.pDeviceCollection.as_ref() {
            None => Vec::new(),
            Some(collection) => endpoint(collection)?,
        };
        Some(Arc::new(Self {
            endpoint,
            reader: Slot::default(),
            enabled: AtomicBool::new(true),
            bound: AtomicBool::new(false),
        }))
    }

    pub fn active(&self) -> bool {
        self.enabled.load(SeqCst)
    }

    pub fn bind(&self, map: Arc<Mapping>, reader: Reader<StreamView>) -> Result<()> {
        self.reader
            .try_with(|slot| {
                *slot = Some(Input { map, reader });
                self.bound.store(true, SeqCst);
            })
            .ok_or(APOERR_APO_LOCKED.into())
    }

    pub fn unbind(&self) {
        self.bound.store(false, SeqCst);
        // The control path invalidates the bus first. If RT still owns the
        // reader, free it at the next bind or stream release, never in RT.
        self.reader.try_with(|slot| {
            *slot = None;
        });
    }

    fn enable(&self, events: &mut Events) -> Result<()> {
        if !self.enabled.swap(true, SeqCst) {
            events.notify()?;
        }
        Ok(())
    }

    pub fn invalidate(&self) {
        self.bound.store(false, SeqCst);
        self.reader.try_with(|slot| {
            if let Some(input) = slot {
                input.map.channel().bus.invalidate();
            }
        });
    }

    pub fn revoke(self: &Arc<Self>, events: &mut Events) -> Result<()> {
        self.enabled.store(false, SeqCst);
        self.cancel()?;
        events.notify()
    }

    pub fn mix(&self, samples: &mut [f32], silent: bool) -> bool {
        if !self.active() || !self.bound.load(SeqCst) {
            return false;
        }
        let mixed = self.reader.try_with(|slot| {
            let Some(input) = slot.as_mut() else {
                return false;
            };
            if !self.bound.load(SeqCst) {
                return false;
            }
            let flag = if silent { Flag::Silent } else { Flag::Valid };
            input
                .reader
                .process(
                    input.map.channel().now(),
                    Permission::Confirmed,
                    flag,
                    samples,
                )
                .action
                == Action::Mixed
        });
        mixed.unwrap_or_else(|| {
            self.invalidate();
            false
        })
    }
}

#[derive(Default)]
pub(crate) struct Events {
    legacy: Option<OwnedHandle>,
    modern: Option<OwnedHandle>,
}
impl Events {
    fn notify(&self) -> Result<()> {
        for event in [&self.legacy, &self.modern].into_iter().flatten() {
            unsafe {
                SetEvent(HANDLE(event.as_raw_handle()))?;
            }
        }
        Ok(())
    }
}

fn report<T: Copy>(
    out: *mut *mut T,
    count: *mut u32,
    item: Option<T>,
    event: HANDLE,
    observer: &mut Option<OwnedHandle>,
) -> Result<()> {
    if out.is_null() || count.is_null() || !out.is_aligned() || !count.is_aligned() {
        return Err(E_POINTER.into());
    }
    // SAFETY: Out parameters follow the COM contract. Keep only an owned
    // duplicate of a caller event. The returned array belongs to the caller.
    unsafe {
        out.write(ptr::null_mut());
        count.write(0);
        let notify = if event.0.is_null() {
            None
        } else {
            let mut copy = HANDLE::default();
            let process = GetCurrentProcess();
            DuplicateHandle(
                process,
                event,
                process,
                &mut copy,
                EVENT_MODIFY_STATE.0,
                false,
                DUPLICATE_HANDLE_OPTIONS::default(),
            )?;
            Some(OwnedHandle::from_raw_handle(copy.0))
        };
        if let Some(value) = item {
            let p = CoTaskMemAlloc(size_of::<T>()).cast::<T>();
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            p.write(value);
            out.write(p);
            count.write(1);
        }
        *observer = notify;
    }
    Ok(())
}

impl IAudioSystemEffects2_Impl for Effect_Impl {
    fn GetEffectsList(&self, out: *mut *mut GUID, count: *mut u32, event: HANDLE) -> Result<()> {
        let mut guard = self.control()?;
        let id = self
            .settings()?
            .link
            .as_ref()
            .filter(|x| x.active())
            .map(|_| EFFECT);
        report(out, count, id, event, &mut guard.events.legacy)
    }
}

impl IAudioSystemEffects3_Impl for Effect_Impl {
    fn GetControllableSystemEffectsList(
        &self,
        out: *mut *mut AUDIO_SYSTEMEFFECT,
        count: *mut u32,
        event: HANDLE,
    ) -> Result<()> {
        let mut guard = self.control()?;
        let item = self
            .settings()?
            .link
            .as_ref()
            .map(|link| AUDIO_SYSTEMEFFECT {
                id: EFFECT,
                canSetState: true.into(),
                state: if link.active() {
                    AUDIO_SYSTEMEFFECT_STATE_ON
                } else {
                    AUDIO_SYSTEMEFFECT_STATE_OFF
                },
            });
        report(out, count, item, event, &mut guard.events.modern)
    }

    fn SetAudioSystemEffectState(&self, id: &GUID, state: AUDIO_SYSTEMEFFECT_STATE) -> Result<()> {
        if *id != EFFECT {
            return Err(E_INVALIDARG.into());
        }
        let link = self.settings()?.link.as_ref().ok_or(E_INVALIDARG)?;
        let mut guard = self.control()?;
        match state {
            AUDIO_SYSTEMEFFECT_STATE_ON => link.enable(&mut guard.events),
            AUDIO_SYSTEMEFFECT_STATE_OFF if link.active() => link.revoke(&mut guard.events),
            AUDIO_SYSTEMEFFECT_STATE_OFF => Ok(()),
            _ => Err(E_INVALIDARG.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Slot;
    #[test]
    fn contended_slot_never_waits_or_allows_a_second_borrow() {
        let slot = Slot::<u64>::default();
        slot.try_with(|value| {
            *value = 4;
            assert_eq!(slot.try_with(|_| 1), None);
            std::thread::scope(|scope| {
                scope.spawn(|| assert_eq!(slot.try_with(|_| 1), None));
            });
        })
        .unwrap();
        assert_eq!(slot.try_with(|x| *x), Some(4));
    }
}
