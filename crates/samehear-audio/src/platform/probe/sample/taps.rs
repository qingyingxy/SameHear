//! Observe a continuous signal at three points on an idle, validated cable.
//! No samples are logged, played on speakers, or used to drive another output.
use super::{inventory, Apartment, Render, BLOCK, SECOND};
use crate::platform::native::Capture;
use anyhow::{ensure, Result};
use std::time::{Duration, Instant};

const SECONDS: usize = 30;
const TOTAL: usize = SECOND * SECONDS;
const SHORT: usize = BLOCK / 2;

// Continuous 1 kHz with a louder 20 ms timing mark once a second. The
// half-sample shift keeps every generated sample clear of zero crossings.
fn tone(i: usize) -> f32 {
    let amplitude = if i % SECOND < 2 * BLOCK { 0.10 } else { 0.025 };
    let phase = (i % 48) as f32 + 0.5;
    amplitude * (phase * std::f32::consts::TAU / 48.).sin()
}

#[derive(Default)]
struct Tap {
    frames: usize,
    start: Option<usize>,
    last: usize,
    markers: [usize; SECONDS],
    marks: usize,
    quiet: usize,
    gaps: usize,
    longest: usize,
    at: usize,
}

impl Tap {
    fn observe(&mut self, sample: f32) {
        let index = self.frames;
        self.frames += 1;
        if sample.abs() < 1e-6 {
            self.quiet += 1;
            return;
        }
        let start = *self.start.get_or_insert(index);
        // Only close an internal run on a later non-silent sample. Startup
        // padding and the flush after the signal are deliberately excluded.
        if index > start && self.quiet != 0 {
            self.gaps += usize::from(self.quiet >= SHORT);
            if self.quiet > self.longest {
                self.longest = self.quiet;
                self.at = index - self.quiet - start;
            }
        }
        self.quiet = 0;
        self.last = index;
        if sample.abs() > 0.05
            && self.marks < SECONDS
            && (self.marks == 0 || index - self.markers[self.marks - 1] > SECOND / 2)
        {
            self.markers[self.marks] = index;
            self.marks += 1;
        }
    }

    fn report(&self, name: &str) -> bool {
        let length = self.start.map_or(0, |s| self.last - s + 1);
        let mut worst: i64 = 0;
        let mut when = 0;
        for (i, pair) in self.markers[..self.marks].windows(2).enumerate() {
            let diff = (pair[1] - pair[0]) as i64 - SECOND as i64;
            if diff.abs() > worst.abs() {
                (worst, when) = (diff, i + 1);
            }
        }
        println!("{name}: length={length} start={:?} gaps={} longest={} at={:.4}s markers={} max_shift={worst} at_second={when}",
            self.start, self.gaps, self.longest, self.at as f64 / SECOND as f64, self.marks);
        self.gaps == 0
            && self.marks == SECONDS
            && length.abs_diff(TOTAL) < SHORT
            && worst.unsigned_abs() < SHORT as u64
    }
}

#[test]
fn tone_detects_padding_insertion_and_deletion_separately() {
    let mut good = Tap::default();
    let mut inserted = Tap::default();
    let mut deleted = Tap::default();
    for i in 0..TOTAL {
        if i == SECOND * 2 + 100 {
            for _ in 0..BLOCK {
                inserted.observe(0.);
            }
        }
        let x = tone(i);
        good.observe(x);
        inserted.observe(x);
        if !(SECOND * 2 + 100..SECOND * 2 + 100 + BLOCK).contains(&i) {
            deleted.observe(x);
        }
    }
    assert!(good.report("direct"));
    assert_eq!(inserted.gaps, 1);
    assert_eq!(deleted.gaps, 0);
    assert!(!inserted.report("inserted"));
    assert!(!deleted.report("deleted"));
}

#[test]
#[ignore = "synthetic test on a single free virtual pair, no physical endpoints"]
fn windows_cable_taps() -> Result<()> {
    let _com = Apartment::new()?;
    let mut pairs = inventory()?.cables;
    ensure!(pairs.len() == 1, "需要唯一的虚拟线");
    let id = pairs.remove(0).id;
    let opening = Instant::now();
    let (mut output, mut mic, usage) =
        Render::diagnostic_pair(&id, || opening.elapsed() < Duration::from_secs(45))?;
    let (mut tap, mut stereo) = Capture::cable_taps(&id, &usage)?;
    let mut left = Tap::default();
    let mut right = Tap::default();
    let (mut sent, mut playback, mut returned) = (Tap::default(), Tap::default(), Tap::default());
    let start = Instant::now();
    let mut checked = start;
    let mut previous = start;
    let mut longest = Duration::ZERO;
    let mut max_frames = 0;
    while returned.frames.min(playback.frames) < TOTAL + SECOND {
        ensure!(start.elapsed() < Duration::from_secs(SECONDS as u64 + 5));
        ensure!(previous.elapsed() < Duration::from_secs(3));
        if checked.elapsed() >= Duration::from_millis(120) {
            usage.check(true)?;
            checked = Instant::now();
        }
        tap.read(|s| playback.observe(s[0]))?;
        mic.read(|s| returned.observe(s[0]))?;
        stereo.read(|s| {
            left.observe(s[0]);
            right.observe(s[1]);
        })?;
        output.fill(|frames| {
            max_frames = max_frames.max(frames.len());
            for frame in frames {
                let x = if sent.frames < TOTAL && previous.elapsed() < Duration::from_secs(3) {
                    tone(sent.frames)
                } else {
                    0.
                };
                sent.observe(x);
                *frame = [x; 2];
            }
        })?;
        longest = longest.max(previous.elapsed());
        previous = Instant::now();
        output.event.wait(10);
    }
    usage.check(true)?;
    let gaps = [output.gaps, tap.gaps, mic.gaps, stereo.gaps];
    drop((output, tap, mic, stereo));
    println!("device_gaps={gaps:?} longest_poll={longest:?} max_frames={max_frames}");
    let pass = sent.report("sent")
        & playback.report("render_loopback")
        & returned.report("mono")
        & left.report("left")
        & right.report("right");
    ensure!(pass && gaps == [0; 4], "虚拟线连续性或标记间隔异常");
    Ok(())
}
