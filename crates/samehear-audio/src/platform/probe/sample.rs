//! Offline voice comparison and an opt-in, one-minute VB-CABLE check.
//! Keep just the envelope of the cable return, never its waveform.
mod player;
mod taps;

use super::{inventory, Apartment, Render};
use crate::mixer::PLAYER_PREROLL;
use crate::{Frame, Mixer, BLOCK, RATE};
use anyhow::{ensure, Result};
use std::time::{Duration, Instant};

const SECOND: usize = RATE as usize;
const HZ: usize = SECOND / BLOCK;
const LENGTH: usize = 60 * HZ;

fn fixture(name: &str, seconds: usize) -> Result<Vec<f32>> {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs")
            .join(name),
    )?;
    ensure!(bytes.len() == 44 + seconds * SECOND * 2);
    ensure!(&bytes[..4] == b"RIFF" && &bytes[8..16] == b"WAVEfmt ");
    ensure!(bytes[20..24] == [1, 0, 1, 0] && bytes[24..28] == RATE.to_le_bytes());
    ensure!(&bytes[34..40] == b"\x10\0data");
    Ok(bytes[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(|b| i16::from_le_bytes(b) as f32 / 32768.)
        .collect())
}

#[test]
fn offline_voice_comparison_preserves_speech_with_and_without_music() -> Result<()> {
    let stems = fixture("SameHear-call-60s.wav", 60)?;
    let reference = fixture("SameHear-voice-30s.wav", 30)?;
    let section = 10 * SECOND;
    let voice = &stems[..section];
    let music = &stems[section..2 * section];
    ensure!(voice.iter().any(|x| x.abs() > 0.1) && music.iter().any(|x| x.abs() > 0.01));
    for (part, gain) in [0, 40, 20].into_iter().enumerate() {
        let mut mixer = Mixer::default();
        mixer.gains(gain, 100);
        mixer.reset();
        let mut out = [[0.; 2]; BLOCK];
        let mut peak = 0_f32;
        // Feed one block ahead, including a silent block to flush the tail.
        for n in 0..=section / BLOCK {
            for i in n * BLOCK..(n + 1) * BLOCK {
                mixer.push_mic([voice.get(i).copied().unwrap_or(0.); 2]);
                if gain != 0 {
                    mixer.push_app([music.get(i).copied().unwrap_or(0.); 2]);
                }
            }
            let levels = mixer.render(&mut out);
            ensure!(!levels.limited);
            peak = peak.max(levels.mix);
            if n == 0 {
                ensure!(out.iter().all(|f| *f == [0.; 2]));
                continue;
            }
            for (j, frame) in out.iter().enumerate() {
                let i = (n - 1) * BLOCK + j;
                let expected = voice[i] + music[i] * (gain as f32 / 100.);
                ensure!(*frame == [expected; 2], "mix mismatch at {gain}% frame {i}");
                // The separate PCM16 reference was made without the mixer.
                let pcm = (frame[0] * 32768.).round() / 32768.;
                ensure!(
                    pcm == reference[part * section + i],
                    "WAV mismatch at {gain}% frame {i}"
                );
            }
        }
        ensure!(mixer.dropped() == 0);
        println!("music={gain}% checked={section} peak={peak:.6} dropped=0 limited=false");
    }
    Ok(())
}

#[test]
fn offline_voice_comparison_as_one_player_keeps_every_frame() -> Result<()> {
    let reference = fixture("SameHear-voice-30s.wav", 30)?;
    // Simulate playback with the mic closed. Keep the packet jitter within
    // the elastic queue's dead band so the expected alignment is exact.
    let packets = [BLOCK, BLOCK, BLOCK - 64, BLOCK + 96, BLOCK - 32];
    for gain in [40, 100] {
        let mut mixer = Mixer::default();
        mixer.gains(gain, 0);
        mixer.reset();
        mixer.start_player();
        let mut out = [[0.; 2]; BLOCK];
        let mut input = reference.iter().copied().chain(std::iter::repeat(0.));
        let lead = PLAYER_PREROLL - BLOCK;
        let mut expected = std::iter::repeat_n(0., lead).chain(reference.iter().copied());
        for n in 0..(reference.len() + lead) / BLOCK {
            for sample in input.by_ref().take(packets[n % packets.len()]) {
                mixer.push_app([sample; 2]);
            }
            let levels = mixer.render(&mut out);
            ensure!(!levels.limited && levels.mic == 0.);
            for frame in out {
                let sample = expected.next().unwrap() * (gain as f32 / 100.);
                ensure!(frame == [sample; 2], "player mismatch at {gain}% block {n}");
            }
        }
        ensure!(expected.next().is_none() && mixer.dropped() == 0);
        println!(
            "player={gain}% checked={} dropped=0 limited=false",
            reference.len()
        );
    }
    Ok(())
}

fn mix(m: &mut Mixer, wav: &[f32], n: usize, out: &mut [Frame; BLOCK]) {
    if n == 55 * HZ {
        m.clear_app();
    }
    // Use the isolated stems for the duet instead of the pre-mixed section.
    for i in n * BLOCK..(n + 1) * BLOCK {
        let t = i % (10 * SECOND);
        if n < 55 * HZ {
            let music = match n / (10 * HZ) {
                0 => 0.,
                4 => wav[40 * SECOND + t],
                _ => wav[10 * SECOND + t],
            };
            m.push_app([music; 2]);
        }
        let voice = if matches!(n / (10 * HZ), 0 | 2) {
            wav[t]
        } else {
            0.
        };
        m.push_mic([voice; 2]);
    }
    assert!(!m.render(out).limited);
}

fn rms(values: &[f64]) -> f64 {
    (values.iter().map(|x| x * x).sum::<f64>() / values.len() as f64).sqrt()
}

fn similarity(a: &[f64], b: &[f64]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    dot / (a.len() as f64 * rms(a) * rms(b)).max(1e-15)
}

#[test]
#[ignore = "60 seconds of synthetic audio to one idle VB-CABLE, no physical endpoints"]
fn windows_cable_minute() -> Result<()> {
    run_minute(false)
}

#[test]
#[ignore = "60 s synthetic mic and music through one idle VB-CABLE, no physical endpoints"]
fn windows_ducking_minute() -> Result<()> {
    run_minute(true)
}

fn run_minute(ducking: bool) -> Result<()> {
    let wav = fixture("SameHear-call-60s.wav", 60)?;
    let _com = Apartment::new()?;
    let mut pairs = inventory()?.cables;
    ensure!(pairs.len() == 1, "需要唯一的虚拟线");
    let mut mixer = Mixer::default();
    mixer.gains(40, 100);
    mixer.duck_music(ducking);
    mixer.optimize_for_calls(ducking);
    mixer.reset();
    let mut lowered = 0;
    let mut after_voice = 0.;
    let mut expected = Vec::with_capacity(LENGTH);
    let mut received = Vec::with_capacity(LENGTH + 2 * HZ);
    let mut block = [[0.; 2]; BLOCK];
    let mut pos = BLOCK;
    let mut power = 0.;
    let mut count = 0;
    let open = Instant::now();
    let id = pairs.remove(0).id;
    let (mut output, mut capture, usage) =
        Render::diagnostic_pair(&id, || open.elapsed() < Duration::from_secs(45))?;
    if ducking {
        let receiver = crate::platform::standby::line_use(&id)?;
        println!("manual virtual input reader: {receiver:?}");
        ensure!(matches!(receiver, crate::LineUse::Unknown));
    }
    let start = Instant::now();
    let mut checked = start;
    let mut previous = start;
    while received.len() < LENGTH + HZ {
        ensure!(start.elapsed() < Duration::from_secs(65));
        ensure!(previous.elapsed() < Duration::from_secs(3));
        if checked.elapsed() >= Duration::from_millis(120) {
            usage.check(true)?;
            checked = Instant::now();
        }
        capture.read(|s| {
            power += (s[0] as f64).powi(2);
            count += 1;
            if count == BLOCK {
                received.push((power / BLOCK as f64).sqrt());
                power = 0.;
                count = 0;
            }
        })?;
        output.fill(|frames| {
            for frame in frames {
                if pos == BLOCK {
                    if expected.len() == LENGTH || previous.elapsed() >= Duration::from_secs(3) {
                        *frame = [0.; 2];
                        continue;
                    }
                    mix(&mut mixer, &wav, expected.len(), &mut block);
                    if (20 * HZ..30 * HZ).contains(&expected.len()) && mixer.ducking_db() > 3. {
                        lowered += 10;
                    }
                    if expected.len() == 30 * HZ {
                        after_voice = mixer.ducking_db();
                    }
                    expected.push(
                        (block.iter().map(|f| (f[0] as f64).powi(2)).sum::<f64>() / BLOCK as f64)
                            .sqrt(),
                    );
                    pos = 0;
                }
                *frame = block[pos];
                pos += 1;
            }
        })?;
        previous = Instant::now();
        output.event.wait(8);
    }
    let gaps = output.gaps + capture.gaps;
    drop((output, capture));
    ensure!(expected.len() == LENGTH && mixer.dropped() == 0);
    ensure!(received.iter().all(|x| x.is_finite()));
    // Align against the first spoken segment to within one 10 ms block.
    let (shift, _) = (0..=HZ)
        .map(|i| {
            (
                i,
                similarity(&expected[..10 * HZ], &received[i..i + 10 * HZ]),
            )
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    let actual = &received[shift..shift + LENGTH];
    let level = |start: usize, end: usize| rms(&actual[start * HZ + 10..end * HZ - 10]);
    let change = 20. * (level(30, 40) / level(10, 20)).log10();
    let quiet = 20. * (level(40, 50) / level(10, 20)).log10();
    let silent = actual[55 * HZ + 10..].iter().copied().fold(0., f64::max);
    let lost = actual[10 * HZ + 10..55 * HZ - 10]
        .iter()
        .filter(|&&r| r < 0.0001)
        .count();
    println!("gaps={gaps} music_change={change:.3} dB quiet={quiet:.3} dB silent_RMS_max={silent:.8} quiet_music_blocks={lost}");
    for (a, b) in [(0, 10), (10, 20), (20, 30), (30, 40), (40, 50), (50, 55)] {
        let range = a * HZ..b * HZ;
        let score = similarity(&expected[range.clone()], &actual[range]);
        println!("{a}-{b}s envelope_similarity={score:.5}");
        ensure!(score > 0.95);
    }
    println!("ducking={ducking} lowered_ms={lowered} reduction_after_voice={after_voice:.3}dB");
    let predicted_quiet = 20.
        * (rms(&expected[40 * HZ + 10..50 * HZ - 10]) / rms(&expected[10 * HZ + 10..20 * HZ - 10]))
            .log10();
    ensure!(change.abs() < 0.5 && (quiet - predicted_quiet).abs() < 0.5);
    if ducking {
        ensure!(lowered > 4000 && after_voice < 0.1);
    } else {
        ensure!(lowered == 0 && (quiet + 12.).abs() < 0.5);
    }
    ensure!(gaps == 0 && lost == 0 && silent < 0.0001);
    Ok(())
}
