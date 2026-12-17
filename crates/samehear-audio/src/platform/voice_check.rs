//! Bounded microphone check with a synthetic music bus. This path never
//! constructs a render client, opens a player or enters standby.
use super::Engine;
use crate::{Mixer, Status, VoiceCheck, BLOCK, RATE};
use anyhow::{ensure, Context, Result};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(12);
const TICK: Duration = Duration::from_millis(10);

impl VoiceCheck {
    fn tick(&mut self, mixer: &mut Mixer, frame: usize) -> crate::Levels {
        for i in frame..frame + BLOCK {
            let phase = std::f32::consts::TAU * (i % RATE as usize) as f32 / RATE as f32;
            let x = 0.35 * (phase * 440.).sin() + 0.15 * (phase * 660.).sin();
            mixer.push_app([x; 2]);
        }
        let mut discard = [[0.; 2]; BLOCK];
        let levels = mixer.render(&mut discard);
        let db = mixer.ducking_db();
        self.peak = self.peak.max(levels.mic);
        self.limited |= levels.limited;
        self.dropped = mixer.dropped();
        if self.elapsed_ms < 2000 {
            if db > 3. {
                self.early_noise_ms += 10;
            }
        } else if self.elapsed_ms < 8000 {
            if levels.mic > 0.003 && levels.app > 0.04 && levels.mix > 0.01 {
                self.together_ms += 10;
                // The shallowest intentional reduction is now 2 dB.
                if db >= 1.5 {
                    self.ducked_ms += 10;
                }
            }
            self.max_reduction_db = self.max_reduction_db.max(db);
        } else {
            if levels.mic > 0.003 {
                self.late_input_ms += 10;
            }
            if db <= 0.2 && levels.app > 0.15 && self.ducked_ms >= 100 {
                // Keep the longest *continuous* return. A later cough can
                // trigger a new dip without erasing a completed recovery.
                self.recovered_ms += 10;
                self.longest_recovery_ms = self.longest_recovery_ms.max(self.recovered_ms);
            } else {
                self.recovered_ms = 0;
            }
        }
        levels
    }
}

impl Engine {
    pub(super) fn start_voice_check(&mut self, id: String) -> Result<()> {
        ensure!(
            self.output.is_none() && self.mic.is_none() && self.watch.is_none(),
            "试麦前需停止通话输出"
        );
        let started = Instant::now();
        let opening = super::Opening::microphone(&id)?;
        self.normal_mixer = Some(std::mem::take(&mut self.mixer));
        self.mixer.duck_music(true);
        self.status = Status {
            checking: true,
            mic: Some(id),
            mic_pending: true,
            voice_check: Some(VoiceCheck::default()),
            check_remaining: 12,
            ..Status::default()
        };
        self.mic_opening = Some(opening);
        self.voice_trial = Some(started);
        self.clock = Some(Instant::now());
        self.test_frame = 0;
        Ok(())
    }

    pub(super) fn pump_voice_check(&mut self, started: Instant) -> Result<()> {
        ensure!(
            self.output.is_none() && self.status.cable.is_none(),
            "本机试麦禁止发送"
        );
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(started);
        // Bound capture by the monotonic clock, even when the microphone
        // never returns a packet or the webview stops polling. Allow one
        // worker wake interval for closing the WASAPI client.
        if elapsed + TICK >= LIMIT {
            let mut result = self.status.voice_check.take().context("试麦状态已失效")?;
            result.elapsed_ms = elapsed.as_millis().min(12_000) as u32;
            self.stop();
            self.status.voice_check = Some(result);
            return Ok(());
        }
        let mic = self.mic.as_mut().context("试麦设备已断开")?;
        mic.drain(&mut self.mixer)
            .context("试麦中断，麦克风已关闭")?;
        let stats = self.status.voice_check.as_mut().context("试麦状态已失效")?;
        stats.gaps = mic.gaps;
        stats.elapsed_ms = elapsed.as_millis() as u32;
        self.status.check_remaining = 12 - elapsed.as_secs() as u8;
        let mut clock = self.clock.unwrap_or(now);
        if now.saturating_duration_since(clock) > TICK * 10 {
            clock = now - TICK;
        }
        while now.saturating_duration_since(clock) >= TICK {
            self.peaks
                .merge(stats.tick(&mut self.mixer, self.test_frame));
            self.test_frame += BLOCK;
            clock += TICK;
        }
        self.clock = Some(clock);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;
    #[test]
    fn no_confirmation_or_busy_engine_cannot_open_a_mic() {
        let mut e = Engine::default();
        for (mic, confirmed) in [("unconfirmed", false), ("", true)] {
            assert!(e
                .apply(Action::CheckMic {
                    mic: mic.into(),
                    confirmed
                })
                .is_err());
        }
        e.apply(Action::Test).unwrap();
        assert!(e
            .apply(Action::CheckMic {
                mic: "busy".into(),
                confirmed: true
            })
            .is_err());
        assert!(e.status.test && e.mic.is_none() && e.output.is_none());
    }

    #[test]
    fn trial_is_exclusive_and_deadline_or_mute_clears_the_mic_without_ui() {
        for finish in [Action::Stop, Action::Mute, Action::Test] {
            let mut e = Engine {
                voice_trial: Some(Instant::now() - LIMIT),
                ..Engine::default()
            };
            e.status.checking = true;
            e.status.mic = Some("synthetic".into());
            e.status.voice_check = Some(VoiceCheck::default());
            e.normal_mixer = Some(std::mem::take(&mut e.mixer));
            e.mixer.duck_music(true);
            for a in [
                Action::Test,
                Action::Rehearse,
                Action::Ducking { enabled: false },
                Action::Share {
                    id: "x".into(),
                    cable: Some("line".into()),
                },
            ] {
                assert!(e.apply(a).is_err());
            }
            if matches!(finish, Action::Test) {
                e.pump().unwrap();
                assert!(e.status.voice_check.is_some());
            } else {
                e.apply(finish).unwrap();
                assert!(e.status.voice_check.is_none());
            }
            assert!(!e.status.active() && e.voice_trial.is_none() && e.output.is_none());
            assert!(!e.mixer.ducking_enabled() && e.normal_mixer.is_none());
        }
    }

    #[test]
    fn trial_separates_silence_speech_and_continuing_noise() {
        for mode in 0..4 {
            let mut mix = Mixer::default();
            mix.duck_music(true);
            let mut report = VoiceCheck::default();
            for tick in 0..1200 {
                report.elapsed_ms = 10 * tick;
                for i in 0..BLOCK {
                    let x = if mode == 2
                        || (mode == 1 || mode == 3) && (200..800).contains(&tick)
                        || mode == 3 && tick > 1140
                    {
                        (std::f32::consts::TAU * i as f32 * 300. / RATE as f32).sin() * 0.15
                    } else {
                        0.
                    };
                    mix.push_mic([x; 2]);
                }
                report.tick(&mut mix, tick as usize * BLOCK);
            }
            assert_eq!(report.ducked_ms > 5500, mode != 0);
            assert_eq!(report.recovered_ms > 2500, mode == 1);
            assert_eq!(report.longest_recovery_ms > 2200, mode == 1 || mode == 3);
            assert_eq!(report.late_input_ms > 300, mode == 2 || mode == 3);
            assert_eq!(report.early_noise_ms > 1000, mode == 2);
            assert_eq!(report.together_ms > 5500, mode != 0);
            assert!(!report.limited && report.dropped == 0);
        }
    }
}
