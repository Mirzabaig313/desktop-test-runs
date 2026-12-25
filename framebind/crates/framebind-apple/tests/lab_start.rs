//! The lab start of the two Swift shells, read as text: `--lab` is read in one place in every
//! build, its value goes to `framebind_host_create_lab` only, and both shells start the lab
//! timer, which ends when the host has no lab run.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const SESSION: &str = "Common/HostSession.swift";
const ARGUMENT: &str = "Common/LabArgument.swift";
const SHELLS: [&str; 2] = ["iOS/HostSceneDelegate.swift", "macOS/HostApp.swift"];

#[test]
fn the_argument_is_the_value_after_lab() {
    let code = squeezed(&code_of(ARGUMENT));
    assert!(code.contains("static let name = \"--lab\""), "{code}");
    assert!(code.contains("firstIndex(of: name)"), "{code}");
    assert!(code.contains("Array(arguments[index + 1].utf8)"), "{code}");
    // A measure needs a release build, so no build leaves the argument out.
    for file in [ARGUMENT, SESSION] {
        assert!(!code_of(file).contains("#if DEBUG"), "{file}");
    }
}

#[test]
fn the_value_goes_to_the_create_export_only() {
    let session = code_of(SESSION);
    let create = squeezed(body_of(&session, "func createHost("));
    assert!(create.contains("LabArgument.value"), "{create}");
    assert!(create.contains("framebind_host_create_lab("), "{create}");
    assert!(create.contains("framebind_host_create("), "{create}");
    // The other two uses ask only whether there is one.
    let uses = |file: &str| code_of(file).matches("LabArgument.").count();
    assert_eq!(uses(SESSION), 2, "the create and the timer");
    assert_eq!(uses("Common/HostLog.swift"), 1);
    let log = squeezed(&code_of("Common/HostLog.swift"));
    assert!(log.contains("LabArgument.value != nil"), "{log}");
    for file in SHELLS {
        assert_eq!(uses(file), 0, "{file}");
    }
}

#[test]
fn the_timer_ends_without_a_lab_run() {
    let session = code_of(SESSION);
    let start = squeezed(body_of(&session, "func startLabTimer("));
    let guard = "guard LabArgument.value != nil";
    assert!(
        comes_before(&start, guard, "framebind_host_lab_tick("),
        "{start}"
    );
    assert!(start.contains("Int32(FRAMEBIND_LAB_OFF)"), "{start}");
    assert!(start.contains("timer.invalidate()"), "{start}");
    let destroy = squeezed(body_of(&session, "func destroy("));
    assert!(destroy.contains("labTimer?.invalidate()"), "{destroy}");
}

#[test]
fn both_shells_start_the_timer_with_the_layer() {
    for file in SHELLS {
        let code = code_of(file);
        let layout = squeezed(body_of(&code, "func layout("));
        let attached = layout
            .split_once("if layerAttached { ")
            .and_then(|(_, rest)| rest.rsplit_once("if layerAttached { "))
            .map(|(_, rest)| rest)
            .unwrap_or_else(|| panic!("{file}: the attach"));
        assert!(attached.contains("session.startLabTimer()"), "{file}");
    }
}
