//! A session list is a veto, never proof of a stream's destination. Synthetic
//! hosts may model a binding or explicitly opt in their own exact SFX object.
use super::{Bus, Key, Mode, Reader};
use std::borrow::Borrow;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Independent from the music producer heartbeat. No automatic rearming.
pub const MAX_SCAN_AGE_MS: u64 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub pid: u32,
    pub process_start: u64,
    pub session_instance: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Single(Identity),
    MultipleProcesses,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scan {
    Stable,
    Changed,
    Failed,
}

#[derive(Clone, Copy, Debug)]
pub struct Snapshot<'a> {
    pub started_ms: u64,
    pub key: Key,
    pub scan: Scan,
    pub active: &'a [Owner],
    /// The host must also account for other relevant mute states.
    pub muted: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    NoSession,
    Ambiguous,
    Unknown,
    Muted,
    Stale,
    Changed,
    NoBinding,
    Revoked,
}

impl Snapshot<'_> {
    /// A unique single-process session is only a candidate. It can still
    /// contain several streams. Never turn this result into a grant by itself.
    pub fn candidate(&self, now: u64) -> Result<Identity, Denied> {
        if !matches!(now.checked_sub(self.started_ms), Some(age) if age < MAX_SCAN_AGE_MS) {
            return Err(Denied::Stale);
        }
        match self.scan {
            Scan::Changed => return Err(Denied::Changed),
            Scan::Failed => return Err(Denied::Unknown),
            Scan::Stable => {}
        }
        if self.key.device == 0 || self.key.logon == 0 || self.key.generation == 0 {
            return Err(Denied::Unknown);
        }
        let who = match self.active {
            [] => return Err(Denied::NoSession),
            [Owner::Unknown] => return Err(Denied::Unknown),
            [Owner::Single(who)] => *who,
            _ => return Err(Denied::Ambiguous),
        };
        if who.pid == 0 || who.process_start == 0 || who.session_instance == 0 {
            return Err(Denied::Unknown);
        }
        match self.muted {
            Some(true) => Err(Denied::Muted),
            None => Err(Denied::Unknown),
            Some(false) => Ok(who),
        }
    }
}

// Shared integers only. Exactly one communications instance can claim a bus.
// A second claim permanently revokes it, even before the next desktop scan.
const UNBOUND: u64 = 0;
const REVOKED: u64 = u64::MAX;
const DSP_FIXTURE: u64 = u64::MAX - 1;
// In-process simulator IDs only. Don't let a saved link match a new reader
// even if the allocator reuses the bus address and the host repeats its key.
static NEXT_CLAIM: AtomicU64 = AtomicU64::new(1);

#[repr(C)]
pub(crate) struct Gate {
    claimed: AtomicU64,
    opted_in: AtomicU64,
    deadline: AtomicU64,
}

impl Gate {
    pub(crate) fn new(test_signal: bool) -> Self {
        Self {
            claimed: AtomicU64::new(0),
            opted_in: AtomicU64::new(0),
            deadline: AtomicU64::new(if test_signal { DSP_FIXTURE } else { UNBOUND }),
        }
    }

    pub(crate) fn attach(&self, mode: Mode) -> Option<u64> {
        if mode != Mode::Communications {
            return None;
        }
        if self.deadline.load(SeqCst) == DSP_FIXTURE {
            return Some(DSP_FIXTURE);
        }
        // This runs at stream setup, never on the audio callback.
        let token =
            NEXT_CLAIM.fetch_update(SeqCst, SeqCst, |id| (id < DSP_FIXTURE).then_some(id + 1));
        if let Ok(id) = token {
            if self
                .claimed
                .compare_exchange(UNBOUND, id, SeqCst, SeqCst)
                .is_ok()
                && self.deadline.load(SeqCst) != REVOKED
            {
                return Some(id);
            }
        }
        self.revoke();
        None
    }

    pub(crate) fn matches(&self, token: u64) -> bool {
        match token {
            UNBOUND => false,
            DSP_FIXTURE => self.deadline.load(SeqCst) == DSP_FIXTURE,
            _ => self.claimed.load(SeqCst) == token,
        }
    }

    pub(crate) fn revoke(&self) {
        if self.deadline.load(SeqCst) != DSP_FIXTURE {
            self.deadline.store(REVOKED, SeqCst);
        }
    }

    pub(crate) fn allows(&self, now: u64) -> bool {
        match self.deadline.load(SeqCst) {
            DSP_FIXTURE => true,
            UNBOUND | REVOKED => false,
            // The control thread can finish a scan after the RT thread took
            // its timestamp. Never grant a block older than this observation.
            until if now < until => now >= until - MAX_SCAN_AGE_MS,
            _ => {
                self.revoke();
                false
            }
        }
    }
}

/// Opaque link created only in a controlled test where the caller created
/// both ends. Windows session enumeration cannot construct one.
#[derive(Clone, Copy)]
pub struct SimulatedLink {
    key: Key,
    identity: Identity,
    claim: u64,
}

impl<B: Borrow<Bus>> Reader<B> {
    /// The cooperative harness calls this on the *specific* receiver selected
    /// through its private broker. Only valid for a private, single-use bus
    /// shared with that host. This says nothing about a third-party app's PID.
    pub fn opt_in_current_stream(&self) -> Result<(), Denied> {
        let gate = &self.bus.borrow().gate;
        let id = self.claim.ok_or(Denied::NoBinding)?;
        if self.expired || !gate.matches(id) || gate.deadline.load(SeqCst) != UNBOUND {
            return Err(Denied::Revoked);
        }
        gate.opted_in
            .compare_exchange(UNBOUND, id, SeqCst, SeqCst)
            .map_err(|_| Denied::Revoked)?;
        if gate.deadline.load(SeqCst) == REVOKED {
            return Err(Denied::Revoked);
        }
        Ok(())
    }

    /// For a test host that knows it created a separate SFX instance for
    /// this stream. A mode effect or an endpoint effect cannot supply this.
    pub fn simulate_sfx_link(&self, identity: Identity) -> Option<SimulatedLink> {
        let claim = self.claim?;
        let gate = &self.bus.borrow().gate;
        (!self.expired && gate.matches(claim) && gate.deadline.load(SeqCst) == UNBOUND).then_some(
            SimulatedLink {
                key: self.key,
                identity,
                claim,
            },
        )
    }
}

fn expiry(started_ms: u64) -> Result<u64, Denied> {
    started_ms
        .checked_add(MAX_SCAN_AGE_MS)
        .filter(|&until| until < DSP_FIXTURE)
        .ok_or(Denied::Stale)
}

/// Single owner on the control thread. Losing the monitor must stop sharing
/// even when a perfectly healthy publisher keeps sending fresh music.
#[must_use]
pub struct Monitor<'a> {
    bus: &'a Bus,
    owner: Identity,
    last_ms: u64,
    until: u64,
}

impl Bus {
    /// A stopped or expired channel cannot be reused. A controller may drop
    /// its association and offer a *new* explicit share on the same stream.
    pub fn revoked(&self) -> bool {
        self.gate.deadline.load(SeqCst) == REVOKED
    }

    /// Abandon an unfinished two-sided handshake without racing a monitor
    /// which has just authorized it. No reactivation of a retired bus.
    pub fn cancel_if_unconfirmed(&self) -> bool {
        self.gate
            .deadline
            .compare_exchange(UNBOUND, REVOKED, SeqCst, SeqCst)
            .is_ok()
    }

    /// An independent control-side decision is still required after the
    /// receiver opt-in. The session snapshot is a continuity check only.
    pub fn authorize_opted_in_stream(
        &self,
        now: u64,
        scan: Snapshot<'_>,
    ) -> Result<Monitor<'_>, Denied> {
        let owner = scan.candidate(now)?;
        let id = self.gate.opted_in.load(SeqCst);
        if !self.gate.matches(id) {
            return Err(Denied::NoBinding);
        }
        if scan.key != self.key {
            return Err(Denied::Changed);
        }
        self.begin_monitor(now, scan.started_ms, owner)
    }

    pub fn authorize_simulated(
        &self,
        now: u64,
        scan: Snapshot<'_>,
        link: Option<SimulatedLink>,
    ) -> Result<Monitor<'_>, Denied> {
        let owner = scan.candidate(now)?;
        let link = link.ok_or(Denied::NoBinding)?;
        if scan.key != self.key
            || link.key != self.key
            || link.identity != owner
            || !self.gate.matches(link.claim)
        {
            return Err(Denied::Changed);
        }
        self.begin_monitor(now, scan.started_ms, owner)
    }

    fn begin_monitor(
        &self,
        now: u64,
        started_ms: u64,
        owner: Identity,
    ) -> Result<Monitor<'_>, Denied> {
        let until = expiry(started_ms)?;
        self.gate
            .deadline
            .compare_exchange(UNBOUND, until, SeqCst, SeqCst)
            .map_err(|_| Denied::Revoked)?;
        Ok(Monitor {
            bus: self,
            owner,
            last_ms: now,
            until,
        })
    }

    /// For asynchronous disconnects, newly reported sessions, and device loss.
    pub fn invalidate(&self) {
        self.gate.revoke();
    }
}

impl Monitor<'_> {
    pub fn refresh(&mut self, now: u64, scan: Snapshot<'_>) -> Result<(), Denied> {
        let result = self.check(now, scan);
        if result.is_err() {
            self.bus.invalidate();
        }
        result
    }

    fn check(&mut self, now: u64, scan: Snapshot<'_>) -> Result<(), Denied> {
        if now < self.last_ms || now >= self.until {
            return Err(Denied::Stale);
        }
        let owner = scan.candidate(now)?;
        if owner != self.owner || scan.key != self.bus.key {
            return Err(Denied::Changed);
        }
        let until = expiry(scan.started_ms)?;
        if until < self.until {
            return Err(Denied::Stale);
        }
        self.bus
            .gate
            .deadline
            .compare_exchange(self.until, until, SeqCst, SeqCst)
            .map_err(|_| Denied::Revoked)?;
        self.last_ms = now;
        self.until = until;
        Ok(())
    }
}

impl Drop for Monitor<'_> {
    fn drop(&mut self) {
        self.bus.invalidate();
    }
}
