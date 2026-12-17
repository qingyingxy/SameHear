//! Manual output has the same recording-session notifications as standby,
//! but a new reader cannot restart a suspended route by itself.
use super::{CallSource, Engine, Instant, Levels, Opening};
use crate::ManualPause;
use anyhow::{ensure, Context, Result};

impl Engine {
    pub(super) fn refresh_manual(&mut self) -> Result<()> {
        let Some(guard) = self.manual.as_mut() else {
            return Ok(());
        };
        let reading = guard.poll()?;
        self.readers
            .observe(self.status.manual_session, Instant::now(), &reading.line);
        if self.status.manual_line.as_ref() != Some(&reading.line) {
            self.status.manual_line = Some(reading.line);
        }
        if !reading.paused {
            return Ok(());
        }
        if self.status.manual_pause.is_none() {
            // Release live and pending clients, including group caches. The
            // retained descriptors are only a plan to revalidate on resume.
            self.output = None;
            self.output_opening = None;
            self.status.output_pending = false;
            self.saved_mic = self.status.mic.take();
            self.mute();
            self.app = None;
            self.group = None;
            self.endpoint = None;
            self.playback = None;
            self.status.connecting = false;
            self.status.revision = 0;
            self.status.adjustment_db = 0.;
            self.status.ducking_db = 0.;
            self.mixer.reset();
            self.peaks = Levels::default();
            self.status.levels = Levels::default();
            self.clock = None;
            self.status.manual_pause = Some(ManualPause {
                ticket: None,
                with_mic: self.saved_mic.is_some(),
            });
            self.refresh_sound();
        }

        let old = self.status.manual_pause.as_ref().and_then(|p| p.ticket);
        let ticket = if !reading.resumable {
            None
        } else if reading.changed || old.is_none() {
            Some(self.new_ticket()?)
        } else {
            old
        };
        if let Some(ref mut pause) = self.status.manual_pause {
            pause.ticket = ticket;
        }
        Ok(())
    }

    pub(super) fn resume_manual(&mut self, ticket: u32) -> Result<()> {
        ensure!(
            self.manual.is_some() && self.status.manual_pause.is_some(),
            "没有等待恢复的分享"
        );
        self.refresh_manual()?;
        ensure!(
            self.status.manual_pause.as_ref().and_then(|p| p.ticket) == Some(ticket),
            "接入已变化，请重新确认"
        );
        self.manual.as_mut().context("分享已结束")?.resume()?;
        if let Err(error) = self.reopen_manual() {
            self.stop();
            self.status.error = Some(format!("恢复失败，已停止所有声音。{error:#}"));
            return Err(error);
        }
        Ok(())
    }

    // Keep the original native ids and per-track settings. start_source
    // will revalidate every requested source without guessing replacements.
    pub(super) fn take_manual_source(&mut self) -> Option<CallSource> {
        if let Some(device) = self.status.device.take() {
            Some(CallSource::Device {
                id: device.id,
                confirmed: true,
            })
        } else if !self.status.tracks.is_empty() {
            self.status.members.clear();
            self.status.app = None;
            Some(CallSource::Mix {
                tracks: std::mem::take(&mut self.status.tracks),
            })
        } else {
            self.status
                .app
                .take()
                .map(|app| CallSource::Player { id: app.id })
        }
    }

    fn reopen_manual(&mut self) -> Result<()> {
        let cable = self.status.cable.clone().context("虚拟麦克风已断开")?;
        let source = self.take_manual_source();
        ensure!(
            source.is_some() || self.saved_mic.is_some(),
            "原来的声源已停止"
        );
        self.status.manual_pause = None;
        self.output_opening = Some(Opening::cable(&cable, None)?);
        self.status.output_pending = true;
        self.clock = Some(Instant::now());
        if let Some(source) = source {
            self.start_source(source, Some(cable))?;
        }
        if let Some(id) = self.saved_mic.take() {
            ensure!(self.manual.as_ref().is_some_and(|g| g.live()), "接入已变化");
            self.connect_mic(id)?;
        }
        self.refresh_manual()?;
        Ok(())
    }

    pub(super) fn manual_can_send(&self) -> bool {
        self.status.manual_pause.is_none() && self.manual.as_ref().is_none_or(|g| g.live())
    }
}
