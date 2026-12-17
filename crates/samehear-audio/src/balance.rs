//! Causal loudness control for the shared bus, before the manual fader.
//! Uses K-weighted power, not file analysis or a gated programme LUFS meter.
use crate::{Frame, RATE};

// ITU-R BS.1770-5, Annex 1, tables 1 and 2. These coefficients are for
// the mixer's 48 kHz internal rate, not the capture device's native rate.
const _: () = assert!(RATE == 48_000);
const SHELF: [f64; 5] = [
    1.53512485958697,
    -2.69169618940638,
    1.19839281085285,
    -1.69065929318241,
    0.73248077421585,
];
const HIGH_PASS: [f64; 5] = [1., -2., 1., -1.99004745483398, 0.99007225036621];
const STEP: usize = RATE as usize / 10; // 100 ms, independent of packet boundaries
const FAST: usize = 4;
const SLOW: usize = 30;
const TARGET: f64 = -18.;
const LIMIT: f64 = 12.;

#[derive(Default, Copy, Clone)]
struct Biquad(f64, f64);

impl Biquad {
    fn process(&mut self, x: f64, [b0, b1, b2, a1, a2]: [f64; 5]) -> f64 {
        let y = b0 * x + self.0;
        self.0 = b1 * x - a1 * y + self.1;
        self.1 = b2 * x - a2 * y;
        y
    }
}

#[derive(Default)]
struct Meter {
    filters: [[Biquad; 2]; 2],
    power: f64,
    count: usize,
    // Only 100 ms power sums are retained. Newest first.
    history: [f64; SLOW],
    used: usize,
    quiet: usize,
}

impl Meter {
    fn push(&mut self, frame: Frame) -> bool {
        for (x, [shelf, hp]) in frame.into_iter().zip(&mut self.filters) {
            let y = hp.process(shelf.process(x as f64, SHELF), HIGH_PASS);
            self.power += y * y;
        }
        self.count += 1;
        if self.count < STEP {
            return false;
        }
        self.count = 0;
        self.history.copy_within(0..SLOW - 1, 1);
        self.history[0] = std::mem::take(&mut self.power) / STEP as f64;
        self.used = (self.used + 1).min(SLOW);
        // Let a pause erase old gain decisions. Scaling the noise floor up
        // to programme level makes the next song start much too loud.
        self.quiet = if self.loudness(1) <= -48. {
            self.quiet + 1
        } else {
            0
        };
        if self.quiet >= FAST {
            *self = Self::default();
        }
        true
    }

    fn loudness(&self, steps: usize) -> f64 {
        let n = steps.min(self.used).max(1);
        let mean = self.history[..n].iter().sum::<f64>() / n as f64;
        -0.691 + 10. * mean.max(1e-12).log10()
    }

    fn target_db(&self, current: f64) -> f64 {
        if self.used == 0 {
            return 0.;
        }
        if self.quiet > 0 {
            return if self.quiet == 1 {
                current
            } else {
                current.min(0.)
            };
        }
        // Follow sustained loudness. A sudden rise may exceed the 3 s
        // average; allow it just 2 dB before the 400 ms window takes over.
        let fast = self.loudness(FAST);
        let level = self
            .loudness(SLOW)
            .max(fast - 2.)
            .max(self.loudness(1) - 4.);
        let desired = (TARGET - level).clamp(-LIMIT, LIMIT);
        if self.used < 2 {
            return desired.min(0.);
        }
        // Gradual entry from -48 to -36 LUFS. No gain riding around target.
        let gated = desired.min((fast + 48.).clamp(0., LIMIT));
        if (gated - current).abs() < 0.25 {
            current
        } else {
            gated
        }
    }
}

pub(crate) struct Balance {
    enabled: bool,
    meter: Meter,
    gain: f64,
    increment: f64,
    remaining: usize,
}

impl Default for Balance {
    fn default() -> Self {
        Self {
            enabled: false,
            meter: Meter::default(),
            gain: 1.,
            increment: 0.,
            remaining: 0,
        }
    }
}

impl Balance {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        self.meter = Meter::default();
        self.ramp(1., STEP / 10);
    }

    pub fn reset(&mut self) {
        *self = Self {
            enabled: self.enabled,
            ..Self::default()
        };
    }

    fn ramp(&mut self, target: f64, duration: usize) {
        self.remaining = duration;
        self.increment = (target - self.gain) / duration as f64;
    }

    pub fn gain_db(&self) -> f32 {
        if self.enabled {
            (20. * self.gain.log10()) as f32
        } else {
            0.
        }
    }

    pub fn process(&mut self, frame: Frame) -> Frame {
        if !self.enabled && self.remaining == 0 {
            return frame;
        }
        if self.enabled && self.meter.push(frame) {
            let current = 20. * self.gain.log10();
            let target = self.meter.target_db(current);
            // Acquire an initial level faster than we ride a song. A slow
            // rise during playback avoids lifting every break between words.
            let rise = if self.meter.used <= 10 { 1.8 } else { 0.45 };
            let change = (target - current).clamp(-4., rise);
            let next = if self.meter.used == 0 {
                1.
            } else {
                10f64.powf((current + change) / 20.)
            };
            self.ramp(next, STEP);
        }
        if self.remaining != 0 {
            self.gain += self.increment;
            self.remaining -= 1;
        }
        // On a sudden transient withdraw only the excess boost, and keep
        // both channels linked. The mixer's final limiter remains separate.
        let peak = frame[0].abs().max(frame[1].abs()) as f64;
        if self.gain > 1. && peak * self.gain > 0.8 {
            self.gain = (0.8 / peak).max(1.);
            self.remaining = 0;
        }
        frame.map(|x| x * self.gain as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(i: usize, frequency: f64, peak: f32) -> Frame {
        let t = (i % RATE as usize) as f64 / RATE as f64;
        [(std::f64::consts::TAU * frequency * t).sin() as f32 * peak; 2]
    }

    #[test]
    fn k_weighted_power_matches_steady_state_reference_at_48_khz() {
        // Independently evaluated frequency responses at 0.1 peak per channel.
        for (hz, expected) in [(40., -26.258), (1000., -19.993), (4000., -16.723)] {
            let mut meter = Meter::default();
            for i in 0..RATE as usize {
                meter.push(tone(i, hz, 0.1));
            }
            let actual = meter.loudness(FAST);
            assert!((actual - expected).abs() < 0.005, "{hz} Hz: {actual}");
        }
    }

    #[test]
    fn two_directions_are_bounded_and_converge_before_the_fader() {
        for (peak, expected_db) in [(0.02, 12.), (0.05, 8.014), (0.25, -5.965), (0.8, -12.)] {
            let mut b = Balance::default();
            b.set(true);
            let mut result = Meter::default();
            for i in 0..4 * RATE as usize {
                let before = tone(i, 1000., peak);
                let after = b.process(before);
                result.push(after);
                assert_eq!(after[0], after[1]);
                if i < STEP - 1 {
                    assert_eq!(after, before);
                }
                assert!(b.gain_db().abs() <= 12.001);
            }
            println!(
                "peak={peak} correction={:.2} dB result={:.2} LUFS",
                b.gain_db(),
                result.loudness(FAST)
            );
            assert!((b.gain_db() - expected_db).abs() <= 0.25);
            if expected_db.abs() < 12. {
                assert!((result.loudness(FAST) - TARGET).abs() < 0.25);
            }
        }
    }

    #[test]
    fn quiet_noise_and_pauses_cannot_build_up_gain_or_replay_music() {
        let mut b = Balance::default();
        b.set(true);
        for i in 0..RATE as usize {
            let noise = tone(i, 4000., 0.0001);
            assert_eq!(b.process(noise), noise);
        }
        for i in 0..3 * RATE as usize {
            b.process(tone(i, 1000., 0.025));
        }
        assert!(b.gain_db() > 11.);
        for _ in 0..6 * STEP {
            assert_eq!(b.process([0.; 2]), [0.; 2]);
        }
        assert!(b.gain_db().abs() < 1e-5);
        assert_eq!(b.process([0.5, -0.25]), [0.5, -0.25]);
    }

    #[test]
    fn a_loud_attack_cancels_gain_and_bypass_returns_to_exact_samples() {
        let mut b = Balance::default();
        b.set(true);
        for i in 0..3 * RATE as usize {
            b.process(tone(i, 1000., 0.03));
        }
        assert!(b.gain_db() > 11.);
        assert_eq!(b.process([0.9, -0.45]), [0.9, -0.45]);
        assert_eq!(b.process([0.1; 2]), [0.1; 2]);
        for i in 0..RATE as usize {
            b.process(tone(i, 1000., 0.4));
        }
        assert!(b.gain_db() < -8.);
        b.set(false);
        let input = [0.125, 0.5];
        let mut prev = b.process(input)[1];
        for _ in 0..STEP / 10 {
            let next = b.process(input)[1];
            assert!((prev - next).abs() < 0.002);
            prev = next;
        }
        assert_eq!(b.process(input), input);
        b.set(true);
        assert_eq!(b.process(input), input);
    }
}
