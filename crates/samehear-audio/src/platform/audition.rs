//! A single five-second, in-memory clip. The local renderer is created only
//! after all inputs have been released and the user explicitly requests play.
use super::*;
use crate::{AuditionPhase as Phase, AuditionStatus, Frame};

const FRAMES: usize = 5 * RATE as usize;
const EXPIRY: Duration = Duration::from_secs(60);
const START_TIMEOUT: Duration = Duration::from_secs(13);
const BLOCK_TIME: Duration = Duration::from_millis(10);

pub(super) struct Clip {
    samples: Vec<Frame>,
    cursor: usize,
    trailing: usize,
    output: String,
    mic: Option<String>,
    since: Instant,
    opening: Option<Opening>,
    pub(super) speaker: Option<Render>,
}

impl Drop for Clip {
    fn drop(&mut self) {
        self.samples.fill([0.; 2]);
    }
}

impl Clip {
    fn new(output: String, mic: Option<String>) -> Self {
        Self {
            samples: vec![[0.; 2]; FRAMES],
            cursor: 0,
            trailing: 0,
            output,
            mic,
            since: Instant::now(),
            opening: None,
            speaker: None,
        }
    }

    fn position(&self) -> u32 {
        (self.cursor * 1000 / RATE as usize) as u32
    }

    fn record(&mut self, mixer: &mut Mixer, info: &mut AuditionStatus) -> Levels {
        let end = self.cursor + BLOCK;
        let levels = mixer.render(&mut self.samples[self.cursor..end]);
        self.cursor = end;
        info.music_heard |= levels.app > 0.0001;
        info.voice_heard |= levels.mic > 0.001;
        info.elapsed_ms = self.position();
        levels
    }

    fn play(&mut self, frames: &mut [Frame]) {
        let n = frames.len().min(self.samples.len() - self.cursor);
        frames[..n].copy_from_slice(&self.samples[self.cursor..self.cursor + n]);
        self.samples[self.cursor..self.cursor + n].fill([0.; 2]);
        frames[n..].fill([0.; 2]);
        self.cursor += n;
        self.trailing += frames.len() - n;
    }

    fn render(&mut self) -> Result<bool> {
        let mut speaker = self.speaker.take().context("试听设备没有连接")?;
        speaker
            .fill(|out| self.play(out))
            .context("试听设备已断开，请重新选择耳机")?;
        // Wait until one full hardware queue of silence has replaced the tail.
        let done = self.trailing >= speaker.capacity();
        self.speaker = Some(speaker);
        Ok(done)
    }
}

impl Engine {
    pub(super) fn audition_waiting(&self) -> bool {
        self.status
            .audition
            .as_ref()
            .is_some_and(|a| a.phase == Phase::Ready)
    }

    pub(super) fn start_audition(
        &mut self,
        source: CallSource,
        output: String,
        mic: Option<String>,
        confirm_mic: bool,
        preview_client: Option<crate::CallClient>,
    ) -> Result<()> {
        ensure!(
            !self.status.active() && self.audition.is_none(),
            "请先全部停止，再进行本机试听"
        );
        ensure!(
            mic.is_some() == confirm_mic && mic.as_ref().is_none_or(|id| !id.is_empty()),
            "请先确认本次试听使用的麦克风"
        );
        ensure!(!matches!(source, CallSource::Demo), "请选择要试听的声音");
        ensure!(!output.is_empty(), "请先选择试听耳机或扬声器");
        catalog::playback_device(&output).context("请重新选择本机耳机或扬声器")?;
        self.stop();
        // Reuse the validated source selection and normal mix settings. A cable
        // is never supplied, even when the saved route is a voice chat.
        if let Err(err) = self.start_source(source, None) {
            self.stop();
            return Err(err);
        }
        self.prepare_clip(output, mic, preview_client);
        Ok(())
    }

    fn prepare_clip(
        &mut self,
        output: String,
        mic: Option<String>,
        preview_client: Option<crate::CallClient>,
    ) {
        self.last_audition = self.last_audition.wrapping_add(1).max(1);
        self.select_sound(preview_client, true);
        self.status.checking = true;
        self.status.audition = Some(AuditionStatus {
            ticket: self.last_audition,
            phase: Phase::Connecting,
            elapsed_ms: 0,
            with_mic: mic.is_some(),
            music_heard: false,
            voice_heard: false,
        });
        self.audition = Some(Clip::new(output, mic));
    }

    pub(super) fn play_audition(&mut self, ticket: u32) -> Result<()> {
        let info = self.status.audition.as_mut().context("试听已结束")?;
        ensure!(
            info.phase == Phase::Ready && info.ticket == ticket,
            "试听内容已变化，请重新采集"
        );
        let clip = self.audition.as_mut().context("试听已结束")?;
        ensure!(clip.since.elapsed() < EXPIRY, "试听已过期，请重新采集");
        ensure!(
            self.status.cable.is_none()
                && self.status.mic.is_none()
                && self.status.app.is_none()
                && self.status.device.is_none()
                && self.output.is_none(),
            "采集尚未停止"
        );
        clip.opening = Some(Opening::speaker(&clip.output)?);
        clip.cursor = 0;
        clip.since = Instant::now();
        info.phase = Phase::Opening;
        info.elapsed_ms = 0;
        Ok(())
    }

    pub(super) fn pump_audition(&mut self) -> Result<()> {
        let mut clip = self.audition.take().context("试听已取消")?;
        let mut info = self.status.audition.take().context("缺少试听状态")?;
        if matches!(info.phase, Phase::Recording | Phase::Connecting) {
            self.pump_app().context("试听来源已断开，请重新选择")?;
            if self.status.connecting {
                ensure!(
                    clip.since.elapsed() < START_TIMEOUT,
                    "试听来源连接超时，请重新选择"
                );
            } else if let Some(mic) = clip.mic.take() {
                // Do not open the microphone until the selected source is ready.
                self.connect_mic(mic)?;
            } else if let Some(pending) = &self.mic_opening {
                if let Some(mic) = pending.capture(|| true).context("无法连接试听麦克风")?
                {
                    self.mic = Some(mic);
                    self.mic_opening = None;
                    self.status.mic_pending = false;
                }
            }
            if !self.status.connecting && !self.status.mic_pending {
                if info.phase == Phase::Connecting {
                    info.phase = Phase::Recording;
                    clip.since = Instant::now();
                    self.clock = Some(clip.since);
                    // Flush music queued while waiting for a slow microphone.
                    if self.app.is_some() {
                        self.mixer.start_player();
                    } else {
                        self.mixer.clear_app();
                    }
                }
                if let Some(mic) = &mut self.mic {
                    mic.drain(&mut self.mixer).context("试听麦克风已断开")?;
                }
                let now = Instant::now();
                let clock = self.clock.as_mut().context("试听时钟已停止")?;
                ensure!(
                    now.saturating_duration_since(*clock) < Duration::from_millis(500),
                    "试听被中断，请重新采集"
                );
                while now.saturating_duration_since(*clock) >= BLOCK_TIME && clip.cursor < FRAMES {
                    self.peaks.merge(clip.record(&mut self.mixer, &mut info));
                    *clock += BLOCK_TIME;
                }
                if clip.cursor == FRAMES {
                    self.mute();
                    self.unshare();
                    self.mixer.reset();
                    self.clock = None;
                    self.peaks = Levels::default();
                    info.phase = Phase::Ready;
                    clip.since = Instant::now();
                }
            }
        } else {
            match info.phase {
                Phase::Ready => {
                    ensure!(clip.since.elapsed() < EXPIRY, "试听片段已过期，请重新采集")
                }
                Phase::Opening => {
                    if let Some(speaker) = clip
                        .opening
                        .as_ref()
                        .context("试听已取消")?
                        .listen()
                        .context("试听输出已断开，请重新选择耳机")?
                    {
                        clip.opening = None;
                        clip.speaker = Some(speaker);
                        clip.since = Instant::now();
                        info.phase = Phase::Playing;
                    }
                }
                Phase::Playing => {
                    ensure!(
                        clip.since.elapsed() < Duration::from_secs(9),
                        "试听播放超时，请检查耳机"
                    );
                    if clip.render()? {
                        self.stop();
                        return Ok(());
                    }
                    info.elapsed_ms = clip.position();
                }
                _ => unreachable!(),
            }
        }
        self.status.audition = Some(info);
        self.audition = Some(clip);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run only as a child of tests/audition_desktop.py. Zeroes at a
    // verified physical render endpoint. Never accesses a recording device.
    #[test]
    #[ignore = "silent player for the isolated desktop audition test"]
    fn silent_player() -> Result<()> {
        if std::env::var_os("SAMEHEAR_SILENT_AUDITION_CHILD").is_none() {
            return Ok(());
        }
        let _com = Apartment::new()?;
        let mut speaker = Render::probe_output()?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(80) {
            speaker.fill(|block| block.fill([0.; 2]))?;
            speaker.event.wait(10);
        }
        Ok(())
    }

    fn recording() -> Engine {
        let mut e = Engine {
            app: Some(AppCapture::synthetic("player", 0.3)),
            ..Engine::default()
        };
        e.mixer.start_player();
        e.prepare_clip("headphones".into(), None, None);
        e.pump().unwrap();
        e
    }

    #[test]
    fn clip_is_local_exclusive_and_cannot_switch_routes() {
        let mut e = recording();
        assert!(e.status.active() && e.status.checking && !e.status.sharing());
        assert!(e.status.cable.is_none() && e.output.is_none() && e.mic.is_none());
        let ticket = e.status.audition.as_ref().unwrap().ticket;
        for action in [
            Action::Mic {
                id: "real".into(),
                cable: None,
            },
            Action::Test,
            Action::Rehearse,
            Action::PlayAudition { ticket },
            Action::Share {
                id: "fake".into(),
                cable: Some("virtual".into()),
            },
        ] {
            assert!(e.apply(action).is_err());
        }
        e.apply(Action::DiscardAudition { ticket: ticket + 1 })
            .unwrap();
        assert!(e.audition.is_some());
        e.apply(Action::DiscardAudition { ticket }).unwrap();
        assert!(e.audition.is_none() && !e.status.active());
        assert!(e.apply(Action::PlayAudition { ticket }).is_err());
        e.apply(Action::Test).unwrap();
        e.apply(Action::DiscardAudition { ticket }).unwrap();
        assert!(e.status.test);
    }

    #[test]
    fn exact_five_seconds_then_release_sources_and_discard_on_timeout() {
        let mut e = recording();
        for i in 0..500 {
            for _ in 0..BLOCK {
                e.mixer.push_app([0.28, 0.42]);
            }
            // Advance a deterministic clock without a real audio device.
            e.clock = Some(Instant::now() - BLOCK_TIME);
            e.pump().unwrap();
            if i < 499 {
                assert!(e.app.is_some());
            }
        }
        let a = e.status.audition.as_ref().unwrap();
        assert_eq!(a.phase, Phase::Ready);
        assert!(a.music_heard && !a.voice_heard && !a.with_mic);
        assert_eq!(a.elapsed_ms, 5000);
        assert!(e.app.is_none() && e.mic.is_none() && e.output.is_none());
        assert!(e.apply(Action::PlayAudition { ticket: 0 }).is_err());
        let clip = e.audition.as_mut().unwrap();
        assert_eq!(clip.cursor, 240_000);
        clip.since -= EXPIRY;
        assert!(e.pump().is_err());
        assert!(e.audition.is_none());
        e.stop();
        assert!(!e.status.active());
    }

    #[test]
    fn synthetic_mix_matches_reference_and_never_repeats_the_last_packet() {
        let mut clip = Clip::new("mock".into(), None);
        let mut info = AuditionStatus {
            ticket: 1,
            phase: Phase::Recording,
            elapsed_ms: 0,
            with_mic: true,
            music_heard: false,
            voice_heard: false,
        };
        let mut mixer = Mixer::default();
        mixer.gains(45, 60);
        let mut reference = Mixer::default();
        reference.gains(45, 60);
        let mut expected = Vec::new();
        for _ in 0..500 {
            for _ in 0..BLOCK {
                for m in [&mut mixer, &mut reference] {
                    m.push_app([0.35, 0.]);
                    m.push_mic([0., 0.17]);
                }
            }
            let mut out = [[0.; 2]; BLOCK];
            reference.render(&mut out);
            expected.extend_from_slice(&out);
            clip.record(&mut mixer, &mut info);
        }
        assert!(info.music_heard && info.voice_heard);
        assert_eq!(clip.samples, expected);
        clip.cursor = 0;
        let mut got = vec![[1.; 2]; FRAMES + 3072];
        for block in got.chunks_mut(563) {
            clip.play(block)
        }
        assert_eq!(&got[..FRAMES], expected);
        assert!(got[FRAMES..].iter().all(|f| *f == [0.; 2]));
        assert!(clip.samples.iter().all(|f| *f == [0.; 2]));
        assert_eq!(clip.trailing, 3072);
    }

    #[test]
    fn no_implicit_permission_or_capture_after_failure() {
        let mut e = Engine::default();
        for (mic, confirm_mic) in [
            (Some("real".to_string()), false),
            (None, true),
            (Some(String::new()), true),
        ] {
            let error = e
                .apply(Action::Audition {
                    preview_client: None,
                    source: CallSource::Player { id: "demo".into() },
                    output: "speaker".into(),
                    mic,
                    confirm_mic,
                })
                .unwrap_err();
            assert!(error.to_string().contains("确认本次"));
        }
        assert!(!e.status.active() && e.mic_opening.is_none());
        let mut e = recording();
        e.app.as_ref().unwrap().signal_exit();
        assert!(e.pump().is_err());
        e.stop();
        assert!(e.audition.is_none() && !e.status.active());
        let mut e = recording();
        e.apply(Action::Mute).unwrap();
        assert!(e.audition.is_none() && !e.status.active());
    }
}
