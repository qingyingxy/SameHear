//! One publisher, independent non-destructive readers. One bus per share.
//! Keep counters and packed stereo samples atomic even on the overwrite path.
use super::receiver::Gate;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

pub type Frame = [f32; 2];
pub const RATE: usize = 48_000;
pub const BLOCK: usize = RATE / 100;
pub const TIMEOUT_MS: u64 = 50;
const CAPACITY: usize = BLOCK * 10;
const NEW: u64 = 0;
const LIVE: u64 = 1;
const CLOSED: u64 = 2;

/// Simulated input from a trusted controller. These numbers cannot authenticate a
/// real Windows caller. Each new share needs a fresh generation and a fresh bus.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub device: u64,
    pub logon: u64,
    pub generation: u64,
}

/// No process-local pointers or handles. Initialize fully before sharing.
#[repr(C, align(64))]
pub struct Bus {
    pub(crate) key: Key,
    pub(crate) gate: Gate,
    state: AtomicU64,
    tick: AtomicU64,
    reserved: AtomicU64,
    head: AtomicU64,
    frames: [AtomicU64; CAPACITY],
}

impl Bus {
    pub fn new(key: Key) -> Self {
        Self::with_gate(key, Gate::new(false))
    }

    /// Baseline for isolated signal tests, including the deliberate two-call
    /// leak demonstration. Real receiver experiments must use Bus::new.
    pub fn unrestricted_dsp_fixture(key: Key) -> Self {
        Self::with_gate(key, Gate::new(true))
    }

    fn with_gate(key: Key, gate: Gate) -> Self {
        Self {
            key,
            gate,
            state: AtomicU64::new(NEW),
            tick: AtomicU64::new(0),
            reserved: AtomicU64::new(0),
            head: AtomicU64::new(0),
            frames: [const { AtomicU64::new(0) }; CAPACITY],
        }
    }

    pub fn start(&self) -> Option<Publisher<'_>> {
        let Key {
            device,
            logon,
            generation,
        } = self.key;
        if device == 0 || logon == 0 || generation == 0 {
            return None;
        }
        self.state
            .compare_exchange(NEW, LIVE, SeqCst, SeqCst)
            .ok()?;
        Some(Publisher { bus: self })
    }

    pub(crate) fn head(&self) -> u64 {
        self.head.load(SeqCst)
    }

    pub(crate) fn live(&self, now_ms: u64) -> bool {
        let age = now_ms.checked_sub(self.tick.load(SeqCst));
        age.is_some_and(|ms| ms < TIMEOUT_MS) && self.state.load(SeqCst) == LIVE
    }

    pub(crate) fn timed_out(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.tick.load(SeqCst)) >= TIMEOUT_MS
    }

    pub(crate) fn read(&self, position: u64) -> Frame {
        let bits = self.frames[(position % CAPACITY as u64) as usize].load(SeqCst);
        [
            f32::from_bits(bits as u32),
            f32::from_bits((bits >> 32) as u32),
        ]
    }

    /// If the publisher started overwriting our oldest slot while we were
    /// reading, discard the *whole* scratch block. No spin/retry on the RT path.
    pub(crate) fn intact(&self, first: u64) -> bool {
        self.reserved.load(SeqCst).saturating_sub(first) <= CAPACITY as u64
    }

    fn close(&self) {
        self.state.store(CLOSED, SeqCst);
        self.gate.revoke();
        for frame in &self.frames {
            frame.store(0, SeqCst);
        }
    }
}

pub struct Publisher<'a> {
    bus: &'a Bus,
}

impl Publisher<'_> {
    /// Publish 48 kHz stereo music only. Empty packets cannot keep a frozen
    /// producer alive. A gap past the deadline requires a new share.
    pub fn push(&mut self, now_ms: u64, frames: &[Frame]) -> bool {
        let bus = self.bus;
        let head = bus.head();
        if frames.is_empty()
            || frames.len() > CAPACITY
            || bus.state.load(SeqCst) != LIVE
            || !bus.gate.allows(now_ms)
        {
            return false;
        }
        if head != 0 && !bus.live(now_ms) {
            bus.close();
            return false;
        }
        let Some(end) = head.checked_add(frames.len() as u64) else {
            bus.close();
            return false;
        };
        // A larger packet may already have touched slots before a newer
        // scan made its timestamp stale. Never move the overwrite bound
        // backwards, even if this retry is shorter. One publisher per bus.
        if end > bus.reserved.load(SeqCst) {
            bus.reserved.store(end, SeqCst);
        }
        for (offset, &sample) in frames.iter().enumerate() {
            let [l, r] = sample.map(|x| if x.is_finite() { x.clamp(-1., 1.) } else { 0. });
            let packed = u64::from(l.to_bits()) | (u64::from(r.to_bits()) << 32);
            let index = (head + offset as u64) % CAPACITY as u64;
            bus.frames[index as usize].store(packed, SeqCst);
        }
        // A veto while copying the packet must not advance the published
        // cursor. Readers independently recheck before committing a block.
        if !bus.gate.allows(now_ms) {
            return false;
        }
        bus.tick.store(now_ms, SeqCst);
        bus.head.store(end, SeqCst);
        true
    }
}

impl Drop for Publisher<'_> {
    fn drop(&mut self) {
        self.bus.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shorter_retry_does_not_hide_a_discarded_write() {
        let bus = Bus::unrestricted_dsp_fixture(Key {
            device: 1,
            logon: 2,
            generation: 3,
        });
        let mut tx = bus.start().unwrap();
        assert!(tx.push(0, &[[0.25; 2]; BLOCK * 2]));
        // Model an interrupted full-ring copy before the head is advanced.
        let first = bus.head();
        bus.reserved.store(first + CAPACITY as u64, SeqCst);
        assert!(tx.push(1, &[[0.125; 2]; BLOCK]));
        assert!(!bus.intact(first - 1));
        assert!(bus.intact(first));
    }

    #[test]
    fn no_reopening_old_shares_or_reusing_wiped_slots() {
        let bus = Bus::unrestricted_dsp_fixture(Key {
            device: 1,
            logon: 2,
            generation: 3,
        });
        let mut tx = bus.start().unwrap();
        assert!(bus.start().is_none());
        assert!(tx.push(0, &[[1., -1.]; CAPACITY]));
        assert!(bus.intact(0));
        assert!(tx.push(1, &[[0.5; 2]]));
        assert!(!bus.intact(0));
        assert!(bus.intact(1));
        drop(tx);
        assert!(!bus.live(1));
        assert!(bus.start().is_none());
        assert!(bus.frames.iter().all(|x| x.load(SeqCst) == 0));
    }
}
