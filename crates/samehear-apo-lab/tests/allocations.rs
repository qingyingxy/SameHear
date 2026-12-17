//! Count Rust heap operations only on this thread, only inside process().
use samehear_apo_lab::receiver::{Identity, Owner, Scan, Snapshot};
use samehear_apo_lab::{Action, Bus, Flag, Key, Mode, Permission, Reader, BLOCK};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static EVENTS: Cell<Option<usize>> = const { Cell::new(None) };
}

fn count() {
    let _ = EVENTS.try_with(|c| {
        if let Some(n) = c.get() {
            c.set(Some(n.saturating_add(1)));
        }
    });
}

struct Counted;

// SAFETY: Delegate every allocation and deallocation to the system unchanged.
// GlobalAlloc's default realloc/alloc_zeroed also pass through these methods.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe {
            System.dealloc(ptr, layout);
        }
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

#[test]
fn no_heap_activity_in_first_or_later_callbacks() {
    let key = Key {
        device: 1,
        logon: 2,
        generation: 3,
    };
    for rate in [16_000, 32_000, 44_100, 48_000, 96_000] {
        let bus = Bus::new(key);
        let mut tx = bus.start().unwrap();
        let mut reader = Reader::new(&bus, key, Mode::Communications, rate, 2).unwrap();
        let id = Identity {
            pid: 5,
            process_start: 6,
            session_instance: 7,
        };
        let active = [Owner::Single(id)];
        let info = |started_ms| Snapshot {
            started_ms,
            key,
            scan: Scan::Stable,
            active: &active,
            muted: Some(false),
        };
        let mut monitor = bus
            .authorize_simulated(0, info(0), reader.simulate_sfx_link(id))
            .unwrap();
        let mut mic = vec![0.125; rate / 100 * 2];
        for i in 0..12 {
            let time = i * 10;
            if i <= 10 {
                monitor.refresh(time, info(time)).unwrap();
                assert!(tx.push(time, &[[0.25; 2]; BLOCK]));
            }
            let permission = if i == 10 {
                Permission::Muted
            } else {
                Permission::Confirmed
            };
            mic.fill(0.125);
            EVENTS.set(Some(0));
            let output = reader.process(time, permission, Flag::Valid, &mut mic);
            let n = EVENTS.replace(None);
            assert_eq!(n, Some(0));
            if (1..10).contains(&i) {
                assert_eq!(output.action, Action::Mixed);
            }
        }
    }
}
