//! Which store may keep or read what: a weaker store and a secret kept in a weaker way are refused,
//! each by its own error, and `delete`, `clear` and `security` never are.

use super::fake::Entry;
use super::{
    ANY, APP_ONLY, BOTH, Call, FakeKeeper, HARDWARE, NAME, clear, delete, done, found, get, none,
    put, refused, rig, security, unlock,
};
use crate::platform::{ErrorCode, GET, PUT, SECURITY, Strength, UNLOCK};
use crate::security::{KeyHolder, Readers};
use crate::wire::{Switches, request};

/// The keeper with this store's switches replaced by `switches`.
fn with_switches((method, mut payload): Call, switches: u8) -> Call {
    payload[1] = switches;
    (method, payload)
}

#[test]
fn a_weaker_store_is_refused_before_a_put() {
    for (keeper, strength, answer) in [
        (FakeKeeper::weak(), APP_ONLY, ErrorCode::TooWeak),
        (FakeKeeper::with_chip(), APP_ONLY, ErrorCode::TooWeak),
        (FakeKeeper::weak(), HARDWARE, ErrorCode::NoHardware),
    ] {
        let rig = rig(keeper);
        assert_eq!(rig.ask(put(strength, NAME, b"secret")), refused(answer));
        let calls = rig.calls();
        assert!(
            calls.iter().all(|call| *call == "has_hardware"),
            "nothing is looked at or stored: {calls:?}"
        );
        assert_eq!(rig.entry(NAME), None);
    }
}

#[test]
fn a_secret_kept_in_a_weaker_way_is_refused() {
    // The store passes and the secret does not. The keeper hands it out: the engine's own check is
    // what refuses it.
    let rig = rig(FakeKeeper::with_chip().holding(NAME, Entry::basic(b"old")));
    assert_eq!(rig.ask(get(HARDWARE, NAME)), refused(ErrorCode::TooWeak));
    assert_eq!(rig.entry(NAME), Some(Entry::basic(b"old")), "it is kept");
    assert_eq!(rig.ask(get(ANY, NAME)), found(b"old"));
}

#[test]
fn a_store_that_asks_for_less_reads_both() {
    let keeper = FakeKeeper::with_chip()
        .holding("basic", Entry::basic(b"one"))
        .holding("chip", Entry::in_hardware(b"two"));
    let rig = rig(keeper);
    assert_eq!(rig.ask(get(ANY, "basic")), found(b"one"));
    assert_eq!(rig.ask(get(ANY, "chip")), found(b"two"));
    assert_eq!(rig.ask(get(HARDWARE, "chip")), found(b"two"));
}

#[test]
fn a_put_takes_the_strength_of_its_own_store() {
    let rig = rig(FakeKeeper::with_chip().holding(NAME, Entry::in_hardware(b"old")));
    assert_eq!(rig.ask(put(ANY, NAME, b"new")), done());
    assert_eq!(rig.entry(NAME), Some(Entry::basic(b"new")));
    assert_eq!(rig.ask(put(HARDWARE, NAME, b"newer")), done());
    assert_eq!(rig.entry(NAME), Some(Entry::in_hardware(b"newer")));
}

#[test]
fn delete_and_clear_work_in_a_weak_store() {
    let rig = rig(FakeKeeper::weak()
        .holding(NAME, Entry::basic(b"one"))
        .holding("other", Entry::basic(b"two")));
    assert_eq!(rig.ask(delete(NAME)), Ok(vec![1, 1]));
    assert_eq!(rig.ask(delete(NAME)), Ok(vec![1, 0]), "it is gone");
    assert_eq!(rig.ask(clear()), done());
    assert_eq!(rig.entry("other"), None);
    assert_eq!(rig.calls(), ["delete", "delete", "clear"]);
}

#[test]
fn no_hardware_is_said_by_its_own_error() {
    let keeper = FakeKeeper::weak().holding(NAME, Entry::basic(b"old"));
    let rig = rig(keeper);
    let no_hardware = refused(ErrorCode::NoHardware);
    assert_eq!(rig.ask(put(HARDWARE, NAME, b"new")), no_hardware);
    assert_eq!(rig.ask(get(HARDWARE, NAME)), no_hardware);
    assert_eq!(rig.ask(unlock(HARDWARE)), no_hardware);
    assert_eq!(rig.calls(), ["has_hardware"; 3]);
}

#[test]
fn hardware_in_doubt_is_the_keepers_answer() {
    let mut keeper = FakeKeeper::with_chip();
    keeper.hardware = Err(ErrorCode::Unavailable);
    let rig = rig(keeper);
    for call in [put(HARDWARE, NAME, b"new"), get(HARDWARE, NAME)] {
        assert_eq!(rig.ask(call), refused(ErrorCode::Unavailable));
    }
    assert_eq!(rig.calls(), ["has_hardware"; 2]);
}

#[test]
fn a_key_not_made_yet_is_not_no_hardware() {
    for key in [KeyHolder::NotMade, KeyHolder::Unknown] {
        let mut keeper = FakeKeeper::with_chip();
        keeper.key = key;
        let rig = rig(keeper);
        assert_eq!(rig.ask(put(HARDWARE, NAME, b"secret")), done(), "{key:?}");
        assert_eq!(rig.ask(get(HARDWARE, NAME)), found(b"secret"), "{key:?}");
        let calls = rig.calls();
        assert!(!calls.contains(&"security"), "it is not asked: {calls:?}");
    }
}

#[test]
fn unknown_does_not_pass_as_hardware() {
    // Neither for the store, nor for one secret in a store that has hardware.
    let store = rig(FakeKeeper::weak());
    assert_eq!(store.ask(security(HARDWARE)), Ok(vec![1, 2, 7]));
    let answer = store.ask(put(HARDWARE, NAME, b"secret"));
    assert_eq!(answer, refused(ErrorCode::NoHardware));
    let mut keeper = FakeKeeper::with_chip().holding(NAME, Entry::basic(b"secret"));
    keeper.key = KeyHolder::Unknown;
    let answer = rig(keeper).ask(get(HARDWARE, NAME));
    assert_eq!(answer, refused(ErrorCode::TooWeak));
}

#[test]
fn app_only_is_checked_before_in_hardware() {
    let rig = rig(FakeKeeper::weak());
    for call in [put(BOTH, NAME, b"secret"), get(BOTH, NAME), unlock(BOTH)] {
        assert_eq!(rig.ask(call), refused(ErrorCode::TooWeak));
    }
    assert_eq!(rig.calls(), [""; 0], "hardware is not asked for");
}

#[test]
fn app_only_needs_this_app_alone() {
    for (readers, answer) in [
        (Readers::ThisApp, none()),
        (Readers::AnyProgramOfTheUser, refused(ErrorCode::TooWeak)),
    ] {
        let mut keeper = FakeKeeper::good();
        keeper.readers = readers;
        assert_eq!(rig(keeper).ask(get(APP_ONLY, NAME)), answer, "{readers:?}");
    }
}

#[test]
fn only_the_simulators_build_lets_app_only_pass() {
    use crate::platform::engine::{IS_SIMULATOR, passes_app_only};

    let any = Readers::AnyProgramOfTheUser;
    assert!(passes_app_only(any, true) && !passes_app_only(any, false));
    assert!(passes_app_only(Readers::ThisApp, false));
    let is_simulator = cfg!(target_abi = "sim") && cfg!(target_vendor = "apple");
    assert_eq!(IS_SIMULATOR, is_simulator);
}

#[test]
fn security_takes_the_readers_from_readers() {
    // The keeper's `security` names a key alone, so no slip there says "this app".
    for (keeper, readers) in [(FakeKeeper::good(), 1), (FakeKeeper::with_chip(), 2)] {
        let answer = rig(keeper).ask(security(ANY)).expect("an answer");
        assert_eq!(answer[1], readers);
    }
}

#[test]
fn what_needs_no_strength_is_never_refused_for_it() {
    for code in [ErrorCode::TooWeak, ErrorCode::NoHardware] {
        for (step, call) in [
            ("delete", delete(NAME)),
            ("clear", clear()),
            ("security", security(ANY)),
        ] {
            let rig = rig(FakeKeeper::good().when(step, move || Err(code)));
            assert_eq!(rig.ask(call), refused(ErrorCode::Unavailable), "{step}");
        }
    }
}

#[test]
fn an_unknown_switch_is_too_weak() {
    let rig = rig(FakeKeeper::good().holding(NAME, Entry::in_hardware(b"old")));
    for bit in 2..8 {
        for call in [put(ANY, NAME, b"new"), get(ANY, NAME), unlock(ANY)] {
            let answer = rig.ask(with_switches(call, 1 << bit));
            assert_eq!(answer, refused(ErrorCode::TooWeak), "bit {bit}");
        }
    }
    assert_eq!(rig.calls(), [""; 0], "the keeper is not asked");
}

#[test]
fn security_answers_with_an_unknown_switch() {
    let rig = rig(FakeKeeper::with_chip());
    let answer = rig.ask(with_switches(security(ANY), 0b1000_0110));
    assert_eq!(answer, Ok(vec![1, 2, 4]));
    assert_eq!(super::fake::lock(&rig.store).strengths, [HARDWARE]);
}

#[test]
fn security_and_unlock_carry_the_switches() {
    let strengths = [ANY, APP_ONLY, HARDWARE, BOTH];
    let rig = rig(FakeKeeper::good());
    for strength in strengths {
        assert_eq!(rig.ask(security(strength)), Ok(vec![1, 1, 3]));
        assert_eq!(rig.ask(unlock(strength)), done());
    }
    let given = super::fake::lock(&rig.store).strengths.clone();
    let twice: Vec<Strength> = strengths.iter().flat_map(|s| [*s, *s]).collect();
    assert_eq!(given, twice);
    // One byte, the same four in every method that has it.
    for (number, strength) in [(0, ANY), (1, APP_ONLY), (2, HARDWARE), (3, BOTH)] {
        assert_eq!(Switches::of(strength), Switches(number));
        assert_eq!(Switches(number).known(), strength);
        assert_eq!(request::security(Switches(number)).finish(), [1, number]);
        assert_eq!(request::unlock(Switches(number)).finish(), [1, number]);
    }
    assert_eq!([PUT, GET, SECURITY, UNLOCK], [1, 2, 5, 6]);
}

#[test]
fn unlock_of_a_weak_store_shows_nothing() {
    let rig = rig(FakeKeeper::weak());
    assert_eq!(rig.ask(unlock(APP_ONLY)), refused(ErrorCode::TooWeak));
    assert_eq!(rig.ask(unlock(HARDWARE)), refused(ErrorCode::NoHardware));
    assert!(!rig.calls().contains(&"unlock"));
}
