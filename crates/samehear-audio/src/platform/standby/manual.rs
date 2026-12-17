//! Manual sharing is allowed to start before the first recording client
//! connects. Once a client appears, any change revokes that permission.
//! Only local labels and single-use tickets cross the UI boundary.
use super::{monitor, Sample, Usage, EXPIRE, INITIAL_TIMEOUT};
use crate::LineUse;
use anyhow::{bail, ensure, Result};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    thread,
    time::Instant,
};

pub(in crate::platform) struct Manual {
    revision: Arc<AtomicU64>,
    rx: Receiver<Result<Sample>>,
    _cancel: mpsc::Sender<()>,
    since: Instant,
    last: Option<Sample>,
    stable: bool,
    bound: bool,
    paused: bool,
    previous: Option<&'static str>,
}

pub(in crate::platform) struct Reading {
    pub line: LineUse,
    pub changed: bool,
    pub paused: bool,
    pub resumable: bool,
}

impl Manual {
    pub(in crate::platform) fn start(cable: String) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(6);
        let (cancel, stop) = mpsc::channel();
        let revision = Arc::new(AtomicU64::new(0));
        let counter = revision.clone();
        thread::Builder::new()
            .name("samehear-manual".into())
            .spawn(move || {
                let result = monitor(&cable, None, counter.clone(), &tx, stop);
                counter.fetch_add(1, Ordering::AcqRel);
                if let Err(e) = result {
                    let _ = tx.try_send(Err(e.context("无法检查虚拟麦克风，已停止送声")));
                }
            })?;
        Ok(Self::new(revision, rx, cancel))
    }

    fn new(
        revision: Arc<AtomicU64>,
        rx: Receiver<Result<Sample>>,
        cancel: mpsc::Sender<()>,
    ) -> Self {
        Self {
            revision,
            rx,
            _cancel: cancel,
            since: Instant::now(),
            last: None,
            stable: false,
            bound: false,
            paused: false,
            previous: None,
        }
    }

    fn current(&self) -> bool {
        self.last.as_ref().is_some_and(|s| {
            s.at.elapsed() < EXPIRE && s.revision == self.revision.load(Ordering::Acquire)
        })
    }

    fn single(&self) -> bool {
        self.stable
            && self.current()
            && self
                .last
                .as_ref()
                .is_some_and(|s| matches!(s.usage, Usage::Single(_) | Usage::Other(_)))
    }

    // Manual mic activation is intentional even before a call. Once the
    // first reader is bound, validate the revision again at IAudioClient::Start.
    pub(in crate::platform) fn can_capture(&self) -> bool {
        !self.paused && (!self.bound || self.current())
    }

    pub(in crate::platform) fn live(&self) -> bool {
        !self.paused && self.single()
    }

    fn bind(&mut self) {
        self.bound = true;
        self.previous = match self.last.as_ref().map(|s| &s.usage) {
            Some(Usage::Single(r)) => Some(r.label),
            _ => None,
        };
    }

    pub(in crate::platform) fn resume(&mut self) -> Result<()> {
        ensure!(self.paused && self.single(), "接入已变化，请重新确认");
        self.bind();
        self.paused = false;
        Ok(())
    }

    pub(in crate::platform) fn poll(&mut self) -> Result<Reading> {
        const TIMEOUT: &str = "虚拟麦克风接入检查超时，已停止所有声音";
        let mut changed = false;
        loop {
            let sample = match self.rx.try_recv() {
                Ok(next) => next?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => bail!("虚拟麦克风接入检查中断，已停止所有声音"),
            };
            ensure!(sample.at.elapsed() < EXPIRE, TIMEOUT);
            if let Some(prev) = &self.last {
                ensure!(
                    sample.at >= prev.at && sample.at.duration_since(prev.at) < EXPIRE,
                    TIMEOUT
                );
            } else {
                ensure!(self.since.elapsed() < INITIAL_TIMEOUT, TIMEOUT);
            }
            self.stable = self
                .last
                .as_ref()
                .is_some_and(|last| last.revision == sample.revision && last.usage == sample.usage);
            changed |= !self.stable;
            if (self.bound && !self.stable) || matches!(sample.usage, Usage::Multiple) {
                self.paused = true;
            }
            self.last = Some(sample);
            if !self.paused
                && !self.bound
                && self
                    .last
                    .as_ref()
                    .is_some_and(|s| matches!(s.usage, Usage::Single(_) | Usage::Other(_)))
            {
                self.bind();
            }
        }
        ensure!(
            self.last.as_ref().map_or_else(
                || self.since.elapsed() < INITIAL_TIMEOUT,
                |s| s.at.elapsed() < EXPIRE
            ),
            TIMEOUT
        );
        // Notifications invalidate a grant immediately, including between
        // the monitor's samples or during a second client's short visit.
        let current = self.current();
        if self.bound && !current {
            self.paused = true;
        }
        let line = match self.last.as_ref().filter(|_| current).map(|s| &s.usage) {
            Some(Usage::Idle) => self
                .previous
                .map_or(LineUse::Idle, |client| LineUse::Left { client }),
            Some(Usage::Multiple) => LineUse::Multiple,
            Some(Usage::Single(reader)) if self.stable => LineUse::Recognized {
                client: reader.label,
            },
            Some(Usage::Other(_)) if self.stable => LineUse::Unknown,
            _ => LineUse::Unavailable,
        };
        Ok(Reading {
            line,
            changed,
            paused: self.paused,
            resumable: self.paused && self.single(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Reader;
    use super::*;
    use crate::{platform::Engine, Action, Device, BLOCK};
    use std::sync::mpsc::SyncSender;
    use std::time::Duration;

    struct Monitor {
        tx: SyncSender<Result<Sample>>,
        revision: Arc<AtomicU64>,
    }

    fn person(label: &'static str, n: u32) -> Usage {
        Usage::Single(Reader {
            label,
            process: label.into(),
            session: n.to_string(),
        })
    }

    fn fixture() -> (Engine, Monitor) {
        let (tx, rx) = mpsc::sync_channel(6);
        let (cancel, _stop) = mpsc::channel();
        let revision = Arc::new(AtomicU64::new(0));
        let mut e = Engine {
            manual: Some(Manual::new(revision.clone(), rx, cancel)),
            ..Default::default()
        };
        e.status.cable = Some("synthetic".into());
        e.status.manual_session = 1;
        e.status.mic = Some("mock-mic".into());
        e.status.device = Some(Device {
            id: "fake".into(),
            name: "test".into(),
            recommended: false,
        });
        e.status.revision = 3;
        (e, Monitor { tx, revision })
    }

    impl Monitor {
        fn event(&self) {
            self.revision.fetch_add(1, Ordering::AcqRel);
        }
        fn sample(&self, usage: Usage) {
            self.tx
                .try_send(Ok(Sample {
                    at: Instant::now(),
                    revision: self.revision.load(Ordering::Acquire),
                    usage,
                }))
                .unwrap();
        }
        fn settle(&self, e: &mut Engine, usage: Usage) {
            self.sample(usage.clone());
            self.sample(usage);
            e.refresh_manual().unwrap();
        }
    }

    #[test]
    fn direct_change_closes_inputs_clears_audio_and_needs_a_fresh_ticket() {
        let (mut e, r) = fixture();
        r.settle(&mut e, Usage::Idle);
        assert!(!e.manual_can_send());
        assert!(e.status.manual_pause.is_none());
        assert!(e.manual.as_ref().unwrap().can_capture());
        r.event();
        r.sample(person("微信", 1));
        e.refresh_manual().unwrap();
        assert!(!e.manual_can_send());
        r.sample(person("微信", 1));
        e.refresh_manual().unwrap();
        assert!(e.manual_can_send());
        for _ in 0..BLOCK * 6 {
            e.mixer.push_mic([0.4; 2]);
            e.mixer.push_app([0.5; 2]);
        }
        e.status.levels = e.mixer.render(&mut [[0.; 2]; BLOCK]);
        assert!(e.status.levels.mix > 0.);
        r.event();
        assert!(!e.manual_can_send());
        assert!(!e.manual.as_ref().unwrap().can_capture());
        e.refresh_manual().unwrap();
        assert!(e.status.mic.is_none() && e.saved_mic.is_some());
        assert!(e.status.manual_pause.as_ref().unwrap().with_mic);
        assert_eq!(e.status.levels.mix, 0.);
        assert_eq!(e.mixer.render(&mut [[0.; 2]; BLOCK]).mix, 0.);
        r.settle(&mut e, person("QQ", 2));
        let ticket = e.status.manual_pause.as_ref().unwrap().ticket.unwrap();
        assert_eq!(
            e.status.manual_line,
            Some(LineUse::Recognized { client: "QQ" })
        );
        assert!(!e.manual_can_send());
        assert!(e
            .apply(Action::Share {
                id: "other".into(),
                cable: None
            })
            .is_err());
        assert!(e
            .apply(Action::Mic {
                id: "other".into(),
                cable: None
            })
            .is_err());
        r.event();
        assert!(e.apply(Action::ResumeManual { ticket }).is_err());
        r.settle(&mut e, person("QQ", 3));
        let next = e.status.manual_pause.as_ref().unwrap().ticket.unwrap();
        assert_ne!(ticket, next);
        assert!(e.apply(Action::ResumeManual { ticket }).is_err());
        e.apply(Action::Stop).unwrap();
        assert!(e.saved_mic.is_none() && e.manual.is_none() && !e.status.active());
        assert!(e.apply(Action::ResumeManual { ticket: next }).is_err());
    }

    #[test]
    fn reconnect_or_temporary_conflict_cannot_reopen_the_original_recipient() {
        for interruption in [
            Usage::Multiple,
            Usage::Idle,
            Usage::Other("browser".into()),
            person("微信", 2),
        ] {
            let (mut e, r) = fixture();
            r.settle(&mut e, person("微信", 1));
            r.event();
            r.sample(interruption);
            r.event();
            r.settle(&mut e, person("微信", 1));
            assert!(e.status.manual_pause.as_ref().unwrap().ticket.is_some());
            assert!(!e.manual_can_send());
            // Exercise the monitor's explicit approval without opening devices.
            let watch = e.manual.as_mut().unwrap();
            watch.resume().unwrap();
            assert!(watch.live());
            assert!(watch.resume().is_err());
            r.event();
            assert!(!watch.live());
        }
    }

    #[test]
    fn ambiguous_or_absent_readers_cannot_be_confirmed() {
        let (mut e, r) = fixture();
        r.settle(&mut e, Usage::Multiple);
        assert!(e.status.manual_pause.as_ref().unwrap().ticket.is_none());
        assert!(e.manual.as_mut().unwrap().resume().is_err());
        r.event();
        r.settle(&mut e, Usage::Idle);
        assert!(e.status.manual_pause.as_ref().unwrap().ticket.is_none());
        r.event();
        r.settle(&mut e, Usage::Other("session".into()));
        assert!(e.status.manual_pause.as_ref().unwrap().ticket.is_some());
        assert_eq!(e.status.manual_line, Some(LineUse::Unknown));
        assert!(!e.manual_can_send());
    }

    #[test]
    fn disconnect_keeps_a_local_label_and_never_reuses_capture_or_cached_samples() {
        let (mut e, r) = fixture();
        r.settle(&mut e, person("微信", 1));
        r.event();
        r.settle(&mut e, Usage::Idle);
        assert_eq!(e.status.manual_line, Some(LineUse::Left { client: "微信" }));
        assert!(!e.manual_can_send());
        assert!(e.status.manual_pause.as_ref().unwrap().ticket.is_none());
        e.pump().unwrap();
        assert!(e.status.mic.is_none());
        drop(r);
        assert!(e.pump().is_err());
    }

    #[test]
    fn pause_preserves_original_player_device_group_settings_or_just_the_mic() {
        use crate::{Application, CallSource, Track};
        for kind in ["player", "device", "mix", "mic"] {
            let (mut e, r) = fixture();
            let tracks = vec![
                Track {
                    id: "a:123".into(),
                    volume: 37,
                    muted: true,
                },
                Track {
                    id: "b:456".into(),
                    volume: 24,
                    muted: false,
                },
            ];
            if kind != "device" {
                e.status.device = None;
            }
            if matches!(kind, "player" | "mix") {
                e.status.app = Some(Application {
                    name: "player".into(),
                    id: "a:123".into(),
                    pid: 5,
                    active: true,
                    browser: false,
                    player: true,
                });
            }
            if kind == "mix" {
                e.status.tracks = tracks.clone();
                e.status.members = vec![e.status.app.clone().unwrap()];
                e.status.app.as_mut().unwrap().id = "group".into();
            }
            r.settle(&mut e, person("微信", 1));
            r.event();
            r.settle(&mut e, person("QQ", 2));
            assert_eq!(e.saved_mic.as_deref(), Some("mock-mic"));
            assert!(e.status.manual_pause.as_ref().unwrap().with_mic);
            assert!(e.status.active() && !e.manual_can_send());
            match (kind, e.take_manual_source()) {
                ("player", Some(CallSource::Player { id })) => assert_eq!(id, "a:123"),
                (
                    "device",
                    Some(CallSource::Device {
                        id,
                        confirmed: true,
                    }),
                ) => assert_eq!(id, "fake"),
                ("mix", Some(CallSource::Mix { tracks: saved })) => assert_eq!(saved, tracks),
                ("mic", None) => (),
                _ => panic!("the wrong source was selected"),
            }
            assert!(e.status.members.is_empty() && e.status.tracks.is_empty());
            assert!(e.take_manual_source().is_none());
        }
    }

    #[test]
    fn native_snapshot_mute_is_derived_from_actual_gains_and_tracks() {
        use crate::Track;
        let (mut e, _r) = fixture();
        let gains = |app, mic| Action::Gains {
            app,
            mic,
            test: false,
        };
        e.apply(gains(0, 0)).unwrap();
        assert!(e.snapshot().voice_muted && e.snapshot().music_muted);
        e.apply(gains(20, 80)).unwrap();
        assert!(!e.snapshot().voice_muted && !e.snapshot().music_muted);
        e.status.tracks = vec![Track {
            id: "one".into(),
            volume: 99,
            muted: true,
        }];
        assert!(e.snapshot().music_muted && !e.snapshot().voice_muted);
        e.status.tracks[0].muted = false;
        assert!(!e.snapshot().music_muted);
    }

    #[test]
    fn notification_without_observed_handoff_invalidates_a_previous_grant() {
        let (mut e, r) = fixture();
        r.settle(&mut e, person("微信", 1));
        assert!(e.manual_can_send());
        r.event();
        r.settle(&mut e, person("微信", 1));
        let ticket = e.status.manual_pause.as_ref().unwrap().ticket.unwrap();
        assert!(!e.manual_can_send());
        r.settle(&mut e, person("微信", 1));
        assert_eq!(e.status.manual_pause.as_ref().unwrap().ticket, Some(ticket));
        r.event();
        r.settle(&mut e, person("微信", 1));
        assert!(e.apply(Action::ResumeManual { ticket }).is_err());
        e.apply(Action::Unshare).unwrap();
        assert!(!e.status.active() && e.saved_mic.is_none());
    }

    // Optional on-device integration. Registers session notifications on
    // the virtual recording endpoint only. No audio clients or test tones.
    #[test]
    #[ignore = "requires one installed virtual pair and Windows session metadata"]
    fn windows_manual_metadata_only() -> Result<()> {
        let inventory = super::super::catalog::inventory()?;
        ensure!(
            inventory.cables.len() == 1,
            "expected one virtual microphone"
        );
        let mut guard = Manual::start(inventory.cables[0].id.clone())?;
        let first = Instant::now();
        let mut updates = 0;
        let mut previous = None;
        while first.elapsed() < INITIAL_TIMEOUT {
            let reading = guard.poll()?;
            if let Some(last) = &guard.last {
                if previous != Some(last.at) {
                    previous = Some(last.at);
                    updates += 1;
                }
                if !matches!(reading.line, LineUse::Recognized { .. } | LineUse::Unknown) {
                    assert!(!guard.live());
                }
                if updates >= 8 {
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        bail!("session metadata did not refresh")
    }

    #[test]
    fn stale_observations_are_never_live_even_when_no_event_was_delivered() {
        let (mut e, r) = fixture();
        r.settle(&mut e, person("QQ", 1));
        let watch = e.manual.as_mut().unwrap();
        watch.last.as_mut().unwrap().at = Instant::now() - Duration::from_secs(1);
        assert!(!watch.live());
        assert!(watch.poll().is_err());
    }
}
