//! The watch owns no audio endpoints for streaming. This is the only
//! transition from observed recording demand to live audio for standby.
use super::{standby::Watch, CallPhase, CallSource, Engine, Instant, Levels, Opening};
use crate::{CallStatus, Status};
use anyhow::{ensure, Context, Result};

impl Engine {
    pub(super) fn waiting(&self) -> bool {
        self.status
            .call
            .as_ref()
            .is_some_and(|c| c.phase != CallPhase::Ready)
    }

    pub(super) fn new_ticket(&mut self) -> Result<u32> {
        self.last_ticket = self
            .last_ticket
            .checked_add(1)
            .context("请重新启动 SameHear")?;
        Ok(self.last_ticket)
    }

    // Invalidate pending UI commands when a tray action turns a source off.
    // Waiting for a call is itself an authorization state, never ticket zero.
    pub(super) fn invalidate_commands(&mut self) -> Result<()> {
        if self.status.call.is_some() {
            let ticket = self.new_ticket()?;
            if let Some(call) = &mut self.status.call {
                call.ticket = ticket;
            }
        }
        Ok(())
    }

    pub(super) fn set_voice(&mut self, ticket: u32, enabled: bool) -> Result<()> {
        let call = self.status.call.as_mut().context("待机已停止")?;
        if enabled {
            ensure!(
                ticket != 0
                    && ticket == call.ticket
                    && (call.phase == CallPhase::Waiting
                        || (call.phase == CallPhase::Ready
                            && self.watch.as_ref().is_some_and(Watch::live))),
                "通话状态已更新，请重新确认"
            );
        }
        call.voice_enabled = enabled;
        if !enabled {
            self.mute();
            self.release_unused_output();
            self.invalidate_commands()?;
        }
        Ok(())
    }

    pub(super) fn start_call(&mut self, watch: Watch) -> Result<()> {
        let ticket = self.new_ticket()?;
        let simulated = watch.route().is_none();
        if simulated {
            let ducking = self.mixer.ducking_enabled();
            self.normal_mixer = Some(std::mem::take(&mut self.mixer));
            self.mixer.duck_music(ducking);
            self.test_frame = 0;
        }
        self.status = Status {
            cable: watch.route().map(|route| route.cable.clone()),
            call: Some(CallStatus {
                simulated,
                phase: if simulated {
                    CallPhase::Waiting
                } else {
                    CallPhase::Checking
                },
                client: None,
                ticket,
                voice_enabled: true,
                demo_music: false,
            }),
            ..Status::default()
        };
        self.watch = Some(watch);
        Ok(())
    }

    pub(super) fn share_call(&mut self, ticket: u32, source: CallSource) -> Result<()> {
        ensure!(!self.status.sharing(), "请先停止分享");
        let call = self.status.call.as_mut().context("待机已停止")?;
        ensure!(
            ticket != 0
                && call.ticket == ticket
                && call.phase == CallPhase::Ready
                && self.watch.as_ref().is_some_and(Watch::live),
            "通话状态已更新，请重新开始分享"
        );
        if call.simulated {
            ensure!(
                matches!(source, CallSource::Demo),
                "模拟通话只能使用合成声音"
            );
            call.demo_music = true;
        } else {
            self.start_source(source, self.status.cable.clone())?;
        }
        Ok(())
    }

    pub(super) fn release_unused_output(&mut self) {
        if self.watch.is_some() && !self.status.sharing() && self.status.mic.is_none() {
            self.close_output();
        }
    }

    fn leave_call(&mut self) {
        self.close_output();
        self.mute();
        self.unshare();
        self.clock = None;
        self.mixer.reset();
        self.peaks = Levels::default();
        self.status.levels = Levels::default();
    }

    pub(super) fn refresh_call(&mut self) -> Result<bool> {
        let (phase, client) = self.watch.as_mut().context("待机已停止")?.poll()?;
        let transition = self.status.call.as_ref().context("待机状态异常")?.phase != phase;
        if transition {
            self.invalidate_commands()?;
        }
        let watch = self.watch.as_ref().context("待机已停止")?;
        let call = self.status.call.as_mut().context("待机状态异常")?;
        call.phase = phase;
        call.client = client;
        if phase != CallPhase::Ready {
            if transition {
                self.leave_call();
                self.refresh_sound();
                self.status.error = None;
            }
            return Ok(false);
        }
        if transition {
            self.clock = Some(Instant::now());
            self.test_frame = 0;
            self.status.error = None;
        }
        // A notification can arrive between poll and opening the client.
        // Do not open any endpoint on the strength of that stale snapshot.
        if !watch.live() {
            self.leave_call();
            self.select_sound(None, false);
            return Ok(false);
        }
        let Some(route) = watch.route() else {
            return Ok(true); // synthetic clock, neither render nor capture
        };
        let voice = call.voice_enabled;
        let receiver = client.and_then(crate::CallClient::from_label);
        let id = &route.mic;
        if !voice && !self.status.sharing() {
            self.release_unused_output();
            return Ok(false);
        }
        if self.output.is_none() && self.output_opening.is_none() {
            self.output_opening = Some(Opening::cable(
                &route.cable,
                Some(route.recording_id.clone()),
            )?);
            self.status.output_pending = true;
        }
        if voice && self.status.mic.is_none() {
            self.connect_mic(id.clone())?;
        }
        if transition || self.status.music_client != receiver || self.status.music_mode.is_none() {
            self.select_sound(receiver, true);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Controller, DemoEvent, BLOCK};
    use std::time::Duration;

    fn event(e: &mut Engine, event: DemoEvent) {
        e.apply(Action::DemoCall { event }).unwrap();
    }

    fn connect(e: &mut Engine) -> u32 {
        event(e, DemoEvent::Connect);
        assert_eq!(e.status.call.as_ref().unwrap().phase, CallPhase::Connecting);
        std::thread::sleep(Duration::from_millis(140));
        e.pump().unwrap();
        let c = e.status.call.as_ref().unwrap();
        assert_eq!(c.phase, CallPhase::Ready);
        assert_ne!(c.ticket, 0);
        c.ticket
    }

    fn music(ticket: u32) -> Action {
        Action::CallShare {
            ticket,
            source: CallSource::Demo,
        }
    }

    fn render(e: &mut Engine) -> Levels {
        e.peaks = Levels::default();
        e.clock = Some(Instant::now() - Duration::from_millis(60));
        e.pump().unwrap();
        assert!(e.output.is_none() && e.mic.is_none() && e.endpoint.is_none() && e.app.is_none());
        assert!(e.status.mic.is_none() && e.status.cable.is_none());
        e.peaks
    }

    #[test]
    fn permission_and_current_device_ids_are_required_before_monitoring() {
        let mut e = Engine::default();
        for (confirmed, mic, recording_id) in [
            (false, "m", "pair"),
            (true, "", "pair"),
            (true, "m", "m"),
            (true, "m", ""),
        ] {
            assert!(e
                .apply(Action::Standby {
                    mic: mic.into(),
                    cable: "out".into(),
                    recording_id: recording_id.into(),
                    confirmed
                })
                .is_err());
            assert!(e.watch.is_none() && !e.status.active());
        }
        for raw in [
            r#"{"type":"standby","mic":"m","cable":"out","recordingId":"pair"}"#,
            r#"{"type":"standby","mic":"m","cable":"out","confirmed":true}"#,
            r#"{"type":"callShare","source":{"type":"demo"}}"#,
        ] {
            assert!(serde_json::from_str::<Action>(raw).is_err());
        }
    }

    #[test]
    fn rehearsal_cannot_open_devices_or_promote_to_a_real_source() {
        let mut e = Engine::default();
        e.apply(Action::Rehearse).unwrap();
        for a in [
            Action::Share {
                id: "bad".into(),
                cable: None,
            },
            Action::ShareDevice {
                id: "device".into(),
                cable: None,
                confirmed: true,
            },
            Action::ShareGroup {
                ids: vec!["app".into()],
                cable: None,
            },
            Action::Mic {
                id: "physical".into(),
                cable: None,
            },
            Action::Test,
            Action::Rehearse,
            Action::Diagnose { cable: None },
            Action::Enhance { enabled: true },
            Action::CallMusic { enabled: true },
            Action::Ducking { enabled: true },
            music(0),
            music(1),
        ] {
            assert!(e.apply(a).is_err());
            assert!(e.waiting());
        }
        let ticket = connect(&mut e);
        for source in [
            CallSource::Player { id: "bad".into() },
            CallSource::Group { ids: vec![] },
            CallSource::Device {
                id: "headset".into(),
                confirmed: true,
            },
        ] {
            let err = e.apply(Action::CallShare { ticket, source }).unwrap_err();
            assert!(err.to_string().contains("合成声音"));
        }
        let out = render(&mut e);
        assert!(out.mic > 0. && out.mix > 0. && out.app == 0.);
        e.stop();
        assert!(e
            .apply(Action::DemoCall {
                event: DemoEvent::Connect
            })
            .is_err());
        assert!(e.apply(music(ticket)).is_err());
    }

    #[test]
    fn voice_only_mixed_music_only_then_hangup_uses_the_real_mixer() {
        let mut e = Engine::default();
        e.apply(Action::Rehearse).unwrap();
        assert_eq!(render(&mut e).mix, 0.);
        let ticket = connect(&mut e);
        let voice = render(&mut e);
        assert!(voice.mic > 0. && voice.app == 0.);
        e.apply(music(ticket)).unwrap();
        let both = render(&mut e);
        assert!(both.app > 0. && both.mic > 0. && both.mix > 0.);
        assert!(e.apply(music(ticket)).is_err());
        e.apply(Action::Unshare).unwrap();
        let voice = render(&mut e);
        assert!(voice.mic > 0. && voice.app == 0.);
        assert!(e.apply(music(ticket)).is_err());
        let ticket = e.status.call.as_ref().unwrap().ticket;
        e.apply(music(ticket)).unwrap();
        e.apply(Action::Mute).unwrap();
        let music_only = render(&mut e);
        assert!(music_only.mic == 0. && music_only.app > 0.);
        event(&mut e, DemoEvent::HangUp);
        assert_eq!(e.status.levels.mix, 0.);
        assert_eq!(e.peaks.mix, 0.);
        assert_eq!(e.mixer.render(&mut [[0.; 2]; BLOCK]).mix, 0.);
        assert!(e.waiting() && !e.status.sharing());
        let next = connect(&mut e);
        assert_ne!(next, ticket);
        assert!(!e.status.call.as_ref().unwrap().voice_enabled);
        assert_eq!(render(&mut e).mix, 0.);
        assert!(e.apply(music(ticket)).is_err());
        assert!(e
            .apply(Action::Voice {
                enabled: true,
                ticket
            })
            .is_err());
        e.apply(Action::Voice {
            enabled: true,
            ticket: next,
        })
        .unwrap();
        assert!(render(&mut e).mic > 0.);
        assert!(!e.status.sharing());
        e.apply(music(next)).unwrap();
        event(&mut e, DemoEvent::Conflict);
        assert_eq!(e.status.call.as_ref().unwrap().phase, CallPhase::Conflict);
        assert!(!e.status.sharing());
        assert_eq!(render(&mut e).mix, 0.);
        assert!(e.apply(music(next)).is_err());
    }

    #[test]
    fn stop_invalidates_every_action_and_restores_manual_gains() {
        let mut e = Engine::default();
        e.mixer.gains(17, 23);
        e.apply(Action::Rehearse).unwrap();
        let ticket = connect(&mut e);
        e.apply(music(ticket)).unwrap();
        e.apply(Action::Gains {
            app: 0,
            mic: 0,
            test: true,
        })
        .unwrap();
        e.apply(Action::Stop).unwrap();
        e.apply(Action::Gains {
            app: 100,
            mic: 100,
            test: true,
        })
        .unwrap();
        assert!(e.watch.is_none() && !e.status.active() && e.status.call.is_none());
        assert!(e.apply(music(ticket)).is_err());
        for _ in 0..BLOCK * 2 {
            e.mixer.push_app([1.; 2]);
            e.mixer.push_mic([1.; 2]);
        }
        let levels = e.mixer.render(&mut [[0.; 2]; BLOCK]);
        assert_eq!((levels.app, levels.mic), (0.17, 0.23));
        e.apply(Action::Rehearse).unwrap();
        assert_ne!(ticket, connect(&mut e));
        assert!(e.apply(music(ticket)).is_err());
    }

    #[test]
    fn late_unmute_cannot_override_tray_mute_or_cross_standby_sessions() {
        let mut e = Engine::default();
        let enable = |ticket| Action::Voice {
            ticket,
            enabled: true,
        };
        let current = |e: &Engine| e.status.call.as_ref().unwrap().ticket;
        e.apply(Action::Rehearse).unwrap();
        let first = current(&e);
        e.apply(Action::Mute).unwrap();
        let muted = current(&e);
        assert_ne!(muted, first);
        for stale in [0, first] {
            assert!(e.apply(enable(stale)).is_err());
        }
        e.apply(Action::Stop).unwrap();
        e.apply(Action::Rehearse).unwrap();
        e.apply(Action::Mute).unwrap();
        assert!(e.apply(enable(muted)).is_err());
        e.apply(enable(current(&e))).unwrap();
        let ready = connect(&mut e);
        e.apply(Action::Mute).unwrap();
        let paused = current(&e);
        assert!(e.apply(enable(ready)).is_err());
        assert!(e.apply(music(ready)).is_err());
        assert_eq!(render(&mut e).mix, 0.);
        event(&mut e, DemoEvent::Conflict);
        assert!(e.apply(enable(current(&e))).is_err());
        event(&mut e, DemoEvent::HangUp);
        assert!(e.apply(enable(paused)).is_err());
        assert!(!e.status.call.as_ref().unwrap().voice_enabled);
        assert!(e.mic.is_none() && e.output.is_none());
    }

    #[test]
    fn stopping_wakes_a_waiting_controller_and_cancels_pending_activation() {
        let c = Controller::new().unwrap();
        for _ in 0..32 {
            c.dispatch(Action::Rehearse).unwrap();
            c.dispatch(Action::DemoCall {
                event: DemoEvent::Connect,
            })
            .unwrap();
            assert!(!c.dispatch(Action::Stop).unwrap().active());
        }
        std::thread::sleep(Duration::from_millis(170));
        assert!(!c.status().active());
    }
}
