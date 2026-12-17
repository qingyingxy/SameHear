//! Local audio engine for SameHear.
mod balance;
mod call_music;
mod ducking;
mod mixer;
mod sound;
pub use sound::{CallClient, MusicMode, MusicPreferences};
pub mod quality;
pub use mixer::{Frame, Levels, Mixer, BLOCK, RATE};
use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod platform;
#[cfg(windows)]
pub use platform::{application_image, check_playback, inspect_line, inventory, probe, Controller};

#[derive(Clone, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Application {
    pub id: String,
    pub pid: u32,
    pub name: String,
    pub active: bool,
    pub browser: bool,
    pub player: bool,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub recommended: bool,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Cable {
    pub id: String,
    pub name: String,
    pub microphone: String,
    pub recording_id: String,
}

/// Recording-session metadata, never a claim that a remote party can hear.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LineUse {
    Idle,
    Recognized { client: &'static str },
    Left { client: &'static str },
    Multiple,
    Unknown,
    Unavailable,
    Disconnected,
}

/// Whether the optional standard VB-CABLE setup can safely be offered.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CableSupport {
    Available,
    Missing,
    Incomplete,
    #[default]
    Unknown,
}

#[derive(Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub apps: Vec<Application>,
    pub microphones: Vec<Device>,
    pub playback: Vec<Device>,
    pub cables: Vec<Cable>,
    pub cable_support: CableSupport,
    pub warning: Option<String>,
}

/// Kept separate from manual commands. A stale standby click must never
/// become an ordinary unguarded share, even if standby was just stopped.
#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CallSource {
    Player { id: String },
    Group { ids: Vec<String> },
    Mix { tracks: Vec<Track> },
    Device { id: String, confirmed: bool },
    Demo,
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub volume: u8,
    pub muted: bool,
}

impl Track {
    pub(crate) fn gain(&self) -> f32 {
        if self.muted {
            0.
        } else {
            self.volume.min(100) as f32 / 100.
        }
    }
}

#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum DemoEvent {
    Connect,
    HangUp,
    Conflict,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CallPhase {
    Checking,
    Waiting,
    Connecting,
    Ready,
    Unsupported,
    Conflict,
    Changed,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CallStatus {
    pub simulated: bool,
    pub phase: CallPhase,
    pub client: Option<&'static str>,
    /// A local counter only. No session, account, or process IDs leave the observer.
    pub ticket: u32,
    pub voice_enabled: bool,
    pub demo_music: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    ResumeManual {
        ticket: u32,
    },
    Audition {
        source: CallSource,
        output: String,
        mic: Option<String>,
        #[serde(default, rename = "previewClient")]
        preview_client: Option<CallClient>,
        #[serde(rename = "confirmMic")]
        confirm_mic: bool,
    },
    PlayAudition {
        ticket: u32,
    },
    DiscardAudition {
        ticket: u32,
    },
    Standby {
        mic: String,
        cable: String,
        #[serde(rename = "recordingId")]
        recording_id: String,
        confirmed: bool,
    },
    Rehearse,
    DemoCall {
        event: DemoEvent,
    },
    CallShare {
        ticket: u32,
        source: CallSource,
    },
    SwitchSource {
        revision: u32,
        ticket: Option<u32>,
        source: CallSource,
    },
    SetTrack {
        revision: u32,
        ticket: Option<u32>,
        track: Track,
    },
    Voice {
        enabled: bool,
        ticket: u32,
    },
    Enhance {
        enabled: bool,
    },
    CallMusic {
        enabled: bool,
    },
    MusicPreferences {
        preferences: MusicPreferences,
    },
    Ducking {
        enabled: bool,
    },
    CheckMic {
        mic: String,
        confirmed: bool,
    },
    Diagnose {
        cable: Option<String>,
    },
    CheckContinuity {
        cable: String,
    },
    Share {
        id: String,
        cable: Option<String>,
    },
    ShareGroup {
        ids: Vec<String>,
        cable: Option<String>,
    },
    ShareMix {
        tracks: Vec<Track>,
        cable: Option<String>,
    },
    ShareDevice {
        id: String,
        cable: Option<String>,
        confirmed: bool,
    },
    Unshare,
    Mic {
        id: String,
        cable: Option<String>,
    },
    Mute,
    Gains {
        app: u8,
        mic: u8,
        #[serde(default)]
        test: bool,
    },
    Test,
    Stop,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AuditionPhase {
    Connecting,
    Recording,
    Ready,
    Opening,
    Playing,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditionStatus {
    pub ticket: u32,
    pub phase: AuditionPhase,
    pub elapsed_ms: u32,
    pub with_mic: bool,
    pub music_heard: bool,
    pub voice_heard: bool,
}

/// A paused manual route has no live input/output clients. The UI may
/// only resume a stable single recipient using the current one-shot ticket.
#[derive(Clone, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManualPause {
    pub ticket: Option<u32>,
    pub with_mic: bool,
}

#[derive(Default, Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub music_client: Option<CallClient>,
    pub music_mode: Option<MusicMode>,
    pub audition: Option<AuditionStatus>,
    pub call: Option<CallStatus>,
    pub app: Option<Application>,
    pub device: Option<Device>,
    pub members: Vec<Application>,
    pub tracks: Vec<Track>,
    pub revision: u32,
    /// Local generation for the lifetime of a manual output, including source changes.
    pub manual_session: u32,
    pub manual_line: Option<LineUse>,
    pub manual_pause: Option<ManualPause>,
    /// Effective mute from the current mixer and track controls for the native tray.
    /// The WebView already owns the sliders and uses its local values immediately.
    #[serde(skip)]
    pub music_muted: bool,
    #[serde(skip)]
    pub voice_muted: bool,
    pub output_pending: bool,
    pub mic_pending: bool,
    pub mic: Option<String>,
    pub cable: Option<String>,
    pub connecting: bool,
    pub test: bool,
    pub test_remaining: u8,
    pub test_passed: Option<bool>,
    pub checking: bool,
    pub check_remaining: u8,
    pub report: Option<quality::Report>,
    pub voice_check: Option<VoiceCheck>,
    pub levels: Levels,
    pub dropped: u64,
    pub gaps: u64,
    pub app_underruns: u64,
    pub adjustment_db: f32,
    pub ducking_db: f32,
    pub error: Option<String>,
}

/// Aggregate measurements only. No captured audio leaves the mixer.
#[derive(Default, Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCheck {
    pub elapsed_ms: u32,
    pub peak: f32,
    pub together_ms: u32,
    pub ducked_ms: u32,
    pub max_reduction_db: f32,
    pub recovered_ms: u32,
    pub longest_recovery_ms: u32,
    pub late_input_ms: u32,
    pub early_noise_ms: u32,
    pub gaps: u64,
    pub dropped: u64,
    pub limited: bool,
}

impl Status {
    pub fn simulated(&self) -> bool {
        self.test || self.call.as_ref().is_some_and(|c| c.simulated)
    }

    pub fn sharing(&self) -> bool {
        self.audition.is_none()
            && (self.app.is_some()
                || self.device.is_some()
                || self.call.as_ref().is_some_and(|c| c.demo_music))
    }

    pub fn active(&self) -> bool {
        self.manual_pause.is_some()
            || self.call.is_some()
            || self.sharing()
            || self.mic.is_some()
            || self.test
            || self.checking
    }
}
