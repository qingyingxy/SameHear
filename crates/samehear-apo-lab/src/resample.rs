use super::{Bus, Frame, RATE};
use std::f64::consts::PI;

const TAPS: usize = 49;

pub(super) struct Converter {
    rate: usize,
    phase: f64,
    correction: f64,
    filter: Option<[f32; TAPS]>,
}

impl Converter {
    pub fn new(rate: usize) -> Self {
        Self {
            rate,
            phase: 0.,
            correction: 0.,
            filter: (rate < RATE).then(|| low_pass(rate)),
        }
    }

    pub fn reset(&mut self) {
        self.phase = 0.;
        self.correction = 0.;
    }

    pub fn source_frames(&self, output: usize) -> u64 {
        (output * RATE).div_ceil(self.rate) as u64
    }

    pub fn render(
        &mut self,
        bus: &Bus,
        first: u64,
        available: u64,
        target: u64,
        music: &mut [Frame],
    ) -> Option<u64> {
        let error = available as f64 - target as f64;
        let trim = error.signum() * (error.abs() - 48.).max(0.) / 240_000.;
        self.correction += 0.02 * (trim.clamp(-0.002, 0.002) - self.correction);
        let step = RATE as f64 / self.rate as f64 * (1. + self.correction);
        let extra = if self.filter.is_some() {
            TAPS as u64 - 1
        } else {
            0
        };
        let mut pos = self.phase;
        for frame in music {
            let index = pos as u64;
            let t = (pos - index as f64) as f32;
            if index + extra + u64::from(t != 0.) >= available {
                return None;
            }
            let a = self.sample(bus, first + index);
            *frame = if t == 0. {
                a
            } else {
                let b = self.sample(bus, first + index + 1);
                [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
            };
            pos += step;
        }
        let consumed = pos as u64;
        self.phase = pos - consumed as f64;
        (consumed <= available).then_some(consumed)
    }

    fn sample(&self, bus: &Bus, first: u64) -> Frame {
        let Some(taps) = &self.filter else {
            return bus.read(first);
        };
        let mut sum = [0.; 2];
        for (i, &gain) in taps.iter().enumerate() {
            let x = bus.read(first + i as u64);
            sum[0] += x[0] * gain;
            sum[1] += x[1] * gain;
        }
        sum
    }
}

// Windowed sinc for the downsampling cases. Read ahead within the bounded
// music buffer, without delaying or applying any filter to the microphone.
fn low_pass(rate: usize) -> [f32; TAPS] {
    let cutoff = 0.45 * rate as f64 / RATE as f64;
    let mid = (TAPS / 2) as f64;
    let mut taps: [f32; TAPS] = std::array::from_fn(|i| {
        let x = i as f64 - mid;
        let window = 0.42 + 0.5 * (PI * x / mid).cos() + 0.08 * (2. * PI * x / mid).cos();
        let sinc = if x == 0. {
            2. * cutoff
        } else {
            (2. * PI * cutoff * x).sin() / (PI * x)
        };
        (window * sinc) as f32
    });
    let dc: f32 = taps.iter().sum();
    for tap in &mut taps {
        *tap /= dc;
    }
    taps
}
