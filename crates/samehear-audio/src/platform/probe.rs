//! Command-line diagnostics for the SameHear audio engine.
mod route;
#[cfg(test)]
mod sample;
pub(super) use route::RouteProbe;

use super::{
    catalog::Process,
    inventory,
    native::{Apartment, Pending, Render},
    Controller,
};
use crate::{Action, RATE};
use anyhow::{ensure, Context, Result};
use std::{
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub fn synthetic_child(second: bool) -> Result<()> {
    let _com = Apartment::new()?;
    let mut output = Render::probe_output()?;
    let start = Instant::now();
    let mut index = 0u32;
    let freq = if second { 1500.0 } else { 1000.0 };
    while start.elapsed() < Duration::from_secs(35) {
        output.event.wait(10);
        output.fill(|frames| {
            for frame in frames {
                let angle = std::f64::consts::TAU * freq * index as f64 / RATE as f64;
                *frame = [(angle.sin() * 1.0e-9) as f32; 2];
                index = (index + 1) % RATE;
            }
        })?;
    }
    Ok(())
}

struct TestChild(Child);
impl TestChild {
    fn new(arg: &str) -> Result<Self> {
        Ok(Self(
            Command::new(std::env::current_exe()?)
                .arg(arg)
                .stdin(Stdio::null())
                .spawn()?,
        ))
    }
}
impl Drop for TestChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn measure(p: &Process, expected: usize) -> Result<()> {
    let begin = Instant::now();
    let pending = Pending::new(p)?;
    let mut stream = loop {
        if let Some(stream) = pending.poll(|| p.alive())? {
            break stream;
        }
        thread::sleep(Duration::from_millis(4));
    };
    let mut first = None;
    let mut block = [0.0; 480];
    let mut pos = 0;
    let mut blocks = 0;
    let mut amplitudes = [0.0; 2];
    while blocks < 100 && begin.elapsed() < Duration::from_secs(9) {
        stream.event.wait(20);
        stream.read(|sample| {
            if first.is_none() && sample[0].abs() > 1e-13 {
                first = Some(begin.elapsed());
            }
            if first.is_none() {
                return;
            }
            block[pos] = sample[0] as f64;
            pos += 1;
            if pos == block.len() {
                pos = 0;
                for (k, freq) in [1000., 1500.].iter().enumerate() {
                    let (mut x, mut y) = (0.0, 0.0);
                    for (i, value) in block.iter().enumerate() {
                        let (s, c) =
                            (std::f64::consts::TAU * freq * i as f64 / RATE as f64).sin_cos();
                        x += value * c;
                        y += value * s;
                    }
                    amplitudes[k] += x.hypot(y) * 2.0 / block.len() as f64;
                }
                blocks += 1;
            }
        })?;
    }
    let first =
        first.context("No synthetic signal detected. Check playback endpoint or session mute.")?;
    let db = 20.0
        * (amplitudes[expected] / amplitudes[1 - expected].max(1e-20))
            .max(1e-20)
            .log10();
    let separation = if amplitudes[1 - expected] <= 1e-20 {
        "other frequency below numerical floor".into()
    } else {
        format!("target vs other={db:.1} dB")
    };
    println!(
        "selected={}Hz, blocks={}, first={}ms, {}, gaps={}",
        [1000, 1500][expected],
        blocks,
        first.as_millis(),
        separation,
        stream.gaps
    );
    ensure!(
        blocks >= 90 && db > 30.0 && amplitudes[expected] > blocks as f64 * 1e-10,
        "Process isolation check failed"
    );
    Ok(())
}

/// Targets only the two synthesized children, never external applications.
pub fn loopback() -> Result<()> {
    let _com = Apartment::new()?;
    let child_a = TestChild::new("--child-a")?;
    let child_b = TestChild::new("--child-b")?;
    let a = Process::open(child_a.0.id())?;
    let b = Process::open(child_b.0.id())?;
    let start = Instant::now();
    loop {
        let info = inventory()?;
        if [&a, &b]
            .iter()
            .all(|test| info.apps.iter().any(|app| app.id == test.id && app.active))
        {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(6),
            "Test audio sessions not found"
        );
        thread::sleep(Duration::from_millis(100));
    }
    let controller = Controller::new()?;
    let play = || {
        controller
            .dispatch(Action::Share {
                id: a.id.clone(),
                cable: None,
            })
            .map_err(anyhow::Error::msg)
    };
    // Exercise the very first cold activation. A slow driver must not hold
    // the controller while connecting, cancelling or handling gain events.
    let start = Instant::now();
    let live = play()?;
    let request = start.elapsed();
    ensure!(
        live.connecting && live.mic.is_none() && live.cable.is_none(),
        "Unexpected route"
    );
    thread::sleep(Duration::from_millis(35));
    let start = Instant::now();
    let stopped = controller
        .dispatch(Action::Unshare)
        .map_err(anyhow::Error::msg)?;
    let cancel = start.elapsed();
    ensure!(
        !stopped.active() && stopped.levels.mix == 0.,
        "Cold start cancellation failed"
    );
    ensure!(
        request < Duration::from_millis(500) && cancel < Duration::from_millis(500),
        "Audio command blocked while activating an application"
    );
    println!(
        "cold request={}ms, cancel={}ms",
        request.as_millis(),
        cancel.as_millis()
    );
    play()?;
    let deadline = Instant::now() + Duration::from_secs(11);
    loop {
        let s = controller.status();
        if s.levels.app > 1e-12 && s.levels.mix > 1e-12 {
            break;
        }
        ensure!(
            Instant::now() < deadline && s.error.is_none(),
            "Live mix failed: {:?}",
            s.error
        );
        thread::sleep(Duration::from_millis(25));
    }
    let s = controller
        .dispatch(Action::Unshare)
        .map_err(anyhow::Error::msg)?;
    ensure!(!s.active() && s.levels.app == 0., "Share did not stop");
    measure(&a, 0)?;
    measure(&b, 1)?;
    ensure!(
        !controller.status().active() && controller.status().levels.mix == 0.,
        "Cancelled worker resumed capture"
    );
    let pair = || {
        controller
            .dispatch(Action::ShareGroup {
                ids: vec![a.id.clone(), b.id.clone()],
                cable: None,
            })
            .map_err(anyhow::Error::msg)
    };
    pair()?;
    let deadline = Instant::now() + Duration::from_secs(7);
    loop {
        let state = controller.status();
        // Each generator peaks at 1e-9 with a fader of 0.4. A single
        // generator cannot reach this threshold.
        if state.members.len() == 2 && state.levels.mix > 5.5e-10 {
            break;
        }
        ensure!(
            state.error.is_none() && Instant::now() < deadline,
            "Group capture failed: {:?}",
            state.error
        );
        thread::sleep(Duration::from_millis(25));
    }
    drop(child_a);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let s = controller.status();
        if s.members.len() == 1 && s.members[0].id == b.id && s.levels.app > 1e-12 {
            break;
        }
        ensure!(
            s.error.is_none() && Instant::now() < deadline,
            "Surviving source lost: {:?}",
            s.error
        );
        thread::sleep(Duration::from_millis(25));
    }
    let s = controller
        .dispatch(Action::Unshare)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        !s.active() && s.members.is_empty() && s.levels.mix == 0.,
        "Group stop failed"
    );
    ensure!(pair().is_err(), "Stale group source was silently replaced");
    controller
        .dispatch(Action::Share {
            id: b.id.clone(),
            cable: None,
        })
        .map_err(anyhow::Error::msg)?;
    drop(child_b);
    let deadline = Instant::now() + Duration::from_secs(2);
    while controller.status().app.is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
    let s = controller.status();
    ensure!(
        !s.active() && s.error.is_some() && s.levels.mix == 0.,
        "Source loss did not stop capture"
    );
    println!(
        "PASS discovery, isolated capture, group mix, single survivor, stale ID rejection, restart and process loss"
    );
    Ok(())
}
