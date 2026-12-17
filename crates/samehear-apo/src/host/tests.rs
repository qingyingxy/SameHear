use crate::{
    ids::{LAB_CLASS, PASS_CLASS},
    media::Descriptor,
    provider::{channel, scan, Controller},
    stream::{initialize, Stream},
};
use samehear_apo_lab::{receiver::Denied, BLOCK};
use windows::{
    core::{Interface, GUID},
    Win32::{
        Media::{
            Audio::Apo::*,
            KernelStreaming::{
                AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS as COMM,
                AUDIO_SIGNALPROCESSINGMODE_DEFAULT as DEFAULT,
                AUDIO_SIGNALPROCESSINGMODE_RAW as RAW,
            },
        },
        System::Com::IClassFactory,
    },
};

const ON: AUDIO_SYSTEMEFFECT_STATE = AUDIO_SYSTEMEFFECT_STATE_ON;
const OFF: AUDIO_SYSTEMEFFECT_STATE = AUDIO_SYSTEMEFFECT_STATE_OFF;
const RATES: [u32; 5] = [16_000, 32_000, 44_100, 48_000, 96_000];

pub fn contract(factory: &IClassFactory, class: GUID) {
    let apo: IAudioProcessingObject = unsafe { factory.CreateInstance(None).unwrap() };
    let cfg: IAudioProcessingObjectConfiguration = apo.cast().unwrap();
    let d = Descriptor::new(48_000, 1, 480);
    unsafe {
        assert_eq!(
            cfg.LockForProcess(&[&d.0], &[&d.0]).unwrap_err().code(),
            APOERR_NOT_INITIALIZED
        );
        assert!(apo.Initialize(&[]).is_err());
    }
    assert!(initialize(&apo, GUID::zeroed(), COMM, false).is_err());
    assert_eq!(
        factory
            .cast::<crate::transport::IOfflineController>()
            .is_ok(),
        class == LAB_CLASS
    );
    initialize(&apo, class, COMM, false).unwrap();
    assert!(initialize(&apo, class, COMM, false).is_err());
    unsafe {
        for unsupported in [
            Descriptor::new(8000, 1, 80),
            Descriptor::new(48000, 6, 480),
            Descriptor::new(44100, 1, 441),
            Descriptor::new(48000, 2, 480),
        ] {
            assert!(apo
                .IsInputFormatSupported(d.media(), unsupported.media())
                .is_err());
            assert!(apo
                .IsOutputFormatSupported(d.media(), unsupported.media())
                .is_err());
            assert!(cfg.LockForProcess(&[&d.0], &[&unsupported.0]).is_err());
        }
        let long = Descriptor::new(48000, 1, 961);
        assert!(cfg.LockForProcess(&[&long.0], &[&long.0]).is_err());
        assert!(cfg.LockForProcess(&[], &[&d.0]).is_err());
        cfg.LockForProcess(&[&d.0], &[&d.0]).unwrap();
        assert!(cfg.LockForProcess(&[&d.0], &[&d.0]).is_err());
        cfg.UnlockForProcess().unwrap();
        assert!(cfg.UnlockForProcess().is_err());
    }
    for rate in RATES {
        for ch in 1..=2 {
            let stream = Stream::new(factory, class, COMM, false, rate, ch);
            if class == LAB_CLASS {
                assert_eq!(stream.state(None), Some(ON));
            }
            let n = stream.channels * stream.frames;
            for in_place in [false, true] {
                let mut original = vec![0.1; n];
                original[..4].copy_from_slice(&[
                    -0.0,
                    f32::from_bits(0x7fc00001),
                    -1.125,
                    f32::INFINITY,
                ]);
                let mut samples = original.clone();
                assert_eq!(
                    stream.block(&mut samples, BUFFER_VALID, in_place),
                    BUFFER_VALID
                );
                assert!(samples
                    .iter()
                    .zip(&original)
                    .all(|(x, y)| x.to_bits() == y.to_bits()));
                assert_eq!(
                    stream.block(&mut samples, BUFFER_SILENT, in_place),
                    BUFFER_SILENT
                );
                assert!(samples.iter().all(|x| x.to_bits() == 0));
                assert_eq!(
                    stream.block(&mut samples, BUFFER_INVALID, in_place),
                    BUFFER_INVALID
                );
                let mut long = vec![1.; 3 * n];
                assert_eq!(
                    stream.block(&mut long, BUFFER_VALID, in_place),
                    BUFFER_INVALID
                );
                assert!(long.iter().all(|x| *x == 1.));
            }
            unsafe {
                stream.cfg.UnlockForProcess().unwrap();
                assert_eq!(
                    stream.block(&mut vec![0.; n], BUFFER_VALID, true),
                    BUFFER_INVALID
                );
            }
        }
    }
    let label = if class == PASS_CLASS {
        "原声"
    } else {
        "混音"
    };
    println!("通过 · {label}版的 COM 接口、10 种格式、静默和越界保护");
}

pub fn mix(factory: &IClassFactory) {
    for rate in RATES {
        for ch in 1..=2 {
            let map = channel(false);
            let bus = &map.channel().bus;
            let stream = Stream::new(factory, LAB_CLASS, COMM, false, rate, ch);
            let mut tx = bus.start().unwrap();
            assert_eq!(
                bus.authorize_opted_in_stream(0, scan(&map, 0)).err(),
                Some(Denied::NoBinding)
            );
            assert!(!tx.push(0, &[[0.25; 2]; BLOCK]));
            stream.switch(ON).unwrap();
            assert_eq!(stream.state(None), Some(ON));
            assert!(!tx.push(0, &[[0.25; 2]; BLOCK]));
            let controller = Controller::new(factory);
            let _id = controller.start(&map);
            let _monitor = bus.authorize_opted_in_stream(0, scan(&map, 0)).unwrap();
            assert!(tx.push(0, &[[0.25; 2]; BLOCK * 2]));
            for (mode, discovery) in [
                (DEFAULT, false),
                (RAW, false),
                (COMM, true),
                (GUID::zeroed(), false),
            ] {
                let other = Stream::new(factory, LAB_CLASS, mode, discovery, rate, ch);
                assert_eq!(other.state(None), None);
                assert!(other.switch(ON).is_err());
                other.expect(0.125);
            }
            stream.expect(0.375);
            assert!(tx.push(0, &[[0.25; 2]; BLOCK]));
            let mut silent = vec![f32::NAN; stream.frames * stream.channels];
            assert_eq!(
                stream.block(&mut silent, BUFFER_SILENT, false),
                BUFFER_VALID
            );
            assert!(silent.iter().all(|x| (*x - 0.25).abs() < 2e-6));
            stream.switch(OFF).unwrap();
            stream.switch(ON).unwrap();
            assert!(!tx.push(0, &[[0.25; 2]; BLOCK]));
            stream.expect(0.125);
        }
    }
    println!("通过 · 10 种格式均能叠加音乐，停止分享后仅保留原声");
}

pub fn in_call(factory: &IClassFactory) {
    use crate::transport::CURRENT_STREAM;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{CreateEventW, WaitForSingleObject},
    };
    let ctrl = Controller::new(factory);
    let capture = || Stream::new(factory, LAB_CLASS, COMM, false, 48_000, 1);
    assert!(ctrl.offer().is_err());
    let call = capture();
    call.expect(0.125);
    let pending = ctrl.offer().unwrap();
    let extra = capture();
    assert!(ctrl.offer().is_err());
    drop(extra);
    let map = channel(false);
    let key = map.channel().key;
    assert!(ctrl.submit(pending, CURRENT_STREAM, &map, key).is_err());
    let token = ctrl.offer().unwrap();
    let mut wrong = key;
    wrong.device += 1;
    assert!(ctrl.submit(token, CURRENT_STREAM, &map, wrong).is_err());
    assert!(ctrl.submit(token, GUID::zeroed(), &map, key).is_err());
    assert!(ctrl
        .submit(GUID::zeroed(), CURRENT_STREAM, &map, key)
        .is_err());
    call.expect(0.125);
    let old = ctrl.offer().unwrap();
    drop(call);
    assert!(ctrl.offer().is_err());
    let call = capture();
    assert!(ctrl.submit(old, CURRENT_STREAM, &map, key).is_err());

    let event = unsafe { CreateEventW(None, false, false, None).unwrap() };
    let _handle = unsafe { OwnedHandle::from_raw_handle(event.0) };
    assert_eq!(call.state(Some(event)), Some(ON));
    call.switch(OFF).unwrap();
    assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
    assert!(ctrl.offer().is_err());
    assert_eq!(call.state(None), Some(OFF));
    call.switch(ON).unwrap();
    assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_TIMEOUT);
    call.expect(0.125);
    // Start, stop and restart without replacing the capture or asking the
    // recording client to provide a service or change its effect settings.
    let mut previous = GUID::zeroed();
    for round in 0..10 {
        let next = channel(false);
        let bus = &next.channel().bus;
        let id = ctrl.start(&next);
        assert!(!bus.revoked());
        assert!(ctrl.offer().is_err());
        assert!(ctrl.stop(previous).is_err());
        assert!(ctrl
            .submit(id, CURRENT_STREAM, &next, next.channel().key)
            .is_err());
        let mut monitor = bus.authorize_opted_in_stream(0, scan(&next, 0)).unwrap();
        let mut tx = bus.start().unwrap();
        let music = if round % 2 == 0 { 0.25 } else { -0.25 };
        assert!(tx.push(0, &[[music; 2]; BLOCK * 3]));
        call.expect(0.125 + music);
        match round {
            0 | 1 => ctrl.stop(id).unwrap(),
            2 => unsafe { call.apo.Reset().unwrap() },
            3 => {
                call.switch(OFF).unwrap();
                call.switch(ON).unwrap();
            }
            4 => {
                let mut muted = scan(&next, 1);
                muted.muted = Some(true);
                assert_eq!(monitor.refresh(1, muted), Err(Denied::Muted));
            }
            5 => {
                let second = capture();
                call.expect(0.125);
                second.expect(0.125);
                assert!(ctrl.offer().is_err());
                drop(second);
            }
            6 => {
                next.channel().advance_to(50);
                call.expect(0.125);
            }
            7 => {
                assert!(tx.push(40, &[[music; 2]; BLOCK]));
                assert!(tx.push(80, &[[music; 2]; BLOCK]));
                next.channel().advance_to(100);
                call.expect(0.125);
            }
            8 => {
                let mut changed = scan(&next, 1);
                changed.key.device += 1;
                assert_eq!(monitor.refresh(1, changed), Err(Denied::Changed));
            }
            _ => {
                assert_eq!(
                    call.block(&mut [0.; BLOCK], BUFFER_INVALID, true),
                    BUFFER_INVALID
                );
            }
        }
        call.expect(0.125);
        assert!(bus.revoked());
        assert!(!tx.push(0, &[[music; 2]; BLOCK]));
        assert!(monitor.refresh(1, scan(&next, 1)).is_err());
        previous = id;
    }
    let old = ctrl.start(&map);
    unsafe {
        call.cfg.UnlockForProcess().unwrap();
    }
    assert!(map.channel().bus.revoked());
    assert!(ctrl.offer().is_err());
    let next = capture();
    next.expect(0.125);
    assert!(ctrl.submit(old, CURRENT_STREAM, &map, key).is_err());
    let last = channel(false);
    ctrl.start(&last);
    drop(next);
    assert!(last.channel().bus.revoked());
    assert!(ctrl.offer().is_err());
    println!("通过 · 同一条模拟通话中 10 轮分享，切换设备、静音、超时、重拨和失效授权均已检查");
}

pub fn race(factory: &IClassFactory) {
    use crate::ids::PROP;
    use std::{ptr, sync::mpsc::sync_channel};
    use windows::{
        core::AgileReference,
        Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    };
    let call = Stream::new(factory, LAB_CLASS, COMM, false, 16_000, 2);
    let bridge = AgileReference::new(&call.rt).unwrap();
    let ctrl = Controller::new(factory);
    let (go, start) = sync_channel::<()>(0);
    let (done, result) = sync_channel::<bool>(0);
    let worker = std::thread::spawn(move || {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        let rt = bridge.resolve().unwrap();
        while start.recv().is_ok() {
            let mut pcm = [0.125_f32; 640];
            let input = APO_CONNECTION_PROPERTY {
                pBuffer: pcm.as_mut_ptr() as usize,
                u32ValidFrameCount: 320,
                u32BufferFlags: BUFFER_VALID,
                u32Signature: PROP,
            };
            let mut output = input;
            unsafe {
                rt.APOProcess(
                    1,
                    &ptr::from_ref(&input),
                    1,
                    &mut ptr::from_mut(&mut output),
                );
            }
            assert_eq!(output.u32BufferFlags, BUFFER_VALID);
            assert_eq!(output.u32ValidFrameCount, 320);
            let voice = pcm.iter().all(|&x| x == 0.125);
            let mix = pcm.iter().all(|&x| (x - 0.375).abs() < 2e-6);
            assert!(voice || mix);
            done.send(mix).unwrap();
        }
        drop(rt);
        drop(bridge);
        unsafe {
            CoUninitialize();
        }
    });
    for i in 0..128 {
        let map = channel(false);
        let bus = &map.channel().bus;
        let id = ctrl.start(&map);
        let _monitor = bus.authorize_opted_in_stream(0, scan(&map, 0)).unwrap();
        let mut tx = bus.start().unwrap();
        assert!(tx.push(0, &[[0.25; 2]; BLOCK * 4]));
        go.send(()).unwrap();
        if i % 2 == 0 {
            std::thread::yield_now();
        }
        ctrl.stop(id).unwrap();
        let _ = result.recv().unwrap();
        go.send(()).unwrap();
        assert!(!result.recv().unwrap());
        assert!(bus.revoked());
    }
    drop(go);
    worker.join().unwrap();
    println!("通过 · 128 轮并发停止与处理，未发现半块混音或停止后继续传送");
}
