//! Windows can block for several seconds even after async activation succeeds.
//! Each selected process owns its COM client on its own thread. Starting,
//! stopping or waiting for it must never stall a live microphone or the mixer.
use super::{
    catalog::{self, Process},
    native::{Apartment, AudioTask, Pending},
};
use crate::{mixer::PLAYER_CAPACITY as CAPACITY, Frame};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, TryLockError, Weak},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);

struct Inbox {
    frames: VecDeque<Frame>,
    started: bool,
    dropped: u64,
    gaps: u64,
}

impl Inbox {
    fn new() -> Self {
        Self {
            frames: VecDeque::with_capacity(CAPACITY),
            started: false,
            dropped: 0,
            gaps: 0,
        }
    }

    fn push(&mut self, frame: Frame) {
        if self.frames.len() == CAPACITY {
            self.frames.pop_front();
            self.dropped += 1;
        }
        self.frames.push_back(frame);
    }
}

fn collect(id: &str, target: Weak<Mutex<Inbox>>) -> Result<()> {
    let _com = Apartment::new()?;
    // Recheck both PID and creation time on the capture thread.
    let (process, _) = catalog::lookup_app(id)?;
    let valid = || target.strong_count() > 0 && process.alive();
    if !valid() {
        return Ok(());
    }
    let pending = Pending::new(&process).context("无法启动应用采集，请检查 Windows 版本")?;
    let mut capture = loop {
        if !valid() {
            return Ok(());
        }
        if let Some(stream) = pending.poll(valid)? {
            break stream;
        }
        thread::sleep(Duration::from_millis(4));
    };
    drop(pending);
    let _task = AudioTask::enter();
    let mut local = Inbox::new();
    while valid() {
        capture.event.wait(10);
        let Some(inbox) = target.upgrade() else { break };
        if !process.alive() {
            break;
        }
        // GetBuffer/ReleaseBuffer can block in the driver. Never hold
        // the shared lock across them or the renderer can miss a whole tick.
        capture.read(|frame| local.push(frame))?;
        let mut batch = inbox.lock().unwrap_or_else(|e| e.into_inner());
        batch.dropped += std::mem::take(&mut local.dropped);
        if batch.frames.is_empty() {
            std::mem::swap(&mut batch.frames, &mut local.frames);
        } else {
            local.frames.drain(..).for_each(|frame| batch.push(frame));
        }
        batch.started = true;
        batch.gaps = capture.gaps;
    }
    Ok(())
}

pub(super) struct AppCapture {
    process: Process,
    // The worker holds only a weak reference while connecting or waiting.
    // Dropping this object invalidates its destination, including on restart.
    inbox: Arc<Mutex<Inbox>>,
    local: VecDeque<Frame>,
    worker: Option<JoinHandle<Result<()>>>,
    since: Instant,
    pub ready: bool,
    pub dropped: u64,
    pub gaps: u64,
}

impl AppCapture {
    #[cfg(test)]
    pub fn synthetic(id: &str, signal: f32) -> Self {
        let mut inbox = Inbox::new();
        inbox.started = true;
        for _ in 0..crate::BLOCK * 10 {
            inbox.push([signal; 2]);
        }
        Self {
            process: Process::synthetic(id),
            inbox: Arc::new(Mutex::new(inbox)),
            local: VecDeque::new(),
            worker: None,
            since: Instant::now(),
            ready: true,
            dropped: 0,
            gaps: 0,
        }
    }

    #[cfg(test)]
    pub fn signal_exit(&self) {
        self.process.signal_exit();
    }

    pub fn new(process: Process) -> Result<Self> {
        let inbox = Arc::new(Mutex::new(Inbox::new()));
        let target = Arc::downgrade(&inbox);
        let id = process.id.clone();
        let worker = thread::Builder::new()
            .name(format!("samehear-app-{}", process.pid))
            .spawn(move || collect(&id, target))?;
        Ok(Self {
            process,
            inbox,
            local: VecDeque::with_capacity(CAPACITY),
            worker: Some(worker),
            since: Instant::now(),
            ready: false,
            dropped: 0,
            gaps: 0,
        })
    }

    pub fn alive(&self) -> bool {
        self.process.alive()
    }

    pub fn read(&mut self, emit: impl FnMut(Frame)) -> Result<()> {
        ensure!(self.alive(), "分享的应用已关闭");
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            let worker = self.worker.take().unwrap();
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("应用采集线程已退出"))??;
            bail!("应用采集已停止");
        }
        ensure!(
            self.ready || self.since.elapsed() < TIMEOUT,
            "等待应用音频超时，请重新选择"
        );
        // Swap preallocated queues. Never block the output clock on COM.
        {
            let mut inbox = match self.inbox.try_lock() {
                Ok(batch) => batch,
                Err(TryLockError::WouldBlock) => return Ok(()),
                Err(TryLockError::Poisoned(_)) => bail!("无法读取应用音频"),
            };
            self.ready = inbox.started;
            self.dropped = inbox.dropped;
            self.gaps = inbox.gaps;
            std::mem::swap(&mut self.local, &mut inbox.frames);
        }
        self.local.drain(..).for_each(emit);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BLOCK;

    #[test]
    fn delayed_reader_can_collect_the_observed_eleven_packets_in_order() {
        let mut inbox = Inbox::new();
        let count = 11 * BLOCK;
        for i in 0..count {
            inbox.push([i as f32; 2]);
        }
        assert_eq!(inbox.dropped, 0);
        assert_eq!(inbox.frames.len(), count);
        assert!(inbox
            .frames
            .iter()
            .enumerate()
            .all(|(i, x)| *x == [i as f32; 2]));
    }

    #[test]
    fn overload_keeps_recent_frames_and_stop_revokes_the_old_worker() {
        let mut inbox = Inbox::new();
        for n in 0..=CAPACITY {
            inbox.push([n as f32; 2]);
        }
        assert_eq!(inbox.dropped, 1);
        assert_eq!(inbox.frames.front(), Some(&[1.; 2]));
        assert_eq!(inbox.frames.back(), Some(&[CAPACITY as f32; 2]));
        let session = Arc::new(Mutex::new(inbox));
        let old_target = Arc::downgrade(&session);
        drop(session);
        let next = Arc::new(Mutex::new(Inbox::new()));
        assert!(old_target.upgrade().is_none());
        assert!(next.lock().unwrap().frames.is_empty());
    }
}
