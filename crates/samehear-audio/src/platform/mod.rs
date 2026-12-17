mod application;
mod audition;
mod call;
mod catalog;
mod group;
mod manual;
mod native;
mod playback;
pub mod probe;
mod standby;
mod tuning;
pub use standby::inspect_line;
mod voice_check;
use crate::{Action, CallPhase, CallSource, Levels, Mixer, Status, BLOCK, RATE};
use anyhow::{anyhow, ensure, Context, Result};
use application::AppCapture;
pub use catalog::{application_image, inventory};
use native::{Apartment, Capture, ControlWake, Opening, Render};
pub use playback::check_playback;
use std::{
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

type Reply = mpsc::Sender<Result<Status, String>>;
type Mail = (Action, Reply);
const TEST_SECONDS: u8 = 15;

/// One owner for all live audio clients. No raw samples cross the command boundary.
pub struct Controller {
    tx: Option<SyncSender<Mail>>,
    wake: Arc<ControlWake>,
    state: Arc<Mutex<Status>>,
    worker: Option<JoinHandle<()>>,
}

impl Controller {
    pub fn new() -> Result<Self> {
        let state = Arc::new(Mutex::new(Status::default()));
        let shared = state.clone();
        let (tx, rx) = mpsc::sync_channel(32);
        let (ready, started) = mpsc::sync_channel(1);
        let wake = Arc::new(ControlWake::new()?);
        let notify = wake.clone();
        let worker = thread::Builder::new()
            .name("samehear-audio".into())
            .spawn(move || {
                let _com = match Apartment::new() {
                    Ok(x) => x,
                    Err(e) => {
                        let _ = ready.send(Err(e.to_string()));
                        return;
                    }
                };
                let mut engine = Engine::default();
                let _ = ready.send(Ok(()));
                engine.run(rx, shared, &notify);
            })?;
        started.recv()?.map_err(|s| anyhow!(s))?;
        Ok(Self {
            tx: Some(tx),
            wake,
            state,
            worker: Some(worker),
        })
    }

    pub fn status(&self) -> Status {
        if self.worker.as_ref().is_none_or(|t| t.is_finished()) {
            return Status {
                error: Some("音频线程已退出，请重启 SameHear".into()),
                ..Status::default()
            };
        }
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn dispatch(&self, action: Action) -> Result<Status, String> {
        let (tx, rx) = mpsc::channel();
        let stopped = "音频线程不可用，请重启 SameHear";
        self.tx
            .as_ref()
            .ok_or(stopped)?
            .send((action, tx))
            .map_err(|_| stopped)?;
        self.wake.signal();
        rx.recv().map_err(|_| stopped)?
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.tx.take();
        self.wake.signal();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
struct Engine {
    status: Status,
    watch: Option<standby::Watch>,
    manual: Option<standby::Manual>,
    saved_mic: Option<String>,
    // Never reset when clearing old sessions.
    last_ticket: u32,
    last_revision: u32,
    last_manual_session: u32,
    diagnostic: Option<probe::RouteProbe>,
    voice_trial: Option<Instant>,
    audition: Option<audition::Clip>,
    last_audition: u32,
    group: Option<group::Group>,
    playback: Option<playback::Playback>,
    endpoint: Option<Capture>,
    mic: Option<Capture>,
    mic_opening: Option<Opening>,
    output_opening: Option<Opening>,
    app: Option<AppCapture>,
    output: Option<Render>,
    mixer: Mixer,
    call_music: bool,
    readers: tuning::ReaderSample,
    music_preferences: crate::MusicPreferences,
    clock: Option<Instant>,
    test_frame: usize,
    normal_mixer: Option<Mixer>,
    mixed_both: bool,
    peaks: Levels,
}

impl Engine {
    fn snapshot(&self) -> Status {
        let mut s = self.status.clone();
        let (music, voice) = self.mixer.muted();
        s.music_muted =
            music || (!s.tracks.is_empty() && s.tracks.iter().all(|track| track.gain() == 0.));
        s.voice_muted = voice;
        s
    }

    fn run(&mut self, rx: Receiver<Mail>, state: Arc<Mutex<Status>>, wake: &ControlWake) {
        let mut publish = Instant::now();
        let mut previous = Instant::now();
        loop {
            let message = if !self.status.active() {
                match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => break,
                }
            } else {
                if previous.elapsed() > Duration::from_secs(3) {
                    self.stop();
                    self.status.error = Some("系统暂停过久，已停止所有音频。请重新连接。".into());
                    *state.lock().unwrap_or_else(|e| e.into_inner()) = self.snapshot();
                    continue;
                }
                if self.status.manual_pause.is_some() || self.waiting() || self.audition_waiting() {
                    match rx.recv_timeout(Duration::from_millis(35)) {
                        Ok(m) => Some(m),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                    }
                } else {
                    match rx.try_recv() {
                        Ok(m) => Some(m),
                        Err(mpsc::TryRecvError::Disconnected) => break,
                        Err(mpsc::TryRecvError::Empty) => None,
                    }
                }
            };
            previous = Instant::now();
            let received = message.is_some();
            if let Some((action, respond)) = message {
                let result = self.apply(action).map_err(|err| format!("{err:#}"));
                self.close_idle();
                *state.lock().unwrap_or_else(|e| e.into_inner()) = self.snapshot();
                let _ = respond.send(result.map(|_| self.snapshot()));
                if !self.status.active() {
                    continue;
                }
            }
            if let Err(err) = self.pump() {
                self.stop();
                self.status.error = Some(format!("{err:#}"));
            }
            self.close_idle();
            if publish.elapsed() >= Duration::from_millis(50) || !self.status.active() {
                if self.status.manual_session != 0 {
                    self.refresh_sound();
                }
                self.status.levels = std::mem::take(&mut self.peaks);
                self.status.adjustment_db = self.mixer.adjustment_db();
                self.status.ducking_db = if self.status.sharing()
                    || self.voice_trial.is_some()
                    || self.audition.is_some()
                {
                    self.mixer.ducking_db()
                } else {
                    0.
                };
                self.status.app_underruns =
                    self.mixer.app_underruns() + self.group.as_ref().map_or(0, |g| g.underruns());
                self.status.dropped = self.mixer.dropped()
                    + self.app.as_ref().map_or(0, |c| c.dropped)
                    + self.group.as_ref().map_or(0, |g| g.dropped);
                self.status.gaps = self.app.as_ref().map_or(0, |c| c.gaps)
                    + self.endpoint.as_ref().map_or(0, |c| c.gaps)
                    + self.output.as_ref().map_or(0, |c| c.gaps)
                    + self.group.as_ref().map_or(0, |g| g.gaps)
                    + self.mic.as_ref().map_or(0, |c| c.gaps);
                if let Ok(mut public) = state.try_lock() {
                    *public = self.snapshot();
                } else if !self.status.active() {
                    *state.lock().unwrap_or_else(|e| e.into_inner()) = self.snapshot();
                }
                publish = Instant::now();
            }
            // If several commands share a wakeup, check the queue again after
            // each pump. Never hold off rendering while draining a burst.
            if !received
                && self.status.active()
                && self.status.manual_pause.is_none()
                && !self.waiting()
                && !self.audition_waiting()
            {
                let event = self
                    .output
                    .as_ref()
                    .or_else(|| self.audition.as_ref()?.speaker.as_ref())
                    .map(|out| &out.event)
                    .or_else(|| {
                        self.mic
                            .as_ref()
                            .or(self.endpoint.as_ref())
                            .map(|input| &input.event)
                    });
                wake.wait(event);
            }
        }
        self.stop();
    }

    fn open_output(&mut self, cable: Option<String>) -> Result<()> {
        ensure!(!self.status.simulated(), "请先停止模拟");
        if self.status.active()
            || self.manual.is_some()
            || self.output.is_some()
            || self.output_opening.is_some()
        {
            ensure!(self.status.cable == cable, "先停止所有声音，再切换输出模式");
            return Ok(());
        }
        if let Some(id) = cable.as_deref() {
            let guard = standby::Manual::start(id.to_owned())?;
            self.output_opening = Some(Opening::cable(id, None)?);
            self.manual = Some(guard);
            self.status.output_pending = true;
            self.last_manual_session = self.last_manual_session.wrapping_add(1).max(1);
            self.status.manual_session = self.last_manual_session;
        }
        self.status.cable = cable;
        self.clock = Some(Instant::now());
        Ok(())
    }

    fn connect_mic(&mut self, id: String) -> Result<()> {
        self.mic_opening = Some(Opening::microphone(&id)?);
        self.status.mic_pending = true;
        self.status.mic = Some(id);
        Ok(())
    }

    fn poll_devices(&mut self) -> Result<()> {
        if let Some(pending) = &self.output_opening {
            if let Some(output) = pending
                .render()
                .context("无法连接虚拟声卡，请检查 VB-CABLE")?
            {
                self.output = Some(output);
                self.output_opening = None;
                self.status.output_pending = false;
                // Never forward samples collected before the virtual output was ready.
                if self.app.is_some() {
                    self.mixer.start_player();
                } else {
                    self.mixer.clear_app();
                }
                self.mixer.clear_mic();
            }
        }
        if let Some(pending) = &self.mic_opening {
            if self.status.output_pending {
                return Ok(());
            }
            let live = || {
                self.watch.as_ref().is_none_or(standby::Watch::live)
                    && self
                        .manual
                        .as_ref()
                        .is_none_or(standby::Manual::can_capture)
            };
            let result = pending.capture(live);
            if self.manual.as_ref().is_some_and(|m| !m.can_capture()) {
                // Keep the original mic id in the paused plan even if a
                // notification cancelled an in-flight Start on this thread.
                drop(result);
                return self.refresh_manual();
            }
            match result {
                Ok(Some(mic)) => {
                    self.mic = Some(mic);
                    self.mic_opening = None;
                    self.status.mic_pending = false;
                    if self.voice_trial.is_some() {
                        let now = Instant::now();
                        self.voice_trial = Some(now);
                        self.clock = Some(now);
                    }
                }
                Ok(None) => (),
                Err(err) if self.watch.is_none() && self.voice_trial.is_none() => {
                    self.mute();
                    self.status.error =
                        Some(format!("无法打开麦克风，请检查输入设备及权限。{err:#}"));
                }
                Err(err) => return Err(err.context("无法接通麦克风，请检查设备及权限")),
            }
        }
        Ok(())
    }

    fn close_output(&mut self) {
        self.manual = None;
        self.saved_mic = None;
        self.status.manual_line = None;
        self.status.manual_pause = None;
        self.status.manual_session = 0;
        self.output_opening = None;
        self.status.output_pending = false;
        self.output = None;
    }

    fn apply(&mut self, action: Action) -> Result<()> {
        if self.status.manual_pause.is_some() {
            if matches!(action, Action::Mute | Action::Unshare) {
                // A queued stop always wins, even when the reader just changed.
                self.stop();
                return Ok(());
            }
            ensure!(
                matches!(
                    action,
                    Action::Stop
                        | Action::ResumeManual { .. }
                        | Action::Gains { .. }
                        | Action::Enhance { .. }
                        | Action::Ducking { .. }
                        | Action::MusicPreferences { .. }
                        | Action::CallMusic { .. }
                ),
                "接入已变化，请先恢复或全部停止"
            );
        }
        if self.audition.is_some() && matches!(action, Action::Mute | Action::Unshare) {
            self.stop();
            return Ok(());
        }
        if self.voice_trial.is_some() && matches!(action, Action::Mute) {
            self.stop();
            return Ok(());
        }
        ensure!(
            !self.status.checking
                || matches!(
                    action,
                    Action::Stop | Action::PlayAudition { .. } | Action::DiscardAudition { .. }
                ),
            "本机测试中，请先停止测试"
        );
        if self.watch.is_some() {
            ensure!(
                !matches!(
                    action,
                    Action::Share { .. }
                        | Action::ShareGroup { .. }
                        | Action::ShareMix { .. }
                        | Action::ShareDevice { .. }
                        | Action::Mic { .. }
                ),
                "待机期间不能切换到手动采集"
            );
        }
        let extended = matches!(action, Action::CheckContinuity { .. });
        match action {
            Action::Audition {
                source,
                output,
                mic,
                preview_client,
                confirm_mic,
            } => {
                return self.start_audition(source, output, mic, confirm_mic, preview_client);
            }
            Action::PlayAudition { ticket } => return self.play_audition(ticket),
            Action::DiscardAudition { ticket } => {
                if self
                    .status
                    .audition
                    .as_ref()
                    .is_some_and(|a| a.ticket == ticket)
                {
                    self.stop();
                }
                return Ok(());
            }
            Action::Standby {
                mic,
                cable,
                recording_id,
                confirmed,
            } => {
                ensure!(
                    confirmed && !self.status.active(),
                    "请先停止所有声音，再确认按需开麦"
                );
                self.start_call(standby::Watch::start(standby::Route {
                    mic,
                    cable,
                    recording_id,
                })?)?;
            }
            Action::Rehearse => {
                ensure!(!self.status.active(), "请先停止所有声音，再进行演练");
                self.start_call(standby::Watch::demo())?;
            }
            Action::DemoCall { event } => {
                self.watch
                    .as_mut()
                    .context("请先进入模拟通话")?
                    .simulate(event)?;
                self.refresh_call()?;
            }
            Action::Voice { ticket, enabled } => self.set_voice(ticket, enabled)?,
            Action::CallShare { ticket, source } => self.share_call(ticket, source)?,
            Action::SwitchSource {
                revision,
                ticket,
                source,
            } => {
                self.verify_source(revision, ticket)?;
                if let (Some(group), CallSource::Mix { tracks }) = (&mut self.group, &source) {
                    if group.update(tracks)? {
                        self.mixer.clear_app();
                    }
                    group.describe(&mut self.status);
                    self.bump_revision();
                } else {
                    ensure!(!matches!(source, CallSource::Demo), "请先进入模拟通话");
                    let cable = self.status.cable.clone();
                    self.unshare();
                    if let Err(err) = self.start_source(source, cable) {
                        self.release_unused_output();
                        self.status.error = Some(format!("原分享已停止。{err:#}"));
                        return Err(err);
                    }
                }
            }
            Action::SetTrack {
                revision,
                ticket,
                track,
            } => {
                self.verify_source(revision, ticket)?;
                let group = self.group.as_mut().context("请先选择多个应用")?;
                if group.set_track(&track)? {
                    self.mixer.clear_app();
                }
                group.describe(&mut self.status);
                return Ok(());
            }
            Action::Enhance { enabled } => {
                ensure!(!self.status.simulated(), "请先停止模拟");
                self.mixer.enhance_music(enabled);
                self.refresh_sound();
                return Ok(());
            }
            Action::CallMusic { enabled } => {
                ensure!(!self.status.simulated(), "请先停止模拟");
                self.call_music = enabled;
                self.refresh_sound();
                return Ok(());
            }
            Action::MusicPreferences { preferences } => {
                ensure!(!self.status.simulated(), "请先停止模拟");
                self.music_preferences = preferences;
                self.refresh_sound();
                return Ok(());
            }
            Action::Ducking { enabled } => {
                ensure!(!self.status.simulated(), "请先停止模拟");
                self.mixer.duck_music(enabled);
                return Ok(());
            }
            Action::CheckMic { mic, confirmed } => {
                ensure!(
                    confirmed && !mic.is_empty() && !self.status.active(),
                    "请先停止其他音频，再确认本机试麦"
                );
                self.start_voice_check(mic)?;
                return Ok(());
            }
            Action::CheckContinuity { cable } | Action::Diagnose { cable: Some(cable) } => {
                ensure!(!self.status.active(), "请先停止所有声音，再检测通话音频");
                self.status = Status::default();
                self.diagnostic = Some(probe::RouteProbe::start(&cable, extended)?);
                self.status.checking = true;
                self.status.connecting = true;
                self.status.check_remaining = if extended { 31 } else { 0 };
                self.status.cable = Some(cable);
                return Ok(());
            }
            Action::Diagnose { cable: None } => {
                ensure!(!self.status.active(), "请先停止所有声音，再检测通话音频");
                self.status = Status {
                    report: Some(crate::quality::simulate()),
                    ..Status::default()
                };
                return Ok(());
            }
            Action::Gains { app, mic, test } => {
                // A delayed slider update must not carry test volume into a call.
                if test == self.status.simulated() {
                    self.mixer.gains(app, mic);
                } else if !test {
                    if let Some(normal) = &mut self.normal_mixer {
                        normal.gains(app, mic);
                    }
                }
                return Ok(());
            }
            Action::Stop => self.stop(),
            Action::ResumeManual { ticket } => self.resume_manual(ticket)?,
            Action::Test => {
                ensure!(!self.status.active(), "请先停止采集，再运行本机自测");
                self.normal_mixer = Some(std::mem::take(&mut self.mixer));
                self.test_frame = 0;
                self.mixed_both = false;
                self.status.test = true;
                self.status.test_remaining = TEST_SECONDS;
                self.clock = Some(Instant::now());
            }
            Action::Share { id, cable } => self.start_source(CallSource::Player { id }, cable)?,
            Action::ShareGroup { ids, cable } => {
                self.start_source(CallSource::Group { ids }, cable)?
            }
            Action::ShareMix { tracks, cable } => {
                self.start_source(CallSource::Mix { tracks }, cable)?
            }
            Action::ShareDevice {
                id,
                cable,
                confirmed,
            } => self.start_source(CallSource::Device { id, confirmed }, cable)?,
            Action::Unshare => {
                self.unshare();
                self.release_unused_output();
                self.invalidate_commands()?;
            }
            Action::Mic { id, cable } => {
                ensure!(self.status.mic.is_none(), "请先关闭已连接的麦克风");
                self.open_output(cable)?;
                self.connect_mic(id)?;
            }
            Action::Mute => {
                if self.status.call.is_some() {
                    self.set_voice(0, false)?;
                } else {
                    self.mute();
                }
            }
        }
        self.status.error = None;
        self.status.voice_check = None;
        self.status.test_passed = None;
        self.status.report = None;
        Ok(())
    }

    // A queued change can only edit the share which was visible when the
    // user opened the picker. A stopped share has no editable revision.
    fn verify_source(&self, revision: u32, ticket: Option<u32>) -> Result<()> {
        ensure!(
            revision != 0
                && self.status.revision == revision
                && self.status.sharing()
                && !self.status.simulated()
                && self.status.call.as_ref().map(|c| c.ticket) == ticket
                && !self.waiting()
                && self.watch.as_ref().is_none_or(standby::Watch::live),
            "分享已变化，请重新选择来源"
        );
        Ok(())
    }

    fn bump_revision(&mut self) {
        self.last_revision = self.last_revision.wrapping_add(1).max(1);
        self.status.revision = self.last_revision;
    }

    fn start_source(&mut self, source: CallSource, cable: Option<String>) -> Result<()> {
        ensure!(
            !self.status.simulated() && !self.status.sharing(),
            "请先停止模拟或分享"
        );
        match source {
            CallSource::Player { id } => {
                let (process, app) = catalog::lookup_app(&id)?;
                self.open_output(cable)?;
                self.app = Some(AppCapture::new(process)?);
                self.mixer.start_player();
                self.status.app = Some(app);
                self.status.connecting = true;
            }
            CallSource::Group { ids } => {
                let tracks = ids
                    .into_iter()
                    .map(|id| crate::Track {
                        id,
                        volume: 100,
                        muted: false,
                    })
                    .collect();
                return self.start_source(CallSource::Mix { tracks }, cable);
            }
            CallSource::Mix { tracks } => {
                let group = group::Group::new(&tracks)?;
                self.open_output(cable)?;
                group.describe(&mut self.status);
                self.group = Some(group);
                self.status.connecting = true;
            }
            CallSource::Device { id, confirmed } => {
                ensure!(confirmed && !id.is_empty(), "请先确认要包含的设备声音");
                ensure!(
                    cable.as_deref() != Some(id.as_str()),
                    "不能共享通话输出设备"
                );
                let (_, device) = catalog::playback_device(&id)?;
                self.open_output(cable)?;
                self.playback = Some(playback::Playback::new(id)?);
                self.status.device = Some(device);
                self.status.connecting = true;
            }
            CallSource::Demo => anyhow::bail!("请先进入模拟通话"),
        }
        self.refresh_sound();
        self.bump_revision();
        Ok(())
    }

    fn unshare(&mut self) {
        if let Some(call) = self.status.call.as_mut() {
            call.demo_music = false;
        }
        self.playback = None;
        self.status.device = None;
        self.group = None;
        self.status.members.clear();
        self.status.tracks.clear();
        self.status.revision = 0;
        self.app = None;
        self.endpoint = None;
        self.mixer.clear_app();
        self.status.app_underruns = 0;
        self.status.adjustment_db = 0.;
        self.status.ducking_db = 0.;
        self.status.app = None;
        self.status.connecting = false;
        self.status.levels.app = 0.;
        self.peaks.app = 0.;
    }

    fn mute(&mut self) {
        self.mic_opening = None;
        self.status.mic_pending = false;
        self.mic = None;
        self.mixer.clear_mic();
        self.status.mic = None;
        self.status.levels.mic = 0.;
        self.peaks.mic = 0.;
    }

    fn close_idle(&mut self) {
        if !self.status.active() {
            self.close_output();
            self.status.cable = None;
            self.refresh_sound();
            self.clock = None;
            self.mixer.reset();
            self.peaks = Levels::default();
            self.status.levels = Levels::default();
        }
    }

    fn stop(&mut self) {
        self.audition = None;
        self.voice_trial = None;
        self.watch = None;
        self.diagnostic = None;
        self.unshare();
        self.mute();
        if let Some(normal) = self.normal_mixer.take() {
            self.mixer = normal;
        }
        self.status = Status::default();
        self.close_idle();
    }

    fn pump_app(&mut self) -> Result<()> {
        if let Some(playback) = &mut self.playback {
            let device = self.status.device.as_ref().context("播放设备已断开")?;
            playback.pump(&device.id, &mut self.endpoint, &mut self.mixer)?;
            self.status.connecting = self.endpoint.is_none();
            return Ok(());
        }
        if let Some(group) = &mut self.group {
            let before = self.status.members.len();
            group.pump(&mut self.mixer, &mut self.status)?;
            if self.status.members.len() != before {
                self.bump_revision();
            }
            return Ok(());
        }
        if let Some(c) = self.app.as_mut() {
            c.read(|frame| self.mixer.push_app(frame))?;
            self.status.connecting = !c.ready;
        }
        Ok(())
    }

    fn pump(&mut self) -> Result<()> {
        if self.audition.is_some() {
            return self.pump_audition();
        }
        if self.voice_trial.is_some() && self.status.mic_pending {
            self.poll_devices()?;
            return Ok(());
        }
        if let Some(started) = self.voice_trial {
            return self.pump_voice_check(started);
        }
        if let Some(check) = &mut self.diagnostic {
            if let Some(report) = check.poll().context("虚拟麦克风检测中断")? {
                self.stop();
                self.status.report = Some(report);
            } else {
                self.status.connecting = check.connecting();
                self.status.check_remaining = check.remaining();
            }
            return Ok(());
        }
        if self.watch.is_some() && !self.refresh_call()? {
            return Ok(());
        }
        self.refresh_manual()?;
        if self.status.manual_pause.is_some() {
            return Ok(());
        }
        self.poll_devices()?;
        if self.status.manual_pause.is_some() {
            return Ok(());
        }
        if let Err(err) = self.pump_app() {
            let source = if self.status.device.is_some() {
                "系统声音"
            } else {
                "应用声音"
            };
            self.unshare();
            self.status.error = Some(format!("{source}已停止。{err:#}"));
        }
        if let Some(mic) = self.mic.as_mut() {
            if let Err(err) = mic.drain(&mut self.mixer) {
                if self.watch.is_some() {
                    return Err(err.context("麦克风已断开，已退出待机"));
                }
                self.mute();
                self.status.error = Some(format!("麦克风已断开。{err:#}"));
            }
        }
        self.release_unused_output();
        if !self.status.active() || self.watch.as_ref().is_some_and(|w| !w.live()) {
            return Ok(());
        }
        let may_send = self.manual_can_send();
        if let Some(output) = &mut self.output {
            output
                .fill(|buffer| {
                    for block in buffer.chunks_mut(BLOCK) {
                        self.peaks.merge(self.mixer.render(block));
                    }
                    if !may_send
                        || self.manual.as_ref().is_some_and(|g| !g.live())
                        || self.watch.as_ref().is_some_and(|w| !w.live())
                    {
                        buffer.fill([0.; 2]);
                    }
                })
                .context("虚拟输出已断开，已停止所有声音")?;
        } else {
            // Preview runs against the monotonic clock, never a speaker.
            let now = Instant::now();
            let mut clock = self.clock.unwrap_or(now);
            if now.saturating_duration_since(clock) > Duration::from_millis(100) {
                clock = now - Duration::from_millis(10);
            }
            while now.saturating_duration_since(clock) >= Duration::from_millis(10) {
                if self.status.simulated() {
                    let music = self.status.test || self.status.sharing();
                    let voice = self.status.test
                        || self.status.call.as_ref().is_some_and(|c| c.voice_enabled);
                    for i in self.test_frame..self.test_frame + BLOCK {
                        let t = i as f32 / RATE as f32;
                        let a = (std::f32::consts::TAU * 440. * t).sin()
                            * (0.50 + 0.32 * (4.5 * t).cos());
                        let m = (std::f32::consts::TAU * 180. * t).sin()
                            * 0.46
                            * (7.0 * t).sin().max(0.);
                        if music {
                            self.mixer.push_app([a; 2]);
                        }
                        if voice {
                            self.mixer.push_mic([m; 2]);
                        }
                    }
                    self.test_frame = (self.test_frame + BLOCK) % (RATE as usize * 60);
                }
                let levels = self.mixer.render(&mut [[0.; 2]; BLOCK]);
                self.peaks.merge(levels);
                if self.status.test {
                    self.mixed_both |= levels.app > 0. && levels.mic > 0. && levels.mix > 0.;
                    self.status.test_remaining =
                        TEST_SECONDS - (self.test_frame / RATE as usize) as u8;
                    if self.status.test_remaining == 0 {
                        self.stop();
                        self.status.test_passed = Some(self.mixed_both);
                        return Ok(());
                    }
                }
                clock += Duration::from_millis(10);
            }
            self.clock = Some(clock);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostics_are_exclusive_and_never_fall_back() {
        let mut e = Engine::default();
        e.apply(Action::Test).unwrap();
        assert!(e.apply(Action::Diagnose { cable: None }).is_err());
        e.apply(Action::Stop).unwrap();
        e.apply(Action::Diagnose { cable: None }).unwrap();
        let report = e.status.report.as_ref().unwrap();
        assert!(report.simulated && report.problem.is_none());
        assert!(!e.status.active() && e.output.is_none() && e.mic.is_none());
        e.status.checking = true;
        assert!(e
            .apply(Action::Mic {
                id: "invalid".into(),
                cable: None
            })
            .is_err());
        assert!(e.apply(Action::Test).is_err());
        e.apply(Action::Stop).unwrap();
        assert!(!e.status.checking && e.status.report.is_none());
        let c = Controller::new().unwrap();
        let pending = c
            .dispatch(Action::Diagnose {
                cable: Some("not-a-cable".into()),
            })
            .unwrap();
        assert!(pending.checking && pending.connecting && pending.mic.is_none());
        let until = Instant::now() + Duration::from_secs(5);
        while c.status().checking && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(c.status().error.is_some());
        assert!(!c.status().active() && c.status().report.is_none());
    }
    #[test]
    fn test_gains_are_discarded_even_if_an_update_arrives_after_stop() {
        let mut e = Engine::default();
        e.apply(Action::Gains {
            app: 25,
            mic: 0,
            test: false,
        })
        .unwrap();
        e.close_idle();
        e.apply(Action::Test).unwrap();
        let adjustment = Action::Gains {
            app: 0,
            mic: 100,
            test: true,
        };
        e.apply(adjustment.clone()).unwrap();
        e.apply(Action::Stop).unwrap();
        e.apply(adjustment).unwrap();
        assert!(e.status.test_passed.is_none());
        for _ in 0..BLOCK * 2 {
            e.mixer.push_app([0.8; 2]);
            e.mixer.push_mic([0.4; 2]);
        }
        let levels = e.mixer.render(&mut [[0.; 2]; BLOCK]);
        assert_eq!(levels.app, 0.2);
        assert_eq!(levels.mic, 0.);
        assert_eq!(levels.mix, 0.2);
    }

    #[test]
    fn test_completion_requires_both_generated_sources() {
        for muted in [false, true] {
            let mut e = Engine::default();
            e.apply(Action::Test).unwrap();
            assert_eq!(e.status.test_remaining, 15);
            if muted {
                e.apply(Action::Gains {
                    app: 0,
                    mic: 100,
                    test: true,
                })
                .unwrap();
            }
            // Drive the normal preview clock and jump to the final block.
            e.clock = Some(Instant::now() - Duration::from_millis(60));
            e.pump().unwrap();
            assert_eq!(e.mixed_both, !muted);
            e.test_frame = TEST_SECONDS as usize * RATE as usize - BLOCK;
            e.clock = Some(Instant::now() - Duration::from_millis(10));
            e.pump().unwrap();
            assert_eq!(e.status.test_passed, Some(!muted));
            assert_eq!(e.status.test_remaining, 0);
            assert!(!e.status.active());
            assert!(e.app.is_none() && e.mic.is_none() && e.output.is_none());
        }
    }

    #[test]
    fn local_test_never_uses_devices_and_shutdown_resets_levels() {
        let controller = Controller::new().unwrap();
        assert!(!controller.status().active());
        let s = controller.dispatch(Action::Test).unwrap();
        assert!(s.test && s.mic.is_none() && s.cable.is_none());
        assert!(controller
            .dispatch(Action::Mic {
                id: "invalid".into(),
                cable: None
            })
            .is_err());
        thread::sleep(Duration::from_millis(250));
        assert!(controller.status().levels.mix > 0.);
        controller
            .dispatch(Action::Gains {
                app: 0,
                mic: 0,
                test: true,
            })
            .unwrap();
        thread::sleep(Duration::from_millis(160));
        assert_eq!(controller.status().levels.mix, 0.);
        let end = controller.dispatch(Action::Stop).unwrap();
        assert!(!end.active() && end.levels.mix == 0.);
    }

    #[test]
    fn device_requires_a_confirmed_distinct_live_endpoint() {
        let c = Controller::new().unwrap();
        for (id, cable, confirmed) in [
            ("invalid", None, false),
            ("", None, true),
            ("invalid", Some("invalid".to_string()), true),
            ("missing-playback-id", None, true),
        ] {
            assert!(c
                .dispatch(Action::ShareDevice {
                    id: id.to_string(),
                    cable,
                    confirmed
                })
                .is_err());
            assert!(!c.status().active());
        }
        assert!(
            serde_json::from_str::<Action>(r#"{"type":"shareDevice","id":"a","cable":null}"#)
                .is_err()
        );
    }

    #[test]
    fn stopping_a_simulated_endpoint_keeps_voice_and_discards_device_audio() {
        let mut e = Engine::default();
        e.status.device = Some(crate::Device {
            id: "sim".into(),
            name: "模拟播放端".into(),
            recommended: false,
        });
        e.status.mic = Some("synthetic".into());
        e.status.cable = Some("pair".into());
        e.status.connecting = true;
        for _ in 0..2 * BLOCK {
            e.mixer.push_app([0.25; 2]);
            e.mixer.push_mic([0.1; 2]);
        }
        assert!(e.apply(Action::Test).is_err());
        assert!(e.apply(Action::Diagnose { cable: None }).is_err());
        assert!(e
            .apply(Action::ShareGroup {
                ids: vec![],
                cable: None
            })
            .is_err());
        e.apply(Action::Unshare).unwrap();
        assert!(!e.status.sharing() && !e.status.connecting && e.status.active());
        assert_eq!(e.status.cable.as_deref(), Some("pair"));
        let mut out = [[0.; 2]; BLOCK];
        e.mixer.render(&mut out);
        assert!(out.iter().all(|x| *x == [0.1; 2]));
        e.apply(Action::Stop).unwrap();
        assert!(!e.status.active() && e.status.cable.is_none());
        e.mixer.render(&mut out);
        assert!(out.iter().all(|x| *x == [0.; 2]));
    }

    #[test]
    fn invalid_requests_cannot_start_or_widen_capture() {
        let c = Controller::new().unwrap();
        assert!(c
            .dispatch(Action::Share {
                id: "0-1".into(),
                cable: None
            })
            .is_err());
        let pending = c
            .dispatch(Action::Mic {
                id: "bogus".into(),
                cable: Some("not-a-device".into()),
            })
            .unwrap();
        assert!(pending.output_pending && pending.mic_pending);
        let until = Instant::now() + Duration::from_secs(14);
        while c.status().active() {
            let s = c.status();
            assert!(s.mic.is_none() || s.mic_pending);
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(c.status().error.is_some());
        assert!(!c.status().active());
        assert!(c.status().cable.is_none());
    }

    #[test]
    fn failed_switch_discards_old_source_not_voice_and_rejects_stale_actions() {
        let mut e = Engine::default();
        e.status.device = Some(crate::Device {
            id: "phones".into(),
            name: "mock".into(),
            recommended: false,
        });
        e.status.mic = Some("mock".into());
        e.status.cable = Some("pair".into());
        e.bump_revision();
        let revision = e.status.revision;
        for _ in 0..2 * BLOCK {
            e.mixer.push_app([0.35; 2]);
            e.mixer.push_mic([0.125; 2]);
        }
        let next = |ticket| Action::SwitchSource {
            revision,
            ticket,
            source: CallSource::Player {
                id: "invalid".into(),
            },
        };
        assert!(e.apply(next(Some(1))).is_err());
        assert!(e.status.device.is_some());
        assert!(e.apply(next(None)).is_err());
        assert!(!e.status.sharing());
        assert_eq!(e.status.mic.as_deref(), Some("mock"));
        assert_eq!(e.status.cable.as_deref(), Some("pair"));
        let mut output = [[0.; 2]; BLOCK];
        e.mixer.render(&mut output);
        assert!(output.iter().all(|x| *x == [0.125; 2]));
        e.apply(Action::Stop).unwrap();
        assert!(e.apply(next(None)).is_err());
        e.status.device = Some(crate::Device {
            id: "new".into(),
            name: "mock".into(),
            recommended: false,
        });
        e.bump_revision();
        assert_ne!(e.status.revision, revision);
        assert!(e.apply(next(None)).is_err());
        assert_eq!(e.status.device.unwrap().id, "new");
    }
}
