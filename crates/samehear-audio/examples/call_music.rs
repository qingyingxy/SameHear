//! Repeat the same eight seconds through the desktop mixer's two settings.
//! The second excerpt deliberately has opposite-polarity channels. This
//! simulates mono summing only, not a particular calling application's DSP.
use anyhow::{ensure, Result};
use samehear_audio::{Mixer, BLOCK, RATE};
use std::{fs, path::Path};

const SEC: usize = RATE as usize;
const CLIP: usize = 4 * SEC;
const NAME: &str = "SameHear-Beta5-call-music-16s.wav";

fn comparison() -> Result<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let wav = fs::read(dir.join("SameHear-call-60s.wav"))?;
    ensure!(wav.len() == 44 + 60 * SEC * 2 && &wav[36..40] == b"data");
    ensure!(wav[20..24] == [1, 0, 1, 0] && wav[24..28] == RATE.to_le_bytes());
    let mut result = wav[..44].to_vec();
    let len = (4 * CLIP * 2) as u32;
    result[4..8].copy_from_slice(&(len + 36).to_le_bytes());
    result[40..44].copy_from_slice(&len.to_le_bytes());
    let pcm = wav[44..].as_chunks::<2>().0;
    for enabled in [false, true] {
        let mut mix = Mixer::default();
        mix.optimize_for_calls(enabled);
        mix.gains(80, 0);
        mix.reset();
        let mut block = [[0.; 2]; BLOCK];
        let mut energy = [0.; 2];
        let mut written = 0;
        for n in 0..2 * CLIP / BLOCK + 12 {
            for i in n * BLOCK..(n + 1) * BLOCK {
                let t = i % CLIP;
                let offset = if i < CLIP { 24 * SEC } else { 14 * SEC };
                let fade = t.min(CLIP - 1 - t).min(2 * BLOCK) as f32 / (2 * BLOCK) as f32;
                let x = i16::from_le_bytes(pcm[offset + t]) as f32 * fade / 32768.;
                mix.push_app(if i < CLIP { [x; 2] } else { [x, -0.85 * x] });
            }
            let levels = mix.render(&mut block);
            ensure!(!levels.limited && levels.mic == 0.);
            if written == 0 && levels.app == 0. {
                continue;
            }
            for [l, r] in block {
                let mono = (l + r) * 0.5;
                energy[written / CLIP] += f64::from(mono).powi(2);
                result.extend_from_slice(&((mono * 32767.).round() as i16).to_le_bytes());
                written += 1;
            }
            if written == 2 * CLIP {
                break;
            }
        }
        ensure!(written == 2 * CLIP && mix.dropped() == 0 && mix.app_underruns() == 0);
        let [normal, inverted] = energy.map(|e| 10. * (e / CLIP as f64).log10());
        println!("call_music={enabled} normal={normal:.2} dBFS opposite={inverted:.2} dBFS");
        ensure!(if enabled {
            inverted > -30.
        } else {
            inverted < -35.
        });
    }
    ensure!(result.len() == 44 + len as usize);
    Ok(result)
}

fn main() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    fs::write(dir.join(NAME), comparison()?)?;
    Ok(())
}

#[test]
fn matches_bundled_example() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    ensure!(comparison()? == fs::read(dir.join(NAME))?);
    Ok(())
}
