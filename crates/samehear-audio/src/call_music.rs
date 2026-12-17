//! Optional conditioning of the shared application bus. All decisions are
//! causal. There is no look-ahead buffer, noise source or voice detector.
use crate::{Frame, MusicMode, RATE};

const _: () = assert!(RATE == 48_000);
const STEP: usize = RATE as usize / 200; // control rate, 5 ms
const FADE: usize = 2 * STEP;

// Complete a bounded gain ramp between 5 ms detector observations. Using
// f64 for this single coefficient prevents tiny residual gain offsets.
const LIFT_DB: f32 = 2.5;
const LIFT_MAX: f32 = 1.333_521_5; // 10^(2.5/20)

#[derive(Default)]
struct Detector {
    frames: usize,
    sums: [f32; 3],
    mean: [f32; 3],
    direction: f32,
}

impl Detector {
    fn observe(&mut self, [l, r]: Frame, lift: bool) -> Option<(f32, f32)> {
        let mid = (l + r) * 0.5;
        let side = (l - r) * 0.5;
        self.sums[0] += mid * mid;
        self.sums[1] += side * side;
        self.sums[2] += mid * side;
        self.frames += 1;
        if self.frames < STEP {
            return None;
        }
        self.frames = 0;
        // Smooth powers over ~20 ms. A one-sided signal has 50% mid
        // power and must not trigger cancellation recovery.
        for (avg, sum) in self.mean.iter_mut().zip(std::mem::take(&mut self.sums)) {
            *avg += 0.22 * (sum / STEP as f32 - *avg);
        }
        let [center, width, cross] = self.mean;
        let power = center + width;
        if power < 1e-8 {
            self.mean = [0.; 3];
            self.direction = 0.;
            return Some((0., 1.));
        }
        let fraction = center / power;
        if fraction > 0.28 {
            self.direction = 0.;
        } else if fraction < 0.20 && self.direction == 0. {
            // Hold the stronger channel through an anti-phase passage.
            // Re-selecting on every near tie would flip the recovered audio.
            self.direction = if cross < 0. { -1. } else { 1. };
        }
        let rescue = self.direction * 0.8 * (1. - fraction / 0.20).max(0.);

        // Never colour ordinary audio. With gentle lift, shape only the
        // low-level part of the envelope. Leave silence and loud peaks alone.
        // This operates on the shared source before the user's volume knob.
        let mut gain = 1.;
        if lift && (0.000_003_981..0.002_511_886).contains(&power) {
            let db = 10. * power.log10();
            let boost = ((-26. - db) * 0.25)
                .min((db + 54.) * 0.25)
                .clamp(0., LIFT_DB);
            gain = 10f32.powf(boost / 20.).min(LIFT_MAX);
        }
        Some((rescue, gain))
    }
}

pub(crate) struct CallMusic {
    mode: MusicMode,
    fade: usize,
    detector: Detector,
    blend: f32,
    blend_target: f32,
    gain: f64,
    increment: f64,
    remaining: usize,
}

impl Default for CallMusic {
    fn default() -> Self {
        Self {
            mode: MusicMode::Original,
            fade: 0,
            detector: Detector::default(),
            blend: 0.,
            blend_target: 0.,
            gain: 1.,
            increment: 0.,
            remaining: 0,
        }
    }
}

impl CallMusic {
    pub fn set(&mut self, mode: MusicMode) {
        self.mode = mode;
    }

    pub fn reset(&mut self) {
        *self = Self {
            mode: self.mode,
            fade: if self.mode == MusicMode::Original {
                0
            } else {
                FADE
            },
            ..Self::default()
        };
    }

    pub fn process(&mut self, input: Frame) -> Frame {
        if self.mode != MusicMode::Original {
            self.fade = (self.fade + 1).min(FADE);
        } else if self.fade > 0 {
            self.fade -= 1;
            if self.fade == 0 {
                self.reset();
                return input;
            }
        } else {
            return input;
        }
        let mut wet = input;
        if let Some((blend, gain)) = self.detector.observe(input, self.mode == MusicMode::Lift) {
            self.blend_target = blend;
            // About 140 ms to raise soft passages and 35 ms to let a louder
            // passage through. Interpolate, including during profile changes.
            let delta = gain as f64 - self.gain;
            let time = if delta > 0. { 28. } else { 7. };
            self.increment = (if delta.abs() < 1e-6 {
                delta
            } else {
                delta / time
            }) / STEP as f64;
            self.remaining = STEP;
        }
        if self.remaining != 0 {
            self.gain += self.increment;
            self.remaining -= 1;
        }
        // Slew coefficients every sample, independently of WASAPI packet
        // size. Only blend towards a channel when mono would lose power.
        self.blend += (self.blend_target - self.blend) / 480.;
        if self.blend.abs() < 1e-7 {
            self.blend = 0.;
        }
        let diff = wet[0] - wet[1];
        wet[0] += self.blend.min(0.) * diff;
        wet[1] += self.blend.max(0.) * diff;
        if self.blend == 0. && self.gain as f32 == 1. {
            return input;
        }
        let amount = self.fade as f32 / FADE as f32;
        std::array::from_fn(|i| input[i] + amount * (wet[i] * self.gain as f32 - input[i]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mixer, BLOCK};

    fn sine(i: usize, hz: f32) -> f32 {
        (std::f32::consts::TAU * hz * (i % RATE as usize) as f32 / RATE as f32).sin()
    }

    fn measure(levels: Frame, hz: f32, mode: MusicMode) -> [f32; 3] {
        let mut fx = CallMusic::default();
        fx.set(mode);
        let mut energy = [0f64; 3];
        for i in 0..RATE as usize {
            let [l, r] = fx.process(levels.map(|a| a * sine(i, hz)));
            if i >= RATE as usize / 2 {
                for (sum, v) in energy.iter_mut().zip([l, r, (l + r) * 0.5]) {
                    *sum += (v as f64).powi(2);
                }
            }
        }
        energy.map(|x| (x * 2. / RATE as f64).sqrt() as f32)
    }

    fn db(ratio: f32) -> f32 {
        20. * ratio.log10()
    }

    #[test]
    fn anti_phase_survives_mono_without_folding_ordinary_stereo() {
        for pair in [[0.15, -0.15], [0.15, -0.14], [0.14, -0.15]] {
            let raw = measure(pair, 800., MusicMode::Original);
            let processed = measure(pair, 800., MusicMode::Protect);
            println!(
                "amplitude {pair:?}, mono RMS {:.6} -> {:.6}",
                raw[2], processed[2]
            );
            assert!(raw[2] < 0.004);
            assert!((0.075..0.13).contains(&processed[2]));
        }
        for i in 0..2 {
            let mut pair = [0.; 2];
            pair[i] = 0.15;
            let processed = measure(pair, 800., MusicMode::Protect);
            assert!(processed[i] > 0.1);
            assert_eq!(processed[1 - i], 0.);
        }
        let center = measure([0.15; 2], 800., MusicMode::Protect);
        assert_eq!(center, [center[0]; 3]);
        assert!(db(center[0] / (0.15 / std::f32::consts::SQRT_2)).abs() < 1.);
    }

    #[test]
    fn no_fixed_eq_or_compressor_and_only_bounded_quiet_lift() {
        let ratio = |amp, hz, mode| {
            db(measure([amp; 2], hz, mode)[2] / measure([amp; 2], hz, MusicMode::Original)[2])
        };
        for hz in [45., 120., 800., 1500., 6000., 16000.] {
            for amp in [0.00001, 0.025, 0.15, 0.7] {
                assert_eq!(ratio(amp, hz, MusicMode::Protect), 0.);
            }
            for amp in [0.00001, 0.15, 0.7] {
                assert_eq!(ratio(amp, hz, MusicMode::Lift), 0.);
            }
            let quiet = ratio(0.025, hz, MusicMode::Lift);
            println!("frequency {hz} Hz, protect=0 dB, quiet lift={quiet:.3} dB");
            assert!((2.0..=2.501).contains(&quiet));
        }
    }

    #[test]
    fn no_processing_on_normal_stereo_and_no_level_jump_on_handover() {
        let mut fx = CallMusic::default();
        fx.set(MusicMode::Protect);
        for i in 0..RATE as usize {
            let x = [0.18 * sine(i, 220.), 0.14 * sine(i, 480.)];
            assert_eq!(fx.process(x), x);
        }
        fx.reset();
        let x = [0.012; 2];
        let mut prev = x;
        for mode in [
            MusicMode::Lift,
            MusicMode::Protect,
            MusicMode::Lift,
            MusicMode::Original,
        ] {
            fx.set(mode);
            for _ in 0..RATE as usize {
                let y = fx.process(x);
                assert!((prev[0] - y[0]).abs() < 0.00002);
                prev = y;
            }
            if mode == MusicMode::Lift {
                assert!(prev[0] > x[0] * 1.29);
            } else {
                assert_eq!(prev, x);
            }
        }
    }

    #[test]
    fn stereo_direction_does_not_alternate_on_near_ties() {
        let mut fx = CallMusic::default();
        fx.set(MusicMode::Protect);
        for i in 0..RATE as usize {
            let x = sine(i, 700.) * 0.2;
            let y = if (i / STEP).is_multiple_of(2) {
                -0.99
            } else {
                -1.01
            };
            fx.process([x, x * y]);
            if i > RATE as usize / 8 {
                assert!(fx.blend > 0.75);
            }
        }
    }

    #[test]
    fn toggling_fades_back_to_exact_bypass_and_reset_erases_tail() {
        let mut fx = CallMusic::default();
        for i in 0..STEP * 100 {
            let x = [sine(i, 350.) * 0.2, -sine(i, 350.) * 0.2];
            assert_eq!(fx.process(x), x);
        }
        let input = [0.2, -0.19];
        let mut last = input;
        for active in [true, false, true] {
            fx.set(if active {
                MusicMode::Protect
            } else {
                MusicMode::Original
            });
            for _ in 0..FADE * 10 {
                let next = fx.process(input);
                assert!(next.iter().zip(last).all(|(a, b)| (a - b).abs() < 0.002));
                last = next;
            }
            assert_eq!(last == input, !active);
        }
        fx.reset();
        assert_eq!(fx.mode, MusicMode::Protect);
        for _ in 0..STEP * 20 {
            assert_eq!(fx.process([0.; 2]), [0.; 2]);
        }
    }

    #[test]
    fn microphone_stays_dry_and_music_mute_is_immediate_with_both_options() {
        let mut mixer = Mixer::default();
        mixer.optimize_for_calls(true);
        mixer.enhance_music(true);
        mixer.gains(100, 100);
        let mut out = [[0.; 2]; BLOCK];
        let mic = [0.05, -0.125];
        for tick in 0..140 {
            for i in 0..BLOCK {
                let x = sine(i, 500.) * 0.04;
                mixer.push_app([x, -x]);
                mixer.push_mic(mic);
            }
            mixer.render(&mut out);
            if tick > 10 {
                assert!(out.iter().any(|f| f[0] != mic[0]));
            }
        }
        mixer.gains(0, 100);
        mixer.render(&mut out);
        assert!(out.iter().all(|f| *f == mic));
        mixer.clear_app();
        mixer.gains(100, 100);
        for _ in 0..2 * BLOCK {
            mixer.push_mic(mic);
        }
        mixer.render(&mut out);
        assert!(out.iter().all(|f| *f == mic));
        for _ in 0..2 * BLOCK {
            mixer.push_app([4., f32::NAN]);
        }
        let levels = mixer.render(&mut out);
        assert!(levels.limited);
        assert!(out.iter().flatten().all(|v| v.abs() < 0.971));
    }
}
