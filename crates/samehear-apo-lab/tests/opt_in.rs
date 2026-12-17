//! Opt-in for one concrete stream is separate from the monitor's vetoes.
//! These tests use no platform APIs or Windows endpoint identifiers.
use samehear_apo_lab::{
    receiver::{Denied, Identity, Owner, Scan, Snapshot},
    Bus, Key, Mode, Reader, BLOCK, RATE,
};
const KEY: Key = Key {
    device: 1,
    logon: 2,
    generation: 3,
};
const NAME: Identity = Identity {
    pid: 10,
    process_start: 11,
    session_instance: 12,
};
fn scan() -> Snapshot<'static> {
    Snapshot {
        key: KEY,
        started_ms: 0,
        scan: Scan::Stable,
        active: &[Owner::Single(NAME)],
        muted: Some(false),
    }
}

#[test]
fn abandoned_startup_is_recoverable_without_racing_a_confirmed_share() {
    for confirmed in [false, true] {
        let bus = Bus::new(KEY);
        let reader = Reader::new(&bus, KEY, Mode::Communications, RATE, 1).unwrap();
        reader.opt_in_current_stream().unwrap();
        let _monitor = confirmed.then(|| bus.authorize_opted_in_stream(0, scan()).unwrap());
        assert_eq!(bus.cancel_if_unconfirmed(), !confirmed);
        assert_eq!(bus.revoked(), !confirmed);
        assert!(bus.authorize_opted_in_stream(0, scan()).is_err());
    }
}

#[test]
fn candidate_without_an_explicit_receive_and_send_decision_cannot_share() {
    let bus = Bus::new(KEY);
    let mut tx = bus.start().unwrap();
    let capture = Reader::new(&bus, KEY, Mode::Communications, RATE, 1).unwrap();
    assert_eq!(
        bus.authorize_opted_in_stream(0, scan()).err(),
        Some(Denied::NoBinding)
    );
    capture.opt_in_current_stream().unwrap();
    assert!(!tx.push(0, &[[0.2; 2]; BLOCK]));
    let mut muted = scan();
    muted.muted = Some(true);
    assert_eq!(
        bus.authorize_opted_in_stream(0, muted).err(),
        Some(Denied::Muted)
    );
    let mut other = scan();
    other.key.device += 1;
    assert_eq!(
        bus.authorize_opted_in_stream(0, other).err(),
        Some(Denied::Changed)
    );
    let monitor = bus.authorize_opted_in_stream(0, scan()).unwrap();
    assert!(tx.push(0, &[[0.2; 2]; BLOCK]));
    drop(monitor);
    assert!(bus.revoked());
    assert!(bus.authorize_opted_in_stream(0, scan()).is_err());
    assert!(capture.opt_in_current_stream().is_err());
    assert!(!tx.push(0, &[[0.2; 2]; BLOCK]));
}

#[test]
fn only_a_single_claim_on_a_private_non_fixture_bus_can_opt_in() {
    for mode in [Mode::Default, Mode::Other, Mode::Raw] {
        let bus = Bus::new(KEY);
        let reader = Reader::new(&bus, KEY, mode, RATE, 1).unwrap();
        assert!(reader.opt_in_current_stream().is_err());
        assert!(bus.authorize_opted_in_stream(0, scan()).is_err());
    }
    let fixture = Bus::unrestricted_dsp_fixture(KEY);
    let reader = Reader::new(&fixture, KEY, Mode::Communications, RATE, 1).unwrap();
    assert!(reader.opt_in_current_stream().is_err());
    assert!(fixture.authorize_opted_in_stream(0, scan()).is_err());
    let other = Bus::new(KEY);
    let a = Reader::new(&other, KEY, Mode::Communications, RATE, 1).unwrap();
    a.opt_in_current_stream().unwrap();
    let b = Reader::new(&other, KEY, Mode::Communications, RATE, 1).unwrap();
    assert!(b.opt_in_current_stream().is_err());
    assert!(other.revoked());
    assert!(other.authorize_opted_in_stream(0, scan()).is_err());
}

#[test]
fn the_same_key_on_another_bus_never_inherits_a_share() {
    let a = Bus::new(KEY);
    let b = Bus::new(KEY);
    let reader = Reader::new(&a, KEY, Mode::Communications, RATE, 1).unwrap();
    reader.opt_in_current_stream().unwrap();
    let _monitor = a.authorize_opted_in_stream(0, scan()).unwrap();
    let _other = Reader::new(&b, KEY, Mode::Communications, RATE, 1).unwrap();
    assert!(b.authorize_opted_in_stream(0, scan()).is_err());
    assert!(!b.start().unwrap().push(0, &[[0.25; 2]; BLOCK]));
    drop(reader);
    assert!(a.revoked());
}
