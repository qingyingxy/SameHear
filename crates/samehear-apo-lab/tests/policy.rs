use samehear_apo_lab::{
    Action, Bus, Flag, Key, Mode, Output, Permission, Reader, BLOCK, RATE, TIMEOUT_MS,
};

const KEY: Key = Key {
    device: 11,
    logon: 22,
    generation: 33,
};
const MIC: [f32; BLOCK] = [0.125; BLOCK];
const SONG: [[f32; 2]; 2 * BLOCK] = [[0.25; 2]; 2 * BLOCK];
const YES: Permission = Permission::Confirmed;

fn chat(bus: &Bus) -> Reader<&Bus> {
    Reader::new(bus, KEY, Mode::Communications, RATE, 1).unwrap()
}

fn check(
    reader: &mut Reader<&Bus>,
    ms: u64,
    permission: Permission,
    action: Action,
    expected: f32,
) {
    let mut mic = MIC;
    assert_eq!(
        reader.process(ms, permission, Flag::Valid, &mut mic),
        Output {
            flag: Flag::Valid,
            action
        }
    );
    assert!(mic.iter().all(|&x| x == expected));
}

#[test]
fn only_confirmed_communications_can_mix() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut tx = bus.start().unwrap();
    let mut readers = [Mode::Communications, Mode::Default, Mode::Raw, Mode::Other]
        .map(|mode| Reader::new(&bus, KEY, mode, RATE, 1).unwrap());
    assert!(tx.push(0, &SONG));
    check(&mut readers[0], 0, YES, Action::Mixed, 0.375);
    for reader in &mut readers[1..] {
        let mut input = MIC;
        input[..4].copy_from_slice(&[-0., f32::from_bits(0x7fc0_1234), 1.2, f32::INFINITY]);
        let bits = input.map(f32::to_bits);
        assert_eq!(
            reader.process(0, YES, Flag::Valid, &mut input).action,
            Action::Bypass
        );
        assert_eq!(input.map(f32::to_bits), bits);
    }
}

#[test]
fn mode_alone_reaches_both_calls_and_ambiguous_access_reaches_neither() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut tx = bus.start().unwrap();
    let mut calls = [chat(&bus), chat(&bus)];
    assert!(tx.push(0, &SONG));
    // Deliberately authorize both to demonstrate the limit of mode selection.
    for call in &mut calls {
        check(call, 0, YES, Action::Mixed, 0.375);
    }
    for call in &mut calls {
        check(call, 10, Permission::Ambiguous, Action::Bypass, 0.125);
    }
    assert!(tx.push(20, &[[0.125; 2]; 2 * BLOCK]));
    check(&mut calls[0], 20, YES, Action::Mixed, 0.25);
    check(
        &mut calls[1],
        20,
        Permission::Unknown,
        Action::Bypass,
        0.125,
    );
}

#[test]
fn identity_mismatch_never_delivers_music() {
    for key in [
        Key { device: 12, ..KEY },
        Key { logon: 23, ..KEY },
        Key {
            generation: 34,
            ..KEY
        },
    ] {
        let bus = Bus::unrestricted_dsp_fixture(key);
        let mut call = chat(&bus);
        let mut tx = bus.start().unwrap();
        assert!(tx.push(10, &SONG));
        check(&mut call, 10, YES, Action::Bypass, 0.125);
    }
    for key in [
        Key { device: 0, ..KEY },
        Key { logon: 0, ..KEY },
        Key {
            generation: 0,
            ..KEY
        },
    ] {
        assert!(Bus::unrestricted_dsp_fixture(key).start().is_none());
    }
}

#[test]
fn late_attachment_stop_and_restart_are_independent() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut tx = bus.start().unwrap();
    let mut call = chat(&bus);
    assert!(tx.push(0, &SONG));
    check(&mut call, 0, YES, Action::Mixed, 0.375);
    let mut late = chat(&bus);
    check(&mut late, 0, YES, Action::Waiting, 0.125);
    drop(tx);
    check(&mut call, 10, YES, Action::Bypass, 0.125);
    let key = Key {
        generation: 34,
        ..KEY
    };
    let next = Bus::unrestricted_dsp_fixture(key);
    let mut new_call = Reader::new(&next, key, Mode::Communications, RATE, 1).unwrap();
    let mut restarted = next.start().unwrap();
    assert!(restarted.push(10, &[[-0.25; 2]; 2 * BLOCK]));
    check(&mut call, 10, YES, Action::Bypass, 0.125);
    check(&mut new_call, 10, YES, Action::Mixed, -0.125);
}

#[test]
fn expired_clock_or_frozen_producer_cannot_reanimate_old_audio() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut call = chat(&bus);
    let mut tx = bus.start().unwrap();
    assert!(tx.push(100, &SONG));
    assert!(!tx.push(130, &[]));
    check(&mut call, 100 + TIMEOUT_MS - 1, YES, Action::Mixed, 0.375);
    check(&mut call, 100 + TIMEOUT_MS, YES, Action::Bypass, 0.125);
    check(&mut call, 101, YES, Action::Bypass, 0.125);
    assert!(!tx.push(100 + TIMEOUT_MS, &SONG));
    assert!(!tx.push(200, &SONG));
}

#[test]
fn mute_unknown_and_invalid_discard_pending_music() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut tx = bus.start().unwrap();
    let mut call = chat(&bus);
    for (permission, flag) in [
        (Permission::Muted, Flag::Valid),
        (Permission::default(), Flag::Silent),
        (Permission::Muted, Flag::Silent),
        (YES, Flag::Invalid),
    ] {
        assert!(tx.push(0, &SONG));
        let mut mic = MIC;
        assert_eq!(
            call.process(0, permission, flag, &mut mic),
            Output {
                flag,
                action: Action::Bypass
            }
        );
        assert_eq!(mic, MIC);
        check(&mut call, 0, YES, Action::Waiting, 0.125);
    }
    assert!(tx.push(10, &[[0.125; 2]; 2 * BLOCK]));
    check(&mut call, 10, YES, Action::Mixed, 0.25);
}

#[test]
fn flagged_silence_never_uses_uninitialized_voice_as_audio() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut call = chat(&bus);
    let mut tx = bus.start().unwrap();
    let mut mic = [f32::NAN; BLOCK];
    let mut samples = SONG;
    samples[1] = [0.; 2];
    assert!(tx.push(0, &samples));
    assert_eq!(
        call.process(0, YES, Flag::Silent, &mut mic),
        Output {
            flag: Flag::Valid,
            action: Action::Mixed
        }
    );
    assert_eq!(mic[1], 0.);
    assert_eq!(mic[0], 0.25);
    assert!(mic.iter().all(|x| x.is_finite()));
    drop(tx);
    assert_eq!(
        call.process(1, YES, Flag::Silent, &mut mic).flag,
        Flag::Silent
    );
}

#[test]
fn short_read_discards_tail_and_overrun_picks_recent_music() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut call = chat(&bus);
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &SONG[..BLOCK]));
    check(&mut call, 0, YES, Action::Waiting, 0.125);
    assert!(tx.push(10, &SONG[..BLOCK]));
    check(&mut call, 10, YES, Action::Mixed, 0.375);
    check(&mut call, 20, YES, Action::Mixed, 0.375);
    assert!(tx.push(30, &SONG[..BLOCK / 2]));
    check(&mut call, 30, YES, Action::Waiting, 0.125);
    for step in 4..18 {
        assert!(tx.push(step * 10, &SONG[..BLOCK]));
    }
    assert!(tx.push(180, &[[-0.25; 2]; BLOCK * 2]));
    check(&mut call, 180, YES, Action::Mixed, -0.125);
}

#[test]
fn future_tick_skips_one_block_and_clock_reversal_fails_closed() {
    let bus = Bus::unrestricted_dsp_fixture(KEY);
    let mut call = chat(&bus);
    let mut tx = bus.start().unwrap();
    assert!(tx.push(11, &SONG));
    check(&mut call, 10, YES, Action::Bypass, 0.125);
    assert!(tx.push(20, &SONG));
    check(&mut call, 20, YES, Action::Mixed, 0.375);
    check(&mut call, 19, YES, Action::Bypass, 0.125);
    assert!(!tx.push(19, &SONG));
    check(&mut call, 21, YES, Action::Bypass, 0.125);
}
