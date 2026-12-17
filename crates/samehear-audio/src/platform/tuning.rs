//! Audio adaptation is separate from permission to share. A reader sample
//! can change coefficients only. It never opens a device or changes a route.
use super::{Duration, Engine, Instant};
use crate::{CallClient, CallPhase, LineUse, MusicMode};

const FRESH: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
struct Sample {
    session: u32,
    at: Instant,
    client: Option<CallClient>,
}

// All observations are now delivered directly to the audio owner.
#[derive(Default)]
pub(super) struct ReaderSample(Option<Sample>);

impl ReaderSample {
    pub(super) fn observe(&mut self, session: u32, at: Instant, usage: &LineUse) {
        let last = &mut self.0;
        if last.is_some_and(|v| v.at > at) {
            return;
        }
        let client = match usage {
            LineUse::Recognized { client } => CallClient::from_label(client),
            _ => None,
        };
        *last = Some(Sample {
            session,
            at,
            client,
        });
    }

    fn client(&self, session: u32) -> Option<CallClient> {
        let last = self.0?;
        (session != 0 && last.session == session && last.at.elapsed() < FRESH)
            .then_some(last.client)
            .flatten()
    }
}

impl Engine {
    pub(super) fn select_sound(&mut self, client: Option<CallClient>, active: bool) {
        let mode = if active && self.call_music {
            self.music_preferences.resolve(client)
        } else {
            MusicMode::Original
        };
        self.mixer.set_music_mode(mode);
        self.status.music_client = if active { client } else { None };
        self.status.music_mode = active.then(|| self.mixer.effective_mode());
    }

    pub(super) fn refresh_sound(&mut self) {
        // Local audition takes a one-shot copy of the requested client.
        if self.status.audition.is_some() {
            return;
        }
        let real = !self.status.checking && !self.status.simulated() && self.status.cable.is_some();
        if let Some(call) = &self.status.call {
            let live = real
                && call.phase == CallPhase::Ready
                && self.watch.as_ref().is_some_and(|w| w.live());
            self.select_sound(call.client.and_then(CallClient::from_label), live);
        } else {
            let current = self.status.manual_session;
            // Protect the very first packet. No reader is trusted until the
            // corresponding virtual output is actually ready.
            let active = real && current != 0 && self.status.manual_pause.is_none();
            let client = if active && !self.status.output_pending {
                self.readers.client(current)
            } else {
                None
            };
            self.select_sound(client, active);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, CallSource, MusicPreferences};

    #[test]
    fn native_observer_tracks_only_current_single_reader_and_expires() {
        let mut e = Engine {
            call_music: true,
            ..Engine::default()
        };
        e.status.cable = Some("simulated endpoint id".into());
        e.status.manual_session = 42;
        let now = Instant::now();
        e.readers.observe(
            42,
            now - Duration::from_secs(4),
            &LineUse::Recognized { client: "微信" },
        );
        e.refresh_sound();
        assert_eq!(e.status.music_mode, Some(MusicMode::Protect));
        for client in ["微信", "QQ", "Oopz", "Discord", "微信"] {
            e.readers
                .observe(42, Instant::now(), &LineUse::Recognized { client });
            e.refresh_sound();
            assert_eq!(e.status.music_client, CallClient::from_label(client));
            assert_eq!(
                e.status.music_mode,
                Some(if client == "微信" {
                    MusicMode::Lift
                } else {
                    MusicMode::Protect
                })
            );
        }
        e.readers.observe(42, now, &LineUse::Idle);
        e.refresh_sound();
        assert_eq!(e.status.music_client, Some(CallClient::Wechat));
        e.status.manual_session = 43;
        e.refresh_sound();
        assert_eq!(e.status.music_client, None);
        for stale in [
            LineUse::Unknown,
            LineUse::Idle,
            LineUse::Multiple,
            LineUse::Disconnected,
            LineUse::Unavailable,
        ] {
            e.readers
                .observe(43, Instant::now(), &LineUse::Recognized { client: "微信" });
            e.refresh_sound();
            assert_eq!(e.status.music_mode, Some(MusicMode::Lift));
            e.readers.observe(43, Instant::now(), &stale);
            e.refresh_sound();
            assert_eq!(e.status.music_client, None);
            assert_eq!(e.status.music_mode, Some(MusicMode::Protect));
        }
        e.stop();
        assert!(!e.status.active());
        assert!(e.status.music_mode.is_none() && e.output.is_none() && e.mic.is_none());
    }

    #[test]
    fn actual_mixer_follows_manual_reader_changes_without_restarting() {
        use crate::BLOCK;
        let mut e = Engine {
            call_music: true,
            ..Engine::default()
        };
        e.status.cable = Some("test endpoint".into());
        e.status.manual_session = 104;
        e.mixer.gains(100, 100);
        e.mixer.reset();
        let mut last = 0.;
        for (reader, lift) in [
            (LineUse::Recognized { client: "微信" }, true),
            (LineUse::Recognized { client: "Oopz" }, false),
            (LineUse::Recognized { client: "微信" }, true),
            (LineUse::Multiple, false),
        ] {
            e.readers.observe(104, Instant::now(), &reader);
            e.refresh_sound();
            let mut block = [[0.; 2]; BLOCK];
            for _ in 0..100 {
                for _ in 0..BLOCK {
                    e.mixer.push_app([0.015; 2]);
                    e.mixer.push_mic([0., 0.1]);
                }
                e.mixer.render(&mut block);
                for [a, b] in block {
                    if a > 0. {
                        assert!((b - a - 0.1).abs() < 1e-6);
                        if last > 0. {
                            assert!((a - last).abs() < 1e-5);
                        }
                        last = a;
                    }
                }
            }
            assert_eq!(e.status.manual_session, 104);
            assert_eq!((e.mixer.dropped(), e.mixer.app_underruns()), (0, 0));
            if lift {
                assert!(last > 0.019);
            } else {
                assert_eq!(last, 0.015);
            }
        }
    }

    #[test]
    fn changes_in_place_and_master_bypass_never_start_capture() {
        let mut e = Engine::default();
        e.status.manual_session = 1;
        e.status.cable = Some("fake".into());
        e.readers
            .observe(1, Instant::now(), &LineUse::Recognized { client: "QQ" });
        e.apply(Action::CallMusic { enabled: true }).unwrap();
        assert_eq!(e.status.music_mode, Some(MusicMode::Protect));
        let preferences = MusicPreferences {
            qq: Some(MusicMode::Lift),
            ..MusicPreferences::default()
        };
        e.apply(Action::MusicPreferences { preferences }).unwrap();
        assert_eq!(e.status.music_mode, Some(MusicMode::Lift));
        e.apply(Action::Enhance { enabled: true }).unwrap();
        assert_eq!(e.status.music_mode, Some(MusicMode::Protect));
        e.apply(Action::Enhance { enabled: false }).unwrap();
        assert_eq!(e.status.music_mode, Some(MusicMode::Lift));
        e.apply(Action::CallMusic { enabled: false }).unwrap();
        assert_eq!(e.status.music_mode, Some(MusicMode::Original));
        assert!(e.app.is_none() && e.mic.is_none() && e.output.is_none());
        e.stop();
        e.apply(Action::Rehearse).unwrap();
        assert!(e.apply(Action::MusicPreferences { preferences }).is_err());
        assert_eq!(e.status.music_mode, None);
        assert!(e
            .apply(Action::Audition {
                source: CallSource::Demo,
                output: "fake".into(),
                mic: None,
                confirm_mic: false,
                preview_client: Some(CallClient::Wechat)
            })
            .is_err());
    }
}
