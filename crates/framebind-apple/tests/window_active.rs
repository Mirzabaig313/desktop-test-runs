//! The native Mac tells the app whether its window looks active: `HostWindow.looksActive`, the key
//! or the main window, as AppKit's own materials follow it, and whether it is the key window, as
//! AppKit's controls follow it. Both are sent once the window is ordered front and on each change of
//! either state, and the iPhone shell never sends them. The Swift files
//! are read as text, so this builds and runs on any host. What the call does is tested through the
//! export (`src/ffi/tests/display.rs`).

use std::fs;
use std::path::Path;

mod shell_code;
use shell_code::{body_of, code_of, comes_before, squeezed};

const SYNC: &str = "syncWindowActive()";

#[test]
fn the_window_looks_active_while_key_or_main() {
    let window = code_of("macOS/HostWindow.swift");
    assert!(squeezed(&window).contains("var looksActive: Bool { isKeyWindow || isMainWindow }"));
    for (head, call) in [
        ("func windowDidBecomeKey(", "onBecomeKey?()"),
        ("func windowDidResignKey(", "onResignKey?()"),
        ("func windowDidBecomeMain(", "onMainChange?()"),
        ("func windowDidResignMain(", "onMainChange?()"),
    ] {
        assert!(body_of(&window, head).contains(call), "{head}");
    }
}

#[test]
fn every_change_of_the_window_is_sent() {
    let app = code_of("macOS/HostApp.swift");
    for head in [
        "window.onMainChange =",
        "private func windowBecameKey(",
        "private func windowResignedKey(",
    ] {
        assert!(body_of(&app, head).contains(SYNC), "{head}");
    }
    let sends = body_of(&app, "private func syncWindowActive(");
    assert!(sends.contains("let activeChanged = session.setWindowActive(window.looksActive)"));
    // The call first: a `||` whose left side is true would skip it.
    let focused = "afterCall(session.setWindowFocused(window.isKeyWindow) || activeChanged)";
    assert!(sends.contains(focused));
    for call in ["setWindowActive(", "setWindowFocused("] {
        assert_eq!(app.matches(call).count(), 1, "one place sends it: {call}");
    }
}

#[test]
fn the_first_value_is_sent_once_the_window_is_in_front() {
    // Before the order a window is neither key nor main, and every window would open inactive.
    let app = code_of("macOS/HostApp.swift");
    let front = body_of(&app, "func applicationDidFinishLaunching(")
        .split("window.center()")
        .nth(1)
        .expect("the launch places the window");
    let order = "window.makeKeyAndOrderFront(nil)";
    assert!(comes_before(front, order, SYNC));
    let view = body_of(&app, "private func makeHostView(");
    assert!(!view.contains(SYNC), "not before the order");
}

#[test]
fn the_iphone_shell_never_sends_it() {
    let folder = "../../apple/FramebindHost/Sources/FramebindHost/iOS";
    let files = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(folder));
    let mut read = 0;
    for file in files.expect("the iOS folder is readable") {
        let name = file.expect("a folder entry is readable").file_name();
        let code = code_of(&format!("iOS/{}", name.to_string_lossy()));
        for call in ["setWindowActive", "setWindowFocused", "set_window_"] {
            assert!(!code.contains(call), "{name:?}");
        }
        read += 1;
    }
    assert!(read > 0, "the iPhone shell has files");
}
