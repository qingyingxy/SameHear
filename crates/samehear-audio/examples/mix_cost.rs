//! Repeatable offline estimate of the cost of feeding both tracks and rendering
//! a 10 ms packet. No real-time scheduling, files, device access or network.
use samehear_audio::{Mixer, MusicMode, BLOCK, RATE};
use std::{hint::black_box, time::Instant};

const VOICE: f32 = 0.11;
const PROGRAM: f32 = 0.2;

fn measure(mode: MusicMode, change: bool) -> Vec<u128> {
    let mut mixer = Mixer::default();
    mixer.duck_music(true);
    mixer.set_music_mode(mode);
    mixer.gains(70, 90);
    mixer.reset();
    let mut music = [[0.; 2]; BLOCK];
    let mut mic = [[0.; 2]; BLOCK];
    for i in 0..BLOCK {
        let angle = std::f32::consts::TAU * i as f32 / BLOCK as f32;
        music[i] = [PROGRAM * (3. * angle).sin(), PROGRAM * (5. * angle).cos()];
        mic[i] = [VOICE * (2. * angle).sin(); 2];
    }
    let mut out = [[0.; 2]; BLOCK];
    let modes = [MusicMode::Original, MusicMode::Protect, MusicMode::Lift];
    let mut samples = Vec::with_capacity(12000);
    for block in 0..12200 {
        let voice = (block / 155) % 2 == 0;
        let quiet = (block / 131) % 3 == 1;
        let inverted = (block / 107) % 4 == 2;
        let start = Instant::now();
        if change {
            mixer.set_music_mode(modes[(block / 11) % 3]);
        }
        for i in 0..BLOCK {
            let [l, r] = music[i];
            let r = if inverted { -0.85 * l } else { r };
            let gain = if quiet { 0.1 } else { 1. };
            mixer.push_app([l * gain, r * gain]);
            mixer.push_mic(if voice { mic[i] } else { [0.; 2] });
        }
        let levels = mixer.render(black_box(&mut out));
        black_box(&out);
        let duration = start.elapsed().as_nanos();
        if block >= 200 {
            samples.push(duration);
            assert!(levels.app > 0.001 && !levels.limited);
        }
        assert!(out
            .iter()
            .flatten()
            .all(|x| x.is_finite() && x.abs() <= 0.97));
    }
    assert_eq!((mixer.dropped(), mixer.app_underruns()), (0, 0));
    samples
}

fn main() {
    use MusicMode::*;
    assert_eq!(BLOCK * 100, RATE as usize);
    for (name, mode, changes) in [
        ("Original", Original, false),
        ("Protect", Protect, false),
        ("Lift", Lift, false),
        ("Switch", Original, true),
    ] {
        let mut samples = measure(mode, changes);
        samples.sort_unstable();
        let percentile = |pc| samples[samples.len() * pc / 100] as f64 / 1000.;
        println!(
            "{name}: {} x 10 ms, median {:.1} us, p95 {:.1} us, p99 {:.1} us",
            samples.len(),
            percentile(50usize),
            percentile(95),
            percentile(99)
        );
    }
}
