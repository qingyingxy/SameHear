//! Deterministic call-path check. Each source owns a separate frequency bin.
//! Only the numerical summary crosses IPC. No audio is persisted.
use crate::{Frame, Mixer, BLOCK, RATE};
use serde::Serialize;
use std::f32::consts::TAU;

const TICK: usize = BLOCK * 2; // 20 ms
const SYNC: usize = 8;
const LEAD: usize = 6;
const SPAN: usize = 40;
const TRIM: usize = 4;
const START: usize = LEAD + SYNC + 4;
const LONG_SPAN: usize = 375; // four stages of 7.5 s
#[cfg(test)]
const TAIL: usize = START + 4 * SPAN + 1;
const MARK: f32 = 1700.;
const SONG: f32 = 700.;
const VOICE: f32 = 300.;
const SONG_LEVEL: f32 = 0.08;
const VOICE_LEVEL: f32 = 0.1;

fn stage_length(extended: bool) -> usize {
    if extended {
        LONG_SPAN
    } else {
        SPAN
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    NoSignal,
    Incomplete,
    MissingMusic,
    MissingVoice,
    MusicFades,
    TooQuiet,
    Interrupted,
    Overload,
    Contaminated,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub simulated: bool,
    pub extended: bool,
    pub quiet_runs: usize,
    pub music: bool,
    pub voice: bool,
    pub together: bool,
    pub after_voice: bool,
    pub longest_gap_ms: u32,
    pub timing_shift_ms: Option<i32>,
    pub gain_db: Option<f32>,
    pub discontinuities: u64,
    pub problem: Option<Problem>,
}

impl Report {
    fn empty(simulated: bool, discontinuities: u64, extended: bool) -> Self {
        Self {
            simulated,
            extended,
            quiet_runs: 0,
            music: false,
            voice: false,
            together: false,
            after_voice: false,
            longest_gap_ms: 0,
            timing_shift_ms: None,
            gain_db: None,
            discontinuities,
            problem: Some(Problem::NoSignal),
        }
    }
}

/// Fixed reference levels, independent of the user's live volume and mute state.
pub fn reference() -> Vec<Frame> {
    reference_for(false)
}

fn reference_for(extended: bool) -> Vec<Frame> {
    let span = stage_length(extended);
    let ticks = START + 4 * span + 6;
    let tail = ticks - 5;
    let mut mixer = Mixer::default();
    mixer.gains(40, 100);
    mixer.reset();
    let mut frames = Vec::with_capacity(ticks * TICK);
    let mut block = [[0.; 2]; BLOCK];
    for index in 0..=ticks * 2 {
        let tick = index / 2;
        let segment = tick.checked_sub(START).map(|x| x / span);
        for sample in 0..BLOCK {
            let phase = TAU * sample as f32 / RATE as f32;
            let music = if (LEAD..LEAD + SYNC).contains(&tick) || (tail..tail + 4).contains(&tick) {
                0.15 * (MARK * phase).sin()
            } else if matches!(segment, Some(0 | 2 | 3)) {
                0.2 * (SONG * phase).sin()
            } else {
                0.
            };
            let voice = if matches!(segment, Some(1 | 2)) {
                VOICE_LEVEL * (VOICE * phase).sin()
            } else {
                0.
            };
            mixer.push_app([music; 2]);
            mixer.push_mic([voice; 2]);
        }
        mixer.render(&mut block);
        // The mixer's initial 10 ms of preroll isn't part of the test pattern.
        if index > 0 {
            frames.extend_from_slice(&block);
        }
    }
    frames
}

/// One single-bin DFT via the Goertzel recurrence. All probe tones complete
/// an integral number of periods per tick, regardless of channel delay.
fn amplitude(window: &[f32], frequency: f32) -> f32 {
    let c = 2. * (std::f64::consts::TAU * frequency as f64 / RATE as f64).cos();
    let (mut s1, mut s2) = (0., 0.);
    for &value in window {
        let next = value as f64 + c * s1 - s2;
        s2 = s1;
        s1 = next;
    }
    (2. * (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.).sqrt() / window.len() as f64) as f32
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    values[values.len() / 2]
}

/// This signal has no intentional pauses inside a phase. Count contiguous
/// near-silence across analysis windows, but exclude the start and end margins.
/// Keep the frequency test too: one of two simultaneous tones may disappear.
#[derive(Default)]
struct QuietRuns {
    current: usize,
    longest: usize,
    count: usize,
}

impl QuietRuns {
    fn inspect(&mut self, samples: &[f32]) {
        const MIN_RUN: usize = RATE as usize / 200; // 5 ms
        for x in samples {
            if x.abs() < 1e-6 {
                self.current += 1;
                if self.current == MIN_RUN {
                    self.count += 1;
                }
                self.longest = self.longest.max(self.current);
            } else {
                self.current = 0;
            }
        }
    }

    fn longest_ms(&self) -> u32 {
        if self.count == 0 {
            return 0;
        }
        ((self.longest * 1000 + RATE as usize / 2) / RATE as usize) as u32
    }
}

/// Analyze a 48 kHz mono return. A short preamble allows for buffering and
/// resampling. Ignore transitions near the edges of the four stimulus phases.
pub fn analyze(samples: &[f32], simulated: bool, discontinuities: u64) -> Report {
    analyze_for(samples, simulated, discontinuities, false)
}

pub(crate) fn analyze_for(
    samples: &[f32],
    simulated: bool,
    discontinuities: u64,
    extended: bool,
) -> Report {
    let span = stage_length(extended);
    let mut out = Report::empty(simulated, discontinuities, extended);
    if samples.iter().any(|x| !x.is_finite()) {
        out.problem = Some(Problem::Contaminated);
        return out;
    }
    let (windows, _) = samples.as_chunks::<TICK>();
    let sync: Vec<_> = windows.iter().map(|x| amplitude(x, MARK)).collect();
    let threshold = sync.iter().copied().fold(0.0, f32::max).max(0.0005) * 0.45;
    let Some(marker) = sync
        .windows(4)
        .position(|w| w.iter().all(|x| *x > threshold))
    else {
        return out;
    };
    let start = marker + START - LEAD;
    if windows.len() < start + 4 * span - TRIM {
        out.problem = Some(Problem::Incomplete);
        return out;
    }
    // Some decoders close up time after losing packets. A silence detector
    // cannot see that loss. Compare two markers to cancel constant latency.
    let expected_tail = start + 4 * span + 1;
    out.timing_shift_ms = sync
        .windows(3)
        .enumerate()
        .skip(start + 3 * span)
        .find(|(_, w)| w.iter().all(|x| *x > threshold))
        .map(|(found, _)| (found as i32 - expected_tail as i32) * 20);
    let mut background = false;
    let mut noisy_windows = 0;
    let mut overload = false;
    let mut gains = [[0.; 2]; 4];
    let mut series = Vec::with_capacity(4 * (span - TRIM * 2));
    let mut quiet = QuietRuns::default();
    // The source changes at stage boundaries but there is no intentional
    // silence between stages. Only the frequency analysis needs inner trims.
    quiet.inspect(&samples[(start + TRIM) * TICK..(start + 4 * span - TRIM) * TICK]);
    out.quiet_runs = quiet.count;
    let channels = [[true, false], [false, true], [true, true], [true, false]];
    for (step, expected) in channels.iter().enumerate() {
        let offset = start + step * span;
        let mut app = Vec::new();
        let mut mic = Vec::new();
        for w in &windows[offset + TRIM..offset + span - TRIM] {
            let song = amplitude(w, SONG);
            let voice = amplitude(w, VOICE);
            let a = song / SONG_LEVEL;
            let m = voice / VOICE_LEVEL;
            // Both tones span whole periods per window. Energy outside those
            // orthogonal bins reveals a second writer, even at unrelated pitches.
            let energy = w.iter().map(|x| x * x).sum::<f32>() / TICK as f32;
            let expected_power = 0.5 * (song * song + voice * voice);
            if energy - expected_power > (0.10 * expected_power).max(0.000_025) {
                noisy_windows += 1;
            }
            overload |= w.iter().any(|x| x.abs() >= 0.98);
            app.push(a);
            mic.push(m);
            series.push((step, [a, m]));
        }
        gains[step] = [median(app), median(mic)];
        for (i, enabled) in expected.iter().enumerate() {
            if !enabled && gains[step][i] > 0.04 {
                background = true;
            }
        }
    }
    let strongest = gains.iter().flatten().copied().fold(0., f32::max);
    let present = |x: f32| x > (strongest * 0.1).max(0.005);
    out.music = present(gains[0][0]);
    out.voice = present(gains[1][1]);
    out.together = present(gains[2][0]) && present(gains[2][1]);
    out.after_voice = present(gains[3][0]);
    let gain = median(vec![
        gains[0][0],
        gains[1][1],
        gains[2][0],
        gains[2][1],
        gains[3][0],
    ]);
    if gain > 0.0001 {
        out.gain_db = Some((gain.log10() * 200.).round() / 10.);
    }
    let mut streak = 0;
    out.longest_gap_ms = quiet.longest_ms();
    let mut missing = 0;
    let mut previous = 0;
    for (step, levels) in series {
        if step != previous {
            streak = 0;
        }
        previous = step;
        let lost =
            (0..2).any(|i| channels[step][i] && levels[i] < (gains[step][i] * 0.2).max(0.005));
        if lost {
            missing += 1;
            streak += 20;
            out.longest_gap_ms = out.longest_gap_ms.max(streak);
        } else {
            streak = 0;
        }
    }
    use Problem::*;
    out.problem = if overload {
        Some(Overload)
    } else if out
        .timing_shift_ms
        .is_some_and(|ms| ms.unsigned_abs() >= 40)
    {
        Some(Interrupted)
    } else if background || noisy_windows >= 8 {
        Some(Contaminated)
    } else if strongest < 0.005 {
        Some(NoSignal)
    } else if gains[2][0] > 0.01 && gains[3][0].min(gains[0][0]) < gains[2][0] * 0.24 {
        Some(MusicFades)
    } else if !out.music || !present(gains[2][0]) || !out.after_voice {
        Some(MissingMusic)
    } else if !out.voice || !present(gains[2][1]) {
        Some(MissingVoice)
    } else if discontinuities > 0 || out.longest_gap_ms >= 40 || missing >= 3 || quiet.count >= 3 {
        Some(Interrupted)
    } else if gain < 0.2 || gains[2][0].min(gains[2][1]) < 0.2 {
        Some(TooQuiet)
    } else if out.timing_shift_ms.is_none() {
        Some(Incomplete)
    } else {
        None
    };
    out
}

/// Same write cursor and bounded receive queue for both WASAPI and memory.
pub(crate) struct Transport {
    signal: Vec<Frame>,
    written: usize,
    pub received: Vec<f32>,
}

impl Transport {
    pub fn new(extended: bool) -> Self {
        let signal = reference_for(extended);
        Self {
            received: Vec::with_capacity(signal.len() + 2 * RATE as usize),
            signal,
            written: 0,
        }
    }

    pub fn fill(&mut self, frames: &mut [Frame]) {
        let amount = self
            .signal
            .len()
            .saturating_sub(self.written)
            .min(frames.len());
        frames[..amount].copy_from_slice(&self.signal[self.written..self.written + amount]);
        self.written += amount;
        frames[amount..].fill([0.; 2]);
    }

    pub fn ingest(&mut self, mono: f32) {
        if !self.full() {
            self.received.push(mono);
        }
    }

    pub fn full(&self) -> bool {
        self.received.len() >= self.signal.len() + 2 * RATE as usize
    }

    pub fn done(&self) -> bool {
        self.written == self.signal.len()
    }
}

pub fn simulate() -> Report {
    let mut transport = Transport::new(false);
    // Model a non-block-aligned delay, mono conversion, slight attenuation
    // and 16-bit quantization, with irregular render buffer sizes.
    transport.received.resize(3791, 0.);
    let mut buffer = [[0.; 2]; BLOCK * 2];
    for n in [441, 96, 960, 480, 128].into_iter().cycle() {
        if transport.done() {
            break;
        }
        transport.fill(&mut buffer[..n]);
        for frame in &buffer[..n] {
            let sample = (frame[0] + frame[1]) * 0.45;
            transport.ingest((sample * 32767.).round() / 32767.);
        }
    }
    analyze(&transport.received, true, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mono() -> Vec<f32> {
        reference().iter().map(|x| x[0]).collect()
    }
    #[test]
    fn extended_probe_checks_late_gaps_and_stage_boundaries() {
        let mut signal: Vec<f32> = reference_for(true).into_iter().map(|f| f[0]).collect();
        let clean = analyze_for(&signal, false, 0, true);
        assert!(clean.extended && clean.problem.is_none() && clean.quiet_runs == 0);
        assert!(clean.music && clean.voice && clean.together && clean.after_voice);
        let at = (START + LONG_SPAN) * TICK;
        signal[at - 220..at + 221].fill(0.);
        let single = analyze_for(&signal, false, 0, true);
        assert_eq!((single.quiet_runs, single.longest_gap_ms), (1, 9));
        for second in [18, 29] {
            let offset = second * RATE as usize;
            signal[offset..offset + 542].fill(0.);
        }
        let late = analyze_for(&signal, false, 0, true);
        assert_eq!((late.quiet_runs, late.longest_gap_ms), (3, 11));
        assert_eq!(late.problem, Some(Problem::Interrupted));
        assert_eq!(
            analyze_for(&mono(), false, 0, true).problem,
            Some(Problem::Incomplete)
        );
    }
    #[test]
    fn simulated_transport_passes_with_delay_and_irregular_blocks() {
        let r = simulate();
        assert_eq!(r.problem, None);
        assert!(r.simulated && r.music && r.voice && r.together && r.after_voice);
        assert_eq!(r.longest_gap_ms, 0);
        assert_eq!(r.timing_shift_ms, Some(0));
        assert_eq!(r.gain_db, Some(-0.9));
    }

    #[test]
    fn distinguishes_silence_truncation_and_low_level() {
        let data = mono();
        assert_eq!(
            analyze(&vec![0.; data.len()], true, 0).problem,
            Some(Problem::NoSignal)
        );
        assert_eq!(
            analyze(&data[..data.len() / 2], true, 0).problem,
            Some(Problem::Incomplete)
        );
        let low: Vec<_> = data.into_iter().map(|x| x * 0.08).collect();
        assert_eq!(analyze(&low, true, 0).problem, Some(Problem::TooQuiet));
    }

    #[test]
    fn recognizes_drops_and_suppression_after_speaking() {
        let mut data = mono();
        let start = (START + 2 * SPAN + 10) * TICK;
        data[start..start + TICK * 5].fill(0.);
        let r = analyze(&data, true, 0);
        assert_eq!(r.longest_gap_ms, 100);
        assert_eq!(r.problem, Some(Problem::Interrupted));
        let mut data = mono();
        data[(START + 3 * SPAN) * TICK..].fill(0.);
        let r = analyze(&data, true, 0);
        assert!(r.together && !r.after_voice);
        assert_eq!(r.problem, Some(Problem::MusicFades));
    }
    #[test]
    fn catches_one_lost_source_in_mixed_phase() {
        for (freq, problem) in [
            (SONG, Problem::MissingVoice),
            (VOICE, Problem::MissingMusic),
        ] {
            let mut data = mono();
            let start = (START + 2 * SPAN) * TICK;
            for (i, x) in data[start..start + TICK * SPAN].iter_mut().enumerate() {
                *x = 0.08 * (TAU * freq * (i % BLOCK) as f32 / RATE as f32).sin();
            }
            assert_eq!(analyze(&data, true, 0).problem, Some(problem));
        }
    }
    #[test]
    fn rejects_capture_discontinuities_clipping_and_wrong_tones() {
        let mut data = mono();
        assert_eq!(analyze(&data, false, 1).problem, Some(Problem::Interrupted));
        data[(START + 12) * TICK] = 1.;
        assert_eq!(analyze(&data, true, 0).problem, Some(Problem::Overload));
        let mut data = mono();
        let pos = START * TICK;
        data.copy_within(pos..pos + SPAN * TICK, pos + SPAN * TICK);
        assert_eq!(analyze(&data, true, 0).problem, Some(Problem::Contaminated));
    }

    #[test]
    fn catches_unrelated_audio_even_when_both_expected_tones_survive() {
        let mut data = mono();
        for (i, x) in data.iter_mut().enumerate() {
            *x += 0.06 * (TAU * 1100. * (i % BLOCK) as f32 / RATE as f32).sin();
        }
        let r = analyze(&data, true, 0);
        assert!(r.music && r.voice && r.together && r.after_voice);
        assert_eq!(r.problem, Some(Problem::Contaminated));
    }

    #[test]
    fn isolated_and_repeated_packet_loss_are_distinguished() {
        let mut data = mono();
        let start = (START + 10) * TICK;
        for i in 0..3 {
            let at = start + i * TICK * 4;
            data[at..at + TICK].fill(0.);
            let r = analyze(&data, true, 0);
            assert_eq!(r.longest_gap_ms, 20);
            assert_eq!(r.problem, (i == 2).then_some(Problem::Interrupted));
        }
    }

    #[test]
    fn recognizes_brief_silence_across_windows_without_counting_zero_crossings() {
        let mut data = mono();
        let center = (START + 10) * TICK;
        data[center - 60..center + 60].fill(0.);
        assert_eq!(analyze(&data, false, 0).longest_gap_ms, 0);
        for i in 0..3 {
            let at = center + i * TICK * 4;
            data[at - 209..at + 209].fill(0.);
            let r = analyze(&data, false, 0);
            assert_eq!(r.longest_gap_ms, 9);
            assert_eq!(r.problem, (i == 2).then_some(Problem::Interrupted));
        }
        data[center - 266..center + 266].fill(0.);
        assert_eq!(analyze(&data, false, 0).longest_gap_ms, 11);
    }

    #[test]
    fn detects_compacted_packets_and_missing_end_marker() {
        let mut data = mono();
        let at = (START + 2 * SPAN + 13) * TICK;
        data.drain(at..at + 5 * TICK);
        let r = analyze(&data, true, 0);
        assert_eq!(r.problem, Some(Problem::Interrupted));
        assert_eq!(r.timing_shift_ms, Some(-100));
        let mut data = mono();
        data.splice(at..at, [0.0; 3 * TICK]);
        let r = analyze(&data, true, 0);
        assert_eq!(r.problem, Some(Problem::Interrupted));
        assert_eq!(r.timing_shift_ms, Some(60));
        let data = mono();
        assert_eq!(
            analyze(&data[..TAIL * TICK], true, 0).problem,
            Some(Problem::Incomplete)
        );
    }
}
