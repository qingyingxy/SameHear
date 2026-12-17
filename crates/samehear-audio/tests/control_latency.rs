//! Command round-trip only. No devices, media files or audio playback.
#![cfg(windows)]

use samehear_audio::{Action, Controller};
use std::{
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "manual timing comparison on the same idle machine"]
fn command_round_trip() {
    let engine = Controller::new().unwrap();
    assert!(engine.dispatch(Action::Test).unwrap().test);
    let mut timings = Vec::with_capacity(200);
    for n in 0..210 {
        thread::sleep(Duration::from_millis(1 + (n % 4)));
        let start = Instant::now();
        let snapshot = engine
            .dispatch(Action::Gains {
                app: (n % 101) as u8,
                mic: 100,
                test: true,
            })
            .unwrap();
        let us = start.elapsed().as_micros();
        assert!(snapshot.test && snapshot.mic.is_none() && snapshot.cable.is_none());
        if n >= 10 {
            timings.push(us);
        }
    }
    assert!(!engine.dispatch(Action::Stop).unwrap().test);
    timings.sort_unstable();
    println!(
        "native command response (us), N=200, p50={} p95={} max={}",
        timings[99], timings[189], timings[199]
    );
}
