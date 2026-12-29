//! The Mac view's input context, read as text. AppKit starts its text services, AutoFill's helper
//! process among them, for a window whose first responder has one, and the view is always the first
//! responder.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const DRAIN: &str = "macOS/RequestDrain.swift";

#[test]
fn only_a_focused_field_has_a_context() {
    let view = code_of("macOS/HostView.swift");
    let body = squeezed(body_of(&view, "override var inputContext:"));
    // The user's own input source comes back through the context, so a restriction keeps it.
    let offered = "{ textInputHeld || romanInputOnly ? super.inputContext : nil }";
    assert_eq!(body, offered);
}

/// The first responder stays the same when a field gets the focus or loses it, so AppKit does not
/// ask again.
#[test]
fn the_context_follows_the_focus() {
    let drain = code_of(DRAIN);
    let hold = squeezed(body_of(&drain, "private func holdTextInput("));
    assert!(comes_before(
        &hold,
        "let last = inputContext",
        "textInputHeld = held"
    ));
    assert!(comes_before(
        &hold,
        "textInputHeld = held",
        "inputContext?.activate()"
    ));
    assert!(comes_before(
        &hold,
        "textInputHeld = held",
        "last.deactivate()"
    ));
    // Another window's text field may have taken the text input meanwhile.
    assert!(hold.contains("NSTextInputContext.current === last {"));
    // A window without the keyboard must not take the text input of the one that has it.
    let owns = "if window?.isKeyWindow == true, window?.firstResponder === self { inputContext?.activate() }";
    assert!(hold.contains(owns));
}

#[test]
fn a_restriction_is_lifted_before_the_context_goes() {
    let drain = code_of(DRAIN);
    let follow = squeezed(body_of(&drain, "func followInputSources("));
    assert!(comes_before(
        &follow,
        "restoreInputSources(context)",
        "context.deactivate()"
    ));
    // AppKit applies the user's own source again when the context becomes active, so it does so once
    // more before it goes.
    assert!(comes_before(
        &follow,
        "context.activate()",
        "if !textInputHeld { context.deactivate() }"
    ));
    let requests = body_of(&drain, "func drainRequests(");
    assert!(comes_before(
        requests,
        "session.takeRequest()",
        "followInputSources()"
    ));
}
