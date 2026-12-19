//! Secure Event Input on the native Mac is on while a secret field has the focus and off on every
//! way the focus leaves (D-SEC-22). The calls are counted per process, so one owner
//! (`macOS/SecureInput.swift`) makes each only on a change, and every path that can end the focus
//! runs the one decision (`HostApp.syncSecureInput`), or the plain off at terminate. The request
//! drain reads the pasteboard only within the user's own action. The Swift files are read as text,
//! so this builds and runs on any host and fails when a path loses its call or its guard.

use std::fs;
use std::path::{Path, PathBuf};

const SHELL: &str = "../../apple/FramebindHost/Sources/FramebindHost";

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(path).unwrap_or_else(|_| panic!("a repository file is readable"))
}

fn mac(file: &str) -> String {
    read(&format!("{SHELL}/macOS/{file}"))
}

/// Every file of the Mac shell, with its code.
fn mac_files() -> Vec<(PathBuf, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("{SHELL}/macOS"));
    fs::read_dir(folder)
        .unwrap_or_else(|_| panic!("the macOS folder is readable"))
        .map(|entry| {
            let entry = entry.unwrap_or_else(|_| panic!("a folder entry is readable"));
            let source = fs::read_to_string(entry.path())
                .unwrap_or_else(|_| panic!("a shell file is readable"));
            (entry.path(), code_only(&source))
        })
        .collect()
}

/// `source` with every `//` comment cut, so a comment that names a call does not count.
fn code_only(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The body of the first function or closure whose code line holds `head`, from the `{` after
/// it to its matching `}`; `None` when no line holds it or its braces do not close.
fn body_of<'a>(code: &'a str, head: &str) -> Option<&'a str> {
    let at = code.find(head)?;
    let open = at + code[at..].find('{')?;
    let mut depth = 0usize;
    for (offset, c) in code[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&code[open..=open + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the body of `head` in `code` holds `call`.
fn runs(code: &str, head: &str, call: &str) -> bool {
    body_of(code, head).is_some_and(|body| body.contains(call))
}

const SYNC: &str = "syncSecureInput()";

/// The ways in and out of a secret field's focus in `HostApp.swift`, each with the function or
/// closure and the call it must run: every call, frame and wake delivery (the drain's focus moves
/// and blur come there), background, a window that stops or starts being key, and the host view's
/// first responder change, whose resign turns it off at once; a window shown or hidden, since the
/// app hears of it inside the call and may move the focus.
const APP_PATHS: [(&str, &str); 12] = [
    ("private func afterCall(", SYNC),
    ("session.onWake =", "afterCall("),
    ("func applicationDidResignActive(", SYNC),
    ("func applicationDidBecomeActive(", SYNC),
    ("private func windowResignedKey(", SYNC),
    ("window.onResignKey =", "windowResignedKey()"),
    ("window.onBecomeKey =", "windowBecameKey()"),
    ("private func windowBecameKey(", SYNC),
    ("private func setShown(", "afterCall("),
    ("view.onFirstResponderChange =", "firstResponderChanged("),
    (
        "private func firstResponderChanged(",
        "secureInput.turnOff()",
    ),
    ("private func firstResponderChanged(", SYNC),
];

/// Whether `first` comes before `then` in the body of `head`.
fn in_order(code: &str, head: &str, first: &str, then: &str) -> bool {
    let body = body_of(code, head).unwrap_or("");
    matches!((body.find(first), body.find(then)), (Some(a), Some(b)) if a < b)
}

/// The paths of `app` (HostApp.swift's code) that do not run their call; the after-call step
/// when it decides before the drain has moved the focus; and the terminate path when it does not
/// turn Secure Event Input off before the host ends.
fn paths_without_the_off(app: &str) -> Vec<&'static str> {
    let mut missing: Vec<&'static str> = APP_PATHS
        .iter()
        .filter(|(head, call)| !runs(app, head, call))
        .map(|(head, _)| *head)
        .collect();
    if !in_order(app, "private func afterCall(", "drainRequests(", SYNC) {
        missing.push("the drain before the decision");
    }
    let shown = "private func setShown(";
    if !in_order(app, shown, "setForeground(", "afterCall(")
        || !in_order(app, shown, "afterCall(", "driver.pause()")
    {
        missing.push("the after-call step between the hide and the pause");
    }
    let terminate = "func applicationWillTerminate(";
    if !in_order(
        app,
        terminate,
        "secureInput.turnOff()",
        "session?.destroy()",
    ) {
        missing.push("func applicationWillTerminate(");
    }
    missing
}

/// What the decision in `app` fails to read: it is on only while all of these hold, joined with
/// `&&` and never `||`.
fn facts_the_decision_misses(app: &str) -> Vec<&'static str> {
    let body = body_of(app, "private func syncSecureInput(").unwrap_or("");
    let mut missing: Vec<&'static str> = [
        "FRAMEBIND_EDITOR_SECURE",
        "textInputHeld",
        "isKeyWindow",
        "firstResponder === hostView",
        "isActive",
        "secureInput.turnOff()",
        "secureInput.set(",
    ]
    .into_iter()
    .filter(|fact| !body.contains(fact))
    .collect();
    if body.contains("||") || !body.contains("&&") {
        missing.push("facts joined with && only");
    }
    missing
}

/// `code` with the first `call` inside the body of `head` taken out, whatever its indentation.
fn without(code: &str, head: &str, call: &str) -> String {
    let body = body_of(code, head).unwrap_or_else(|| panic!("the code has the path"));
    let offset = body
        .find(call)
        .unwrap_or_else(|| panic!("the path holds the call"));
    let start = body.as_ptr() as usize - code.as_ptr() as usize + offset;
    format!("{}{}", &code[..start], &code[start + call.len()..])
}

#[test]
fn every_way_out_runs_the_off() {
    let app = code_only(&mac("HostApp.swift"));
    assert_eq!(paths_without_the_off(&app), Vec::<&str>::new());
    assert_eq!(facts_the_decision_misses(&app), Vec::<&str>::new());
}

#[test]
fn the_window_and_view_report_each_change() {
    let window = code_only(&mac("HostWindow.swift"));
    assert!(runs(&window, "func windowDidResignKey(", "onResignKey?()"));
    assert!(runs(&window, "func windowDidBecomeKey(", "onBecomeKey?()"));
    let view = code_only(&mac("HostView.swift"));
    assert!(runs(
        &view,
        "override func resignFirstResponder(",
        "onFirstResponderChange?(false)"
    ));
    assert!(runs(
        &view,
        "override func becomeFirstResponder(",
        "onFirstResponderChange?(true)"
    ));
}

#[test]
fn a_blur_ends_the_held_text_input() {
    let drain = code_only(&mac("RequestDrain.swift"));
    let hide = drain
        .find("FRAMEBIND_REQUEST_HIDE_KEYBOARD")
        .map(|at| &drain[at..])
        .unwrap_or("");
    assert!(
        hide.split("case ")
            .next()
            .is_some_and(|arm| arm.contains("endTextInput()")),
        "HIDE_KEYBOARD ends the text input"
    );
    assert!(runs(
        &drain,
        "private func endTextInput(",
        "holdTextInput(false)"
    ));
}

#[test]
fn one_owner_balances_the_counted_calls() {
    let owner = code_only(&mac("SecureInput.swift"));
    assert_eq!(owner.matches("EnableSecureEventInput()").count(), 1);
    assert_eq!(owner.matches("DisableSecureEventInput()").count(), 1);
    let on = body_of(&owner, "private func turnOn(").unwrap_or("");
    let guard = on.find("guard !isOn else { return }");
    let call = on.find("EnableSecureEventInput()");
    assert!(
        matches!((guard, call), (Some(g), Some(c)) if g < c),
        "Enable only while off"
    );
    let off = body_of(&owner, "func turnOff(").unwrap_or("");
    let guard = off.find("guard isOn else { return }");
    let call = off.find("DisableSecureEventInput()");
    assert!(
        matches!((guard, call), (Some(g), Some(c)) if g < c),
        "Disable only while on"
    );
    for (path, code) in mac_files() {
        let calls = code.contains("SecureEventInput()") && !path.ends_with("SecureInput.swift");
        assert!(
            !calls,
            "{} calls Secure Event Input outside its owner",
            path.display()
        );
    }
}

#[test]
fn a_lost_call_is_found() {
    let app = code_only(&mac("HostApp.swift"));
    let no_resign = without(&app, "func applicationDidResignActive(", SYNC);
    assert_eq!(
        paths_without_the_off(&no_resign),
        vec!["func applicationDidResignActive("]
    );
    let no_wake = without(&app, "session.onWake =", "afterCall(");
    assert_eq!(paths_without_the_off(&no_wake), vec!["session.onWake ="]);
    let late = without(
        &app,
        "func applicationWillTerminate(",
        "secureInput.turnOff()",
    );
    assert_eq!(
        paths_without_the_off(&late),
        vec!["func applicationWillTerminate("]
    );
    let drain_after = without(&app, "private func afterCall(", "drainRequests(");
    assert!(paths_without_the_off(&drain_after).contains(&"the drain before the decision"));
    let no_step = without(&app, "private func setShown(", "afterCall(");
    assert_eq!(
        paths_without_the_off(&no_step),
        vec![
            "private func setShown(",
            "the after-call step between the hide and the pause"
        ]
    );
    let no_key = without(&app, "private func syncSecureInput(", "window.isKeyWindow");
    assert_eq!(facts_the_decision_misses(&no_key), vec!["isKeyWindow"]);
    let either = app.replacen("secret && focused", "secret || focused", 1);
    assert_ne!(either, app, "the decision's join was found");
    assert_eq!(
        facts_the_decision_misses(&either),
        vec!["facts joined with && only"]
    );
}

const READ: &str = "clipboard.paste(";

/// What the drain (`RequestDrain.swift`'s code) lacks of the rule that a paste is read only
/// within the user's own action.
fn paste_gaps(drain: &str) -> Vec<&'static str> {
    let arm = drain
        .split("case ")
        .find(|arm| arm.contains("FRAMEBIND_REQUEST_PASTE"))
        .unwrap_or("");
    let mut gaps = Vec::new();
    let guard = arm.find("guard isInUserAction else");
    if !matches!((guard, arm.find(READ)), (Some(g), Some(r)) if g < r) {
        gaps.push("the guard before the read");
    }
    if drain.matches(READ).count() != 1 {
        gaps.push("one read");
    }
    let action = body_of(drain, "private var isInUserAction").unwrap_or("");
    for fact in ["pasteActionRuns", "userActions > 0", "currentEvent"] {
        if !action.contains(fact) {
            gaps.push(fact);
        }
    }
    gaps
}

#[test]
fn a_paste_needs_the_users_action() {
    let drain = code_only(&mac("RequestDrain.swift"));
    assert_eq!(paste_gaps(&drain), Vec::<&str>::new());
    for (path, code) in mac_files() {
        let reads = code.contains(READ) && !path.ends_with("RequestDrain.swift");
        assert!(!reads, "{} reads a paste past the drain", path.display());
    }
    let view = code_only(&mac("TextInputView.swift"));
    assert!(runs(&view, "func paste(", "pasteActionRuns = false"));
}

#[test]
fn a_lost_paste_guard_is_found() {
    let drain = code_only(&mac("RequestDrain.swift"));
    let open = drain.replacen("guard isInUserAction else", "if false", 1);
    assert_ne!(open, drain, "the guard was found to remove");
    assert_eq!(paste_gaps(&open), vec!["the guard before the read"]);
    let no_event = without(&drain, "private var isInUserAction", "currentEvent");
    assert_eq!(paste_gaps(&no_event), vec!["currentEvent"]);
}

#[test]
fn body_of_matches_nested_braces_and_skips_comments() {
    let code = code_only("func a() {\n  if x { y() }\n  // z() }\n  w()\n}\nfunc b() { v() }");
    assert_eq!(
        body_of(&code, "func a("),
        Some("{\n  if x { y() }\n  \n  w()\n}")
    );
    assert!(runs(&code, "func b(", "v()"));
    assert!(!runs(&code, "func a(", "z()"));
    assert_eq!(body_of(&code, "func c("), None);
}
