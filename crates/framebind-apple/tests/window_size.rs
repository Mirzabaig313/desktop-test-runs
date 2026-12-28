//! The Mac's Swift shell, read as text, makes its window as large as the app asks, and as it always
//! was when the app asks for nothing.

mod shell_code;
use shell_code::{body_of, code_of, comes_before, squeezed};

#[test]
fn the_window_gets_the_sizes_the_app_asked_for() {
    let app = code_of("macOS/HostApp.swift");
    let launch = body_of(&app, "func applicationDidFinishLaunching(");
    let made = squeezed(launch);
    assert!(made.contains("start: session.windowSize(smallest: false)"));
    assert!(made.contains("smallest: session.windowSize(smallest: true)"));
    // `center` places the window by its size.
    assert!(comes_before(launch, "HostWindow(", "window.center()"));
    let session = code_of("Common/HostSession.swift");
    let asked = body_of(&session, "func windowSize(");
    assert!(asked.contains("framebind_host_window_size(handle, smallest, &out)"));
}

#[test]
fn a_window_fits_the_screen_and_an_app_that_asks_for_nothing_changes_nothing() {
    let window = code_of("macOS/HostWindow.swift");
    // `MAC_WINDOW_DP` in `src/host.rs` is the same size.
    assert!(window.contains("initialContentSize = NSSize(width: 960, height: 720)"));
    let made = body_of(&window, "init(title: String");
    assert!(made.contains("if let start { setSizes(start: start, smallest: smallest) }"));
    let sizes = body_of(&window, "private func setSizes(");
    assert!(sizes.contains("contentRect(forFrameRect: $0)"));
    assert!(sizes.contains("let fitted = Self.smaller(start, free)"));
    assert!(sizes.contains("setContentSize(fitted)"));
}
