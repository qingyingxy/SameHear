//! Single-threaded COM control tests. Handles are private test events. This
//! never touches IAudioEffectsManager or any actual Windows audio setting.
use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::{
            DuplicateHandle, DUPLICATE_HANDLE_OPTIONS, E_INVALIDARG, E_OUTOFMEMORY, E_POINTER,
            HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Media::Audio::Apo::*,
        System::{
            Com::{CoTaskMemAlloc, CoTaskMemFree},
            Threading::{
                CreateEventW, GetCurrentProcess, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
            },
        },
    },
};

// Deliberately private. Never impersonate an OS or vendor effect.
const EFFECT: GUID = GUID::from_u128(0xd5d32f74_7c25_4e8e_8239_202e1105eaad);
const OFF: AUDIO_SYSTEMEFFECT_STATE = AUDIO_SYSTEMEFFECT_STATE_OFF;
const ON: AUDIO_SYSTEMEFFECT_STATE = AUDIO_SYSTEMEFFECT_STATE_ON;

#[derive(Default)]
pub(super) struct Controls {
    available: Cell<bool>,
    enabled: Cell<bool>,
    legacy: RefCell<Option<OwnedHandle>>,
    modern: RefCell<Option<OwnedHandle>>,
}

impl Controls {
    pub fn initialize(&self, supported: bool) {
        self.available.set(supported);
        self.enabled.set(supported);
    }

    pub fn enabled(&self) -> bool {
        self.enabled.get()
    }
}

fn duplicate(event: HANDLE) -> Result<Option<OwnedHandle>> {
    if event.0.is_null() {
        return Ok(None);
    }
    let mut copy = HANDLE::default();
    // SAFETY: Only the harness supplies these handles. Own only our duplicate.
    unsafe {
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
        Ok(Some(OwnedHandle::from_raw_handle(copy.0)))
    }
}

unsafe fn report<T: Copy>(
    output: *mut *mut T,
    count: *mut u32,
    item: Option<T>,
    observer: &RefCell<Option<OwnedHandle>>,
    event: HANDLE,
) -> Result<()> {
    if output.is_null() || count.is_null() {
        return Err(E_POINTER.into());
    }
    // SAFETY: Each caller supplies two distinct, writable out parameters.
    // Both GUID and AUDIO_SYSTEMEFFECT are plain, naturally aligned data.
    unsafe {
        output.write(ptr::null_mut());
        count.write(0);
        let notify = duplicate(event)?;
        if let Some(value) = item {
            let buffer = CoTaskMemAlloc(size_of::<T>()).cast::<T>();
            if buffer.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            buffer.write(value);
            output.write(buffer);
            count.write(1);
        }
        observer.replace(notify);
    }
    Ok(())
}

impl IAudioSystemEffects2_Impl for TestEffect_Impl {
    fn GetEffectsList(&self, output: *mut *mut GUID, count: *mut u32, event: HANDLE) -> Result<()> {
        self.mode.get().ok_or(APOERR_NOT_INITIALIZED)?;
        let active = self.controls.enabled().then_some(EFFECT);
        unsafe { report(output, count, active, &self.controls.legacy, event) }
    }
}

impl IAudioSystemEffects3_Impl for TestEffect_Impl {
    fn GetControllableSystemEffectsList(
        &self,
        output: *mut *mut AUDIO_SYSTEMEFFECT,
        count: *mut u32,
        event: HANDLE,
    ) -> Result<()> {
        self.mode.get().ok_or(APOERR_NOT_INITIALIZED)?;
        let item = self.controls.available.get().then_some(AUDIO_SYSTEMEFFECT {
            id: EFFECT,
            canSetState: true.into(),
            state: if self.controls.enabled() { ON } else { OFF },
        });
        unsafe { report(output, count, item, &self.controls.modern, event) }
    }

    fn SetAudioSystemEffectState(&self, id: &GUID, state: AUDIO_SYSTEMEFFECT_STATE) -> Result<()> {
        self.mode.get().ok_or(APOERR_NOT_INITIALIZED)?;
        if *id != EFFECT || !self.controls.available.get() || !matches!(state, OFF | ON) {
            return Err(E_INVALIDARG.into());
        }
        let enabled = state == ON;
        if self.controls.enabled.replace(enabled) == enabled {
            return Ok(());
        }
        // Enablement only allows future setup. It never creates a receiver
        // binding or revives queued audio from a disconnected stream.
        if !enabled {
            self.disconnect();
            self.reader.take();
        }
        for observer in [&self.controls.legacy, &self.controls.modern] {
            if let Some(handle) = observer.borrow().as_ref() {
                unsafe { SetEvent(HANDLE(handle.as_raw_handle()))? };
            }
        }
        Ok(())
    }
}

fn state(fx: &IAudioSystemEffects3, event: Option<HANDLE>) -> Option<AUDIO_SYSTEMEFFECT_STATE> {
    let mut output = ptr::null_mut();
    let mut count = u32::MAX;
    unsafe {
        fx.GetControllableSystemEffectsList(&mut output, &mut count, event)
            .unwrap();
        if count == 0 {
            assert!(output.is_null());
            return None;
        }
        assert_eq!(count, 1);
        assert!(!output.is_null());
        let value = output.read();
        CoTaskMemFree(Some(output.cast()));
        assert_eq!(value.id, EFFECT);
        assert!(value.canSetState.as_bool());
        Some(value.state)
    }
}

fn listed(fx: &IAudioSystemEffects2) -> bool {
    let mut output = ptr::null_mut();
    let mut count = u32::MAX;
    unsafe {
        fx.GetEffectsList(&mut output, &mut count, HANDLE::default())
            .unwrap();
        if count == 0 {
            assert!(output.is_null());
            return false;
        }
        assert_eq!(count, 1);
        assert!(!output.is_null());
        let id = output.read();
        CoTaskMemFree(Some(output.cast()));
        assert_eq!(id, EFFECT);
        true
    }
}

#[test]
fn disabling_an_effect_revokes_the_share_and_enabling_does_not_resume_it() {
    let memory = Rc::new(Mapping::new());
    let time = Rc::new(Cell::new(0));
    let bus = memory.bus();
    let (call, link) = configured(&memory, &time, &init(COMM, false), Permission::Confirmed);
    let mut monitor = bus.authorize_simulated(0, single(0), link.get()).unwrap();
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &[[0.25; 2]; 3 * BLOCK]));
    let fx: IAudioSystemEffects3 = call.cast().unwrap();
    let legacy: IAudioSystemEffects2 = call.cast().unwrap();
    unsafe {
        let event = CreateEventW(None, false, false, None).unwrap();
        let _event_owner = OwnedHandle::from_raw_handle(event.0);
        assert!(listed(&legacy));
        assert_eq!(state(&fx, Some(event)), Some(ON));
        assert!(fx.SetAudioSystemEffectState(GUID::zeroed(), OFF).is_err());
        assert!(fx
            .SetAudioSystemEffectState(EFFECT, AUDIO_SYSTEMEFFECT_STATE(3))
            .is_err());
        assert_eq!(WaitForSingleObject(event, 0), WAIT_TIMEOUT);
        assert_eq!(invoke(&call, true, BLOCK, BUFFER_VALID).1, [0.375; BLOCK]);
        fx.SetAudioSystemEffectState(EFFECT, OFF).unwrap();
        assert_eq!(WaitForSingleObject(event, 0), WAIT_OBJECT_0);
        assert_eq!(state(&fx, None), Some(OFF)); // also unsubscribe
        assert!(!listed(&legacy));
        assert_eq!(invoke(&call, false, BLOCK, BUFFER_VALID).1, [0.125; BLOCK]);
        fx.SetAudioSystemEffectState(EFFECT, ON).unwrap();
        assert_eq!(WaitForSingleObject(event, 0), WAIT_TIMEOUT);
        assert_eq!(state(&fx, None), Some(ON));
        assert!(listed(&legacy));
    }
    assert!(link.get().is_none());
    assert!(monitor.refresh(1, single(1)).is_err());
    assert!(!tx.push(1, &[[0.25; 2]; BLOCK]));
    assert_eq!(invoke(&call, true, BLOCK, BUFFER_VALID).1, [0.125; BLOCK]);
}

#[test]
fn querying_or_toggling_a_discovery_copy_never_arms_or_stops_another_stream() {
    let memory = Rc::new(Mapping::new());
    let time = Rc::new(Cell::new(0));
    let bus = memory.bus();
    let (call, link) = configured(&memory, &time, &init(COMM, false), Permission::Confirmed);
    let _monitor = bus.authorize_simulated(0, single(0), link.get()).unwrap();
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &[[0.25; 2]; 2 * BLOCK]));
    for mode in [COMM, RAW, DEFAULT, GUID::zeroed()] {
        let (copy, link) = configured(&memory, &time, &init(mode, true), Permission::Confirmed);
        let fx: IAudioSystemEffects3 = copy.cast().unwrap();
        assert!(link.get().is_none());
        assert_eq!(state(&fx, None), (mode == COMM).then_some(ON));
        assert_eq!(listed(&fx), mode == COMM);
        for change in [OFF, ON] {
            assert_eq!(
                unsafe { fx.SetAudioSystemEffectState(EFFECT, change) }.is_ok(),
                mode == COMM
            );
            assert_eq!(invoke(&copy, true, BLOCK, BUFFER_VALID).1, [0.125; BLOCK]);
        }
    }
    assert_eq!(invoke(&call, true, BLOCK, BUFFER_VALID).1, [0.375; BLOCK]);
}
