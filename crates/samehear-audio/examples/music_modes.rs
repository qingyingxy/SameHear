//! Matched source and fader, three modes. Render through the actual mixer,
//! then sum to mono locally. Does not activate any endpoint or call a service.
use anyhow::{ensure, Result};
use samehear_audio::{CallClient, Mixer, MusicMode, MusicPreferences, BLOCK, RATE};
use std::{fs, path::Path};

const SEC: usize = RATE as usize;
const PART: usize = 8 * SEC;
const NAME: &str = "SameHear-Beta5-modes-24s.wav";
const WINDOWS: [(usize, usize); 3] = [(0, 2 * SEC), (2 * SEC, 5 * SEC), (5 * SEC, PART)];

fn render() -> Result<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let wav = fs::read(dir.join("SameHear-call-60s.wav"))?;
    ensure!(
        &wav[36..40] == b"data"
            && wav.len() == 44 + 120 * SEC
            && wav[20..24] == [1, 0, 1, 0]
            && wav[24..28] == RATE.to_le_bytes()
    );
    let src = wav[44..].as_chunks::<2>().0;
    let mut out = wav[..44].to_vec();
    let bytes = (PART * 3 * 2) as u32;
    out[4..8].copy_from_slice(&(36 + bytes).to_le_bytes());
    out[40..44].copy_from_slice(&bytes.to_le_bytes());
    let mut levels = [[0.; 3]; 3];
    let prefs = MusicPreferences::default();
    for (idx, mode) in [
        MusicMode::Original,
        prefs.resolve(Some(CallClient::Qq)),
        prefs.resolve(Some(CallClient::Wechat)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut mixer = Mixer::default();
        mixer.gains(80, 0);
        mixer.set_music_mode(mode);
        mixer.reset();
        let mut block = [[0.; 2]; BLOCK];
        for n in 0..=PART / BLOCK {
            for i in n * BLOCK..(n + 1) * BLOCK {
                let frame = if i >= PART {
                    [0.; 2]
                } else {
                    let section = if i < 2 * SEC {
                        0
                    } else if i < 5 * SEC {
                        1
                    } else {
                        2
                    };
                    let (start, end) = WINDOWS[section];
                    let fade =
                        (i - start).min(end - 1 - i).min(BLOCK * 2) as f32 / (BLOCK * 2) as f32;
                    let volume = [1., 0.18, 1.][section];
                    let v = i16::from_le_bytes(src[10 * SEC + i]) as f32 * fade * volume / 32768.;
                    if section == 2 {
                        [v, -0.85 * v]
                    } else {
                        [v; 2]
                    }
                };
                mixer.push_app(frame);
            }
            let status = mixer.render(&mut block);
            ensure!(!status.limited && status.mic == 0.);
            if n == 0 {
                continue;
            }
            for (j, [l, r]) in block.into_iter().enumerate() {
                let i = (n - 1) * BLOCK + j;
                let mono = (l + r) * 0.5;
                let section = if i < 2 * SEC {
                    0
                } else if i < 5 * SEC {
                    1
                } else {
                    2
                };
                levels[idx][section] += f64::from(mono).powi(2);
                out.extend_from_slice(&((mono * 32767.).round() as i16).to_le_bytes());
            }
        }
        ensure!(mixer.dropped() == 0 && mixer.app_underruns() == 0);
        for (power, (start, end)) in levels[idx].iter_mut().zip(WINDOWS) {
            *power = 10. * (*power / (end - start) as f64).log10();
        }
        println!(
            "{mode:?} normal {:+.3}, quiet {:+.3}, phase test {:+.3} dBFS",
            levels[idx][0], levels[idx][1], levels[idx][2]
        );
    }
    ensure!(out.len() == 44 + bytes as usize);
    ensure!(levels[0][0] == levels[1][0] && levels[0][1] == levels[1][1]);
    ensure!((levels[2][0] - levels[0][0]).abs() < 0.35);
    ensure!((1.0..2.51).contains(&(levels[2][1] - levels[0][1])));
    ensure!(levels[1][2] - levels[0][2] > 16. && levels[2][2] - levels[0][2] > 16.);
    Ok(out)
}

fn main() -> Result<()> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    fs::write(docs.join(NAME), render()?)?;
    Ok(())
}

#[test]
fn reproduce_three_modes() -> Result<()> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    ensure!(render()? == fs::read(docs.join(NAME))?);
    Ok(())
}
