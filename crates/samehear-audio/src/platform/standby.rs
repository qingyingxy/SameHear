//! Demand is measured on the *recording* side of the selected virtual line.
//! This worker only reads metadata. It never instantiates an audio client.
//! The signal is a convenience heuristic, not a per-recipient access control.
mod manual;
mod sessions;
use super::{catalog, native::Apartment};
use crate::{CallPhase, DemoEvent};
use anyhow::{bail, ensure, Context, Result};
pub(super) use manual::Manual;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::Interface,
    Win32::{Foundation::S_OK, Media::Audio::*},
};

const INTERVAL: Duration = Duration::from_millis(120);
const EXPIRE: Duration = Duration::from_millis(500);
const INITIAL_TIMEOUT: Duration = Duration::from_secs(4);
const TIMEOUT: &str = "虚拟麦克风状态检查超时，已退出待机。请检查设备后重新启用。";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Reader {
    label: &'static str,
    process: String,
    session: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Usage {
    Idle,
    Single(Reader),
    Other(String),
    Multiple,
}

impl From<Usage> for crate::LineUse {
    fn from(value: Usage) -> Self {
        match value {
            Usage::Idle => Self::Idle,
            Usage::Single(reader) => Self::Recognized {
                client: reader.label,
            },
            Usage::Multiple => Self::Multiple,
            Usage::Other(_) => Self::Unknown,
        }
    }
}

// A one-off probe opens a session manager,
// never IAudioClient or a physical microphone, and cannot change the route.
#[cfg(test)]
pub(super) fn line_use(cable: &str) -> Result<crate::LineUse> {
    let _com = Apartment::new()?;
    let (_, capture) = catalog::route_devices(cable)?;
    inspect_sessions(&capture)
}

/// A foreground hint only. Confirm both endpoint identities again before
/// querying recording sessions. No client activation, audio stream or monitor.
pub fn inspect_line(cable: &str, recording_id: &str) -> crate::LineUse {
    use crate::LineUse;
    let Ok(_com) = Apartment::new() else {
        return LineUse::Unavailable;
    };
    let Ok((_, capture)) = catalog::route_devices(cable) else {
        return LineUse::Disconnected;
    };
    if catalog::device_id(&capture).as_deref().ok() != Some(recording_id) {
        return LineUse::Disconnected;
    }
    inspect_sessions(&capture).unwrap_or(LineUse::Unavailable)
}

fn inspect_sessions(capture: &windows::Win32::Media::Audio::IMMDevice) -> Result<crate::LineUse> {
    let revision = Arc::new(AtomicU64::new(0));
    let mut sessions = sessions::Sessions::new(capture, revision.clone())?;
    let before = revision.load(Ordering::Acquire);
    Ok(sessions
        .usage()?
        .filter(|_| before == revision.load(Ordering::Acquire))
        .map_or(crate::LineUse::Unavailable, Into::into))
}

#[derive(Clone)]
struct Sample {
    at: Instant,
    revision: u64,
    usage: Usage,
}

struct Gate {
    since: Instant,
    last: Option<Sample>,
    phase: CallPhase,
}

impl Gate {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            last: None,
            phase: CallPhase::Checking,
        }
    }

    fn receive(&mut self, sample: Sample, now: Instant) -> Result<()> {
        use CallPhase::*;
        ensure!(now.saturating_duration_since(sample.at) < EXPIRE, TIMEOUT);
        let same = self
            .last
            .as_ref()
            .is_some_and(|last| last.revision == sample.revision && last.usage == sample.usage);
        if let Some(last) = &self.last {
            ensure!(
                sample.at >= last.at && sample.at.duration_since(last.at) < EXPIRE,
                TIMEOUT
            );
        } else {
            ensure!(
                now.saturating_duration_since(self.since) < INITIAL_TIMEOUT,
                TIMEOUT
            );
        }
        self.phase = match (&sample.usage, self.phase) {
            (Usage::Idle, _) => Waiting,
            (Usage::Multiple, _) => Conflict,
            // A vanishing second client or a direct handoff must not
            // silently resume voice. Wait for the entire line to go idle.
            (_, Conflict | Changed | Unsupported) => self.phase,
            (Usage::Other(_), _) => Unsupported,
            (Usage::Single(_), Ready) if !same => Changed,
            (Usage::Single(_), Connecting | Ready) if same => Ready,
            (Usage::Single(_), _) => Connecting,
        };
        self.last = Some(sample);
        Ok(())
    }

    fn check(&mut self, revision: u64, now: Instant) -> Result<()> {
        if let Some(last) = &self.last {
            ensure!(now.saturating_duration_since(last.at) < EXPIRE, TIMEOUT);
            if last.revision != revision && self.phase == CallPhase::Ready {
                self.phase = CallPhase::Changed;
            }
        } else {
            ensure!(
                now.saturating_duration_since(self.since) < INITIAL_TIMEOUT,
                TIMEOUT
            );
        }
        Ok(())
    }

    fn live(&self, revision: u64, now: Instant) -> bool {
        self.phase == CallPhase::Ready
            && self.last.as_ref().is_some_and(|last| {
                last.revision == revision && now.saturating_duration_since(last.at) < EXPIRE
            })
    }
}

// These are executable basenames, never displayed as a verified caller.
// Other software can still use the explicit manual routing mode.
fn client_label(file: &str) -> Option<&'static str> {
    match file.to_ascii_lowercase().as_str() {
        "wechat" | "weixin" | "wechatapp" | "weixinapp" => Some("微信"),
        "qq" | "qqnt" | "tim" => Some("QQ"),
        "discord" | "discordptb" | "discordcanary" => Some("Discord"),
        "oopz" | "oopzhelper" => Some("Oopz"),
        _ => None,
    }
}

fn reader(session: &IAudioSessionControl2, instance: &str) -> Option<Reader> {
    let mut pid = 0;
    // AUDCLNT_S_NO_SINGLE_PROCESS is success, but ambiguous. Require S_OK.
    let hr = unsafe { (session.vtable().GetProcessId)(session.as_raw(), &mut pid) };
    if hr != S_OK || pid == 0 || pid == std::process::id() {
        return None;
    }
    let process = catalog::Process::open(pid).ok()?;
    let label = client_label(&process.file)?;
    if !process.alive() {
        return None;
    }
    Some(Reader {
        label,
        process: process.id,
        session: instance.to_owned(),
    })
}

#[derive(Clone)]
pub(super) struct Route {
    pub mic: String,
    pub cable: String,
    pub recording_id: String,
}

fn monitor(
    cable: &str,
    standby: Option<&Route>,
    revision: Arc<AtomicU64>,
    tx: &SyncSender<Result<Sample>>,
    stop: Receiver<()>,
) -> Result<()> {
    let _com = Apartment::new()?;
    let (render, capture) = catalog::route_devices(cable)?;
    let mic = if let Some(route) = standby {
        ensure!(
            catalog::device_id(&capture)? == route.recording_id,
            "虚拟麦克风已变化，请重新选择"
        );
        let (mic, ep) = catalog::find_device(&catalog::enumerator()?, &route.mic, eCapture)?;
        ensure!(ep.microphone(), "请选择真实麦克风");
        Some(mic)
    } else {
        None
    };
    let mut sessions = sessions::Sessions::new(&capture, revision.clone())?;
    let mut previous = Usage::Idle;
    loop {
        let at = Instant::now();
        let before = revision.load(Ordering::Acquire);
        for dev in [&render, &capture].into_iter().chain(mic.iter()) {
            ensure!(
                unsafe { dev.GetState()? } == DEVICE_STATE_ACTIVE,
                "所选设备已断开"
            );
        }
        let current = sessions.usage()?;
        // Ignore a snapshot that raced a notification. The revision
        // immediately invalidates any old permission on the audio worker.
        if let Some(current) = current.filter(|_| before == revision.load(Ordering::Acquire)) {
            let mut current_rev = before;
            if previous != current {
                current_rev = before.wrapping_add(1);
                if revision
                    .compare_exchange(before, current_rev, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    continue;
                }
                previous = current.clone();
            }
            if tx
                .try_send(Ok(Sample {
                    at,
                    revision: current_rev,
                    usage: current,
                }))
                .is_err()
            {
                break;
            }
        }
        if !matches!(
            stop.recv_timeout(INTERVAL),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            break;
        }
    }
    Ok(())
}

enum Source {
    Native {
        route: Route,
        revision: Arc<AtomicU64>,
        rx: Receiver<Result<Sample>>,
        _cancel: mpsc::Sender<()>,
    },
    Demo {
        event: DemoEvent,
        revision: u64,
    },
}

pub(super) struct Watch {
    source: Source,
    gate: Gate,
}

impl Watch {
    pub fn start(route: Route) -> Result<Self> {
        ensure!(
            !route.cable.is_empty()
                && !route.mic.is_empty()
                && !route.recording_id.is_empty()
                && route.mic != route.recording_id
                && route.cable != route.recording_id
                && route.cable != route.mic,
            "请重新选择麦克风和通话设备"
        );
        let (tx, rx) = mpsc::sync_channel(6);
        let (cancel, stop) = mpsc::channel();
        let revision = Arc::new(AtomicU64::new(0));
        let counter = revision.clone();
        let selected = route.clone();
        thread::Builder::new()
            .name("samehear-standby".into())
            .spawn(move || {
                if let Err(err) =
                    monitor(&selected.cable, Some(&selected), counter.clone(), &tx, stop)
                {
                    counter.fetch_add(1, Ordering::AcqRel);
                    let _ = tx.try_send(Err(err.context("无法继续检查虚拟麦克风，已退出待机")));
                }
            })?;
        Ok(Self {
            source: Source::Native {
                route,
                revision,
                rx,
                _cancel: cancel,
            },
            gate: Gate::new(),
        })
    }

    pub fn demo() -> Self {
        Self {
            source: Source::Demo {
                event: DemoEvent::HangUp,
                revision: 0,
            },
            gate: Gate::new(),
        }
    }

    pub fn simulate(&mut self, next: DemoEvent) -> Result<()> {
        let Source::Demo { event, revision } = &mut self.source else {
            bail!("真实通话不能使用演练操作")
        };
        *event = next;
        *revision += 1;
        Ok(())
    }

    pub fn route(&self) -> Option<&Route> {
        match &self.source {
            Source::Native { route, .. } => Some(route),
            Source::Demo { .. } => None,
        }
    }

    fn revision(&self) -> u64 {
        match &self.source {
            Source::Native { revision, .. } => revision.load(Ordering::Acquire),
            Source::Demo { revision, .. } => *revision,
        }
    }

    pub fn live(&self) -> bool {
        self.gate.live(self.revision(), Instant::now())
    }

    pub fn poll(&mut self) -> Result<(CallPhase, Option<&'static str>)> {
        let previous = self.gate.last.as_ref().map(|s| s.revision);
        let was_ready = self.gate.phase == CallPhase::Ready;
        match &self.source {
            Source::Native { rx, .. } => loop {
                match rx.try_recv() {
                    Ok(next) => self.gate.receive(next?, Instant::now())?,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => bail!("检测已中断，已退出待机"),
                }
            },
            Source::Demo { event, revision } => {
                let now = Instant::now();
                if self
                    .gate
                    .last
                    .as_ref()
                    .is_none_or(|s| s.revision != *revision || now.duration_since(s.at) >= INTERVAL)
                {
                    let usage = match event {
                        DemoEvent::Connect => Usage::Single(Reader {
                            label: "模拟通话",
                            process: "demo".into(),
                            session: revision.to_string(),
                        }),
                        DemoEvent::HangUp => Usage::Idle,
                        DemoEvent::Conflict => Usage::Multiple,
                    };
                    self.gate.receive(
                        Sample {
                            at: now,
                            revision: *revision,
                            usage,
                        },
                        now,
                    )?;
                }
            }
        }
        self.gate.check(self.revision(), Instant::now())?;
        if was_ready && self.gate.phase == CallPhase::Ready && previous != Some(self.revision()) {
            // Multiple queued observations may cover an entire hangup and
            // reconnect. Always give the engine a turn to clear its buffers.
            return Ok((CallPhase::Connecting, None));
        }
        let client = if self.gate.phase == CallPhase::Ready {
            let last = self.gate.last.as_ref().context("通话状态未知")?;
            match &last.usage {
                Usage::Single(r) => Some(r.label),
                _ => bail!("通话发生变化"),
            }
        } else {
            None
        };
        Ok((self.gate.phase, client))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_observer_discloses_only_the_client_family() {
        for (file, expected) in [
            ("Weixin", "微信"),
            ("WeChatApp", "微信"),
            ("QQNT", "QQ"),
            ("Discord", "Discord"),
            ("OopzHelper", "Oopz"),
        ] {
            let usage = Usage::Single(Reader {
                label: client_label(file).unwrap(),
                process: "private-process".into(),
                session: "private-session".into(),
            });
            let json = serde_json::to_value(crate::LineUse::from(usage)).unwrap();
            assert_eq!(
                json,
                serde_json::json!({"kind":"recognized", "client":expected})
            );
        }
        assert_eq!(crate::LineUse::from(Usage::Idle), crate::LineUse::Idle);
        assert_eq!(
            crate::LineUse::from(Usage::Multiple),
            crate::LineUse::Multiple
        );
        assert_eq!(
            crate::LineUse::from(Usage::Other("unknown".into())),
            crate::LineUse::Unknown
        );
    }
    use CallPhase::*;

    fn listener(session: &str) -> Usage {
        Usage::Single(Reader {
            label: "微信",
            process: "101-born".into(),
            session: session.into(),
        })
    }
    fn observe(gate: &mut Gate, ms: u64, revision: u64, usage: Usage) -> CallPhase {
        let at = gate.since + Duration::from_millis(ms);
        gate.receive(
            Sample {
                at,
                revision,
                usage,
            },
            at,
        )
        .unwrap();
        gate.check(revision, at).unwrap();
        gate.phase
    }

    #[test]
    fn program_name_is_exact_and_cannot_be_a_music_player() {
        for name in [
            "WeChat",
            "weixin",
            "QQ",
            "QQNT",
            "DISCORD",
            "DiscordPTB",
            "oopz",
        ] {
            assert!(client_label(name).is_some());
            assert!(catalog::communication(&name.to_ascii_lowercase()));
        }
        for name in [
            "QQMusic",
            "WeixinAppEx",
            "NotWeChat",
            "firefox",
            "record",
            "samehear",
            "",
        ] {
            assert!(client_label(name).is_none());
        }
    }

    #[test]
    fn matching_pair_of_scans_is_required_to_open() {
        let mut gate = Gate::new();
        assert_eq!(observe(&mut gate, 0, 0, Usage::Idle), Waiting);
        assert_eq!(observe(&mut gate, 120, 1, listener("first")), Connecting);
        assert_eq!(observe(&mut gate, 240, 2, listener("second")), Connecting);
        assert_eq!(observe(&mut gate, 360, 2, listener("second")), Ready);
        assert!(gate.live(2, gate.since + Duration::from_millis(410)));
        assert_eq!(observe(&mut gate, 480, 3, Usage::Idle), Waiting);
        assert_eq!(observe(&mut gate, 600, 4, listener("second")), Connecting);
    }

    #[test]
    fn unknown_multiple_and_replaced_clients_require_a_fully_idle_line() {
        for (replacement, expected) in [
            (Usage::Other("unknown".into()), Unsupported),
            (Usage::Multiple, Conflict),
            (listener("changed"), Changed),
            (listener("first"), Changed),
        ] {
            let mut g = Gate::new();
            observe(&mut g, 0, 1, listener("first"));
            assert_eq!(observe(&mut g, 120, 1, listener("first")), Ready);
            assert_eq!(observe(&mut g, 240, 2, replacement), expected);
            assert_eq!(observe(&mut g, 360, 3, listener("first")), expected);
            assert_eq!(observe(&mut g, 480, 3, listener("first")), expected);
            assert_eq!(observe(&mut g, 600, 4, Usage::Idle), Waiting);
            assert_eq!(observe(&mut g, 720, 5, listener("first")), Connecting);
            assert_eq!(observe(&mut g, 840, 5, listener("first")), Ready);
        }
    }

    #[test]
    fn notifications_and_missing_heartbeats_close_immediately() {
        let mut g = Gate::new();
        let start = g.since;
        assert!(g.check(0, start + INITIAL_TIMEOUT).is_err());
        observe(&mut g, 0, 1, listener("x"));
        observe(&mut g, 120, 1, listener("x"));
        let last = start + INTERVAL;
        assert!(g.live(1, last + EXPIRE - Duration::from_millis(1)));
        assert!(!g.live(2, last));
        assert!(!g.live(1, last + EXPIRE));
        assert!(g.check(1, last + EXPIRE).is_err());
        g.check(2, last).unwrap();
        assert_eq!(g.phase, Changed);
        assert!(g
            .receive(
                Sample {
                    at: last,
                    revision: 1,
                    usage: listener("x")
                },
                last + EXPIRE
            )
            .is_err());
        assert!(g
            .receive(
                Sample {
                    at: last + EXPIRE,
                    revision: 1,
                    usage: listener("x")
                },
                last + EXPIRE
            )
            .is_err());
    }

    #[test]
    fn active_standby_client_selects_music_until_the_reader_leaves() {
        use super::super::Engine;
        use crate::{CallClient, MusicMode};
        let (tx, rx) = mpsc::sync_channel(6);
        let (cancel, _stop) = mpsc::channel();
        let revision = Arc::new(AtomicU64::new(1));
        let watch = Watch {
            source: Source::Native {
                route: Route {
                    mic: "mock-only".into(),
                    cable: "mock-only".into(),
                    recording_id: "mock-only".into(),
                },
                revision: revision.clone(),
                rx,
                _cancel: cancel,
            },
            gate: Gate::new(),
        };
        let mut engine = Engine {
            call_music: true,
            ..Engine::default()
        };
        engine.start_call(watch).unwrap();
        for _ in 0..2 {
            tx.send(Ok(Sample {
                at: Instant::now(),
                revision: 1,
                usage: listener("first"),
            }))
            .unwrap();
        }
        // Only advance the metadata gate; this test must never call pump().
        let (phase, client) = engine.watch.as_mut().unwrap().poll().unwrap();
        assert_eq!(phase, Ready);
        let call = engine.status.call.as_mut().unwrap();
        call.phase = phase;
        call.client = client;
        engine.refresh_sound();
        assert_eq!(engine.status.music_mode, Some(MusicMode::Lift));
        assert_eq!(engine.status.music_client, Some(CallClient::Wechat));
        revision.store(2, Ordering::Release);
        engine.refresh_sound();
        assert_eq!(engine.status.music_mode, None);
        assert_eq!(engine.status.music_client, None);
        assert!(engine.mic.is_none() && engine.output.is_none() && engine.app.is_none());
    }

    #[test]
    fn reader_may_disappear_and_return_between_audio_ticks() {
        let (tx, rx) = mpsc::sync_channel(6);
        let (cancel, _stop) = mpsc::channel();
        let revision = Arc::new(AtomicU64::new(1));
        let mut watch = Watch {
            source: Source::Native {
                route: Route {
                    mic: "mic".into(),
                    cable: "cable".into(),
                    recording_id: "paired".into(),
                },
                revision: revision.clone(),
                rx,
                _cancel: cancel,
            },
            gate: Gate::new(),
        };
        let push = |rev, usage| {
            revision.store(rev, Ordering::Release);
            tx.send(Ok(Sample {
                at: Instant::now(),
                revision: rev,
                usage,
            }))
            .unwrap();
        };
        push(1, listener("first"));
        push(1, listener("first"));
        assert_eq!(watch.poll().unwrap(), (Ready, Some("微信")));
        push(2, Usage::Idle);
        push(3, listener("second"));
        push(3, listener("second"));
        assert!(!watch.live());
        assert_eq!(watch.poll().unwrap(), (Connecting, None));
        assert_eq!(watch.poll().unwrap(), (Ready, Some("微信")));
        drop(tx);
        assert!(watch.poll().is_err());
    }
}
