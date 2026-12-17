//! Offline model of a capture stream effect. The host supplies policy, mode,
//! identity and a monotonic clock. Nothing here discovers or opens a device.
#![forbid(unsafe_code)]

mod bus;
pub mod receiver;
mod resample;
pub use bus::{Bus, Frame, Key, Publisher, BLOCK, RATE, TIMEOUT_MS};
use resample::Converter;
use std::borrow::Borrow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Communications,
    Default,
    Raw,
    Other,
}

/// Independent of sample values. Neither silence nor an APO mode identifies
/// the recipient or proves a microphone is unmuted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permission {
    #[default]
    Unknown,
    Ambiguous,
    Muted,
    Confirmed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Valid,
    Silent,
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Bypass,
    Waiting,
    Mixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub flag: Flag,
    pub action: Action,
}

/// One reader per stream. Scratch space and filter coefficients are prepared
/// on the control path, before processing the first audio block. Retain the
/// same bus (a borrow, or an owned test mapping) for the stream's lifetime.
pub struct Reader<B: Borrow<Bus>> {
    bus: B,
    key: Key,
    claim: Option<u64>,
    channels: usize,
    scratch: Box<[Frame]>,
    converter: Converter,
    cursor: u64,
    primed: bool,
    last_ms: u64,
    expired: bool,
}

impl<B: Borrow<Bus>> Drop for Reader<B> {
    fn drop(&mut self) {
        if self.claim.is_some() {
            self.bus.borrow().invalidate();
        }
    }
}

impl<B: Borrow<Bus>> Reader<B> {
    pub fn new(storage: B, key: Key, mode: Mode, rate: usize, channels: usize) -> Option<Self> {
        let bus = storage.borrow();
        if !matches!(rate, 16_000 | 32_000 | 44_100 | 48_000 | 96_000) || !matches!(channels, 1 | 2)
        {
            if bus.key == key && mode == Mode::Communications {
                bus.invalidate();
            }
            return None;
        }
        Some(Self {
            key,
            claim: if bus.key == key {
                bus.gate.attach(mode)
            } else {
                None
            },
            channels,
            scratch: vec![[0.; 2]; rate / 50].into_boxed_slice(),
            converter: Converter::new(rate),
            cursor: bus.head(), // Never play anything buffered before attachment.
            primed: false,
            last_ms: 0,
            expired: bus.key != key,
            bus: storage,
        })
    }

    fn skip_to(&mut self, head: u64) {
        self.cursor = head;
        self.primed = false;
        self.converter.reset();
    }

    /// In-place interleaved float microphone buffer. No waits, retries,
    /// allocations, logging, I/O or clock queries. Bypass preserves input bits.
    pub fn process(
        &mut self,
        now_ms: u64,
        permission: Permission,
        flag: Flag,
        mic: &mut [f32],
    ) -> Output {
        let bypass = Output {
            flag,
            action: Action::Bypass,
        };
        let waiting = Output {
            flag,
            action: Action::Waiting,
        };
        let bus = self.bus.borrow();
        let head = bus.head();
        let count = mic.len() / self.channels;
        if now_ms < self.last_ms || bus.key != self.key || head < self.cursor {
            self.expired = true;
        }
        self.last_ms = now_ms;
        // A racing writer can publish a newer tick after the host sampled
        // the clock. Skip that block without permanently expiring the share.
        if head > 0 && bus.timed_out(now_ms) {
            self.expired = true;
        }
        if self.claim.is_some() && (self.expired || permission != Permission::Confirmed) {
            bus.invalidate();
        }
        if self.expired
            || !self.claim.is_some_and(|id| bus.gate.matches(id))
            || !bus.gate.allows(now_ms)
            || !bus.live(now_ms)
            || permission != Permission::Confirmed
            || flag == Flag::Invalid
            || count == 0
            || count > self.scratch.len()
            || !mic.len().is_multiple_of(self.channels)
        {
            self.skip_to(head);
            return bypass;
        }

        let target = self.converter.source_frames(count) + BLOCK as u64;
        if head - self.cursor > target + (2 * BLOCK) as u64 {
            self.skip_to(head - target);
        }
        let bus = self.bus.borrow();
        let available = head - self.cursor;
        if !self.primed && available < target {
            return waiting;
        }
        let first = self.cursor;
        let music = &mut self.scratch[..count];
        let Some(consumed) = self.converter.render(bus, first, available, target, music) else {
            self.skip_to(head);
            return waiting;
        };
        // No writes to the microphone until we know the snapshot survived.
        if !bus.intact(first) || !bus.live(now_ms) || !bus.gate.allows(now_ms) {
            self.skip_to(bus.head());
            return bypass;
        }
        self.primed = true;
        self.cursor += consumed;

        if self.channels == 1 {
            for frame in music.iter_mut() {
                *frame = [(frame[0] + frame[1]) * 0.5, 0.];
            }
        }
        if music.iter().all(|&frame| frame == [0.; 2]) {
            return bypass;
        }
        // Stage the complete mix first so a revocation during DSP doesn't
        // leave a partially updated microphone buffer.
        for (voice, app) in mic.chunks_exact(self.channels).zip(music.iter_mut()) {
            let mut peak = 0.97_f32;
            for (&sample, add) in voice.iter().zip(app.iter_mut()) {
                let x = if flag == Flag::Valid && sample.is_finite() {
                    sample.clamp(-4., 4.)
                } else {
                    0.
                };
                *add += x;
                peak = peak.max(add.abs());
            }
            for sample in &mut app[..self.channels] {
                *sample *= 0.97 / peak;
            }
        }
        if !bus.live(now_ms) || !bus.gate.allows(now_ms) {
            self.skip_to(bus.head());
            return bypass;
        }
        for (out, frame) in mic.chunks_exact_mut(self.channels).zip(music.iter()) {
            out.copy_from_slice(&frame[..self.channels]);
        }
        Output {
            flag: Flag::Valid,
            action: Action::Mixed,
        }
    }
}
