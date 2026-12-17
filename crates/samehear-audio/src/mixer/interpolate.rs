//! Fractional positions for small clock corrections around 48 kHz.
//! The queue already has the look-ahead. Never wait for another packet.
use super::{Frame, VecDeque};
use std::{f64::consts::PI, sync::LazyLock};

const RADIUS: usize = 8;
const TAPS: usize = RADIUS * 2;
pub(super) const HISTORY: usize = RADIUS - 1;
const PHASES: usize = 128;

pub(super) struct Kernel([[f32; TAPS]; PHASES + 1]);

impl Kernel {
    // The first stream builds the table before rendering. The audio loop
    // needs only reads, including when several processes are being mixed.
    pub(super) fn shared() -> &'static Self {
        static TABLE: LazyLock<Kernel> = LazyLock::new(|| {
            Kernel(std::array::from_fn(|p| {
                let t = p as f64 / PHASES as f64;
                let coeffs: [f64; TAPS] = std::array::from_fn(|i| {
                    let x = PI * (i as f64 - HISTORY as f64 - t);
                    if x == 0. {
                        return 1.;
                    }
                    // Blackman-windowed sinc, centered on the fractional sample.
                    let w = x / RADIUS as f64;
                    x.sin() / x * (0.42 + 0.5 * w.cos() + 0.08 * (2. * w).cos())
                });
                let sum = coeffs.iter().sum::<f64>();
                coeffs.map(|c| (c / sum) as f32)
            }))
        });
        &TABLE
    }

    pub(super) fn sample(&self, frames: &VecDeque<Frame>, past: usize, phase: f64) -> Frame {
        let x = frames[past];
        if phase == 0. {
            return x;
        }
        if past < HISTORY || frames.len() < TAPS {
            // At a stream boundary use only the samples on this side of it.
            let y = frames.get(past + 1).copied().unwrap_or(x);
            return std::array::from_fn(|ch| x[ch] + (y[ch] - x[ch]) * phase as f32);
        }
        let pos = phase * PHASES as f64;
        let row = pos as usize;
        let t = (pos - row as f64) as f32;
        let (a, b) = (&self.0[row], &self.0[row + 1]);
        // Work relative to the current sample. DC stays exact even as
        // the clock moves between adjacent phases of the filter.
        let mut delta = [0.; 2];
        for i in 0..TAPS {
            let w = a[i] + (b[i] - a[i]) * t;
            let s = frames[i];
            delta[0] += w * (s[0] - x[0]);
            delta[1] += w * (s[1] - x[1]);
        }
        [x[0] + delta[0], x[1] + delta[1]]
    }
}
