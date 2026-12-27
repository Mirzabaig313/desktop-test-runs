//! The order of the checks: every request here has two faults, and the first check decides.

use framebind_core::plugin::PluginError;

use super::fake::Entry;
use super::{
    ANY, APP_ONLY, Answer, BOTH, Call, FakeKeeper, HARDWARE, NAME, Rig, delete, get, next, put,
    refused, rig, security, unlock,
};
use crate::MAX_SECRETS;
use crate::platform::{CLEAR, ErrorCode, GET, PUT};
use crate::wire::{Switches, request};

/// Any program reads it, no hardware, a newer version's secret under `newer`, and full.
fn at_fault() -> FakeKeeper {
    let mut keeper = FakeKeeper::weak().holding("newer", Entry::Newer);
    for number in 1..MAX_SECRETS {
        keeper = keeper.holding(&format!("n{number}"), Entry::basic(b"x"));
    }
    keeper
}

/// A put or a get with a switch that this version does not know.
fn unknown(name: &str, secret: Option<&[u8]>) -> Call {
    let switches = Switches(0b111);
    match secret {
        Some(secret) => (PUT, request::put(switches, name, secret).finish()),
        None => (GET, request::get(switches, name).finish()),
    }
}

/// The same call with a byte behind its end.
fn too_long((method, mut payload): Call) -> Call {
    payload.push(0);
    (method, payload)
}

#[test]
fn the_checks_come_in_the_designs_order() {
    let bad_message = || Err(PluginError::BadMessage);
    let large = vec![b'x'; crate::MAX_SECRET_BYTES + 1];
    let cases: [(&str, Call, Answer); 17] = [
        (
            "message, switches",
            too_long(unknown(NAME, None)),
            bad_message(),
        ),
        ("message, name", too_long(delete("Bad")), bad_message()),
        (
            "switches, name",
            unknown("Bad", Some(b"x")),
            refused(ErrorCode::TooWeak),
        ),
        (
            "switches, name, get",
            unknown("Bad", None),
            refused(ErrorCode::TooWeak),
        ),
        (
            "switches, size",
            unknown(NAME, Some(b"")),
            refused(ErrorCode::TooWeak),
        ),
        (
            "name, size",
            put(ANY, "Bad", b""),
            refused(ErrorCode::BadName),
        ),
        (
            "name, app only",
            put(APP_ONLY, "Bad", b"x"),
            refused(ErrorCode::BadName),
        ),
        (
            "name, app only, get",
            get(APP_ONLY, "Bad"),
            refused(ErrorCode::BadName),
        ),
        (
            "name, hardware",
            get(HARDWARE, "Bad"),
            refused(ErrorCode::BadName),
        ),
        (
            "empty, app only",
            put(APP_ONLY, NAME, b""),
            refused(ErrorCode::Empty),
        ),
        (
            "size, app only",
            put(APP_ONLY, NAME, &large),
            refused(ErrorCode::TooLarge),
        ),
        (
            "size, hardware",
            put(HARDWARE, NAME, &large),
            refused(ErrorCode::TooLarge),
        ),
        (
            "app only, hardware",
            put(BOTH, NAME, b"x"),
            refused(ErrorCode::TooWeak),
        ),
        (
            "app only, version",
            put(APP_ONLY, "newer", b"x"),
            refused(ErrorCode::TooWeak),
        ),
        (
            "hardware, version",
            put(HARDWARE, "newer", b"x"),
            refused(ErrorCode::NoHardware),
        ),
        (
            "hardware, full",
            put(HARDWARE, NAME, b"x"),
            refused(ErrorCode::NoHardware),
        ),
        (
            "version, full",
            put(ANY, "newer", b"x"),
            refused(ErrorCode::UnknownVersion),
        ),
    ];
    let rig = rig(at_fault());
    for (faults, call, answer) in cases {
        assert_eq!(rig.ask(call), answer, "{faults}");
    }
    assert!(!rig.calls().contains(&"put"));
}

/// A rig whose keeper still works for a call that was cancelled.
fn stuck(keeper: FakeKeeper) -> (Rig, std::sync::mpsc::Sender<()>) {
    let (keeper, runs, go) = keeper.blocking("clear");
    let rig = rig(keeper);
    let first = rig.send((CLEAR, vec![1]));
    next(&runs, "the keeper works");
    rig.driver.cancel(&first);
    rig.driver.wait_for_calls();
    (rig, go)
}

#[test]
fn busy_comes_after_the_message_alone() {
    let (rig, _go) = stuck(at_fault());
    let malformed = rig.ask(too_long(get(ANY, NAME)));
    assert_eq!(malformed, Err(PluginError::BadMessage));
    let method = rig.ask((7, vec![1]));
    assert_eq!(method, Err(PluginError::UnknownMethod));
    for call in [
        unknown(NAME, None),
        put(APP_ONLY, "Bad", b""),
        delete("Bad"),
        security(ANY),
        unlock(BOTH),
    ] {
        assert_eq!(rig.ask(call), refused(ErrorCode::Busy));
    }
}

#[test]
fn a_second_unlock_is_judged_first() {
    let (shown_to, shown) = std::sync::mpsc::channel();
    let mut keeper = FakeKeeper::weak();
    keeper.on_unlock = super::unlock::waiting(shown_to);
    let rig = rig(keeper);
    let first = rig.send(unlock(ANY));
    next(&shown, "the first shows its window");
    let switch = rig.ask((crate::platform::UNLOCK, vec![1, 0b100]));
    assert_eq!(switch, refused(ErrorCode::TooWeak));
    assert_eq!(rig.ask(unlock(APP_ONLY)), refused(ErrorCode::TooWeak));
    assert_eq!(rig.ask(unlock(HARDWARE)), refused(ErrorCode::NoHardware));
    assert_eq!(rig.ask(unlock(ANY)), refused(ErrorCode::Busy));
    assert_eq!(first.try_answer(), None);
}
