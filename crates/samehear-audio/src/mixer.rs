//! Stereo f32 mixing. The output device drives the clock. Each producer
//! has its own small elastic queue, so silence on one never blocks the other.
use crate::balance::Balance;
use crate::call_music::CallMusic;
use crate::ducking::Ducking;
use crate::MusicMode;
use serde::Serialize;
use std::collections::VecDeque;

mod interpolate;
use interpolate::{Kernel, HISTORY};

pub const RATE: u32 = 48_000;
pub const BLOCK: usize = RATE as usize / 100;
const PREROLL: usize = 2 * BLOCK;
// Five packets remain after the first render. Only process loopback has
// the extra worker handoff. Never stack this reserve on the mic or group sum.
pub(crate) const PLAYER_PREROLL: usize = 6 * BLOCK;
const CAPACITY: usize = 10 * BLOCK;
// A stalled reader can receive 110 ms at once on this machine. Allow the
// whole batch alongside the normal reserve without waiting for it at startup.
pub(crate) const PLAYER_CAPACITY: usize = PLAYER_PREROLL - BLOCK + 11 * BLOCK;

#[derive(Clone, Copy)]
struct Buffering {
    preroll: usize,
    limit: usize,
}

const LIVE: Buffering = Buffering {
    preroll: PREROLL,
    limit: CAPACITY,
};
const PLAYER: Buffering = Buffering {
    preroll: PLAYER_PREROLL,
    limit: PLAYER_CAPACITY,
};

pub type Frame = [f32; 2];
const ZERO: Frame = [0.; 2];

#[derive(Debug, Default, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Levels {
    pub app: f32,
    pub mic: f32,
    pub mix: f32,
    pub limited: bool,
}

impl Levels {
    pub(crate) fn merge(&mut self, next: Self) {
        self.app = self.app.max(next.app);
        self.mic = self.mic.max(next.mic);
        self.mix = self.mix.max(next.mix);
        self.limited |= next.limited;
    }
}

fn clean(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-4., 4.)
    } else {
        0.
    }
}

fn peak(frame: Frame) -> f32 {
    frame[0].abs().max(frame[1].abs())
}

pub(crate) struct Stream {
    frames: VecDeque<Frame>,
    // Consumed samples at the head are FIR history, never queued latency.
    past: usize,
    kernel: &'static Kernel,
    buffering: Buffering,
    primed: bool,
    refilling: bool,
    phase: f64,
    speed: f64,
    skew_frames: isize,
    gain: f32,
    target: f32,
    pub dropped: u64,
    pub underruns: u64,
}

impl Stream {
    pub(crate) fn new(gain: f32) -> Self {
        Self {
            frames: VecDeque::with_capacity(PLAYER_CAPACITY + HISTORY),
            past: 0,
            kernel: Kernel::shared(),
            buffering: LIVE,
            primed: false,
            refilling: false,
            phase: 0.,
            speed: 1.,
            skew_frames: 0,
            gain,
            target: gain,
            dropped: 0,
            underruns: 0,
        }
    }

    pub(crate) fn player(gain: f32) -> Self {
        Self {
            buffering: PLAYER,
            ..Self::new(gain)
        }
    }

    pub(crate) fn member_gain(&mut self, gain: f32) {
        let previous = self.target;
        self.target = gain.clamp(0., 1.);
        if (previous == 0.) != (self.target == 0.) {
            self.clear();
        }
    }

    fn discard_history(&mut self) {
        self.frames.drain(..self.past);
        self.past = 0;
    }

    fn reset_clock(&mut self) {
        self.discard_history();
        self.phase = 0.;
        self.speed = 1.;
        self.skew_frames = 0;
    }

    fn clear(&mut self) {
        self.reset_clock();
        self.frames.clear();
        self.primed = false;
        self.refilling = false;
        self.gain = self.target;
        self.underruns = 0;
    }

    pub(crate) fn push(&mut self, frame: Frame) {
        if self.available() == self.buffering.limit {
            // Discard only the expired sample. A single excess frame must
            // not skip tens of milliseconds of perfectly usable sound.
            // Keep the clock estimate. Resetting it on each drop would
            // prevent a slightly faster producer ever leaving saturation.
            self.discard_history();
            self.frames.pop_front();
            self.dropped += 1;
        }
        self.frames.push_back([clean(frame[0]), clean(frame[1])]);
    }

    pub(crate) fn add_to(&mut self, frames: &mut [Frame]) {
        self.prepare(frames.len());
        for frame in frames {
            let input = self.next();
            frame[0] += input[0];
            frame[1] += input[1];
        }
    }

    fn available(&self) -> usize {
        self.frames.len() - self.past
    }

    fn prepare(&mut self, len: usize) {
        if !self.primed && self.available() >= self.buffering.preroll {
            self.underruns += u64::from(std::mem::take(&mut self.refilling));
            self.primed = true;
        }
        if !self.primed {
            return;
        }
        // A late packet can temporarily look like a slower source. Require
        // 60 ms on the same side of the dead band before changing pitch.
        // Count output frames rather than calls (WASAPI sizes can vary).
        const HOLD: isize = (6 * BLOCK) as isize;
        let fill = self.available() as isize
            - (self.buffering.preroll + len.saturating_sub(BLOCK)) as isize;
        let drift = fill.signum() * (fill.abs() - 96).max(0);
        if self.skew_frames.signum() != drift.signum() {
            self.skew_frames = 0;
        }
        self.skew_frames = (self.skew_frames + drift.signum() * len as isize).clamp(-HOLD, HOLD);
        let correction = if self.skew_frames.abs() == HOLD {
            (drift as f64 / 400_000.).clamp(-0.002, 0.002)
        } else {
            0.
        };
        let alpha = 0.02 * len.min(BLOCK) as f64 / BLOCK as f64;
        self.speed += alpha * (1. + correction - self.speed);
    }

    fn next(&mut self) -> Frame {
        self.next_raw().map(|x| x * self.gain)
    }

    fn next_raw(&mut self) -> Frame {
        if !self.primed || self.available() == 0 {
            // Count one starvation per refill, never startup, a silent
            // packet, a deliberate stop, or every sample while waiting.
            if self.primed {
                self.refilling = true;
                self.reset_clock();
            }
            self.primed = false;
            self.gain = self.target;
            return ZERO;
        }
        let frame = self.kernel.sample(&self.frames, self.past, self.phase);
        self.phase += self.speed;
        let advance = self.phase as usize;
        self.phase -= advance as f64;
        self.past += advance.min(self.available());
        while self.past > HISTORY {
            self.frames.pop_front();
            self.past -= 1;
        }
        // Setting zero must mute immediately. Smooth other moves over up to 5 ms.
        self.gain = if self.target == 0. {
            0.
        } else {
            self.gain + (self.target - self.gain).clamp(-1. / 240., 1. / 240.)
        };
        frame
    }
}

pub struct Mixer {
    music: Stream,
    mic: Stream,
    limiter: f32,
    peak_hold: usize,
    balance: Balance,
    call_music: CallMusic,
    music_mode: MusicMode,
    ducking: Ducking,
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            music: Stream::new(0.4),
            mic: Stream::new(1.),
            limiter: 1.,
            peak_hold: 0,
            balance: Balance::default(),
            call_music: CallMusic::default(),
            music_mode: MusicMode::Original,
            ducking: Ducking::default(),
        }
    }
}

impl Mixer {
    /// Select the deeper queue only for a newly connected process source.
    /// A group already buffers each member before summing its samples.
    pub(crate) fn start_player(&mut self) {
        self.clear_app();
        self.music.buffering = PLAYER;
    }

    pub fn enhance_music(&mut self, enabled: bool) {
        self.balance.set(enabled);
        self.call_music.set(self.effective_mode());
    }

    pub fn optimize_for_calls(&mut self, enabled: bool) {
        self.set_music_mode(if enabled {
            MusicMode::Protect
        } else {
            MusicMode::Original
        });
    }

    pub fn set_music_mode(&mut self, mode: MusicMode) {
        self.music_mode = mode;
        self.call_music.set(self.effective_mode());
    }

    pub fn effective_mode(&self) -> MusicMode {
        // One level controller at a time. Preserve the user's explicit
        // levelling choice and the mono protection without stacking boosts.
        if self.balance.enabled() && self.music_mode == MusicMode::Lift {
            MusicMode::Protect
        } else {
            self.music_mode
        }
    }

    pub fn duck_music(&mut self, enabled: bool) {
        self.ducking.set(enabled);
    }

    pub fn ducking_enabled(&self) -> bool {
        self.ducking.enabled()
    }

    pub fn ducking_db(&self) -> f32 {
        self.ducking.reduction_db()
    }

    pub fn adjustment_db(&self) -> f32 {
        self.balance.gain_db()
    }

    #[cfg(windows)]
    pub(crate) fn muted(&self) -> (bool, bool) {
        (self.music.target == 0., self.mic.target == 0.)
    }

    pub fn gains(&mut self, music: u8, mic: u8) {
        if mic == 0 && self.mic.target != 0. {
            self.ducking.cancel();
        }
        self.music.target = music.min(100) as f32 / 100.;
        self.mic.target = mic.min(100) as f32 / 100.;
    }

    pub fn push_app(&mut self, frame: Frame) {
        self.music.push(frame)
    }
    pub fn push_mic(&mut self, frame: Frame) {
        self.mic.push(frame)
    }
    pub fn clear_app(&mut self) {
        self.music.clear();
        self.music.buffering = LIVE;
        self.balance.reset();
        self.call_music.reset();
        self.ducking.reset();
    }
    pub fn clear_mic(&mut self) {
        self.mic.clear();
        self.ducking.cancel();
    }
    pub fn reset(&mut self) {
        self.clear_app();
        self.clear_mic();
        self.limiter = 1.;
        self.peak_hold = 0;
        self.music.dropped = 0;
        self.mic.dropped = 0;
    }

    pub fn dropped(&self) -> u64 {
        self.music.dropped + self.mic.dropped
    }

    pub fn app_underruns(&self) -> u64 {
        self.music.underruns
    }

    pub fn render(&mut self, output: &mut [Frame]) -> Levels {
        let mut levels = Levels::default();
        self.music.prepare(output.len());
        self.mic.prepare(output.len());
        for frame in output {
            let a = self.music.next_raw();
            let a = self.call_music.process(self.balance.process(a));
            let m = self.mic.next();
            let music = a.map(|x| x * self.music.gain);
            let gain = self.ducking.gain(m, music);
            let a = music.map(|x| x * gain);
            let sum = [a[0] + m[0], a[1] + m[1]];
            let p = peak(sum);
            // A linked peak hold prevents gain cycling between successive
            // half-waves of a sustained bass note. Never delay a voice frame.
            if p >= 0.97 && p * self.limiter >= 0.97 - 1e-6 {
                self.limiter = self.limiter.min(0.97 / p);
                self.peak_hold = 2 * BLOCK;
            } else if self.peak_hold > 0 {
                self.peak_hold -= 1;
            } else if self.limiter < 1. {
                let released = self.limiter + (1. - self.limiter) / 2400.;
                self.limiter = if released >= 0.9999 { 1. } else { released };
                if p * self.limiter > 0.97 {
                    self.limiter = 0.97 / p;
                    self.peak_hold = 2 * BLOCK;
                }
            }
            *frame = [sum[0] * self.limiter, sum[1] * self.limiter];
            levels.app = levels.app.max(peak(a));
            levels.mic = levels.mic.max(peak(m));
            levels.mix = levels.mix.max(peak(*frame));
            levels.limited |= self.limiter < 0.99;
        }
        levels
    }
}

#[cfg(test)]
mod fidelity;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_track_mute_drops_buffered_audio_and_retains_other_tracks() {
        let mut a = Stream::player(0.5);
        let mut b = Stream::player(1.);
        for _ in 0..PLAYER_PREROLL + 2 * BLOCK {
            a.push([0.5, 0.]);
            b.push([0., 0.25]);
        }
        let mut out = [ZERO; BLOCK];
        a.add_to(&mut out);
        b.add_to(&mut out);
        assert!(out.iter().all(|x| *x == [0.25, 0.25]));
        a.member_gain(0.);
        a.member_gain(1.);
        out.fill(ZERO);
        a.add_to(&mut out);
        b.add_to(&mut out);
        assert!(out.iter().all(|x| *x == [0., 0.25]));
    }

    #[test]
    fn grouped_inputs_are_sample_aligned_and_independently_buffered() {
        let mut left = Stream::new(1.);
        let mut right = Stream::new(1.);
        for _ in 0..PREROLL {
            left.push([0.25, 0.]);
            right.push([0., 0.25]);
        }
        let mut out = [ZERO; BLOCK];
        left.add_to(&mut out);
        right.add_to(&mut out);
        assert!(out.iter().all(|x| *x == [0.25, 0.25]));
        left.clear();
        out.fill(ZERO);
        left.add_to(&mut out);
        right.add_to(&mut out);
        assert!(out.iter().all(|x| *x == [0., 0.25]));
    }

    #[test]
    fn player_tolerates_late_batches_without_delaying_voice() {
        // Inject the same late delivery into the old and new queues. The
        // producer catches up in full, so neither queue reports overflow.
        for late in [2, 3] {
            let mut baseline = Mixer::default();
            let mut current = Mixer::default();
            current.start_player();
            let mut out = [ZERO; BLOCK];
            let mut missing = 0;
            for tick in 0..500 {
                let packets = if (200..200 + late).contains(&tick) {
                    0
                } else if tick == 200 + late {
                    late + 1
                } else {
                    1
                };
                for _ in 0..packets * BLOCK {
                    baseline.push_app([0.5, 0.]);
                    current.push_app([0.5, 0.]);
                }
                for _ in 0..BLOCK {
                    current.push_mic([0., 0.125]);
                }
                baseline.render(&mut out);
                if tick > 3 {
                    missing += out.iter().filter(|f| f[0] == 0.).count();
                }
                current.render(&mut out);
                let music = if tick < PLAYER_PREROLL / BLOCK - 1 {
                    0.
                } else {
                    0.2
                };
                let voice = if tick == 0 { 0. } else { 0.125 };
                assert!(out.iter().all(|f| *f == [music, voice]), "at {tick}");
            }
            println!(
                "late={}ms baseline_missing={missing} player_missing=0",
                late * 10
            );
            assert!(missing >= (late - 1) * BLOCK - 2);
            assert_eq!(baseline.dropped(), 0);
            assert_eq!(current.dropped(), 0);
            assert_eq!(baseline.app_underruns(), 1);
            assert_eq!(current.app_underruns(), 0);
        }
    }

    #[test]
    fn only_a_drained_running_source_counts_as_waiting_for_packets() {
        let mut m = Mixer::default();
        m.start_player();
        let mut out = [ZERO; BLOCK];
        for _ in 0..20 {
            for _ in 0..BLOCK {
                m.push_app(ZERO);
            }
            m.render(&mut out);
        }
        assert_eq!(m.app_underruns(), 0);
        for run in 1..=2 {
            for _ in 0..10 {
                m.render(&mut out);
            }
            assert_eq!(m.app_underruns(), run - 1);
            for _ in 0..PLAYER_PREROLL {
                m.push_app([0.25; 2]);
            }
            m.render(&mut out);
            assert_eq!(out[0], [0.1; 2]);
            assert_eq!(m.app_underruns(), run);
        }
        m.clear_app();
        m.render(&mut out);
        assert_eq!(m.app_underruns(), 0);
    }

    #[test]
    fn stopping_a_player_discards_the_reserve_and_restores_normal_timing() {
        let mut m = Mixer::default();
        let mut out = [ZERO; BLOCK];
        m.gains(25, 100);
        m.start_player();
        for _ in 0..PLAYER_PREROLL {
            m.push_app([0.4, 0.]);
        }
        m.render(&mut out);
        assert!(out.iter().all(|f| *f == [0.1, 0.]));
        m.clear_app();
        m.render(&mut out);
        assert!(out.iter().all(|f| *f == ZERO));
        for _ in 0..PREROLL {
            m.push_app([0., 0.8]);
        }
        m.render(&mut out);
        assert!(out.iter().all(|f| *f == [0., 0.2]));
    }

    #[test]
    fn balancing_music_preserves_voice_stereo_and_slider_control() {
        let mut m = Mixer::default();
        m.enhance_music(true);
        let mut out = [ZERO; BLOCK];
        for step in 0..500 {
            if step == 350 {
                m.gains(20, 100);
            }
            for i in 0..BLOCK {
                let x = 0.03 * (std::f32::consts::TAU * i as f32 / 48.).sin();
                m.push_app([x, -x]);
                m.push_mic([0.1; 2]);
            }
            let levels = m.render(&mut out);
            if step > 300 && step != 350 {
                let expected = if step < 350 { 0.0478 } else { 0.0239 };
                assert!((levels.app - expected).abs() < 0.001);
                assert_eq!(levels.mic, 0.1);
                assert!(out.iter().all(|f| (f[0] + f[1] - 0.2).abs() < 1e-6));
            }
        }
        m.gains(0, 100);
        assert_eq!(m.render(&mut out).app, 0.);
        assert!(out.iter().all(|x| *x == [0.1; 2]));
        m.clear_app();
        assert_eq!(m.adjustment_db(), 0.);
    }

    fn filled() -> Mixer {
        let mut mixer = Mixer::default();
        for _ in 0..PREROLL {
            mixer.push_app([0.5, -0.5]);
            mixer.push_mic([0.25; 2]);
        }
        mixer
    }

    #[test]
    fn independent_levels_preserve_stereo() {
        let mut m = filled();
        let mut out = [ZERO; BLOCK];
        let levels = m.render(&mut out);
        assert_eq!(levels.app, 0.2);
        assert_eq!(levels.mic, 0.25);
        assert!((out[0][0] - 0.45).abs() < 1e-5 && (out[0][1] - 0.05).abs() < 1e-5);
        m.gains(0, 100);
        m.render(&mut out);
        assert!(out.iter().all(|f| *f == [0.25; 2]));
    }

    #[test]
    fn stop_flushes_only_requested_track() {
        let mut m = filled();
        let mut out = [ZERO; BLOCK];
        m.clear_app();
        assert_eq!(m.render(&mut out).app, 0.);
        assert_eq!(out[0], [0.25; 2]);
        m.clear_mic();
        assert_eq!(m.render(&mut out).mix, 0.);
        let mut m = filled();
        m.clear_mic();
        assert_eq!(m.render(&mut out).mic, 0.);
        assert_eq!(out[0], [0.2, -0.2]);
    }

    #[test]
    fn bad_data_is_silenced_and_peaks_are_bounded() {
        let mut m = Mixer::default();
        let mut out = [ZERO; BLOCK];
        for _ in 0..PREROLL {
            m.push_app([-1., f32::NAN]);
            m.push_mic([-1., f32::INFINITY]);
        }
        assert!(m.render(&mut out).limited);
        assert!(out.iter().all(|f| f[0].abs() <= 0.971 && f[1] == 0.));
    }

    #[test]
    fn silence_on_one_source_never_holds_the_other() {
        let mut m = Mixer::default();
        let mut out = [ZERO; BLOCK];
        for i in 0..100 {
            for _ in 0..BLOCK {
                m.push_mic([0.22; 2]);
                if i == 1 || i == 2 {
                    m.push_app([0.3; 2]);
                }
            }
            let levels = m.render(&mut out);
            if i > 0 {
                assert!(levels.mic > 0.2);
            }
            if i > 4 {
                assert_eq!(levels.app, 0.);
            }
        }
    }

    #[test]
    fn backpressure_is_bounded() {
        let mut m = Mixer::default();
        for _ in 0..(CAPACITY * 3) {
            m.push_app([0.1; 2]);
        }
        assert!(m.music.frames.len() <= CAPACITY);
        assert!(m.dropped() > 0);
    }

    #[test]
    fn small_clock_drift_does_not_build_up_for_either_source() {
        let mut m = Mixer::default();
        let mut out = [ZERO; BLOCK];
        for i in 0..5000 {
            let skew = usize::from(i % 5 == 0);
            for _ in 0..BLOCK + skew {
                m.push_app([0.2; 2]);
            }
            for _ in 0..BLOCK - skew {
                m.push_mic([0.1; 2]);
            }
            let levels = m.render(&mut out);
            if i > 3 {
                assert!(levels.app > 0.07 && levels.mic > 0.09);
                assert!(out.iter().all(|f| f[0] > 0.17));
            }
        }
        assert_eq!(m.dropped(), 0);
        assert!(m.music.available() < BLOCK * 2 && m.mic.available() < BLOCK * 2);
    }
}
