//! The accessibility wiring of the Apple shell, read as text: the native Mac's flush comes first in
//! the after-call step and not when the window hides, its view turns a point of the screen into
//! one of its own, and both shells use one hook. What the calls do is tested through the exports
//! (`src/ffi/tests/accessibility/`, `tests/mac_elements/`).

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

#[test]
fn the_flush_is_first_after_every_call() {
    let app = code_of("macOS/HostApp.swift");
    let after = body_of(&app, "private func afterCall(");
    assert!(comes_before(
        after,
        "flushAccessibility()",
        "drainRequests("
    ));
    let after = squeezed(after);
    for wanted in [
        "frameOwed = frameOwed || wanted || flushed || drained",
        "scheduleFrame(wanted || flushed || drained)",
    ] {
        assert!(after.contains(wanted), "an action's frame is asked for");
    }
}

#[test]
fn a_hidden_window_is_told_nothing() {
    let app = code_of("macOS/HostApp.swift");
    let shown = squeezed(body_of(&app, "private func setShown("));
    assert!(
        comes_before(&shown, "isShown = shown", "session.setForeground(shown)"),
        "the hide's own step already knows"
    );
    assert!(comes_before(
        &shown,
        "session.setForeground(shown)",
        "if shown, layerAttached, AssistiveTechnology.isRunning { session.accessibilityAppear(running: true) }"
    ));
    let after = squeezed(body_of(&app, "private func afterCall("));
    assert!(
        after.contains("isShown || forElement ? session?.flushAccessibility() ?? false : false")
    );
    let connect = squeezed(body_of(&app, "private func connectAccessibility("));
    assert!(
        connect.contains("self?.afterCall(false, forElement: true)"),
        "an element's action on a hidden window runs"
    );
}

#[test]
fn the_view_is_attached_and_asked() {
    let app = code_of("macOS/HostApp.swift");
    assert!(
        body_of(&app, "private func makeHostView(").contains("connectAccessibility(session, view)")
    );
    let connect = squeezed(body_of(&app, "private func connectAccessibility("));
    for wired in [
        "session.attachAccessibility(view: view, hook: AccessibilityHook.call, context: hook)",
        "self?.session?.accessibilityElements()",
        "self?.session?.accessibilityHitTest(x: Double(point.x), y: Double(point.y))",
        "self?.session?.accessibilityFocused()",
        "accessibilityAppear(running: AssistiveTechnology.isRunning)",
    ] {
        assert!(connect.contains(wired), "{wired}");
    }
    let layout = body_of(&app, "private func layout(");
    assert!(comes_before(
        layout,
        "session.attach(",
        "accessibilityAppear(running: AssistiveTechnology.isRunning)"
    ));
    let ends = body_of(&app, "func applicationWillTerminate(");
    assert!(
        comes_before(ends, "session?.destroy()", "accessibilityHook = nil"),
        "Rust keeps the hook's address until the host ends"
    );
}

/// The view's answers: what Rust gives, else AppKit's own. No answer asks whether the window is
/// key, so an open menu or the About panel leaves the focused field the app's focus.
#[test]
fn the_view_answers_with_rusts_elements() {
    let view = code_of("macOS/HostView.swift");
    let hit = squeezed(body_of(&view, "override func accessibilityHitTest("));
    assert!(hit.contains("convert(window.convertPoint(fromScreen: point), from: nil)"));
    assert!(
        hit.contains("bounds.height - inView.y"),
        "AppKit's y goes up and Rust's goes down"
    );
    let focused = squeezed(body_of(&view, "override var accessibilityFocusedUIElement"));
    assert_eq!(
        focused,
        "{ onAccessibilityFocused?() ?? super.accessibilityFocusedUIElement }"
    );
    let children = squeezed(body_of(&view, "override func accessibilityChildren("));
    assert_eq!(children, "{ onAccessibilityElements?() }");
    let element = squeezed(body_of(&view, "override func isAccessibilityElement("));
    assert_eq!(element, "{ false }");
}

#[test]
fn both_shells_share_one_hook() {
    let hook = code_of("Common/AccessibilityHook.swift");
    assert!(squeezed(&hook).contains("DispatchQueue.main.async { hook.run() }"));
    for shell in ["iOS/HostSceneDelegate.swift", "macOS/HostApp.swift"] {
        let code = code_of(shell);
        assert!(code.contains("AccessibilityHook.call"), "{shell}");
        assert!(!code.contains("class AccessibilityHook"), "{shell}");
    }
}
