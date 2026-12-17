//! Reproducible local A/B files, using only the project's synthetic fixture.
//! No device APIs. The first ten seconds are the mic, the next ten the player.
use samehear_apo_lab::{
    receiver::{Identity, Owner, Scan, Snapshot},
    Action, Bus, Flag, Key, Mode, Permission, Reader, BLOCK, RATE,
};
use samehear_audio::Mixer;
use std::{fs, path::Path};

const LEN: usize = RATE * 10;
const STOP: usize = RATE * 5;
const KEY: Key = Key {
    device: 1,
    logon: 1,
    generation: 1,
};

fn main() {
    compare(false, |path, data| fs::write(path, data).unwrap());
    println!("PASS: {LEN} frames each. Music removed at frame {STOP}. Default and RAW unchanged.");
}

#[test]
fn checked_in_audio_matches_the_simulated_call_and_recording() {
    compare(false, verify_saved);
}

#[test]
fn a_second_call_at_five_seconds_sounds_exactly_like_stopping_manually() {
    compare(true, verify_saved);
}

#[cfg(test)]
fn verify_saved(path: &Path, data: &[u8]) {
    let saved = fs::read(path).unwrap();
    assert!(
        saved == data,
        "Preview differs from current mixer: {}",
        path.display()
    );
}

fn compare(second_call: bool, mut output: impl FnMut(&Path, &[u8])) {
    assert_eq!(RATE, samehear_audio::RATE as usize);
    assert_eq!(BLOCK, samehear_audio::BLOCK);
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let wav = fs::read(docs.join("SameHear-call-60s.wav")).unwrap();
    // Only accept the known, canonical PCM16 mono fixture.
    assert_eq!(wav.len(), 44 + RATE * 60 * 2);
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(&wav[8..20], b"WAVEfmt \x10\0\0\0");
    assert_eq!(&wav[20..28], b"\x01\0\x01\0\x80\xbb\0\0");
    assert_eq!(&wav[32..40], b"\x02\0\x10\0data");
    let (pcm, _) = wav[44..44 + LEN * 4].as_chunks::<2>();
    let samples: Vec<_> = pcm
        .iter()
        .map(|&x| i16::from_le_bytes(x) as f32 / 32768.)
        .collect();
    let (voice, song) = samples.split_at(LEN);
    let mut call = voice.to_vec();
    let mut recording = voice.to_vec();
    let mut raw = voice.to_vec();
    let mut player = Mixer::default();
    player.gains(100, 0);
    player.reset(); // Start at the selected gain, without a live fader transition.

    let bus = Bus::new(KEY);
    let mut publisher = Some(bus.start().unwrap());
    let attach = |mode| Reader::new(&bus, KEY, mode, RATE, 1).unwrap();
    let mut chat = attach(Mode::Communications);
    let mut ordinary = attach(Mode::Default);
    let mut unprocessed = attach(Mode::Raw);
    let mut newcomer = None;
    let mut second_voice = voice.to_vec();
    // The synthetic host knows which session owns the communications effect.
    // Only this session is visible to the simulated communications monitor.
    let owner = Identity {
        pid: 7,
        process_start: 42,
        session_instance: 3,
    };
    let active = [Owner::Single(owner)];
    let snapshot = |started_ms| Snapshot {
        key: KEY,
        started_ms,
        scan: Scan::Stable,
        active: &active,
        muted: Some(false),
    };
    let mut monitor = bus
        .authorize_simulated(0, snapshot(0), chat.simulate_sfx_link(owner))
        .unwrap();

    // Pre-roll music only, so file time zero is aligned for sample comparisons.
    // Keep the simulated player running even after SameHear stops forwarding it.
    let mut music = [[0.; 2]; BLOCK];
    for step in 0..(LEN / BLOCK + 2) {
        let ms = step as u64 * 10;
        for i in step * BLOCK..(step + 1) * BLOCK {
            player.push_app([song.get(i).copied().unwrap_or_default(); 2]);
        }
        if step == 0 {
            continue;
        }
        let levels = player.render(&mut music);
        assert!(!levels.limited && levels.mic == 0.);
        if step == STOP / BLOCK + 2 {
            if second_call {
                // The monitor still reports one session. A second SFX claims
                // this bus just before the callback, with music still queued.
                newcomer = Some(attach(Mode::Communications));
            } else {
                drop(publisher.take());
            }
        }
        if step == (STOP + 2 * RATE) / BLOCK + 2 {
            drop(newcomer.take());
        }
        if let Some(sender) = publisher.as_mut() {
            let sharing = step < STOP / BLOCK + 2;
            assert_eq!(monitor.refresh(ms, snapshot(ms)).is_ok(), sharing);
            assert_eq!(sender.push(ms, &music), sharing);
        }
        if step < 2 {
            continue;
        }
        let begin = (step - 2) * BLOCK;
        if let Some(reader) = &mut newcomer {
            let out = reader.process(
                ms,
                Permission::Confirmed,
                Flag::Valid,
                &mut second_voice[begin..begin + BLOCK],
            );
            assert_eq!(out.action, Action::Bypass);
        }
        for (reader, pcm, expected) in [
            (
                &mut chat,
                &mut call,
                if begin < STOP {
                    Action::Mixed
                } else {
                    Action::Bypass
                },
            ),
            (&mut ordinary, &mut recording, Action::Bypass),
            (&mut unprocessed, &mut raw, Action::Bypass),
        ] {
            let result = reader.process(
                ms,
                Permission::Confirmed,
                Flag::Valid,
                &mut pcm[begin..begin + BLOCK],
            );
            assert_eq!(result.action, expected, "at sample {begin}");
        }
    }
    assert_eq!(player.dropped(), 0);
    assert_eq!(recording, voice);
    assert_eq!(raw, voice);
    assert_eq!(second_voice, voice);
    for i in 0..LEN {
        let expected = voice[i] + if i < STOP { song[i] } else { 0. };
        assert_eq!(call[i], expected, "at sample {i}");
    }
    let mut out = wav[..44].to_vec();
    out[4..8].copy_from_slice(&((LEN * 2 + 36) as u32).to_le_bytes());
    out[40..44].copy_from_slice(&((LEN * 2) as u32).to_le_bytes());
    for (name, pcm) in [
        ("SameHear-apo-call.wav", call),
        ("SameHear-apo-recording.wav", recording),
    ] {
        out.truncate(44);
        for sample in pcm {
            assert!(sample.abs() < 1.);
            out.extend_from_slice(&((sample * 32768.) as i16).to_le_bytes());
        }
        output(&docs.join(name), &out);
    }
}
