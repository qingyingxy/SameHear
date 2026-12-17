//! Keep the notification list as well as WASAPI's session enumerator. Windows
//! can report a new session in a callback before it appears in an enumeration.
//! https://learn.microsoft.com/windows/win32/api/audiopolicy/nn-audiopolicy-iaudiosessionenumerator
use super::{catalog, reader, Usage};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
};
use windows::{
    core::{implement, AgileReference, Interface, Ref, BOOL, GUID, PCWSTR},
    Win32::{Media::Audio::*, System::Com::CLSCTX_ALL},
};

const MAX_SESSIONS: usize = 128;
type Reference = AgileReference<IAudioSessionControl>;

#[derive(Default)]
struct Pending {
    count: AtomicUsize,
    lost: AtomicBool,
}

#[implement(IAudioSessionNotification)]
struct NewSession {
    revision: Arc<AtomicU64>,
    pending: Arc<Pending>,
    incoming: SyncSender<Reference>,
}

impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(&self, session: Ref<IAudioSessionControl>) -> windows::core::Result<()> {
        // Revoke first. Keep an apartment-safe reference and leave all session
        // inspection, process queries and registration to the monitor.
        self.pending.count.fetch_add(1, Ordering::AcqRel);
        self.revision.fetch_add(1, Ordering::AcqRel);
        let reference = session.ok().and_then(AgileReference::new);
        if !reference.is_ok_and(|r| self.incoming.try_send(r).is_ok()) {
            self.pending.lost.store(true, Ordering::Release);
        }
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct Changes(Arc<AtomicU64>);

impl IAudioSessionEvents_Impl for Changes_Impl {
    fn OnStateChanged(&self, _: AudioSessionState) -> windows::core::Result<()> {
        // Clients can restart an existing session without OnSessionCreated.
        self.0.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> windows::core::Result<()> {
        self.0.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(
        &self,
        _: u32,
        _: *const f32,
        _: u32,
        _: *const GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
}

struct Tracked {
    control: IAudioSessionControl2,
    events: IAudioSessionEvents,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .control
                .UnregisterAudioSessionNotification(&self.events);
        }
    }
}

pub(super) struct Sessions {
    manager: IAudioSessionManager2,
    notify: IAudioSessionNotification,
    events: IAudioSessionEvents,
    sessions: HashMap<String, Tracked>,
    pending: Arc<Pending>,
    rx: Receiver<Reference>,
}

impl Sessions {
    pub fn new(device: &IMMDevice, revision: Arc<AtomicU64>) -> Result<Self> {
        let manager: IAudioSessionManager2 = unsafe { device.Activate(CLSCTX_ALL, None)? };
        let (incoming, rx) = mpsc::sync_channel(MAX_SESSIONS);
        let pending = Arc::new(Pending::default());
        let notify: IAudioSessionNotification = NewSession {
            revision: revision.clone(),
            pending: pending.clone(),
            incoming,
        }
        .into();
        let events: IAudioSessionEvents = Changes(revision).into();
        unsafe { manager.RegisterSessionNotification(&notify)? };
        Ok(Self {
            manager,
            notify,
            events,
            sessions: HashMap::new(),
            pending,
            rx,
        })
    }

    fn track(&mut self, control: IAudioSessionControl) -> Result<()> {
        let control: IAudioSessionControl2 = control.cast()?;
        if unsafe { control.GetState()? } == AudioSessionStateExpired {
            return Ok(());
        }
        let id = catalog::free_string(unsafe { control.GetSessionInstanceIdentifier()? })?;
        ensure!(!id.is_empty(), "无法识别虚拟麦克风会话");
        if !self.sessions.contains_key(&id) {
            ensure!(self.sessions.len() < MAX_SESSIONS, "虚拟麦克风会话过多");
            unsafe { control.RegisterAudioSessionNotification(&self.events)? };
            self.sessions.insert(
                id,
                Tracked {
                    control,
                    events: self.events.clone(),
                },
            );
        }
        Ok(())
    }

    pub fn usage(&mut self) -> Result<Option<Usage>> {
        // GetCount enables notifications after registration. Merge by instance
        // ID, so one session appearing in both sources is counted only once.
        let list = unsafe { self.manager.GetSessionEnumerator()? };
        let count = unsafe { list.GetCount()? };
        ensure!(
            (0..=MAX_SESSIONS as i32).contains(&count),
            "无法核对虚拟麦克风会话数量"
        );
        for i in 0..count {
            self.track(unsafe { list.GetSession(i)? })?;
        }
        for _ in 0..MAX_SESSIONS {
            let Ok(reference) = self.rx.try_recv() else {
                break;
            };
            self.track(reference.resolve().context("无法读取新录音会话")?)?;
            self.pending.count.fetch_sub(1, Ordering::AcqRel);
        }
        ensure!(
            !self.pending.lost.load(Ordering::Acquire),
            "未能核对所有新录音会话"
        );
        if self.pending.count.load(Ordering::Acquire) != 0 {
            return Ok(None);
        }
        use windows::Win32::Media::Audio::{
            AudioSessionStateActive as ACTIVE, AudioSessionStateExpired as EXPIRED,
            AudioSessionStateInactive as INACTIVE,
        };
        let mut active = None;
        let mut expired = Vec::new();
        let mut multiple = false;
        for (id, session) in &self.sessions {
            match unsafe { session.control.GetState()? } {
                EXPIRED => expired.push(id.clone()),
                INACTIVE => (),
                ACTIVE if active.is_none() => active = Some((id, session)),
                ACTIVE => multiple = true,
                _ => bail!("无法判断虚拟麦克风会话状态"),
            }
        }
        let usage = match active {
            _ if multiple => Usage::Multiple,
            None => Usage::Idle,
            Some((id, session)) => {
                reader(&session.control, id).map_or_else(|| Usage::Other(id.clone()), Usage::Single)
            }
        };
        for id in expired {
            self.sessions.remove(&id);
        }
        Ok(Some(usage))
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        unsafe {
            let _ = self.manager.UnregisterSessionNotification(&self.notify);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::native::Apartment;

    #[test]
    fn reusing_a_session_revokes_before_the_next_scan_but_volume_does_not() {
        let revision = Arc::new(AtomicU64::new(8));
        let events: IAudioSessionEvents = Changes(revision.clone()).into();
        unsafe {
            events
                .OnSimpleVolumeChanged(0.25, false, std::ptr::null())
                .unwrap();
            assert_eq!(revision.load(Ordering::Acquire), 8);
            events.OnStateChanged(AudioSessionStateInactive).unwrap();
            assert_eq!(revision.load(Ordering::Acquire), 9);
            events.OnStateChanged(AudioSessionStateActive).unwrap();
            assert_eq!(revision.load(Ordering::Acquire), 10);
            events
                .OnSessionDisconnected(DisconnectReasonDeviceRemoval)
                .unwrap();
            assert_eq!(revision.load(Ordering::Acquire), 11);
        }
    }

    #[test]
    fn lost_notification_fails_closed() {
        let (incoming, _rx) = mpsc::sync_channel(1);
        let pending = Arc::new(Pending::default());
        let revision = Arc::new(AtomicU64::new(1));
        let notify: IAudioSessionNotification = NewSession {
            revision: revision.clone(),
            pending: pending.clone(),
            incoming,
        }
        .into();
        unsafe {
            notify.OnSessionCreated(None).unwrap();
        }
        assert!(pending.lost.load(Ordering::Acquire));
        assert_eq!(pending.count.load(Ordering::Acquire), 1);
        assert_eq!(revision.load(Ordering::Acquire), 2);
    }

    // Interactive, optional metadata-only check. Never activates IAudioClient
    // or modifies a session or endpoint. No device names or IDs are printed.
    #[test]
    #[ignore = "needs a Windows desktop with audio session metadata"]
    fn windows_session_metadata_only() -> Result<()> {
        let _com = Apartment::new()?;
        let mm = catalog::enumerator()?;
        let mut replayed = false;
        for flow in [eCapture, eRender] {
            let device = unsafe { mm.GetDefaultAudioEndpoint(flow, eCommunications)? };
            let mut list = Sessions::new(&device, Arc::new(AtomicU64::new(0)))?;
            list.usage()?;
            if let Some(known) = list.sessions.values().next() {
                let control: IAudioSessionControl = known.control.cast()?;
                let size = list.sessions.len();
                unsafe {
                    list.notify.OnSessionCreated(&control)?;
                }
                list.usage()?;
                ensure!(
                    list.sessions.len() == size,
                    "session list changed during test"
                );
                ensure!(list.pending.count.load(Ordering::Acquire) == 0);
                replayed = true;
            }
        }
        ensure!(replayed, "no existing session was available to replay");
        Ok(())
    }
}
