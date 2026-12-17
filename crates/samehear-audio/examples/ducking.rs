//! Listen to two independent synthetic stems through the real mixer. No
//! audio endpoints are opened. Use identical faders on both passes.
use anyhow::{ensure, Result};
use samehear_audio::{Mixer, BLOCK, RATE};
use std::{fs, path::Path};

const PART: usize = 10 * RATE as usize;
const NAME: &str = "SameHear-Beta5-ducking-20s.wav";

fn comparison() -> Result<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let wav = fs::read(dir.join("SameHear-call-60s.wav"))?;
    ensure!(wav.len() == 44 + 12 * PART && &wav[36..40] == b"data");
    ensure!(wav[20..24] == [1, 0, 1, 0] && wav[24..28] == RATE.to_le_bytes());
    let mut result = wav[..44].to_vec();
    let bytes = (PART * 4) as u32;
    result[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    result[40..44].copy_from_slice(&bytes.to_le_bytes());
    let pcm = wav[44..].as_chunks::<2>().0;
    let sample = |i| i16::from_le_bytes(pcm[i]) as f32 / 32768.;
    let music = |i: usize| {
        let fade = i.min(PART - 1 - i).min(BLOCK) as f32 / BLOCK as f32;
        sample(PART + i) * fade
    };
    for enabled in [false, true] {
        let mut mix = Mixer::default();
        mix.gains(80, 70);
        mix.duck_music(enabled);
        mix.reset();
        let mut block = [[0.; 2]; BLOCK];
        let mut lowered = 0;
        let mut last_low = 0;
        let mut recovered = 0;
        let mut full_energy = 0.;
        let mut actual_energy = 0.;
        for n in 0..=PART / BLOCK {
            for i in n * BLOCK..(n + 1) * BLOCK {
                mix.push_mic([if i < PART { sample(i) } else { 0. }; 2]);
                mix.push_app([if i < PART { music(i) } else { 0. }; 2]);
            }
            let levels = mix.render(&mut block);
            ensure!(!levels.limited);
            if n == 0 {
                continue;
            }
            let db = mix.ducking_db();
            if db >= 3. {
                lowered += 10;
                last_low = n * 10;
            }
            if db > 0.01 {
                recovered = n * 10 + 10;
            }
            for (j, [l, r]) in block.into_iter().enumerate() {
                let i = (n - 1) * BLOCK + j;
                ensure!(l == r && l.abs() < 0.97);
                let expected = music(i) * 0.8;
                let actual = l - sample(i) * 0.7;
                ensure!(actual.abs() <= expected.abs() + 1e-6);
                ensure!(actual.abs() >= expected.abs() * 10f32.powf(-8. / 20.) - 1e-6);
                if !enabled || i > PART * 9 / 10 {
                    ensure!((actual - expected).abs() < 1e-6);
                }
                if sample(i).abs() > 0.03 {
                    full_energy += f64::from(expected).powi(2);
                    actual_energy += f64::from(actual).powi(2);
                }
                result.extend_from_slice(&((l * 32767.).round() as i16).to_le_bytes());
            }
        }
        let db = 10. * (actual_energy / full_energy).log10();
        println!("ducking={enabled} speech_music_delta={db:.3}dB lowered={lowered}ms last_low={last_low}ms recovered_by={recovered}ms");
        ensure!(mix.dropped() == 0 && mix.app_underruns() == 0);
        ensure!(if enabled {
            db < -3. && lowered > 4000 && recovered < 9000
        } else {
            lowered == 0
        });
    }
    Ok(result)
}

fn main() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    fs::write(dir.join(NAME), comparison()?)?;
    Ok(())
}

#[test]
fn matches_bundled_ducking_comparison() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    ensure!(comparison()? == fs::read(dir.join(NAME))?);
    Ok(())
}
