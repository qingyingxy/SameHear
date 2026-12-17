//! Make a listening comparison with the desktop mixer and synthetic stems.
//! Does not open any audio devices. No gain correction after rendering.
use anyhow::{ensure, Result};
use samehear_audio::{Mixer, BLOCK, RATE};
use std::{fs, path::Path};

const SECOND: usize = RATE as usize;
const PART: usize = 6 * SECOND;

fn db_difference(samples: &[f32], skip: usize) -> f64 {
    let power = |i: usize| {
        samples[i + skip..i + PART]
            .iter()
            .map(|&x| f64::from(x).powi(2))
            .sum::<f64>()
    };
    10. * (power(PART) / power(0)).log10()
}

fn render(clip: &[f32], enabled: bool) -> Result<Vec<f32>> {
    let mut mixer = Mixer::default();
    mixer.gains(100, 0);
    mixer.reset();
    mixer.enhance_music(enabled);
    let mut rendered = Vec::with_capacity(2 * PART);
    let mut block = [[0.; 2]; BLOCK];
    let input = |i: usize| {
        let level = if i < PART { 0.25 } else { 1. };
        let t = i % PART;
        // Taper both edges of the six-second excerpt for a click-free edit.
        let fade = t.min(PART - 1 - t).min(BLOCK) as f32 / BLOCK as f32;
        clip[t] * level * fade
    };
    for n in 0..=2 * PART / BLOCK {
        for i in n * BLOCK..(n + 1) * BLOCK {
            mixer.push_app([if i < 2 * PART { input(i) } else { 0. }; 2]);
        }
        let levels = mixer.render(&mut block);
        ensure!(!levels.limited && levels.mic == 0.);
        if n == 0 {
            continue;
        }
        for [l, r] in block {
            ensure!(l == r && l.abs() < 0.97);
            let original = input(rendered.len());
            ensure!(enabled || l == original);
            ensure!(original == 0. || (l / original > 0.25 && l / original < 4.));
            rendered.push(l);
        }
    }
    ensure!(mixer.dropped() == 0 && mixer.app_underruns() == 0);
    let all = db_difference(&rendered, 0);
    let last = db_difference(&rendered, 3 * SECOND);
    println!("balance={enabled} difference={all:.3}dB last_three_seconds={last:.3}dB");
    if enabled {
        ensure!(all.abs() < 3. && last.abs() < 2.);
    } else {
        ensure!((all - 12.0412).abs() < 0.001);
    }
    Ok(rendered)
}

fn comparison() -> Result<Vec<u8>> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let wav = fs::read(docs.join("SameHear-call-60s.wav"))?;
    ensure!(wav.len() == 44 + 60 * SECOND * 2 && &wav[36..40] == b"data");
    ensure!(wav[20..24] == [1, 0, 1, 0] && wav[24..28] == RATE.to_le_bytes());
    let clip = wav[44 + 24 * SECOND * 2..44 + 30 * SECOND * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b) as f32 / 32768.)
        .collect::<Vec<_>>();
    let mut result = wav[..44].to_vec();
    let bytes = (4 * PART * 2) as u32;
    result[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    result[40..44].copy_from_slice(&bytes.to_le_bytes());
    for enabled in [false, true] {
        for sample in render(&clip, enabled)? {
            result.extend_from_slice(&((sample * 32768.).round() as i16).to_le_bytes());
        }
    }
    Ok(result)
}

fn main() -> Result<()> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    fs::write(docs.join("SameHear-balance-24s.wav"), comparison()?)?;
    Ok(())
}

#[test]
fn comparison_is_reproducible() -> Result<()> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    ensure!(comparison()? == fs::read(docs.join("SameHear-balance-24s.wav"))?);
    Ok(())
}
