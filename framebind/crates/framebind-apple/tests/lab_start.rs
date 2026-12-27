//! The lab start of the two Swift shells, read as text: every line of it is in the compilation condition
//! `FRAMEBIND_LAB`, `--lab` is read in one place, its value goes to `framebind_host_create_lab` only,
//! and both shells start the lab timer, which ends when the host has no lab run.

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
    // A measure needs a release build, so a debug build is not what decides.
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

/// `code` without the lines between `#if FRAMEBIND_LAB` and its `#endif`: what an app compiles.
fn without_the_lab(code: &str) -> String {
    let mut kept = String::new();
    let mut in_lab = false;
    for line in code.lines() {
        match line.trim() {
            "#if FRAMEBIND_LAB" => in_lab = true,
            "#endif" if in_lab => in_lab = false,
            "#else" => assert!(!in_lab, "a lab condition with another half"),
            _ if in_lab => {}
            _ => {
                kept.push_str(line);
                kept.push('\n');
            }
        }
    }
    assert!(!in_lab, "a lab condition with no end");
    kept
}

#[test]
fn an_app_compiles_no_lab_code() {
    let common = ["Common/HostLog.swift", SESSION, ARGUMENT];
    for file in common.into_iter().chain(SHELLS) {
        let code = code_of(file);
        assert!(code.contains("#if FRAMEBIND_LAB"), "{file}");
        let app = without_the_lab(&code).to_lowercase();
        // `label` and `available` hold the three letters and are no lab words.
        let words = app.replace("label", "").replace("availab", "");
        assert!(!words.contains("lab"), "{file}: {words}");
    }
    let session = without_the_lab(&code_of(SESSION));
    assert!(session.contains("framebind_host_create("), "{session}");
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
