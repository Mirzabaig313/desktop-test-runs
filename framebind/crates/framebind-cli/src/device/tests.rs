//! `adb devices`' lines, the one-device rule and a device's ABI, through the fake system.

use std::path::Path;

use super::{
    Listed, MAX_SERIAL_CHARS, NotOne, Refusal, State, abi_of, is_serial, list, parse, pick,
    property, the_one,
};
use crate::system::fake::FakeSystem;
use crate::system::{Captured, Os};

const ADB: &str = "/sdk/platform-tools/adb";

fn listed(serial: &str, state: State) -> Listed {
    Listed {
        serial: serial.to_owned(),
        state,
    }
}

fn lines(text: &str) -> Vec<String> {
    Captured::exited(0, text, "").output_lines()
}

#[test]
fn devices_output_with_crlf_parses() {
    let parsed = parse(&lines(
        "* daemon started successfully\r\nList of devices attached\r\nemulator-5554\tdevice\r\n\
         R5CT\tdevice\r\n\r\n",
    ));
    assert_eq!(
        parsed,
        [
            listed("emulator-5554", State::Ready),
            listed("R5CT", State::Ready)
        ]
    );
}

#[test]
fn unauthorized_is_reported() {
    let parsed = parse(&lines("List of devices attached\nR5CT\tunauthorized\n"));
    assert_eq!(parsed, [listed("R5CT", State::Unauthorized)]);
    assert_eq!(the_one(&parsed), Err(NotOne::Unauthorized));
}

#[test]
fn offline_devices_are_skipped() {
    let parsed = parse(&lines(
        "List of devices attached\nold\toffline\nR5CT\tdevice\nbad\tno permissions\n",
    ));
    assert_eq!(parsed[0], listed("old", State::Other));
    assert_eq!(parsed[2], listed("bad", State::Other));
    assert_eq!(the_one(&parsed).map(|one| one.serial.as_str()), Ok("R5CT"));
    assert_eq!(the_one(&parsed[..1]), Err(NotOne::None));
}

#[test]
fn a_ready_device_wins_over_an_unauthorized_one() {
    let parsed = [
        listed("locked", State::Unauthorized),
        listed("R5CT", State::Ready),
    ];
    assert_eq!(the_one(&parsed).map(|one| one.serial.as_str()), Ok("R5CT"));
}

#[test]
fn two_ready_devices_are_several() {
    let parsed = [listed("a", State::Ready), listed("b", State::Ready)];
    assert_eq!(the_one(&parsed), Err(NotOne::Several));
    assert_eq!(the_one(&[]), Err(NotOne::None));
}

#[test]
fn the_list_runs_adb_devices() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        ADB,
        &["devices"],
        Captured::exited(0, "List of devices attached\nR5CT\tdevice\n", ""),
    );
    let found = list(&fake, false, Path::new(ADB), Path::new("/work")).expect("listed");
    assert_eq!(found, [listed("R5CT", State::Ready)]);
    assert_eq!(fake.invocations()[0].folder(), Path::new("/work"));
}

/// `adb devices` would start the server itself, and on Windows hand it the tool's own output.
#[test]
fn windows_starts_the_server_first() {
    for (os, expected) in [
        (Os::Windows, vec!["start-server", "devices"]),
        (Os::MacOs, vec!["devices"]),
        (Os::Linux, vec!["devices"]),
    ] {
        let mut fake = FakeSystem::new(os);
        fake.answer(ADB, &["devices"], Captured::exited(0, "R5CT\tdevice\n", ""));
        let found = list(&fake, false, Path::new(ADB), Path::new("/work"));
        assert_eq!(found, Some(vec![listed("R5CT", State::Ready)]), "{os:?}");
        let asked: Vec<_> = fake
            .invocations()
            .iter()
            .map(|run| run.arguments()[0].to_string_lossy().into_owned())
            .collect();
        assert_eq!(asked, expected, "{os:?}");
    }
}

/// Asking on would start the server the other way.
#[test]
fn a_server_that_does_not_start_lists_nothing() {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.answer(ADB, &["start-server"], Captured::exited(1, "", ""));
    assert_eq!(list(&fake, false, Path::new(ADB), Path::new("/work")), None);
    assert_eq!(fake.invocations().len(), 1);
}

#[test]
fn a_failed_adb_devices_lists_nothing() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(ADB, &["devices"], Captured::exited(1, "", "error\n"));
    assert_eq!(list(&fake, false, Path::new(ADB), Path::new("/work")), None);
}

#[test]
fn a_property_is_its_first_nonempty_line() {
    let mut fake = FakeSystem::new(Os::Windows);
    let arguments = ["-s", "R5CT", "shell", "getprop", "ro.product.cpu.abi"];
    fake.answer(ADB, &arguments, Captured::exited(0, "\r\n x86_64 \r\n", ""));
    let found = property(
        &fake,
        false,
        Path::new(ADB),
        Path::new("/work"),
        "R5CT",
        arguments[4],
    );
    assert_eq!(found.as_deref(), Some("x86_64"));
    fake.replace_answer(ADB, &arguments, Captured::exited(1, "x86_64\n", ""));
    let failed = property(
        &fake,
        false,
        Path::new(ADB),
        Path::new("/work"),
        "R5CT",
        arguments[4],
    );
    assert_eq!(failed, None);
}

#[test]
fn only_the_two_built_abis_are_known() {
    assert_eq!(abi_of("arm64-v8a"), Some("arm64-v8a"));
    assert_eq!(abi_of("x86_64"), Some("x86_64"));
    for other in ["armeabi-v7a", "x86", "", "arm64-v8a "] {
        assert_eq!(abi_of(other), None, "{other}");
    }
}

fn picked(listed: &[Listed], named: Option<&str>) -> Result<String, Refusal> {
    pick(listed, named).map(|one| one.serial.clone())
}

#[test]
fn a_named_ready_device_is_the_choice_among_several() {
    let parsed = [listed("a", State::Ready), listed("b", State::Ready)];
    assert_eq!(picked(&parsed, Some("b")), Ok("b".to_owned()));
    assert_eq!(picked(&parsed, None), Err(Refusal::Several));
}

#[test]
fn a_named_device_that_is_not_ready_is_refused() {
    let parsed = [
        listed("a", State::Ready),
        listed("locked", State::Unauthorized),
        listed("gone", State::Other),
    ];
    assert_eq!(picked(&parsed, Some("nope")), Err(Refusal::NotAttached));
    assert_eq!(picked(&parsed, Some("locked")), Err(Refusal::Unauthorized));
    assert_eq!(picked(&parsed, Some("gone")), Err(Refusal::NotReady));
    assert_eq!(
        picked(&parsed, Some("A")),
        Err(Refusal::NotAttached),
        "a serial matches exactly"
    );
}

#[test]
fn no_name_takes_the_one_device_rule() {
    assert_eq!(picked(&[], None), Err(Refusal::NoneReady));
    let locked = [listed("locked", State::Unauthorized)];
    assert_eq!(picked(&locked, None), Err(Refusal::Unauthorized));
    let one = [listed("old", State::Other), listed("R5CT", State::Ready)];
    assert_eq!(picked(&one, None), Ok("R5CT".to_owned()));
}

#[test]
fn a_serial_the_tool_cannot_pass_on_is_refused() {
    for odd in ["-x", "a b", "a;b", "a$b", "", "a\u{e9}", "a\"b", "a`b"] {
        let parsed = [listed(odd, State::Ready)];
        assert_eq!(picked(&parsed, None), Err(Refusal::OddSerial), "{odd:?}");
        assert_eq!(
            picked(&parsed, Some(odd)),
            Err(Refusal::OddSerial),
            "{odd:?}"
        );
    }
    let long = "a".repeat(MAX_SERIAL_CHARS + 1);
    assert!(!is_serial(&long));
    assert!(is_serial(&long[1..]));
}

#[test]
fn the_serials_adb_prints_are_accepted() {
    for usual in [
        "R5CT1234ABC",
        "emulator-5554",
        "192.168.1.20:5555",
        "adb-R5CT-x1y2._adb-tls-connect._tcp",
        "0123456789ABCDEF",
    ] {
        assert!(is_serial(usual), "{usual}");
    }
}
