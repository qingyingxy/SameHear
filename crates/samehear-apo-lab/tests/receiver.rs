//! Receiver safety tests. All session identities are invented here. No system APIs.
use samehear_apo_lab::{
    receiver::{Denied, Identity, Monitor, Owner, Scan, Snapshot, MAX_SCAN_AGE_MS},
    Action, Bus, Flag, Key, Mode, Permission, Reader, BLOCK, RATE,
};
use std::sync::Barrier;
use std::thread;

const KEY: Key = Key {
    device: 7,
    logon: 8,
    generation: 9,
};
const CALL: Identity = Identity {
    pid: 50,
    process_start: 65,
    session_instance: 2,
};
const OTHER: Identity = Identity { pid: 51, ..CALL };
const MUSIC: [[f32; 2]; BLOCK * 2] = [[0.25; 2]; BLOCK * 2];
const YES: Permission = Permission::Confirmed;

fn single(started_ms: u64) -> Snapshot<'static> {
    Snapshot {
        started_ms,
        key: KEY,
        scan: Scan::Stable,
        active: &[Owner::Single(CALL)],
        muted: Some(false),
    }
}

fn call(bus: &Bus) -> Reader<&Bus> {
    Reader::new(bus, KEY, Mode::Communications, RATE, 1).unwrap()
}

fn authorize<'a>(bus: &'a Bus, reader: &Reader<&Bus>, now: u64) -> Monitor<'a> {
    bus.authorize_simulated(now, single(now), reader.simulate_sfx_link(CALL))
        .unwrap()
}

fn check(reader: &mut Reader<&Bus>, now: u64, permission: Permission, expected: Action) {
    let mut mic = [0.125; BLOCK];
    let result = reader.process(now, permission, Flag::Valid, &mut mic);
    assert_eq!(result.action, expected);
    assert_eq!(result.flag, Flag::Valid);
    let level = if expected == Action::Mixed {
        0.375
    } else {
        0.125
    };
    assert_eq!(mic, [level; BLOCK]);
}

#[test]
fn even_a_unique_session_or_per_block_yes_cannot_grant_by_itself() {
    let bus = Bus::new(KEY);
    let mut receiver = call(&bus);
    let mut tx = bus.start().unwrap();
    assert_eq!(single(0).candidate(0), Ok(CALL));
    assert_eq!(
        bus.authorize_simulated(0, single(0), None).err(),
        Some(Denied::NoBinding)
    );
    assert!(!tx.push(0, &MUSIC));
    check(&mut receiver, 0, YES, Action::Bypass);
    assert_eq!(
        bus.authorize_simulated(0, single(0), receiver.simulate_sfx_link(OTHER))
            .err(),
        Some(Denied::Changed)
    );
    let other = Bus::new(KEY);
    assert_eq!(
        other
            .authorize_simulated(0, single(0), receiver.simulate_sfx_link(CALL))
            .err(),
        Some(Denied::Changed)
    );
    for mode in [Mode::Raw, Mode::Other, Mode::Default] {
        let mic = Reader::new(&bus, KEY, mode, RATE, 1).unwrap();
        assert!(mic.simulate_sfx_link(CALL).is_none());
    }
}

#[test]
fn snapshot_vetoes_missing_shared_unknown_and_multiple_sessions() {
    let info = single(0);
    for (sessions, reason) in [
        (&[][..], Denied::NoSession),
        (&[Owner::Unknown], Denied::Unknown),
        (&[Owner::MultipleProcesses], Denied::Ambiguous),
        (
            &[Owner::Single(CALL), Owner::Single(OTHER)],
            Denied::Ambiguous,
        ),
        (
            &[Owner::Single(CALL), Owner::Single(CALL)],
            Denied::Ambiguous,
        ),
        (
            &[Owner::Single(Identity { pid: 0, ..CALL })],
            Denied::Unknown,
        ),
        (
            &[Owner::Single(Identity {
                process_start: 0,
                ..CALL
            })],
            Denied::Unknown,
        ),
        (
            &[Owner::Single(Identity {
                session_instance: 0,
                ..CALL
            })],
            Denied::Unknown,
        ),
    ] {
        assert_eq!(
            Snapshot {
                active: sessions,
                ..info
            }
            .candidate(0),
            Err(reason)
        );
    }
    assert_eq!(single(1).candidate(0), Err(Denied::Stale));
    assert_eq!(info.candidate(MAX_SCAN_AGE_MS), Err(Denied::Stale));
}

#[test]
fn veto_discards_queued_music_and_never_auto_resumes() {
    let now = 10;
    let next = single(now);
    for (scan, reason) in [
        (
            Snapshot {
                muted: None,
                ..next
            },
            Denied::Unknown,
        ),
        (
            Snapshot {
                muted: Some(true),
                ..next
            },
            Denied::Muted,
        ),
        (
            Snapshot {
                scan: Scan::Failed,
                ..next
            },
            Denied::Unknown,
        ),
        (
            Snapshot {
                scan: Scan::Changed,
                ..next
            },
            Denied::Changed,
        ),
        (
            Snapshot {
                active: &[],
                ..next
            },
            Denied::NoSession,
        ),
        (
            Snapshot {
                active: &[Owner::MultipleProcesses],
                ..next
            },
            Denied::Ambiguous,
        ),
        (
            Snapshot {
                active: &[Owner::Single(CALL), Owner::Single(OTHER)],
                ..next
            },
            Denied::Ambiguous,
        ),
        (
            Snapshot {
                key: Key { device: 10, ..KEY },
                ..next
            },
            Denied::Changed,
        ),
        (
            Snapshot {
                key: Key { logon: 10, ..KEY },
                ..next
            },
            Denied::Changed,
        ),
        (
            Snapshot {
                key: Key {
                    generation: 10,
                    ..KEY
                },
                ..next
            },
            Denied::Changed,
        ),
    ] {
        let bus = Bus::new(KEY);
        let mut receiver = call(&bus);
        let mut monitor = authorize(&bus, &receiver, 0);
        let mut tx = bus.start().unwrap();
        assert!(tx.push(0, &MUSIC));
        check(&mut receiver, 0, YES, Action::Mixed);
        assert_eq!(monitor.refresh(now, scan), Err(reason));
        check(&mut receiver, now, YES, Action::Bypass);
        assert!(!tx.push(now, &MUSIC));
        assert_eq!(monitor.refresh(20, single(20)), Err(Denied::Revoked));
        assert!(bus
            .authorize_simulated(20, single(20), receiver.simulate_sfx_link(CALL))
            .is_err());
    }
}

#[test]
fn redial_process_restart_and_pid_reuse_do_not_inherit_a_grant() {
    for change in [
        OTHER,
        Identity {
            process_start: 66,
            ..CALL
        },
        Identity {
            session_instance: 3,
            ..CALL
        },
    ] {
        let bus = Bus::new(KEY);
        let mut receiver = call(&bus);
        let mut monitor = authorize(&bus, &receiver, 0);
        let mut tx = bus.start().unwrap();
        assert!(tx.push(0, &MUSIC));
        let active = [Owner::Single(change)];
        assert_eq!(
            monitor.refresh(
                1,
                Snapshot {
                    active: &active,
                    ..single(1)
                }
            ),
            Err(Denied::Changed)
        );
        check(&mut receiver, 1, YES, Action::Bypass);
        drop(receiver);
        check(&mut call(&bus), 2, YES, Action::Bypass);
    }
}

#[test]
fn audio_heartbeat_cannot_keep_a_stalled_observer_alive() {
    let bus = Bus::new(KEY);
    let mut receiver = call(&bus);
    let mut monitor = authorize(&bus, &receiver, 0);
    let mut tx = bus.start().unwrap();
    for t in (0..MAX_SCAN_AGE_MS).step_by(10) {
        assert!(tx.push(t, &MUSIC[..BLOCK]));
    }
    check(&mut receiver, MAX_SCAN_AGE_MS - 1, YES, Action::Mixed);
    check(&mut receiver, MAX_SCAN_AGE_MS, YES, Action::Bypass);
    assert_eq!(
        monitor.refresh(MAX_SCAN_AGE_MS, single(MAX_SCAN_AGE_MS)),
        Err(Denied::Stale)
    );
    assert!(!tx.push(MAX_SCAN_AGE_MS, &MUSIC));
}

#[test]
fn age_starts_at_scan_start_and_out_of_order_updates_cannot_revive_it() {
    let bus = Bus::new(KEY);
    let mut receiver = call(&bus);
    let mut monitor = authorize(&bus, &receiver, 10);
    let mut tx = bus.start().unwrap();
    assert!(!tx.push(9, &MUSIC));
    assert!(tx.push(10, &MUSIC));
    monitor.refresh(60, single(30)).unwrap();
    assert_eq!(monitor.refresh(61, single(29)), Err(Denied::Stale));
    check(&mut receiver, 61, YES, Action::Bypass);
    let bus = Bus::new(KEY);
    let receiver = call(&bus);
    let mut monitor = authorize(&bus, &receiver, 10);
    monitor.refresh(80, single(20)).unwrap();
    let until = 20 + MAX_SCAN_AGE_MS;
    assert_eq!(monitor.refresh(until, single(until)), Err(Denied::Stale));
}

#[test]
fn notification_monitor_exit_and_input_mute_are_immediate() {
    for event in [0, 1, 2, 3, 4] {
        let bus = Bus::new(KEY);
        let mut receiver = call(&bus);
        let monitor = authorize(&bus, &receiver, 0);
        let mut tx = bus.start().unwrap();
        assert!(tx.push(0, &MUSIC));
        match event {
            0 => drop(monitor),
            1 => bus.invalidate(),
            2 => check(&mut receiver, 0, Permission::Muted, Action::Bypass),
            3 => check(&mut receiver, 0, Permission::Unknown, Action::Bypass),
            _ => assert!(Reader::new(&bus, KEY, Mode::Communications, 8_000, 1).is_none()),
        }
        assert!(!tx.push(1, &MUSIC));
        check(&mut receiver, 1, YES, Action::Bypass);
    }
}

#[test]
fn simultaneous_claims_block_both_even_if_the_host_only_saw_one_session() {
    for _ in 0..32 {
        let bus = Bus::new(KEY);
        let barrier = Barrier::new(2);
        let racers = thread::scope(|scope| {
            let first = scope.spawn(|| {
                barrier.wait();
                call(&bus)
            });
            barrier.wait();
            let second = call(&bus);
            [first.join().unwrap(), second]
        });
        for mut reader in racers {
            assert!(bus
                .authorize_simulated(0, single(0), reader.simulate_sfx_link(CALL))
                .is_err());
            check(&mut reader, 0, YES, Action::Bypass);
        }
    }
}

#[test]
fn a_stale_link_cannot_target_a_replacement_at_the_same_address() {
    let mut storage = Box::new(Bus::new(KEY));
    let receiver = call(&storage);
    let stale = receiver.simulate_sfx_link(CALL).unwrap();
    drop(receiver);
    assert_eq!(
        storage.authorize_simulated(0, single(0), Some(stale)).err(),
        Some(Denied::Revoked)
    );

    // Keep the allocation, repeat even the share ID and the session identity.
    *storage = Bus::new(KEY);
    let mut replacement = call(&storage);
    let mut tx = storage.start().unwrap();
    assert_eq!(
        storage.authorize_simulated(0, single(0), Some(stale)).err(),
        Some(Denied::Changed)
    );
    assert!(!tx.push(0, &MUSIC));
    let _monitor = authorize(&storage, &replacement, 0);
    assert!(tx.push(0, &MUSIC));
    check(&mut replacement, 0, YES, Action::Mixed);
}

#[test]
fn releasing_the_claimed_reader_itself_stops_the_publisher() {
    let bus = Bus::new(KEY);
    let mut receiver = call(&bus);
    let mut monitor = authorize(&bus, &receiver, 0);
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &MUSIC));
    for mode in [Mode::Default, Mode::Raw, Mode::Other] {
        drop(Reader::new(&bus, KEY, mode, RATE, 1).unwrap());
    }
    check(&mut receiver, 0, YES, Action::Mixed);
    drop(receiver);
    assert!(!tx.push(1, &MUSIC));
    assert_eq!(monitor.refresh(1, single(1)), Err(Denied::Revoked));
    let mut replacement = call(&bus);
    assert!(replacement.simulate_sfx_link(CALL).is_none());
    check(&mut replacement, 1, YES, Action::Bypass);
}

#[test]
fn racing_veto_refresh_publish_and_mix_cannot_rearm_or_split_a_block() {
    for _ in 0..32 {
        let bus = Bus::new(KEY);
        let mut receiver = call(&bus);
        let mut monitor = authorize(&bus, &receiver, 0);
        let mut tx = bus.start().unwrap();
        assert!(tx.push(0, &MUSIC));
        let barrier = Barrier::new(4);
        thread::scope(|scope| {
            let refresh = scope.spawn(|| {
                barrier.wait();
                monitor.refresh(1, single(1))
            });
            let publish = scope.spawn(|| {
                barrier.wait();
                tx.push(1, &MUSIC)
            });
            let revoke = scope.spawn(|| {
                barrier.wait();
                bus.invalidate();
            });
            let mut mic = [0.125; BLOCK];
            barrier.wait();
            let out = receiver.process(1, YES, Flag::Valid, &mut mic);
            // An already committed block may win the race. It must be whole.
            let expected = match out.action {
                Action::Mixed => 0.375,
                Action::Bypass => 0.125,
                Action::Waiting => panic!("the input was already primed"),
            };
            assert_eq!(mic, [expected; BLOCK]);
            assert!(matches!(
                refresh.join().unwrap(),
                Ok(()) | Err(Denied::Revoked)
            ));
            publish.join().unwrap();
            revoke.join().unwrap();
        });
        assert_eq!(monitor.refresh(2, single(2)), Err(Denied::Revoked));
        assert!(!tx.push(2, &MUSIC));
        check(&mut receiver, 2, YES, Action::Bypass);
    }
}
