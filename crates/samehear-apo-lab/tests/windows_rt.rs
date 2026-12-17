//! Windows ABI harness. Calls our own in-process COM object on synthetic
//! buffers only. Nothing registers a class or connects to the audio engine.
#![cfg(windows)]

#[path = "windows_rt/contract.rs"]
mod contract;
#[path = "windows_rt/controls.rs"]
mod controls;
#[path = "windows_rt/mapping.rs"]
mod mapping;
use contract::configured;
use mapping::Mapping;
use samehear_apo_lab::{
    receiver::{Identity, Owner, Scan, SimulatedLink, Snapshot},
    Bus, Flag, Key, Mode, Permission, Reader, BLOCK, RATE, TIMEOUT_MS,
};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    ptr,
    rc::Rc,
    slice,
};
use windows::{
    core::{implement, GUID},
    Win32::Media::{
        Audio::Apo::{
            APOInitSystemEffects3, IAudioProcessingObject, IAudioProcessingObjectConfiguration,
            IAudioProcessingObjectRT, IAudioProcessingObjectRT_Impl, IAudioSystemEffects3,
            APO_BUFFER_FLAGS, APO_CONNECTION_PROPERTY, BUFFER_INVALID, BUFFER_SILENT, BUFFER_VALID,
        },
        KernelStreaming::{
            AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS as COMM,
            AUDIO_SIGNALPROCESSINGMODE_DEFAULT as DEFAULT, AUDIO_SIGNALPROCESSINGMODE_RAW as RAW,
        },
    },
};

const KEY: Key = Key {
    device: 1,
    logon: 2,
    generation: 3,
};
const SIGNATURE: u32 = u32::from_be_bytes(*b"ACPS"); // audioenginebaseapo.h

#[implement(
    IAudioProcessingObject,
    IAudioProcessingObjectConfiguration,
    IAudioProcessingObjectRT,
    IAudioSystemEffects3
)]
struct TestEffect {
    memory: Rc<Mapping>,
    time: Rc<Cell<u64>>,
    mode: Cell<Option<Mode>>,
    controls: controls::Controls,
    capacity: Cell<usize>,
    reader: RefCell<Option<Reader<mapping::StreamView>>>,
    link: Rc<Cell<Option<SimulatedLink>>>,
    permission: Permission,
}

impl TestEffect {
    fn disconnect(&self) {
        if self.link.take().is_some() {
            self.memory.bus().invalidate();
        }
    }

    fn discard_pending_music(&self) {
        if let Ok(mut slot) = self.reader.try_borrow_mut() {
            let Some(reader) = slot.as_mut() else { return };
            reader.process(self.time.get(), self.permission, Flag::Invalid, &mut []);
        }
    }
}

impl Drop for TestEffect {
    fn drop(&mut self) {
        self.disconnect();
    }
}

impl IAudioProcessingObjectRT_Impl for TestEffect_Impl {
    fn CalcInputFrames(&self, count: u32) -> u32 {
        count
    }
    fn CalcOutputFrames(&self, count: u32) -> u32 {
        count
    }

    fn APOProcess(
        &self,
        n_in: u32,
        ins: *const *const APO_CONNECTION_PROPERTY,
        n_out: u32,
        outs: *mut *mut APO_CONNECTION_PROPERTY,
    ) {
        if n_out != 1 || outs.is_null() {
            return self.discard_pending_music();
        }
        // SAFETY: This private test host supplies distinct, live descriptors
        // and frame-aligned mono f32 buffers of BLOCK samples each. Only
        // sample storage can alias. ptr::copy handles the in-place case.
        unsafe {
            let Some(out) = (*outs).as_mut() else {
                return self.discard_pending_music();
            };
            out.u32ValidFrameCount = 0;
            out.u32BufferFlags = BUFFER_INVALID;
            if n_in != 1 || ins.is_null() {
                return self.discard_pending_music();
            }
            let Some(input) = (*ins).as_ref() else {
                return self.discard_pending_music();
            };
            let frames = input.u32ValidFrameCount as usize;
            let dst = out.pBuffer as *mut f32;
            let src = input.pBuffer as *const f32;
            if input.u32Signature != SIGNATURE
                || out.u32Signature != SIGNATURE
                || frames == 0
                || frames > self.capacity.get()
                || dst.is_null()
                || !dst.is_aligned()
            {
                return self.discard_pending_music();
            }
            let flag = match input.u32BufferFlags {
                BUFFER_VALID if !src.is_null() && src.is_aligned() => {
                    ptr::copy(src, dst, frames);
                    Flag::Valid
                }
                BUFFER_SILENT => {
                    ptr::write_bytes(dst, 0, frames);
                    Flag::Silent
                }
                _ => return self.discard_pending_music(),
            };
            out.u32ValidFrameCount = frames as u32;
            out.u32BufferFlags = input.u32BufferFlags;
            let Ok(mut slot) = self.reader.try_borrow_mut() else {
                return;
            };
            let Some(reader) = slot.as_mut() else { return };
            let result = reader.process(
                self.time.get(),
                self.permission,
                flag,
                slice::from_raw_parts_mut(dst, frames),
            );
            out.u32BufferFlags = match result.flag {
                Flag::Valid => BUFFER_VALID,
                Flag::Silent => BUFFER_SILENT,
                Flag::Invalid => BUFFER_INVALID,
            };
        }
    }
}

fn effect(
    memory: &Rc<Mapping>,
    time: &Rc<Cell<u64>>,
    init: &APOInitSystemEffects3,
    permission: Permission,
) -> IAudioProcessingObjectRT {
    configured(memory, time, init, permission).0
}

fn init(mode: GUID, discovery: bool) -> APOInitSystemEffects3 {
    let mut info = APOInitSystemEffects3::default();
    info.APOInit.cbSize = size_of::<APOInitSystemEffects3>() as u32;
    info.APOInit.clsid = contract::CLASS;
    info.AudioProcessingMode = mode;
    info.InitializeForDiscoveryOnly = discovery.into();
    info
}

fn invoke(
    effect: &IAudioProcessingObjectRT,
    in_place: bool,
    frames: usize,
    flag: APO_BUFFER_FLAGS,
) -> (APO_CONNECTION_PROPERTY, [f32; BLOCK]) {
    let mut source = [0.125_f32; BLOCK];
    let mut dest = [f32::NAN; BLOCK];
    let input = APO_CONNECTION_PROPERTY {
        pBuffer: source.as_mut_ptr() as usize,
        u32ValidFrameCount: frames as u32,
        u32BufferFlags: flag,
        u32Signature: SIGNATURE,
    };
    let mut output = APO_CONNECTION_PROPERTY {
        pBuffer: if in_place {
            input.pBuffer
        } else {
            dest.as_mut_ptr() as usize
        },
        u32Signature: SIGNATURE,
        ..Default::default()
    };
    // SAFETY: All pointers live for the synchronous, single-threaded call.
    unsafe {
        effect.APOProcess(
            1,
            &ptr::from_ref(&input),
            1,
            &mut ptr::from_mut(&mut output),
        );
    }
    if !in_place {
        assert_eq!(source, [0.125; BLOCK]);
    }
    (output, if in_place { source } else { dest })
}

#[test]
fn synthetic_com_buffers_modes_flags_and_discovery() {
    let memory = Rc::new(Mapping::dsp_fixture());
    let time = Rc::new(Cell::new(0));
    let allowed = Permission::Confirmed;
    let create = |mode, discovery, p| effect(&memory, &time, &init(mode, discovery), p);
    let normal = create(COMM, false, allowed);
    let silent = create(COMM, false, allowed);
    let bypass = [
        create(DEFAULT, false, allowed),
        create(RAW, false, allowed),
        create(GUID::zeroed(), false, allowed),
        create(COMM, true, allowed),
        create(COMM, false, Permission::Unknown),
    ];
    let mut tx = memory.bus().start().unwrap();
    assert!(tx.push(0, &[[0.25; 2]; 2 * BLOCK]));
    unsafe {
        assert_eq!(normal.CalcInputFrames(480), 480);
        assert_eq!(normal.CalcOutputFrames(441), 441);
    }
    for in_place in [false, true] {
        let (result, pcm) = invoke(&normal, in_place, BLOCK, BUFFER_VALID);
        assert_eq!(result.u32BufferFlags, BUFFER_VALID);
        assert_eq!(result.u32ValidFrameCount as usize, BLOCK);
        assert_eq!(pcm, [0.375; BLOCK]);
        let (result, pcm) = invoke(&silent, in_place, BLOCK, BUFFER_SILENT);
        assert_eq!(result.u32BufferFlags, BUFFER_VALID);
        assert_eq!(pcm, [0.25; BLOCK]);
        for pass in &bypass {
            assert_eq!(
                invoke(pass, in_place, BLOCK, BUFFER_VALID).1,
                [0.125; BLOCK]
            );
            let (result, pcm) = invoke(pass, in_place, BLOCK, BUFFER_SILENT);
            assert_eq!(result.u32BufferFlags, BUFFER_SILENT);
            assert_eq!(pcm, [0.; BLOCK]);
        }
    }
    for (frames, flags) in [
        (0, BUFFER_VALID),
        (BLOCK + 1, BUFFER_VALID),
        (BLOCK, BUFFER_INVALID),
    ] {
        let (result, pcm) = invoke(&normal, false, frames, flags);
        assert_eq!(result.u32BufferFlags, BUFFER_INVALID);
        assert_eq!(result.u32ValidFrameCount, 0);
        assert!(pcm.iter().all(|x| x.is_nan()));
    }
}

#[test]
fn invalid_apo_block_does_not_replay_previously_buffered_music() {
    let memory = Rc::new(Mapping::dsp_fixture());
    let time = Rc::new(Cell::new(0));
    let call = effect(&memory, &time, &init(COMM, false), Permission::Confirmed);
    let mut tx = memory.bus().start().unwrap();
    assert!(tx.push(0, &[[0.25; 2]; 2 * BLOCK]));
    assert_eq!(
        invoke(&call, false, BLOCK, BUFFER_INVALID).0.u32BufferFlags,
        BUFFER_INVALID
    );
    assert_eq!(invoke(&call, false, BLOCK, BUFFER_VALID).1, [0.125; BLOCK]);
    assert!(tx.push(0, &[[-0.25; 2]; 2 * BLOCK]));
    assert_eq!(invoke(&call, false, BLOCK, BUFFER_VALID).1, [-0.125; BLOCK]);
}

const CLIENT: Identity = Identity {
    pid: 7,
    process_start: 100,
    session_instance: 2,
};
fn single(started_ms: u64) -> Snapshot<'static> {
    Snapshot {
        started_ms,
        key: KEY,
        scan: Scan::Stable,
        active: &[Owner::Single(CLIENT)],
        muted: Some(false),
    }
}

#[test]
fn another_communications_effect_cuts_off_buffered_music_before_the_next_scan() {
    let memory = Rc::new(Mapping::new());
    let time = Rc::new(Cell::new(0));
    let bus = memory.bus();
    let (call, link) = configured(&memory, &time, &init(COMM, false), Permission::Confirmed);
    let mut monitor = bus.authorize_simulated(0, single(0), link.get()).unwrap();
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &[[0.25; 2]; 3 * BLOCK]));
    assert_eq!(invoke(&call, true, BLOCK, BUFFER_VALID).1, [0.375; BLOCK]);
    let recording = effect(&memory, &time, &init(DEFAULT, false), Permission::Confirmed);
    assert_eq!(
        invoke(&recording, false, BLOCK, BUFFER_VALID).1,
        [0.125; BLOCK]
    );
    assert_eq!(invoke(&call, true, BLOCK, BUFFER_VALID).1, [0.375; BLOCK]);
    let newcomer = effect(&memory, &time, &init(COMM, false), Permission::Confirmed);
    for receiver in [&newcomer, &call] {
        assert_eq!(
            invoke(receiver, false, BLOCK, BUFFER_VALID).1,
            [0.125; BLOCK]
        );
    }
    drop(newcomer);
    assert!(monitor.refresh(1, single(1)).is_err());
    assert!(!tx.push(1, &[[0.25; 2]; 2 * BLOCK]));
}

#[test]
fn publisher_process_exit() {
    if std::env::var_os("SAMEHEAR_SYNTHETIC_WRITER").is_some() {
        let memory = Mapping::receive_from_parent();
        let mut tx = memory.bus().start().unwrap();
        assert!(tx.push(100, &[[0.25; 2]; BLOCK * 3]));
        std::process::exit(37); // Deliberately bypass Publisher::drop.
    }
    let memory = Rc::new(Mapping::new());
    let time = Rc::new(Cell::new(100));
    let (call, link) = configured(&memory, &time, &init(COMM, false), Permission::Confirmed);
    let _monitor = memory
        .bus()
        .authorize_simulated(100, single(100), link.get())
        .unwrap();
    let mut child = memory.launch_publisher();
    assert_eq!(child.wait().unwrap().code(), Some(37));
    // Deliberately leave usable frames queued. The clock here is simulated.
    for age in [0, TIMEOUT_MS - 1, TIMEOUT_MS, TIMEOUT_MS + 10] {
        time.set(100 + age);
        let (output, pcm) = invoke(&call, true, BLOCK, BUFFER_VALID);
        assert_eq!(output.u32BufferFlags, BUFFER_VALID);
        assert_eq!(pcm, [if age < TIMEOUT_MS { 0.375 } else { 0.125 }; BLOCK]);
    }
}
