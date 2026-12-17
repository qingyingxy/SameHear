//! Measure the arrival times of silent packets from our own isolated child.
//! After releasing loopback, replay the timing with a known synthetic song.
//! No captured audio data is retained or forwarded to the virtual cable.
use super::{fixture, inventory, rms, similarity, Apartment, Mixer, Render, BLOCK, HZ, SECOND};
use crate::platform::{
    application::AppCapture, catalog::Process, native::Capture, probe::TestChild,
};
use anyhow::{ensure, Result};
use std::{
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const SECONDS: usize = 30;
const FRAMES: usize = SECONDS * SECOND;
const CHILD: &str = "SAMEHEAR_SILENT_TIMING_CHILD";

fn arrival_times() -> Result<Vec<(Duration, usize)>> {
    let child = TestChild(
        Command::new(std::env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "platform::probe::sample::player::windows_player_continuity",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::null())
            .spawn()?,
    );
    let mut input = AppCapture::new(Process::open(child.0.id())?)?;
    let mut times = Vec::with_capacity(SECONDS * HZ + 16);
    let open = Instant::now();
    let mut first = None;
    let mut received = 0;
    while received < FRAMES + super::PLAYER_PREROLL {
        ensure!(
            open.elapsed() < Duration::from_secs(50),
            "process clock timed out"
        );
        let mut count = 0;
        input.read(|_| count += 1)?;
        if count > 0 {
            let now = Instant::now();
            let since = *first.get_or_insert(now);
            times.push((now.duration_since(since), count));
            received += count;
        } else {
            ensure!(
                first.is_some() || open.elapsed() < Duration::from_secs(12),
                "no silent process packets"
            );
        }
        thread::sleep(Duration::from_millis(1));
    }
    let max_ms = times
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).as_secs_f64() * 1000.)
        .fold(0., f64::max);
    println!(
        "batches={} elapsed={:.3}s longest_interval={max_ms:.2}ms process_gaps={} dropped={}",
        times.len(),
        times.last().unwrap().0.as_secs_f64(),
        input.gaps,
        input.dropped
    );
    ensure!(input.dropped == 0 && input.gaps == 0);
    Ok(times)
}

#[derive(Default)]
struct Envelope {
    power: f64,
    count: usize,
    blocks: Vec<f64>,
    zeros: usize,
    longest: usize,
    silent_runs: Vec<usize>,
}

impl Envelope {
    fn push(&mut self, x: f32) {
        self.zeros = if x.abs() < 1e-6 { self.zeros + 1 } else { 0 };
        self.longest = self.longest.max(self.zeros);
        self.power += (x as f64).powi(2);
        self.count += 1;
        if self.count == BLOCK {
            self.blocks.push((self.power / BLOCK as f64).sqrt());
            self.silent_runs.push(self.longest);
            self.longest = 0;
            (self.power, self.count) = (0., 0);
        }
    }

    fn check(&self, name: &str, reference: &Self) -> Result<()> {
        let (start, score) = self
            .blocks
            .windows(reference.blocks.len())
            .enumerate()
            .map(|(i, w)| (i, similarity(&reference.blocks, w)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .ok_or_else(|| anyhow::anyhow!("incomplete {name}"))?;
        let actual = &self.blocks[start..start + reference.blocks.len()];
        let gain = rms(actual) / rms(&reference.blocks);
        let mut longest = 0;
        let mut run = 0;
        let mut missing = 0;
        for &power in &actual[10..actual.len() - 10] {
            if power < 0.0001 * gain {
                run += 1;
                longest = longest.max(run);
                missing += 1;
            } else {
                run = 0;
            }
        }
        let (offset, &near_zero) = self.silent_runs[start + 10..start + actual.len() - 10]
            .iter()
            .enumerate()
            .max_by_key(|(_, n)| *n)
            .unwrap();
        let over_limit = self.silent_runs[start + 10..start + actual.len() - 10]
            .iter()
            .filter(|&&n| n >= BLOCK / 2)
            .count();
        println!("{name} similarity={score:.5} gain={gain:.5} quiet_blocks={missing} longest_ms={} longest_near_zero_frames={near_zero} at_block={} flagged_blocks={over_limit}", longest * 10, offset + 10);
        ensure!(
            (0.9..1.1).contains(&gain) && score > 0.95 && missing == 0 && near_zero < BLOCK / 2,
            "{name} interrupted"
        );
        Ok(())
    }
}

#[test]
fn short_gaps_are_detected_even_when_they_straddle_meter_blocks() -> Result<()> {
    let mut reference = Envelope::default();
    let mut received = Envelope::default();
    for i in 0..100 * BLOCK {
        reference.push(0.1);
        let missing = i.abs_diff(50 * BLOCK) < BLOCK / 3;
        received.push(if missing { 0. } else { 0.1 });
    }
    reference.check("normal", &reference)?;
    ensure!(received.blocks.iter().all(|&x| x > 0.05));
    ensure!(received.check("short gap", &reference).is_err());
    Ok(())
}

#[test]
#[ignore = "silent process timing followed by synthetic song on one idle VB-CABLE"]
fn windows_player_continuity() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        thread::sleep(Duration::from_secs(55));
        return Ok(());
    }
    run_player(false, false)
}

#[test]
#[ignore = "synthetic song through live gain control into one idle VB-CABLE"]
fn windows_player_balanced() -> Result<()> {
    run_player(true, false)
}

#[test]
#[ignore = "synthetic song through the call profile into one idle VB-CABLE"]
fn windows_player_call_music() -> Result<()> {
    run_player(false, true)
}

#[test]
#[ignore = "synthetic song through both music controls into one idle VB-CABLE"]
fn windows_player_call_music_balanced() -> Result<()> {
    run_player(true, true)
}

fn run_player(balance: bool, call_music: bool) -> Result<()> {
    let wav = fixture("SameHear-call-60s.wav", 60)?;
    let song = &wav[10 * SECOND..40 * SECOND];
    // Produce a matching, regularly clocked reference through a separate
    // mixer. For unprocessed playback continue to compare to the source.
    let mut reference = Envelope::default();
    let mut dry = Envelope::default();
    let mut normal = Mixer::default();
    normal.start_player();
    normal.enhance_music(balance);
    normal.optimize_for_calls(call_music);
    let mut block = [[0.; 2]; BLOCK];
    let warmup = super::PLAYER_PREROLL / BLOCK - 1;
    for n in 0..FRAMES / BLOCK + warmup {
        for i in n * BLOCK..(n + 1) * BLOCK {
            let x = song.get(i).copied().unwrap_or(0.);
            normal.push_app([x; 2]);
            if i < FRAMES {
                dry.push(x * 0.4);
            }
        }
        ensure!(!normal.render(&mut block).limited);
        if n >= warmup {
            for [x, _] in block {
                reference.push(x);
            }
        }
    }
    ensure!(balance || call_music || reference.blocks == dry.blocks);
    println!(
        "balance={balance} call_music={call_music} level_change={:.3} dB",
        20. * (rms(&reference.blocks) / rms(&dry.blocks)).log10()
    );
    let mut arrivals = arrival_times()?;
    // Hold back two packets once, then deliver them alongside the next
    // batch. Both mixers see exactly the same timing and input samples.
    let release = Duration::from_millis(15_020);
    for (at, _) in &mut arrivals {
        if (Duration::from_secs(15)..release).contains(at) {
            *at = release;
        }
    }
    let mut batches = arrivals.into_iter().peekable();
    // Allow the process capture worker to observe the dropped owner.
    thread::sleep(Duration::from_millis(250));
    let _com = Apartment::new()?;
    let mut pairs = inventory()?.cables;
    ensure!(pairs.len() == 1, "需要唯一的虚拟线");
    let mut baseline = Mixer::default();
    let mut comparison = Envelope::default();
    let mut scratch = [[0.; 2]; BLOCK];
    let mut mixer = Mixer::default();
    mixer.start_player();
    mixer.enhance_music(balance);
    mixer.optimize_for_calls(call_music);
    let mut mixed = Envelope::default();
    let mut playback = Envelope::default();
    let mut returned = Envelope::default();
    let mut sent = 0;
    let open = Instant::now();
    let id = pairs.remove(0).id;
    let (mut output, mut capture, usage) =
        Render::diagnostic_pair(&id, || open.elapsed() < Duration::from_secs(45))?;
    let (mut tap, mut stereo) = Capture::cable_taps(&id, &usage)?;
    let mut left = Envelope::default();
    let mut right = Envelope::default();
    println!("audio_scheduled={}", output.scheduled());
    let start = Instant::now();
    let mut checked = start;
    let mut previous = start;
    let mut longest_poll = Duration::ZERO;
    let mut max_request = 0;
    while returned.blocks.len().min(playback.blocks.len()) < (SECONDS + 1) * HZ {
        ensure!(start.elapsed() < Duration::from_secs(35));
        ensure!(previous.elapsed() < Duration::from_secs(3));
        if checked.elapsed() >= Duration::from_millis(120) {
            usage.check(true)?;
            checked = Instant::now();
        }
        tap.read(|s| playback.push(s[0]))?;
        capture.read(|s| returned.push(s[0]))?;
        stereo.read(|s| {
            left.push(s[0]);
            right.push(s[1]);
        })?;
        let elapsed = start.elapsed();
        while batches.peek().is_some_and(|(at, _)| *at <= elapsed) {
            let (_, count) = batches.next().unwrap();
            for i in sent..sent + count {
                let frame = [song.get(i).copied().unwrap_or(0.); 2];
                mixer.push_app(frame);
                baseline.push_app(frame);
            }
            sent += count;
        }
        output.fill(|frames| {
            max_request = max_request.max(frames.len());
            if previous.elapsed() < Duration::from_secs(3) {
                for block in frames.chunks_mut(BLOCK) {
                    let old = &mut scratch[..block.len()];
                    baseline.render(old);
                    for frame in old {
                        comparison.push(frame[0]);
                    }
                    mixer.render(block);
                    for frame in block {
                        mixed.push(frame[0]);
                    }
                }
            } else {
                frames.fill([0.; 2]);
            }
        })?;
        longest_poll = longest_poll.max(previous.elapsed());
        previous = Instant::now();
        output.event.wait(10);
    }
    usage.check(true)?;
    let gaps = [output.gaps, tap.gaps, capture.gaps, stereo.gaps];
    drop((output, capture, tap, stereo));
    println!(
        "device_gaps={gaps:?} dropped={} app_underruns={} longest_poll={longest_poll:?} max_request={max_request}",
        mixer.dropped(), mixer.app_underruns()
    );
    // The in-memory baseline deliberately keeps the old two-packet queue.
    if let Err(error) = comparison.check("baseline", &dry) {
        println!("Comparison only: {error}");
    }
    let before = mixed.check("mix", &reference);
    let render = playback.check("render_loopback", &reference);
    let after = returned.check("mono", &reference);
    let l = left.check("left", &reference);
    let r = right.check("right", &reference);
    before?;
    render?;
    after?;
    l?;
    r?;
    ensure!(sent >= FRAMES && mixer.dropped() == 0 && mixer.app_underruns() == 0 && gaps == [0; 4]);
    Ok(())
}
