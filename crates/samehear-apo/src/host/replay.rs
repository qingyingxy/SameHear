//! Exercise the exact release DLL with a separate music-publishing process.
//! The pipes carry only the private startup handle, clocked commands and acks.
//! Only the anonymous section transports stereo PCM. No actual audio devices.
use crate::{
    ids::LAB_CLASS,
    provider::{channel, scan, Controller},
    stream::Stream,
    transport::Mapping,
};
use samehear_apo_lab::{Key, BLOCK, RATE};
use samehear_audio::Mixer;
use std::{
    fs,
    io::{Read, Write},
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    process::{Child, Command, Stdio},
};
use windows::Win32::{
    Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE},
    Media::{
        Audio::Apo::*,
        KernelStreaming::{
            AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS as COMM,
            AUDIO_SIGNALPROCESSINGMODE_DEFAULT as DEFAULT, AUDIO_SIGNALPROCESSINGMODE_RAW as RAW,
        },
    },
    System::{Com::IClassFactory, Threading::GetCurrentProcess},
};

const LENGTH: usize = RATE * 10;
const STOP: usize = RATE * 5;
// Only embed the two fixture excerpts and one extra pre-roll packet.
const BYTES: usize = 44 + 4 * LENGTH + 2 * BLOCK;
static WAV: [u8; BYTES] = *include_bytes!("../../../../docs/SameHear-call-60s.wav")
    .first_chunk::<BYTES>()
    .unwrap();

fn sample(i: usize) -> f32 {
    let p = 44 + 2 * i;
    i16::from_le_bytes([WAV[p], WAV[p + 1]]) as f32 / 32768.
}

fn start_child(map: &Mapping, balanced: bool) -> Child {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--fixture-writer")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut copy = HANDLE::default();
    unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            HANDLE(map.handle.as_raw_handle()),
            HANDLE(child.as_raw_handle()),
            &mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
        .unwrap();
    }
    let input = child.stdin.as_mut().unwrap();
    input.write_all(&(copy.0 as usize).to_le_bytes()).unwrap();
    input
        .write_all(&map.channel().key.generation.to_le_bytes())
        .unwrap();
    input.write_all(&[u8::from(balanced)]).unwrap();
    assert_eq!(ack(&mut child), 1);
    child
}

fn ack(child: &mut Child) -> u8 {
    let mut result = [0; 1];
    child
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut result)
        .unwrap();
    result[0]
}

fn command(child: &mut Child, value: u8) -> u8 {
    child.stdin.as_mut().unwrap().write_all(&[value]).unwrap();
    ack(child)
}

// A quiet synthetic player on the sender side. No gain adjustment is
// applied to the receiving APO or to its simulated microphone stream.
fn player_for_fixture(balanced: bool) -> Mixer {
    let mut player = Mixer::default();
    player.gains(if balanced { 40 } else { 100 }, 0);
    player.reset();
    player.enhance_music(balanced);
    player
}

fn feed(player: &mut Mixer, begin: usize, balanced: bool) {
    for pos in begin..begin + BLOCK {
        let x = sample(pos) * if balanced { 0.25 } else { 1. };
        player.push_app([x; 2]);
    }
}

// Called only in our synthetic producer child. The numeric handle is a
// DuplicateHandle copy in *this* process; it is never a name or a PID.
pub fn writer() {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut handle = [0; size_of::<usize>()];
    let mut generation = [0; 8];
    input.read_exact(&mut handle).unwrap();
    input.read_exact(&mut generation).unwrap();
    let mut option = [0; 1];
    input.read_exact(&mut option).unwrap();
    let balanced = option[0] == 1;
    let key = Key {
        device: 1,
        logon: 2,
        generation: u64::from_le_bytes(generation),
    };
    let map = unsafe {
        Mapping::receive(
            OwnedHandle::from_raw_handle(usize::from_le_bytes(handle) as _),
            key,
            false,
        )
        .unwrap()
    };
    let data = map.channel();
    let mut tx = data.bus.start().unwrap();
    let mut player = player_for_fixture(balanced);
    let mut frames = [[0.; 2]; BLOCK];
    feed(&mut player, LENGTH, balanced);
    let mut pos = LENGTH + BLOCK;
    let mut status = 1;
    loop {
        output.write_all(&[status]).unwrap();
        output.flush().unwrap();
        let mut cmd = [0];
        if input.read_exact(&mut cmd).is_err() {
            break;
        }
        match cmd[0] {
            b'M' => {
                assert!(pos <= 2 * LENGTH);
                feed(&mut player, pos, balanced);
                pos += BLOCK;
                let levels = player.render(&mut frames);
                assert_eq!(levels.mic, 0.);
                assert!(!levels.limited && player.dropped() == 0);
                status = u8::from(tx.push(data.now(), &frames));
            }
            b'X' => {
                // An abnormal exit intentionally bypasses Publisher::drop.
                assert!(tx.push(data.now(), &[[0.25; 2]; 4 * BLOCK]));
                std::process::exit(37);
            }
            b'Q' => break,
            _ => std::process::exit(2),
        }
    }
}

fn attach(factory: &IClassFactory, map: &Mapping) -> (Stream, windows::core::GUID) {
    let call = Stream::new(factory, LAB_CLASS, COMM, false, RATE as u32, 1);
    call.expect(0.125);
    let id = Controller::new(factory).start(map);
    (call, id)
}

fn render(factory: &IClassFactory, collision: bool, balanced: bool) -> (Vec<f32>, Vec<f32>) {
    let map = channel(false);
    let ch = map.channel();
    let (call, id) = attach(factory, &map);
    let other = |mode| Stream::new(factory, LAB_CLASS, mode, false, RATE as u32, 1);
    let default = other(DEFAULT);
    let raw = other(RAW);
    let mut second = None;
    let mut child = start_child(&map, balanced);
    let mut monitor = ch.bus.authorize_opted_in_stream(0, scan(&map, 0)).unwrap();
    assert_eq!(command(&mut child, b'M'), 1); // Music-only pre-roll.
    let voice = (0..LENGTH).map(sample).collect::<Vec<_>>();
    let mut mix = voice.clone();
    let mut recording = voice.clone();
    let mut extra = voice.clone();
    let mut direct = voice.clone();
    for (i, begin) in (0..LENGTH).step_by(BLOCK).enumerate() {
        let now = (i as u64 + 1) * 10;
        ch.advance_to(now);
        if begin == STOP {
            if collision {
                // Same synthetic monitor snapshot, no advance notice.
                second = Some(other(COMM));
            } else {
                Controller::new(factory).stop(id).unwrap();
            }
        }
        if begin == STOP + RATE * 2 {
            drop(second.take());
        }
        if begin <= STOP {
            assert_eq!(monitor.refresh(now, scan(&map, now)).is_ok(), begin < STOP);
            assert_eq!(command(&mut child, b'M'), u8::from(begin < STOP));
        }
        let range = begin..begin + BLOCK;
        for (stream, pcm) in [
            (&call, &mut mix),
            (&default, &mut recording),
            (&raw, &mut direct),
        ] {
            assert_eq!(
                stream.block(&mut pcm[range.clone()], BUFFER_VALID, i % 2 == 0),
                BUFFER_VALID
            );
        }
        if let Some(s) = &second {
            assert_eq!(s.block(&mut extra[range], BUFFER_VALID, true), BUFFER_VALID);
        }
    }
    child.stdin.take().unwrap().write_all(b"Q").unwrap();
    assert!(child.wait().unwrap().success());
    assert!(voice == recording && voice == direct && voice == extra);
    let mut reference = player_for_fixture(balanced);
    feed(&mut reference, LENGTH, balanced);
    let mut frames = [[0.; 2]; BLOCK];
    for start in (0..STOP).step_by(BLOCK) {
        feed(&mut reference, LENGTH + start + BLOCK, balanced);
        let levels = reference.render(&mut frames);
        assert!(!levels.limited && levels.mic == 0.);
        for (j, frame) in frames.iter().enumerate() {
            let i = start + j;
            let addition = if balanced {
                frame[0]
            } else {
                sample(i + LENGTH)
            };
            assert_eq!(mix[i], voice[i] + addition, "sample {i}");
        }
    }
    if balanced {
        assert!(reference.adjustment_db() > 8.);
    }
    assert_eq!(&mix[STOP..], &voice[STOP..]);
    (mix, recording)
}

fn save(folder: &Path, name: &str, data: &[f32]) {
    let mut wav = WAV[..44].to_vec();
    wav[4..8].copy_from_slice(&((LENGTH * 2 + 36) as u32).to_le_bytes());
    wav[40..44].copy_from_slice(&((LENGTH * 2) as u32).to_le_bytes());
    for &x in data {
        assert!(x.abs() < 1.);
        wav.extend_from_slice(&((x * 32768.) as i16).to_le_bytes());
    }
    fs::File::create_new(folder.join(name))
        .unwrap()
        .write_all(&wav)
        .unwrap();
}

pub fn check(factory: &IClassFactory, output: Option<&Path>) {
    assert_eq!(&WAV[8..16], b"WAVEfmt ");
    assert_eq!(&WAV[20..28], b"\x01\0\x01\0\x80\xbb\0\0");
    assert_eq!(&WAV[32..40], b"\x02\0\x10\0data");
    assert_eq!(BLOCK, samehear_audio::BLOCK);
    assert_eq!(RATE, samehear_audio::RATE as usize);
    let pair = render(factory, false, false);
    assert!(pair == render(factory, true, false));
    let balanced = render(factory, false, true);
    assert!(balanced == render(factory, true, true));
    assert!(balanced.0 != pair.0 && balanced.1 == pair.1);
    println!("通过 · 独立发送端平衡轻配乐，逐帧核对混音，普通及 RAW 模拟录音保持原声");
    if let Some(folder) = output {
        fs::create_dir(folder).expect("试听输出目录必须是全新目录");
        save(folder, "SameHear-apo-call.wav", &pair.0);
        save(folder, "SameHear-apo-recording.wav", &pair.1);
    }
    println!("通过 · 独立进程发送配乐，第 5 秒手动停止与第二条通信流加入的 480000 帧完全一致");
    for real in [false, true] {
        let map = channel(real);
        let ch = map.channel();
        let (call, _) = attach(factory, &map);
        let mut child = start_child(&map, false);
        let now = ch.now();
        let _monitor = ch
            .bus
            .authorize_opted_in_stream(now, scan(&map, now))
            .unwrap();
        child.stdin.take().unwrap().write_all(b"X").unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(37));
        if real {
            // Real monotonic time. Deterministic boundary checks use the
            // manually advanced clock in the other run.
            std::thread::sleep(std::time::Duration::from_millis(75));
        } else {
            call.expect(0.375);
            ch.advance_to(49);
            call.expect(0.375);
            ch.advance_to(50);
        }
        call.expect(0.125);
    }
    println!("通过 · 发送进程异常退出，过期后只保留原声");
}
