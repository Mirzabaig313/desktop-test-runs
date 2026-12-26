//! The registry of a real machine. Ignored by default: run on Windows with
//! `cargo test -p framebind-plugin-demo-desktop --lib -- --include-ignored`.

use super::{LocalMachine, MAX_REGISTRY_TEXT_UNITS, read_text};
use crate::source::System;
use crate::windows_values::{MODEL, Registry, RegistryText, WindowsSystem};

/// The build's number as text, which every Windows has.
const BUILD: RegistryText = RegistryText {
    key: r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    name: "CurrentBuildNumber",
};

#[test]
#[ignore = "reads this machine's registry: run with --include-ignored on Windows"]
fn a_text_is_read_with_its_nul() {
    let units = LocalMachine.read(BUILD).expect("every Windows has a build");
    let (nul, digits) = units.split_last().expect("a NUL at least");
    assert_eq!(*nul, 0);
    let build = String::from_utf16(digits).expect("a number");
    assert!(
        build.parse::<u32>().is_ok_and(|build| build >= 17_763),
        "{build}"
    );
}

#[test]
#[ignore = "reads this machine's registry: run with --include-ignored on Windows"]
fn what_is_no_text_is_not_there() {
    for (key, name) in [
        (BUILD.key, "No Such Value"),
        (r"SOFTWARE\No Such Key", BUILD.name),
        // A number, and bytes.
        (BUILD.key, "CurrentMajorVersionNumber"),
        (BUILD.key, "DigitalProductId"),
    ] {
        assert_eq!(
            LocalMachine.read(RegistryText { key, name }),
            None,
            "{name}"
        );
    }
}

#[test]
#[ignore = "reads this machine's registry: run with --include-ignored on Windows"]
fn this_machine_tells_its_version() {
    let system = WindowsSystem(LocalMachine);
    let version = system.os_version().expect("a Windows since 20H2");
    assert!(!version.is_empty() && version.is_ascii(), "{version}");
    // A virtual machine may have no model.
    if let Some(units) = LocalMachine.read(MODEL) {
        assert!(units.len() <= MAX_REGISTRY_TEXT_UNITS);
        assert_eq!(units.last(), Some(&0), "a text ends with its NUL");
        let model = system.model().expect("read a moment ago");
        assert!(!model.contains('\0') && model.trim() == model, "{model}");
    }
}

#[test]
#[ignore = "reads this machine's registry: run with --include-ignored on Windows"]
fn a_text_over_the_bound_is_not_there() {
    let units = LocalMachine.read(BUILD).expect("every Windows has a build");
    assert_eq!(read_text(BUILD, units.len()), Some(units.clone()));
    assert_eq!(read_text(BUILD, units.len() - 1), None);
}
