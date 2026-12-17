//! Explicit endpoint loopback. A separate MTA worker checks session metadata
//! on the selected endpoint. Only approved audio batches reach the mixer.
//! Process names cannot identify every call (notably calls inside browsers).
use super::{
    catalog::{self, Process},
    native::{Apartment, Capture, Opening},
};
use crate::{Frame, Mixer, BLOCK};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{implement, Interface, Ref},
    Win32::{Foundation::S_OK, Media::Audio::*, System::Com::CLSCTX_ALL},
};

const INTERVAL: Duration = Duration::from_millis(35);
const HOLD: Duration = Duration::from_millis(70);
const MAX_AGE: Duration = Duration::from_millis(200);
const LIMIT: usize = 24 * BLOCK;
const UNKNOWN: &str = "无法确认播放来源，请改用「多选应用」";

fn check_name(name: &str) -> Result<()> {
    let lower = name.to_ascii_lowercase();
    ensure!(!lower.is_empty(), UNKNOWN);
    ensure!(
        !catalog::communication(&lower) && lower != "samehear",
        "这个设备上有通话或混音软件在播放。请改用「多选应用」，或让对方的声音从另一台设备播放。"
    );
    Ok(())
}

fn check_sessions(manager: &IAudioSessionManager2) -> Result<()> {
    unsafe {
        let list = manager.GetSessionEnumerator()?;
        for index in 0..list.GetCount()? {
            let session: IAudioSessionControl2 = list.GetSession(index)?.cast()?;
            if session.GetState()? != AudioSessionStateActive {
                continue;
            }
            let system = session.IsSystemSoundsSession();
            system.ok()?;
            if system == S_OK {
                // Windows notifications are explicitly included in this mode.
                continue;
            }
            let mut pid = 0;
            // The high-level wrapper maps both success codes to a PID. A
            // multi-process session's first PID cannot identify all senders.
            let result = (session.vtable().GetProcessId)(session.as_raw(), &mut pid);
            ensure!(result == S_OK && pid != 0, UNKNOWN);
            if pid != std::process::id() {
                let process = Process::open(pid).context(UNKNOWN)?;
                check_name(&process.file)?;
            }
        }
    }
    Ok(())
}

/// Read metadata before the confirmation sheet allows broad capture. The live
/// guard repeats this check on the same endpoint throughout the session.
pub fn check_playback(id: &str) -> Result<()> {
    let _com = Apartment::new()?;
    let (endpoint, _) = catalog::playback_device(id)?;
    let manager: IAudioSessionManager2 = unsafe { endpoint.Activate(CLSCTX_ALL, None)? };
    check_sessions(&manager)
}

#[implement(IAudioSessionNotification)]
struct OnCreate(Arc<AtomicBool>);
impl IAudioSessionNotification_Impl for OnCreate_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> windows::core::Result<()> {
        // Never call COM, block or do process lookups on a callback thread.
        self.0.store(true, Ordering::Release);
        Ok(())
    }
}

fn monitor(id: &str, tx: &SyncSender<Result<Instant>>, stop: Receiver<()>) -> Result<()> {
    let _com = Apartment::new()?;
    let (endpoint, _) = catalog::playback_device(id)?;
    let manager: IAudioSessionManager2 = unsafe { endpoint.Activate(CLSCTX_ALL, None)? };
    let dirty = Arc::new(AtomicBool::new(false));
    let notify: IAudioSessionNotification = OnCreate(dirty.clone()).into();
    unsafe {
        manager.RegisterSessionNotification(&notify)?;
    }
    let outcome = (|| -> Result<()> {
        loop {
            let before = Instant::now();
            ensure!(
                unsafe { endpoint.GetState()? } == DEVICE_STATE_ACTIVE,
                "播放设备已断开"
            );
            dirty.store(false, Ordering::Release);
            check_sessions(&manager)?;
            // If a session appeared during the scan, wait for a fresh scan.
            if !dirty.load(Ordering::Acquire) && tx.try_send(Ok(before)).is_err() {
                break;
            }
            if !matches!(
                stop.recv_timeout(INTERVAL),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
        }
        Ok(())
    })();
    unsafe {
        let _ = manager.UnregisterSessionNotification(&notify);
    }
    outcome
}

/// Keep a short, bounded delay only on the broad playback source. Release
/// nothing until a scan begun after the read has completed successfully.
struct Gate {
    samples: VecDeque<Frame>,
    batches: VecDeque<(Instant, usize)>,
    last: Option<Instant>,
    started: Instant,
}

impl Gate {
    fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(LIMIT),
            batches: VecDeque::with_capacity(64),
            last: None,
            started: Instant::now(),
        }
    }

    fn poll(&mut self, rx: &Receiver<Result<Instant>>, now: Instant) -> Result<bool> {
        loop {
            match rx.try_recv() {
                Ok(result) => self.last = Some(result?),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => bail!(UNKNOWN),
            }
        }
        match self.last {
            Some(last) => {
                ensure!(
                    now.saturating_duration_since(last) <= MAX_AGE,
                    "回声检查超时，请改用「多选应用」"
                );
                Ok(true)
            }
            None => {
                ensure!(
                    now.duration_since(self.started) < Duration::from_secs(3),
                    UNKNOWN
                );
                Ok(false)
            }
        }
    }

    fn release(&mut self, now: Instant, mixer: &mut Mixer) {
        while let Some(&(time, n)) = self.batches.front() {
            if now.saturating_duration_since(time) < HOLD
                || self.last.is_none_or(|last| last <= time)
            {
                break;
            }
            self.batches.pop_front();
            for frame in self.samples.drain(..n) {
                mixer.push_app(frame);
            }
        }
    }
}

pub(super) struct Playback {
    opening: Option<Opening>,
    rx: Receiver<Result<Instant>>,
    // Dropping this sender wakes the worker immediately. The worker holds
    // metadata only, so a blocked COM call never delays stopping capture.
    _stop: mpsc::Sender<()>,
    gate: Gate,
}

impl Playback {
    pub fn new(id: String) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(8);
        let (cancel, stop) = mpsc::channel();
        thread::Builder::new()
            .name("samehear-playback-check".into())
            .spawn(move || {
                if let Err(err) = monitor(&id, &tx, stop) {
                    let _ = tx.try_send(Err(err));
                }
            })?;
        Ok(Self {
            opening: None,
            rx,
            _stop: cancel,
            gate: Gate::new(),
        })
    }

    pub fn pump(
        &mut self,
        id: &str,
        capture: &mut Option<Capture>,
        mixer: &mut Mixer,
    ) -> Result<()> {
        if !self.gate.poll(&self.rx, Instant::now())? {
            return Ok(());
        }
        if capture.is_none() {
            if self.opening.is_none() {
                self.opening = Some(Opening::playback(id)?);
            }
            let opening = self.opening.as_ref().context("播放设备未连接")?;
            *capture = opening
                .capture(|| true)
                .context("无法读取该播放设备，请尝试多选应用")?;
            if capture.is_none() {
                return Ok(());
            }
            self.opening = None;
        }
        let before = self.gate.samples.len();
        capture.as_mut().unwrap().read(|frame| {
            if self.gate.samples.len() < LIMIT {
                self.gate.samples.push_back(frame);
            }
        })?;
        let now = Instant::now();
        let size = self.gate.samples.len();
        ensure!(size < LIMIT, "系统音频缓冲已满，请重新选择来源");
        if size > before {
            self.gate.batches.push_back((now, size - before));
        }
        self.gate.poll(&self.rx, now)?;
        self.gate.release(now, mixer);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{platform::Engine, Device};

    #[test]
    fn echo_alarm_flushes_queued_playback_and_keeps_synthetic_voice() {
        let mut engine = Engine::default();
        engine.status.device = Some(Device {
            id: "simulated".into(),
            name: "测试播放端".into(),
            recommended: false,
        });
        engine.status.mic = Some("synthetic voice".into());
        let (tx, rx) = mpsc::sync_channel(4);
        let (cancel, _stop) = mpsc::channel();
        let mut gate = Gate::new();
        // Both the pre-check queue and the mixer contain pending playback.
        // Do not activate either a native capture client or an output device.
        gate.samples.extend([[0.5; 2]; BLOCK * 2]);
        gate.batches.push_back((Instant::now() - HOLD, BLOCK * 2));
        engine.playback = Some(Playback {
            opening: None,
            rx,
            _stop: cancel,
            gate,
        });
        engine.status.connecting = true;
        for _ in 0..BLOCK * 2 {
            engine.mixer.push_app([0.5; 2]);
            engine.mixer.push_mic([0.125; 2]);
        }
        tx.send(Ok(Instant::now())).unwrap();
        tx.send(check_name("Weixin").map(|_| Instant::now()))
            .unwrap();
        engine.clock = Some(Instant::now() - Duration::from_millis(10));
        engine.pump().unwrap();
        assert!(engine.status.active() && !engine.status.sharing() && !engine.status.connecting);
        assert!(engine.status.error.as_deref().unwrap().contains("多选应用"));
        assert_eq!(engine.status.mic.as_deref(), Some("synthetic voice"));
        assert_eq!(
            (engine.peaks.app, engine.peaks.mic, engine.peaks.mix),
            (0., 0.125, 0.125)
        );
        assert!(engine.playback.is_none() && engine.endpoint.is_none() && engine.mic.is_none());
        assert!(tx.try_send(Ok(Instant::now())).is_err());
        engine.stop();
        assert!(!engine.status.active() && engine.peaks.mix == 0.);
    }

    #[test]
    fn known_chat_apps_block_the_device_but_music_does_not() {
        for name in [
            "Weixin",
            "WeChatAppEx",
            "QQ",
            "DiscordPTB",
            "Oopz",
            "SameHear",
            "",
        ] {
            assert!(check_name(name).is_err());
        }
        for name in ["QQMusic", "VLC", "Spotify"] {
            assert!(check_name(name).is_ok());
        }
    }

    #[test]
    fn no_device_samples_leave_before_a_subsequent_clean_scan() {
        let (tx, rx) = mpsc::sync_channel(4);
        let mut gate = Gate::new();
        let mut mixer = Mixer::default();
        let start = gate.started;
        assert!(!gate.poll(&rx, start).unwrap());
        let mut out = [[0.; 2]; BLOCK];
        gate.samples.extend([[0.5; 2]; BLOCK * 2]);
        gate.batches.push_back((start, BLOCK * 2));
        tx.send(Ok(start)).unwrap();
        assert!(gate.poll(&rx, start + HOLD).unwrap());
        gate.release(start + HOLD, &mut mixer);
        assert_eq!(mixer.render(&mut out).app, 0.);
        tx.send(Ok(start + INTERVAL)).unwrap();
        gate.poll(&rx, start + HOLD).unwrap();
        gate.release(start + INTERVAL, &mut mixer);
        assert_eq!(mixer.render(&mut out).app, 0.);
        gate.release(start + HOLD, &mut mixer);
        assert_eq!(mixer.render(&mut out).app, 0.2);
        assert!(gate.samples.is_empty() && gate.batches.is_empty());
    }

    #[test]
    fn stale_failed_and_disconnected_monitors_fail_closed() {
        let (tx, rx) = mpsc::sync_channel(4);
        let mut gate = Gate::new();
        let start = gate.started;
        assert!(gate.poll(&rx, start + Duration::from_secs(4)).is_err());
        tx.send(Ok(start)).unwrap();
        assert!(gate.poll(&rx, start + MAX_AGE + INTERVAL).is_err());
        tx.send(Ok(start + HOLD)).unwrap();
        tx.send(check_name("Discord").map(|_| start + HOLD))
            .unwrap();
        assert!(gate.poll(&rx, start + HOLD).is_err());
        drop(tx);
        assert!(gate.poll(&rx, start + HOLD).is_err());
    }
}
