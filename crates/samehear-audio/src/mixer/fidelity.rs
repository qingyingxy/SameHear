//! Synthetic regressions for delayed packet delivery and asynchronous clocks.
use super::*;

#[test]
fn sustained_overload_has_a_stable_stereo_gain_and_releases() {
    let mut mixer = Mixer::default();
    mixer.gains(100, 100);
    mixer.reset();
    let mut out = [ZERO; BLOCK];
    let mut low = 1f32;
    let mut high = 0f32;
    for n in 0..200 {
        for j in 0..BLOCK {
            let x = if n < 100 {
                1.4 * (std::f32::consts::TAU * ((n * BLOCK + j) % 1200) as f32 / 1200.).sin()
            } else {
                0.15
            };
            mixer.push_app([x, x * 0.5]);
        }
        let levels = mixer.render(&mut out);
        assert!(levels.mix <= 0.97001);
        for [l, r] in out {
            assert_eq!(l * 0.5, r);
        }
        if (10..100).contains(&n) {
            // Probe the gain every frame, including between peaks.
            for (j, [l, _]) in out.iter().enumerate() {
                let idx = (n - 1) * BLOCK + j;
                let raw = 1.4 * (std::f32::consts::TAU * (idx % 1200) as f32 / 1200.).sin();
                if raw.abs() > 0.01 {
                    low = low.min(l / raw);
                    high = high.max(l / raw);
                }
            }
        }
    }
    assert!((high - low) < 1e-5 && (0.69..0.70).contains(&high));
    assert!(out.iter().all(|f| f[0] == 0.15));
    assert_eq!(mixer.limiter, 1.);
}

#[test]
fn balance_does_not_stack_quiet_boost_and_resets_keep_selection() {
    let mut a = Mixer::default();
    let mut b = Mixer::default();
    a.set_music_mode(MusicMode::Lift);
    b.set_music_mode(MusicMode::Protect);
    for mixer in [&mut a, &mut b] {
        mixer.enhance_music(true);
        mixer.reset();
        assert_eq!(mixer.effective_mode(), MusicMode::Protect);
    }
    for _ in 0..120 {
        for i in 0..BLOCK {
            let v = 0.025 * (std::f32::consts::TAU * i as f32 / 48.).sin();
            a.push_app([v; 2]);
            b.push_app([v; 2]);
        }
        let (mut x, mut y) = ([ZERO; BLOCK], [ZERO; BLOCK]);
        a.render(&mut x);
        b.render(&mut y);
        assert_eq!(x, y);
    }
    a.enhance_music(false);
    assert_eq!(a.effective_mode(), MusicMode::Lift);
}

#[test]
fn player_bursts_keep_sample_order_and_do_not_move_the_mic() {
    let mut failures = 0;
    for late in [2, 3, 4, 5] {
        let mut mixer = Mixer::default();
        mixer.start_player();
        let mut block = [ZERO; BLOCK];
        let sample = |i: usize| 0.25 + (i % 101) as f32 / 1024.;
        let mut sent = 0;
        let mut missing = 0;
        let mut changed = 0;
        let lead = PLAYER_PREROLL - BLOCK;
        for tick in 0..500 {
            // Pause the producer at 1 and 3 s. On the next wake-up it
            // supplies the entire backlog, with no source data lost.
            if !(100..100 + late).contains(&(tick % 200)) {
                while sent < (tick + 1) * BLOCK {
                    mixer.push_app([sample(sent), 0.]);
                    sent += 1;
                }
            }
            for i in tick * BLOCK..(tick + 1) * BLOCK {
                mixer.push_mic([0., sample(i)]);
            }
            mixer.render(&mut block);
            for (j, &[music, voice]) in block.iter().enumerate() {
                let i = tick * BLOCK + j;
                assert_eq!(voice, i.checked_sub(BLOCK).map_or(0., sample));
                if i >= lead {
                    missing += usize::from(music == 0.);
                    changed += usize::from(music != 0.4 * sample(i - lead));
                }
            }
        }
        println!(
            "delay={}ms missing={missing} changed={changed} refills={} dropped={}",
            late * 10,
            mixer.app_underruns(),
            mixer.dropped()
        );
        failures += changed + mixer.app_underruns() as usize + mixer.dropped() as usize;
    }
    assert_eq!(failures, 0);
}

#[test]
fn opposing_clock_skew_preserves_tone_amplitude() {
    // Sine on the left, cosine on the right. Their combined power is
    // constant at every phase, even while the queue corrects clock skew.
    let mut worst: f64 = 0.;
    for hz in [6_000, 12_000, 16_000] {
        for faster in [false, true] {
            let mut s = Stream::player(1.);
            let mut next = 0;
            let mut low: f64 = 1.;
            let mut high: f64 = 1.;
            let mut block = [ZERO; BLOCK];
            for tick in 0..900 {
                let offset = usize::from(tick % 5 == 0);
                let n = if faster {
                    BLOCK + offset
                } else {
                    BLOCK - offset
                };
                for _ in 0..n {
                    let angle =
                        (next * hz % RATE as usize) as f64 * std::f64::consts::TAU / RATE as f64;
                    s.push([angle.sin() as f32, angle.cos() as f32]);
                    next += 1;
                }
                block.fill(ZERO);
                s.add_to(&mut block);
                if tick >= 200 {
                    for [l, r] in block {
                        let amplitude = (l as f64).hypot(r as f64);
                        low = low.min(amplitude);
                        high = high.max(amplitude);
                    }
                }
            }
            let db = 20. * low.log10();
            println!(
                "hz={hz} faster={faster} min_db={db:.4} max_db={:.4}",
                20. * high.log10()
            );
            worst = worst.max(db.abs()).max(20. * high.log10());
            assert_eq!((s.dropped, s.underruns), (0, 0));
        }
    }
    assert!(worst < 0.06, "worst amplitude change {worst:.4} dB");
}

#[test]
fn one_extra_frame_never_discards_a_whole_reserve() {
    let mut s = Stream::player(1.);
    let capacity = s.frames.capacity();
    for i in 0..=PLAYER_CAPACITY {
        s.push([i as f32 / PLAYER_CAPACITY as f32; 2]);
    }
    println!("one extra frame dropped={}", s.dropped);
    assert_eq!(s.dropped, 1);
    assert_eq!(s.frames.capacity(), capacity);
    assert_eq!(s.frames.front(), Some(&[1. / PLAYER_CAPACITY as f32; 2]));
}

#[test]
fn a_full_queue_can_recover_while_the_source_is_still_faster() {
    let mut s = Stream::player(1.);
    let mut out = [ZERO; BLOCK];
    for _ in 0..PLAYER_CAPACITY {
        s.push([0.25; 2]);
    }
    let mut initial = 0;
    for tick in 0..400 {
        out.fill(ZERO);
        s.add_to(&mut out);
        assert!(out.iter().all(|&x| x == [0.25; 2]));
        for _ in 0..BLOCK + usize::from(tick % 5 == 0) {
            s.push([0.25; 2]);
        }
        if tick == 100 {
            initial = s.dropped;
        }
    }
    assert!(initial > 0 && initial < BLOCK as u64);
    assert_eq!(s.dropped, initial);
    assert!(s.available() < PLAYER_CAPACITY - 100);
}

#[test]
fn a_late_render_can_collect_eleven_packets_on_top_of_the_usual_reserve() {
    let mut m = Mixer::default();
    m.start_player();
    let sample = |i: usize| [i as f32 / PLAYER_CAPACITY as f32; 2];
    for i in 0..PLAYER_PREROLL {
        m.push_app(sample(i));
    }
    let mut block = [ZERO; BLOCK];
    m.render(&mut block);
    assert_eq!(m.music.available(), PLAYER_PREROLL - BLOCK);
    for i in PLAYER_PREROLL..PLAYER_PREROLL + 11 * BLOCK {
        m.push_app(sample(i));
    }
    assert_eq!(m.dropped(), 0);
    assert_eq!(m.music.available(), PLAYER_PREROLL - BLOCK + 11 * BLOCK);
    assert!((0..m.music.available()).all(|n| m.music.frames[m.music.past + n] == sample(BLOCK + n)));
    m.clear_app();
    assert_eq!(m.music.buffering.limit, CAPACITY);
    assert_eq!(m.mic.buffering.limit, CAPACITY);
    assert_eq!(m.render(&mut block).mix, 0.);
}

#[test]
fn clear_and_starvation_never_reuse_fractional_history() {
    for stop in [false, true] {
        let mut s = Stream::player(1.);
        for _ in 0..PLAYER_PREROLL {
            s.push([0.5, -0.75]);
        }
        s.prepare(BLOCK);
        s.phase = 0.375;
        for _ in 0..BLOCK {
            assert_eq!(s.next(), [0.5, -0.75]);
        }
        assert_eq!(s.past, HISTORY);
        if stop {
            s.clear();
        } else {
            for _ in 0..PLAYER_PREROLL - BLOCK {
                s.next();
            }
            assert_eq!(s.next(), ZERO);
        }
        assert_eq!(s.past, 0);
        assert_eq!(s.phase, 0.);
        for _ in 0..PLAYER_PREROLL {
            s.push(ZERO);
        }
        s.prepare(BLOCK);
        assert_eq!(s.underruns, u64::from(!stop));
        s.phase = 0.5;
        assert!((0..BLOCK).all(|_| s.next() == ZERO));
    }
}
