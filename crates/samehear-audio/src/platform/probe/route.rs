//! A cold WASAPI activation can block for seconds. Keep it off the control
//! thread so Stop still works, and never transfer COM objects across threads.
use crate::{
    platform::native::{Apartment, Render},
    quality::{analyze_for, Report, Transport},
};
use anyhow::{bail, ensure, Result};
use std::{
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};

const OPEN_LIMIT: Duration = Duration::from_secs(45);
const RUN_LIMIT: Duration = Duration::from_secs(8);
fn run_limit(extended: bool) -> Duration {
    if extended {
        Duration::from_secs(36)
    } else {
        RUN_LIMIT
    }
}
const OPEN_TIMEOUT: &str = "连接虚拟声卡超时，请检查设备后重新检测";
const RUN_TIMEOUT: &str = "等待虚拟声卡回读超时";
// Bound outstanding activations if a driver is stuck after cancellation.
static DEVICE: Mutex<()> = Mutex::new(());

enum Progress {
    Connected(Instant),
    Finished(Result<Report>),
}

pub(in crate::platform) struct RouteProbe {
    // Only this handle owns the request. A blocked worker cannot retain or
    // revive it after Stop, even if another test starts on the same cable.
    _request: Arc<()>,
    rx: Receiver<Progress>,
    requested: Instant,
    connected: Option<Instant>,
    extended: bool,
}

impl RouteProbe {
    pub(in crate::platform) fn start(id: &str, extended: bool) -> Result<Self> {
        ensure!(!id.is_empty(), "请先选择虚拟声卡");
        let id = id.to_owned();
        let (mut probe, token, tx) = Self::channel();
        probe.extended = extended;
        let requested = probe.requested;
        thread::Builder::new()
            .name("samehear-cable-check".into())
            .spawn(move || {
                let result = measure(&id, requested, token, &tx, extended);
                let _ = tx.send(Progress::Finished(result));
            })?;
        Ok(probe)
    }

    fn channel() -> (Self, Weak<()>, mpsc::Sender<Progress>) {
        let (tx, rx) = mpsc::channel();
        let request = Arc::new(());
        let token = Arc::downgrade(&request);
        let probe = Self {
            _request: request,
            rx,
            requested: Instant::now(),
            connected: None,
            extended: false,
        };
        (probe, token, tx)
    }

    pub(in crate::platform) fn connecting(&self) -> bool {
        self.connected.is_none()
    }

    pub(in crate::platform) fn remaining(&self) -> u8 {
        if !self.extended {
            return 0;
        }
        let seconds = self.connected.map_or(0, |at| at.elapsed().as_secs());
        31u64.saturating_sub(seconds).max(1) as u8
    }

    pub(in crate::platform) fn poll(&mut self) -> Result<Option<Report>> {
        loop {
            match self.rx.try_recv() {
                Ok(Progress::Connected(at)) => {
                    ensure!(at.duration_since(self.requested) < OPEN_LIMIT, OPEN_TIMEOUT);
                    self.connected = Some(at);
                }
                Ok(Progress::Finished(result)) => return result.map(Some),
                Err(TryRecvError::Disconnected) => bail!("虚拟声卡检测线程已退出"),
                Err(TryRecvError::Empty) => break,
            }
        }
        if let Some(at) = self.connected {
            ensure!(at.elapsed() < run_limit(self.extended), RUN_TIMEOUT);
        } else {
            ensure!(self.requested.elapsed() < OPEN_LIMIT, OPEN_TIMEOUT);
        }
        Ok(None)
    }
}

fn measure(
    id: &str,
    requested: Instant,
    token: Weak<()>,
    tx: &mpsc::Sender<Progress>,
    extended: bool,
) -> Result<Report> {
    let _exclusive = DEVICE
        .try_lock()
        .map_err(|_| anyhow::anyhow!("上次检测正在释放设备，请稍后重试"))?;
    let _com = Apartment::new()?;
    let mut transfer = Transport::new(extended);
    let valid = || token.strong_count() != 0 && requested.elapsed() < OPEN_LIMIT;
    ensure!(valid(), OPEN_TIMEOUT);
    let (mut output, mut capture, usage) = Render::diagnostic_pair(id, valid)?;
    ensure!(valid(), OPEN_TIMEOUT);
    let started = Instant::now();
    tx.send(Progress::Connected(started))
        .map_err(|_| anyhow::anyhow!("检测已停止"))?;
    let mut finished = None;
    let mut checked = started;
    let mut previous = started;
    loop {
        let live = || {
            token.strong_count() != 0
                && started.elapsed() < run_limit(extended)
                && previous.elapsed() < Duration::from_secs(3)
        };
        ensure!(live(), RUN_TIMEOUT);
        if checked.elapsed() >= Duration::from_millis(120) {
            usage.check(true)?;
            checked = Instant::now();
        }
        capture.read(|frame| transfer.ingest(frame[0]))?;
        output.fill(|out| {
            if live() {
                transfer.fill(out);
            } else {
                out.fill([0.; 2]);
            }
        })?;
        ensure!(live(), RUN_TIMEOUT);
        previous = Instant::now();
        if transfer.done() {
            let elapsed = finished.get_or_insert_with(Instant::now).elapsed();
            if elapsed >= Duration::from_millis(900) || transfer.full() {
                usage.check(true)?;
                let gaps = capture.gaps + output.gaps;
                drop((capture, output));
                return Ok(analyze_for(&transfer.received, false, gaps, extended));
            }
        }
        output.event.wait(8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_check_has_an_independent_deadline_and_cancellation() {
        let (mut check, token, _tx) = RouteProbe::channel();
        check.extended = true;
        assert_eq!(check.remaining(), 31);
        check.connected = Some(Instant::now() - Duration::from_secs(20));
        assert!(check.poll().unwrap().is_none());
        assert_eq!(check.remaining(), 11);
        check.connected = Some(Instant::now() - run_limit(true));
        assert_eq!(check.poll().unwrap_err().to_string(), RUN_TIMEOUT);
        drop(check);
        assert_eq!(token.strong_count(), 0);
    }

    #[test]
    fn slow_connection_does_not_consume_the_readback_budget() {
        let (mut probe, _, tx) = RouteProbe::channel();
        probe.requested -= Duration::from_secs(33);
        assert!(probe.poll().unwrap().is_none() && probe.connecting());
        tx.send(Progress::Connected(Instant::now())).unwrap();
        assert!(probe.poll().unwrap().is_none() && !probe.connecting());
        probe.connected = Some(Instant::now() - RUN_LIMIT);
        assert_eq!(probe.poll().unwrap_err().to_string(), RUN_TIMEOUT);
    }

    #[test]
    fn stop_during_activation_revokes_the_request_and_discards_late_results() {
        let (probe, old, tx) = RouteProbe::channel();
        drop(probe);
        let (mut next, current, _tx) = RouteProbe::channel();
        assert_eq!(old.strong_count(), 0);
        assert_eq!(current.strong_count(), 1);
        assert!(tx.send(Progress::Connected(Instant::now())).is_err());
        assert!(next.poll().unwrap().is_none() && next.connecting());
    }

    #[test]
    fn missing_or_late_activation_times_out_without_starting_a_transfer() {
        let (mut probe, _, tx) = RouteProbe::channel();
        probe.requested -= OPEN_LIMIT;
        assert_eq!(probe.poll().unwrap_err().to_string(), OPEN_TIMEOUT);
        tx.send(Progress::Connected(Instant::now())).unwrap();
        assert_eq!(probe.poll().unwrap_err().to_string(), OPEN_TIMEOUT);
    }

    // Manual opt-in only. Uses a validated virtual pair and synthetic signals.
    // Never start a physical capture client or send a sample to the speakers.
    #[test]
    #[ignore = "requires one idle VB-CABLE on an interactive Windows desktop"]
    fn windows_cable_stop_and_busy() -> Result<()> {
        use crate::{inventory, Action, Controller};
        let _com = Apartment::new()?;
        let mut pairs = inventory()?.cables;
        ensure!(pairs.len() == 1, "需要唯一的虚拟线");
        let pair = pairs.remove(0);
        let engine = Controller::new()?;
        let dispatch = |action| engine.dispatch(action).map_err(anyhow::Error::msg);
        let begin = || {
            dispatch(Action::Diagnose {
                cable: Some(pair.id.clone()),
            })
        };
        let wait_until = |ready: &dyn Fn() -> bool| -> Result<()> {
            let until = Instant::now() + OPEN_LIMIT + RUN_LIMIT;
            while !ready() {
                ensure!(Instant::now() < until, "等待检测状态超时");
                thread::sleep(Duration::from_millis(10));
            }
            Ok(())
        };
        for connected in [false, true] {
            let started = Instant::now();
            let state = begin()?;
            let request = started.elapsed();
            ensure!(state.checking && state.connecting && state.mic.is_none());
            if connected {
                wait_until(&|| !engine.status().connecting)?;
                ensure!(engine.status().checking, "{:?}", engine.status().error);
            } else {
                thread::sleep(Duration::from_millis(30));
            }
            let was_connecting = engine.status().connecting;
            let stopped = Instant::now();
            let state = dispatch(Action::Stop)?;
            let cancel = stopped.elapsed();
            println!("connecting={was_connecting} request={request:?} stop={cancel:?}");
            ensure!(request < Duration::from_millis(500) && cancel < Duration::from_millis(500));
            ensure!(!state.active() && state.report.is_none() && state.cable.is_none());
            wait_until(&|| DEVICE.try_lock().is_ok())?;
            ensure!(!engine.status().active() && engine.status().report.is_none());
        }
        // Hold a silent connection. A second test must refuse to send audio.
        let (render, capture, usage) = Render::diagnostic_pair(&pair.id, || true)?;
        ensure!(usage.check(false).is_err());
        begin()?;
        wait_until(&|| !engine.status().checking)?;
        let rejected = engine.status();
        ensure!(
            rejected
                .error
                .as_deref()
                .is_some_and(|s| s.contains("虚拟线正在使用")),
            "{:?}",
            rejected.error
        );
        ensure!(rejected.report.is_none() && rejected.mic.is_none());
        drop((render, capture));
        wait_until(&|| usage.check(false).is_ok())?;
        begin()?;
        wait_until(&|| !engine.status().checking)?;
        let done = engine.status();
        ensure!(!done.active() && done.mic.is_none(), "{:?}", done.error);
        ensure!(
            done.report
                .is_some_and(|r| !r.simulated && r.problem.is_none()),
            "{:?}",
            done.error
        );
        usage.check(false)?;
        Ok(())
    }
}
