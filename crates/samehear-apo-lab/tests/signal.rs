use samehear_apo_lab::{Action, Bus, Flag, Key, Mode, Permission, Reader, BLOCK, RATE};
use std::{f32::consts::TAU, sync::Barrier, thread};

const KEY: Key = Key {
    device: 123,
    logon: 4,
    generation: 5,
};
const YES: Permission = Permission::Confirmed;
const CALL: Mode = Mode::Communications;

#[test]
fn sample_rates_and_channel_mapping_preserve_dc_and_voice() {
    for rate in [16_000, 32_000, 44_100, 48_000, 96_000] {
        for channels in [1, 2] {
            let bus = Bus::unrestricted_dsp_fixture(KEY);
            let mut call = Reader::new(&bus, KEY, CALL, rate, channels).unwrap();
            let mut tx = bus.start().unwrap();
            let mut mic = vec![0.125; rate / 100 * channels];
            assert!(tx.push(0, &[[0.375, -0.125]; BLOCK]));
            for i in 1..=10 {
                mic.fill(0.125);
                assert!(tx.push(i * 10, &[[0.375, -0.125]; BLOCK]));
                assert_eq!(
                    call.process(i * 10, YES, Flag::Valid, &mut mic).action,
                    Action::Mixed
                );
                let expected: &[f32] = if channels == 1 { &[0.25] } else { &[0.5, 0.] };
                assert!(mic
                    .iter()
                    .zip(expected.iter().cycle())
                    .all(|(a, b)| (a - b).abs() < 1e-5));
            }
        }
    }
}

fn energy(hz: f32) -> f32 {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut call = Reader::new(&bus, KEY, CALL, 16_000, 1).unwrap();
    let mut tx = bus.start().unwrap();
    let tone: [[f32; 2]; 2 * BLOCK] =
        std::array::from_fn(|i| [0.5 * (TAU * hz * i as f32 / RATE as f32).sin(); 2]);
    assert!(tx.push(0, &tone));
    let mut samples = [0.; 160];
    call.process(0, YES, Flag::Valid, &mut samples);
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
}

#[test]
fn downsampling_rejects_out_of_band_tone() {
    let low = energy(1000.);
    let high = energy(12000.);
    assert!((0.35..0.36).contains(&low));
    assert!(
        high < 0.001 * low,
        "12 kHz leaked into the 16 kHz stream, RMS {high}"
    );
}

#[test]
fn invalid_formats_lengths_and_peaks_are_handled() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    for (rate, channels) in [(0, 1), (RATE, 0), (RATE, 3), (123, 2)] {
        assert!(Reader::new(&bus, KEY, CALL, rate, channels).is_none());
    }
    let mut call = Reader::new(&bus, KEY, CALL, RATE, 2).unwrap();
    let mut tx = bus.start().unwrap();
    for length in [0, 3, BLOCK * 4 + 2] {
        let mut mic = vec![0.125; length];
        assert!(tx.push(0, &[[0.25; 2]; 2 * BLOCK]));
        assert_eq!(
            call.process(0, YES, Flag::Valid, &mut mic).action,
            Action::Bypass
        );
        assert!(mic.iter().all(|&x| x == 0.125));
    }
    let mut song = [[1., 0.]; 2 * BLOCK];
    song[1] = [f32::NAN, f32::NEG_INFINITY];
    assert!(tx.push(0, &song));
    let mut mic = [1.; 2 * BLOCK];
    mic[2..4].copy_from_slice(&[f32::NAN, f32::INFINITY]);
    assert_eq!(
        call.process(0, YES, Flag::Valid, &mut mic).action,
        Action::Mixed
    );
    assert!(mic.iter().all(|x| x.is_finite() && x.abs() <= 0.970001));
    assert_eq!(mic[..4], [0.97, 0.485, 0., 0.]);
}

#[test]
fn zero_or_cancelled_music_is_bit_exact_bypass() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut call = Reader::new(&bus, KEY, CALL, RATE, 1).unwrap();
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &[[0.25, -0.25]; 2 * BLOCK]));
    for flag in [Flag::Valid, Flag::Silent] {
        let mut mic = [-0.; BLOCK];
        let output = call.process(0, YES, flag, &mut mic);
        assert_eq!(output.action, Action::Bypass);
        assert_eq!(output.flag, flag);
        assert!(mic.iter().all(|x| x.is_sign_negative()));
    }
}

#[test]
fn drift_and_packet_jitter_do_not_interrupt_a_minute_of_music() {
    for skew in [-1_isize, 1] {
        let bus = Bus::unrestricted_dsp_fixture(KEY);
        let mut call = Reader::new(&bus, KEY, CALL, RATE, 1).unwrap();
        let mut tx = bus.start().unwrap();
        let music = [[0.25; 2]; BLOCK + 50];
        assert!(tx.push(0, &music[..BLOCK]));
        for i in 1..=6000 {
            // One additional or missing frame every 5 blocks, about +/-417 ppm.
            let delta = [-40, 16, -24, 48, 0][i % 5] + if i % 5 == 0 { skew } else { 0 };
            let count = BLOCK.checked_add_signed(delta).unwrap();
            let now = i as u64 * 10;
            assert!(tx.push(now, &music[..count]));
            let mut voice = [0.125; BLOCK];
            let result = call.process(now, YES, Flag::Valid, &mut voice);
            assert_eq!(result.action, Action::Mixed, "block {i}, skew {skew}");
            assert_eq!(voice, [0.375; BLOCK]);
        }
    }
}

#[test]
fn independent_concurrent_readers_never_steal_samples() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let barrier = Barrier::new(4);
    let mut tx = bus.start().unwrap();
    let mut streams =
        [CALL, CALL, Mode::Default].map(|mode| Reader::new(&bus, KEY, mode, RATE, 1).unwrap());
    let mut outputs = [[0.; 80]; 3];
    thread::scope(|scope| {
        for (reader, output) in streams.iter_mut().zip(&mut outputs) {
            let barrier = &barrier;
            scope.spawn(move || {
                for (i, sample) in output.iter_mut().enumerate() {
                    barrier.wait();
                    let mut mic = [0.125; BLOCK];
                    reader.process(i as u64 * 10, YES, Flag::Valid, &mut mic);
                    *sample = mic[0];
                    barrier.wait();
                }
            });
        }
        for i in 0..80 {
            let x = (i + 1) as f32 / 128.;
            assert!(tx.push(i * 10, &[[x; 2]; BLOCK]));
            barrier.wait();
            barrier.wait();
        }
    });
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[2], [0.125; 80]);
    for (i, &sample) in outputs[0].iter().enumerate() {
        assert_eq!(sample, 0.125 + i as f32 / 128.);
    }
}
