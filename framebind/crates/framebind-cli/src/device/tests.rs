//! `adb devices`' lines, the one-device rule and a device's ABI, through the fake system.

use std::path::Path;

use super::{Listed, NotOne, State, abi_of, list, parse, property, the_one};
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
