use anyhow::{bail, ensure, Result};
use samehear_audio::{inventory, probe, quality, Action, Controller};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

fn run_check(action: Action) -> Result<()> {
    let controller = Controller::new()?;
    let extended = matches!(action, Action::CheckContinuity { .. });
    let mut state = controller.dispatch(action).map_err(anyhow::Error::msg)?;
    // A cold device has a separate connection budget before the signal begins.
    let deadline = Instant::now() + Duration::from_secs(if extended { 85 } else { 55 });
    while state.checking && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
        state = controller.status();
    }
    ensure!(!state.checking, "虚拟声卡检测超时");
    let report = state
        .report
        .ok_or_else(|| anyhow::anyhow!("{}", state.error.unwrap_or_else(|| "检测中断".into())))?;
    print_report(report)
}

fn print_report(report: quality::Report) -> Result<()> {
    println!("{}", serde_json::to_string(&report)?);
    ensure!(report.problem.is_none(), "Signal check failed");
    ensure!(
        !report.extended || report.longest_gap_ms == 0,
        "Brief interruption in the 30 s return"
    );
    Ok(())
}

fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--simulate") => run_check(Action::Diagnose { cable: None }),
        Some(mode @ ("--cable-test" | "--cable-continuity")) => {
            let mut pairs = inventory()?.cables;
            ensure!(pairs.len() == 1, "需要唯一可用的虚拟声卡，请在 SameHear 设置里检查");
            let cable = pairs.remove(0).id;
            run_check(if mode == "--cable-continuity" { Action::CheckContinuity { cable } }
                else { Action::Diagnose { cable: Some(cable) } })
        }
        Some("--reference-f32") => {
            let bytes: Vec<u8> = quality::reference().into_iter().flat_map(|frame| frame[0].to_le_bytes()).collect();
            std::io::stdout().lock().write_all(&bytes)?;
            Ok(())
        }
        Some("--analyze-f32") => {
            // Bounded input of simulated 48 kHz mono f32 samples from a pipe.
            let mut bytes = Vec::new();
            let max = 10 * 48000 * 4;
            std::io::stdin().lock().take(max + 1).read_to_end(&mut bytes)?;
            ensure!(!bytes.is_empty() && bytes.len() <= max as usize && bytes.len().is_multiple_of(4), "Expected up to 10 s mono f32le");
            let samples: Vec<f32> = bytes.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect();
            print_report(quality::analyze(&samples, true, 0))
        }
        Some("--loopback") => probe::loopback(),
        Some("--child-a") => probe::synthetic_child(false),
        Some("--child-b") => probe::synthetic_child(true),
        Some("--devices") => {
            let info = inventory()?;
            if let Some(message) = &info.warning {
                eprintln!("{message}");
            }
            println!(
                "{} app sessions, {} playback endpoints, {} microphones, {} virtual pairs",
                info.apps.len(),
                info.playback.len(),
                info.microphones.len(),
                info.cables.len()
            );
            for mic in info.microphones {
                println!("Mic: {}", mic.name)
            }
            for cable in info.cables {
                println!("VB-CABLE: {} -> {}", cable.name, cable.microphone)
            }
            Ok(())
        }
        None | Some("--self-test") => {
            let ctrl = Controller::new()?;
            ctrl.dispatch(Action::Test).map_err(anyhow::Error::msg)?;
            std::thread::sleep(std::time::Duration::from_millis(300));
            let s = ctrl.status();
            ensure!(
                s.test && s.levels.mix > 0. && s.mic.is_none() && s.cable.is_none(),
                "Local mix was not ready"
            );
            ctrl.dispatch(Action::Stop).map_err(anyhow::Error::msg)?;
            println!("PASS in-memory mix, no microphone, physical output or virtual cable opened.");
            Ok(())
        }
        _ => bail!("Usage: samehear-check [--devices | --self-test | --simulate | --loopback | --cable-test | --cable-continuity | --reference-f32 | --analyze-f32]"),
    }
}
