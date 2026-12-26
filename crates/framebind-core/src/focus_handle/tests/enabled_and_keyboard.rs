//! A request follows the element's [enabled value](crate::BuildCx::bind_enabled) as a tap
//! does, and a request for the text input that already has the focus asks for the keyboard
//! again, as a second tap on it does.

use super::{app, bound_field, column, focused, is_start, sized};
use crate::{BuildCx, ElementId, FocusHandle, PlatformRequest, signal};

/// A 100 × 48 dp box with a tap handler, its activation following `enabled`, bound to a new
/// handle.
fn gated_box(cx: &mut BuildCx, enabled: crate::Signal<bool>) -> (ElementId, FocusHandle) {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 48.0));
    cx.on_tap(e, || {});
    cx.bind_enabled(e, enabled);
    let handle = FocusHandle::new();
    cx.bind_focus_handle(e, &handle);
    (e, handle)
}

#[test]
fn a_request_for_an_element_whose_enabled_value_is_false_is_refused() {
    let (mut app, focus, (e, handle, enabled)) = app(|cx| {
        let enabled = signal(false);
        let (e, handle) = gated_box(cx, enabled);
        (column(cx, &[e]), (e, handle, enabled))
    });
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), None, "a tap on it runs nothing");
    assert_eq!(app.take_requests(), []);

    // The value is read when the request is applied: enabled again, the same request moves it.
    app.update(|| enabled.set(true));
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), Some(e));
}

#[test]
fn a_request_for_a_text_input_whose_enabled_value_is_false_is_refused() {
    let (mut app, focus, (handle, enabled)) = app(|cx| {
        let enabled = signal(false);
        let (field, handle) = bound_field(cx, "a");
        cx.bind_enabled(field, enabled);
        (column(cx, &[field]), (handle, enabled))
    });
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), [], "no keyboard for it");
    app.update(|| enabled.set(true));
    app.update(|| handle.focus());
    assert!(app.take_requests().iter().any(is_start));
}

#[test]
fn a_request_for_the_focused_text_input_shows_the_keyboard_again() {
    let (mut app, focus, (a, ha)) = app(|cx| {
        let (a, ha) = bound_field(cx, "a");
        (column(cx, &[a]), (a, ha))
    });
    app.update(|| ha.focus());
    assert_eq!(focused(&mut app, focus), Some(a));
    let first = app.take_requests();
    assert!(first.iter().any(is_start), "{first:?}");

    // The user closed the keyboard with Back; the app returns the focus to the field (a
    // failed check): the keyboard opens again, with no restart.
    app.update(|| ha.focus());
    assert_eq!(app.take_requests(), [PlatformRequest::ShowKeyboard]);
    assert_eq!(focused(&mut app, focus), Some(a));
}

#[test]
fn a_request_for_a_focused_element_that_is_no_text_input_asks_for_no_keyboard() {
    let (mut app, focus, (e, handle)) = app(|cx| {
        let enabled = signal(true);
        let (e, handle) = gated_box(cx, enabled);
        (column(cx, &[e]), (e, handle))
    });
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), Some(e));
    app.update(|| handle.focus());
    assert_eq!(app.take_requests(), []);
}

#[test]
fn a_request_for_the_focused_text_input_turned_unfocusable_asks_for_no_keyboard() {
    let (mut app, focus, (a, ha, enabled)) = app(|cx| {
        let enabled = signal(true);
        let (a, ha) = bound_field(cx, "a");
        cx.bind_enabled(a, enabled);
        (column(cx, &[a]), (a, ha, enabled))
    });
    app.update(|| ha.focus());
    assert_eq!(focused(&mut app, focus), Some(a));
    app.take_requests();
    // Its enabled value turns false while it keeps the focus: a request for it is refused,
    // so no keyboard opens for a field a tap could not reach.
    app.update(|| enabled.set(false));
    app.update(|| ha.focus());
    assert_eq!(app.take_requests(), []);
}
