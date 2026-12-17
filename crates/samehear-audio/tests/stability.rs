//! Accelerated, synthetic-only tests of the real-time mixer. No clock,
//! microphone, render device, audio file or physical cable is involved.
use samehear_audio::{Frame, Mixer, MusicMode, BLOCK, RATE};

// Deliberately route the two producers to opposite channels. Non-zero
// plateaus make even a single missing sample visible after interpolation.
const APP: Frame = [0.5, 0.];
const VOICE: Frame = [0., 0.125];
const BOTH: Frame = [0.2, 0.125];
const SILENCE: Frame = [0.; 2];

#[test]
#[ignore = "accelerated four-hour audio stream, run in release mode"]
fn long_mix_reset_and_independent_stop() {
    let mut mixer = Mixer::default();
    let mut out = [SILENCE; BLOCK];
    let mut program = [SILENCE; BLOCK];
    let mut speech = [SILENCE; BLOCK];
    for i in 0..BLOCK {
        let x = i as f32 / BLOCK as f32 * std::f32::consts::TAU;
        program[i] = [(4. * x).sin() * 0.36, (6. * x).sin() * 0.25];
        speech[i] = [(2. * x).sin() * 0.16; 2];
    }
    let sessions = 240;
    let blocks = 60 * RATE as usize / BLOCK;
    for session in 0..sessions {
        mixer.enhance_music(session % 2 == 0);
        mixer.set_music_mode(
            [MusicMode::Original, MusicMode::Protect, MusicMode::Lift][session % 3],
        );
        mixer.duck_music(true);
        mixer.gains(40, 80);
        for block in 0..blocks {
            let talking = block / 250 % 2 == 1;
            let music = block < blocks - 100;
            let quiet = block / 300 % 3 == 1;
            if block == blocks - 100 {
                mixer.clear_app();
            }
            for i in 0..BLOCK {
                if music {
                    mixer.push_app(if quiet {
                        program[i].map(|x| x * 0.09)
                    } else {
                        program[i]
                    });
                }
                mixer.push_mic(if talking { speech[i] } else { SILENCE });
            }
            let levels = mixer.render(&mut out);
            assert!(out
                .iter()
                .flatten()
                .all(|x| x.is_finite() && x.abs() <= 0.97001));
            if block >= 10 {
                assert!(levels.mix > 0.0001, "empty output at {session}/{block}");
                assert_eq!(levels.app > 0.0001, music, "music at {session}/{block}");
            }
            if block % 250 > 10 {
                assert_eq!(levels.mic > 0.0001, talking, "mic at {session}/{block}");
            }
        }
        assert_eq!(mixer.dropped(), 0);
        assert_eq!(mixer.app_underruns(), 0);
        mixer.reset();
        mixer.render(&mut out);
        assert!(out.iter().all(|x| *x == SILENCE));
    }
    println!(
        "{} simulated minutes, {} frames, no device I/O",
        sessions,
        sessions * blocks * BLOCK
    );
}

#[test]
fn half_hour_with_opposing_clocks_and_variable_packets() {
    let mut m = Mixer::default();
    let mut out = [SILENCE; BLOCK];
    let seconds = 30 * 60;
    let blocks = seconds * RATE as usize / BLOCK;
    let mut verified = 0;
    for i in 0..blocks {
        // Opposing ~417 ppm clock offsets and deterministic packet jitter.
        let skew = usize::from(i % 5 == 0);
        let jitter = [56, 0, 88, 16, 40][i % 5];
        for _ in 0..(BLOCK + skew + jitter - 40) {
            m.push_app(APP);
        }
        for _ in 0..(BLOCK + 40 - skew - jitter) {
            m.push_mic(VOICE);
        }
        let levels = m.render(&mut out);
        if i >= 4 {
            assert!(
                out.iter().all(|frame| *frame == BOTH),
                "lost audio at block {i}"
            );
            assert!(!levels.limited);
            verified += out.len();
        }
    }
    assert_eq!(verified, seconds * RATE as usize - 4 * BLOCK);
    assert_eq!(m.dropped(), 0);
    m.reset();
    for _ in 0..100 {
        m.render(&mut out);
        assert!(out.iter().all(|frame| *frame == SILENCE));
    }
}

#[test]
fn voice_pauses_and_stalls_never_interrupt_the_other_source() {
    let mut m = Mixer::default();
    let mut out = [SILENCE; BLOCK];
    for i in 0..2000 {
        let step = i % 100;
        for _ in 0..BLOCK {
            m.push_app(APP);
            if step < 50 {
                m.push_mic(VOICE);
            }
        }
        m.render(&mut out);
        if i >= 1 {
            assert!(out.iter().all(|x| x[0] == 0.2));
        }
        if step >= 53 {
            assert!(out.iter().all(|x| x[1] == 0.));
        } else if step > 3 && step < 50 {
            assert!(out.iter().all(|x| x[1] == 0.125));
        }
    }
    m.clear_app();
    // Model a producer resuming with a large backlog. Keep recent data,
    // then discard even that data on mute.
    for _ in 0..RATE {
        m.push_mic(VOICE);
    }
    assert!(m.dropped() > 0);
    m.clear_mic();
    m.render(&mut out);
    assert!(out.iter().all(|frame| *frame == SILENCE));
}
