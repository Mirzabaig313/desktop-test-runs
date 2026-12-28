//! Focus handles: when a request moves the focus and when it is refused.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_layout::{Dimension, Direction, LayoutStyle};
use framebind_render::color::Rgba;
use framebind_text::{EditBuffer, TextStyle};

use crate::test_support::painter;
use crate::{
    App, BuildCx, Capitalize, EditColors, ElementId, EnterAction, FocusHandle, ImeEdit,
    InputConfig, InputKind, Key, KeyEvent, Modifiers, PlatformRequest, PointerEvent, PointerPhase,
    Role, Scope, Semantics, Signal, Visual, create_scope, effect, signal,
};

mod enabled_and_keyboard;
mod modal;

const INK: Rgba = Rgba(20, 20, 20, 255);
const SECOND_NS: i64 = 1_000_000_000;

fn sized(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

fn config() -> InputConfig {
    InputConfig {
        kind: InputKind::Text,
        action: EnterAction::Next,
        suggestions: true,
        capitalize: Capitalize::Sentences,
        read_only: false,
        copy_allowed: true,
        autofill: None,
    }
}

/// A box with `children` in a column that shrinks none of them.
fn column(cx: &mut BuildCx, children: &[ElementId]) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || LayoutStyle {
        direction: Direction::Column,
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    cx.set_children(e, children);
    e
}

/// A 300 × 40 dp one-line field without a tap handler.
fn field(cx: &mut BuildCx, buffer: Signal<EditBuffer>) -> ElementId {
    let text = cx.text(String::new, || {
        (TextStyle::new(16.0).with_line_height(1.25), INK)
    });
    cx.bind_layout(text, || sized(300.0, 40.0));
    let editable = cx.editable(
        text,
        buffer,
        || false,
        || true,
        || EditColors {
            caret: INK,
            selection: INK,
            composing: INK,
        },
    );
    cx.text_input(text, crate::TextInputConfig::new(editable, buffer, config));
    text
}

fn bound_field(cx: &mut BuildCx, text: &str) -> (ElementId, FocusHandle) {
    let id = field(cx, signal(EditBuffer::new(text)));
    let handle = FocusHandle::new();
    cx.bind_focus_handle(id, &handle);
    (id, handle)
}

/// A 100 × 48 dp button that runs `f` when tapped.
fn button(cx: &mut BuildCx, f: impl FnMut() + 'static) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 48.0));
    cx.on_tap(e, f);
    cx.bind_semantics(e, || Semantics {
        role: Role::Button,
        label: Some("Go".to_owned()),
        ..Semantics::default()
    });
    e
}

/// The app built by `build` on a 400 × 800 dp screen, painted once, with an empty outbox. Returned
/// with its focus signal.
fn app<T: Copy + 'static>(
    build: impl FnOnce(&mut BuildCx) -> (ElementId, T) + 'static,
) -> (App, Signal<Option<ElementId>>, T) {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let focus = cx.env().focus;
            let (root, value) = build(cx);
            o.set(Some((focus, value)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some());
    assert_eq!(app.take_requests(), []);
    let (focus, value) = out.get().expect("built");
    (app, focus, value)
}

fn focused(app: &mut App, focus: Signal<Option<ElementId>>) -> Option<ElementId> {
    app.update(|| focus.get_untracked())
}

/// The button is at the top left, 100 × 48 dp.
fn tap_button(app: &mut App) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 50.0, 24.0, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 50.0, 24.0, 0));
}

fn is_start(request: &PlatformRequest) -> bool {
    matches!(request, PlatformRequest::StartInput { .. })
}

#[test]
fn focus_moves_to_the_bound_field_and_starts_input() {
    let (mut app, focus, (a, b, hb)) = app(|cx| {
        let (a, _) = bound_field(cx, "a");
        let (b, hb) = bound_field(cx, "b");
        let go = button(cx, move || hb.focus());
        (column(cx, &[go, a, b]), (a, b, hb))
    });
    tap_button(&mut app);
    assert_eq!(focused(&mut app, focus), Some(b));
    let requests = app.take_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(is_start(&requests[0]), "the keyboard starts as for a tap");
    assert!(!requests.contains(&PlatformRequest::ShowKeyboard));
    assert!(app.update(|| hb.is_focused()));
    assert_ne!(focused(&mut app, focus), Some(a));
    app.update(|| hb.focus());
    assert_eq!(app.take_requests(), [PlatformRequest::ShowKeyboard]);
}

#[test]
fn is_focused_follows_the_focus() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let (mut app, focus, (b, hb)) = app(move |cx| {
        let (a, _) = bound_field(cx, "a");
        let (b, hb) = bound_field(cx, "b");
        let after = button(cx, || {});
        effect(move || l.borrow_mut().push(hb.is_focused()));
        (column(cx, &[a, b, after]), (b, hb))
    });
    assert_eq!(*log.borrow(), [false]);
    // The request is applied only in the flush.
    let during = app.update(|| {
        hb.focus();
        hb.is_focused()
    });
    assert!(!during);
    assert_eq!(*log.borrow(), [false, true], "the effect ran in that flush");
    assert_eq!(focused(&mut app, focus), Some(b));
    assert!(app.key_event(KeyEvent::new(Key::Tab, Modifiers::default())));
    assert_ne!(focused(&mut app, focus), Some(b));
    assert_eq!(*log.borrow(), [false, true, false]);
}

#[test]
fn an_unbound_handle_does_nothing() {
    let (mut app, focus, (handle, other)) = app(|cx| {
        let (a, other) = bound_field(cx, "a");
        (column(cx, &[a]), (FocusHandle::new(), other))
    });
    let shown = app.update(|| format!("{handle:?}"));
    assert_eq!(shown, "FocusHandle { element: None }");
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), []);
    assert!(!app.update(|| handle.is_focused()));
    assert!(app.frame(SECOND_NS).is_none(), "no frame for nothing");
    app.update(|| {
        other.focus();
        handle.focus();
    });
    assert!(app.update(|| other.is_focused()));
    // The bound element cannot be read outside the runtime.
    let shown = app.update(|| format!("{other:?}"));
    assert!(shown.starts_with("FocusHandle { element: Some("), "{shown}");
    assert_eq!(format!("{other:?}"), "FocusHandle { element: None }");
}

#[test]
fn a_handle_whose_scope_is_gone_does_nothing() {
    let (mut app, focus, (b, owner, dead)) = app(|cx| {
        let (a, _) = bound_field(cx, "a");
        let (b, _) = bound_field(cx, "b");
        let owner = create_scope(None);
        let dead = owner.run(FocusHandle::new);
        cx.bind_focus_handle(a, &dead);
        (column(cx, &[a, b]), (b, owner, dead))
    });
    app.update(|| owner.dispose());
    let (shown, focused_now) = app.update(|| {
        dead.focus();
        (format!("{dead:?}"), dead.is_focused())
    });
    assert_eq!(shown, "FocusHandle { element: None }");
    assert!(!focused_now);
    app.with_cx(|cx| cx.bind_focus_handle(b, &dead));
    app.update(|| dead.focus());
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), []);
}

#[test]
fn a_gone_element_is_not_focused() {
    let current = Rc::new(Cell::new(None));
    let c = current.clone();
    let (mut app, focus, (version, handle, loose)) = app(move |cx| {
        let version = signal(0_u32);
        let handle = FocusHandle::new();
        // Alive, but never given a parent.
        let (_, loose) = bound_field(cx, "loose");
        let holder = cx.element();
        cx.bind_children(holder, move |cx| {
            // Version 1 has no field. The others build a new one, bound to the handle.
            if version.get() == 1 {
                c.set(None);
                return Vec::new();
            }
            let id = field(cx, signal(EditBuffer::new("x")));
            cx.bind_focus_handle(id, &handle);
            c.set(Some(id));
            vec![id]
        });
        (column(cx, &[holder]), (version, handle, loose))
    });
    let first = current.get().expect("built");
    app.update(|| loose.focus());
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), []);
    // The rebuild of the same flush removes the element.
    app.update(|| {
        handle.focus();
        version.set(1);
    });
    assert_eq!(current.get(), None);
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), []);
    let shown = app.update(|| format!("{handle:?}"));
    assert_eq!(shown, "FocusHandle { element: None }");
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), []);
    app.update(|| version.set(2));
    let second = current.get().expect("rebuilt");
    assert_ne!(second, first);
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), Some(second));
    assert!(app.take_requests().iter().any(is_start));
}

#[test]
fn a_hidden_or_faded_element_is_not_focused() {
    let (mut app, focus, (hidden, fade, (a, ha), (b, hb))) = app(|cx| {
        let hidden = signal(true);
        let fade = signal(0.0_f32);
        let (a, ha) = bound_field(cx, "a");
        let (b, hb) = bound_field(cx, "b");
        let hiding = column(cx, &[a]);
        cx.bind_semantics(hiding, move || Semantics {
            hidden: hidden.get(),
            ..Semantics::default()
        });
        let fading = column(cx, &[b]);
        cx.bind_visual(fading, move || Visual::default().opacity(fade.get()));
        (
            column(cx, &[hiding, fading]),
            (hidden, fade, (a, ha), (b, hb)),
        )
    });
    app.update(|| ha.focus());
    app.update(|| hb.focus());
    assert_eq!(
        focused(&mut app, focus),
        None,
        "under a hidden and a faded-out ancestor"
    );
    assert_eq!(app.take_requests(), []);
    app.update(|| hidden.set(false));
    app.update(|| ha.focus());
    assert_eq!(focused(&mut app, focus), Some(a));
    app.update(|| fade.set(0.5));
    app.update(|| hb.focus());
    assert_eq!(focused(&mut app, focus), Some(b));
}

#[test]
fn a_disabled_element_is_not_focused() {
    let (mut app, focus, (disabled, (a, ha), (go, hgo))) = app(|cx| {
        let disabled = signal(true);
        let (a, ha) = bound_field(cx, "a");
        cx.bind_semantics(a, move || Semantics {
            disabled: disabled.get(),
            ..Semantics::default()
        });
        let go = button(cx, || {});
        cx.bind_semantics(go, move || Semantics {
            role: Role::Button,
            disabled: disabled.get(),
            ..Semantics::default()
        });
        let hgo = FocusHandle::new();
        cx.bind_focus_handle(go, &hgo);
        (column(cx, &[go, a]), (disabled, (a, ha), (go, hgo)))
    });
    app.update(|| ha.focus());
    app.update(|| hgo.focus());
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), []);
    app.update(|| disabled.set(false));
    app.update(|| hgo.focus());
    assert_eq!(focused(&mut app, focus), Some(go));
    app.update(|| ha.focus());
    assert_eq!(focused(&mut app, focus), Some(a));
}

#[test]
fn an_element_behind_a_modal_is_not_focused() {
    let (mut app, focus, (modal, (outside, h_out), (inside, h_in))) = app(|cx| {
        let modal = signal(true);
        let (outside, h_out) = bound_field(cx, "out");
        let (inside, h_in) = bound_field(cx, "in");
        let dialog = column(cx, &[inside]);
        cx.bind_semantics(dialog, move || Semantics {
            role: Role::Dialog,
            label: Some("Dialog".to_owned()),
            modal: modal.get(),
            ..Semantics::default()
        });
        (
            column(cx, &[outside, dialog]),
            (modal, (outside, h_out), (inside, h_in)),
        )
    });
    app.update(|| h_out.focus());
    assert_eq!(focused(&mut app, focus), None, "behind the shown modal box");
    assert_eq!(app.take_requests(), []);
    app.update(|| h_in.focus());
    assert_eq!(focused(&mut app, focus), Some(inside));
    app.take_requests();
    app.update(|| modal.set(false));
    app.update(|| h_out.focus());
    assert_eq!(focused(&mut app, focus), Some(outside));
}

#[test]
fn a_field_whose_buffer_is_gone_is_not_focused() {
    let (mut app, focus, (buffer_scope, handle)) = app(|cx| {
        let buffer_scope: Scope = create_scope(None);
        let buffer = buffer_scope.run(|| signal(EditBuffer::new("x")));
        let id = field(cx, buffer);
        let handle = FocusHandle::new();
        cx.bind_focus_handle(id, &handle);
        (column(cx, &[id]), (buffer_scope, handle))
    });
    app.update(|| buffer_scope.dispose());
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), None);
    assert_eq!(app.take_requests(), []);
}

#[test]
fn a_field_scrolled_out_of_view_takes_the_focus() {
    let reveals = Rc::new(RefCell::new(Vec::new()));
    let r = reveals.clone();
    let (mut app, focus, (far, handle)) = app(move |cx| {
        let gap = cx.element();
        cx.bind_layout(gap, || sized(40.0, 400.0));
        let (far, handle) = bound_field(cx, "far");
        let content = column(cx, &[gap, far]);
        let viewport = column(cx, &[content]);
        cx.bind_layout(viewport, || LayoutStyle {
            direction: Direction::Column,
            height: Dimension::Dp(100.0),
            ..LayoutStyle::default()
        });
        cx.bind_visual(viewport, || Visual::default().clip(true));
        cx.on_reveal(viewport, move |top, bottom| {
            r.borrow_mut().push((top, bottom))
        });
        (column(cx, &[viewport]), (far, handle))
    });
    assert_eq!(app.hit_box(far), None, "below the fold: not painted");
    app.update(|| handle.focus());
    assert_eq!(focused(&mut app, focus), Some(far));
    assert!(app.take_requests().iter().any(is_start));
    assert!(app.frame(SECOND_NS).is_some());
    assert_eq!(reveals.borrow().len(), 1);
}

#[test]
fn the_last_request_of_a_handler_wins() {
    let (mut app, focus, b) = app(|cx| {
        let (a, ha) = bound_field(cx, "a");
        let (b, hb) = bound_field(cx, "b");
        let go = button(cx, move || {
            ha.focus();
            hb.focus();
        });
        (column(cx, &[go, a, b]), b)
    });
    tap_button(&mut app);
    assert_eq!(focused(&mut app, focus), Some(b));
    let requests = app.take_requests();
    assert_eq!(
        requests.len(),
        1,
        "only the last field starts input: {requests:?}"
    );
    assert!(is_start(&requests[0]));
}

#[test]
fn focus_needs_no_rebuild_and_nothing_at_rest() {
    let builds = Rc::new(Cell::new(0_u32));
    let n = builds.clone();
    let (mut app, focus, (a, ha)) = app(move |cx| {
        n.set(n.get() + 1);
        let (a, ha) = bound_field(cx, "a");
        let root = column(cx, &[a]);
        // A move of the focus wants a frame for the reveal.
        cx.on_reveal(root, |_, _| {});
        (root, (a, ha))
    });
    assert!(app.frame(SECOND_NS).is_none());
    assert_eq!(app.next_deadline_ns(), None);
    app.update(|| ha.focus());
    assert_eq!(focused(&mut app, focus), Some(a));
    app.take_requests();
    assert!(app.frame(2 * SECOND_NS).is_some());
    let mut t = 3 * SECOND_NS;
    while app.frame(t).is_some() {
        t += SECOND_NS;
        assert!(t < 10 * SECOND_NS, "settles");
    }
    assert_eq!(app.next_deadline_ns(), None);
    app.update(|| ha.focus());
    assert!(app.frame(t + SECOND_NS).is_none());
    assert_eq!(app.take_requests(), [PlatformRequest::ShowKeyboard]);
    assert_eq!(builds.get(), 1, "nothing was rebuilt");
}

fn modal_dialog() -> Semantics {
    Semantics {
        role: Role::Dialog,
        label: Some("Dialog".to_owned()),
        modal: true,
        ..Semantics::default()
    }
}

#[test]
fn modal_opened_by_same_handler_leaves_field_unfocused() {
    let (mut app, focus, behind) = app(|cx| {
        let open = signal(false);
        let (behind, h_behind) = bound_field(cx, "behind");
        let go = button(cx, move || {
            open.set(true);
            h_behind.focus();
        });
        let layer = cx.element();
        cx.bind_children(layer, move |cx| {
            if !open.get() {
                return Vec::new();
            }
            let ok = button(cx, || {});
            let dialog = column(cx, &[ok]);
            cx.bind_semantics(dialog, modal_dialog);
            vec![dialog]
        });
        (column(cx, &[go, behind, layer]), behind)
    });
    tap_button(&mut app);
    assert_ne!(focused(&mut app, focus), Some(behind));
    assert_eq!(
        focused(&mut app, focus),
        None,
        "behind the dialog the tap opened"
    );
    assert_eq!(app.take_requests(), [], "no keyboard behind the dialog");
}

#[test]
fn a_field_in_a_modal_built_by_the_same_handler_takes_the_focus() {
    let (mut app, focus, (root, older)) = app(|cx| {
        let older = cx.element();
        cx.bind_layout(older, || sized(100.0, 48.0));
        cx.bind_semantics(older, modal_dialog);
        let root = column(cx, &[older]);
        (root, (root, older))
    });
    let inside = app.with_cx(|cx| {
        let (inside, handle) = bound_field(cx, "inside");
        let dialog = column(cx, &[inside]);
        cx.bind_semantics(dialog, modal_dialog);
        cx.set_children(root, &[older, dialog]);
        handle.focus();
        inside
    });
    assert_eq!(focused(&mut app, focus), Some(inside));
    let requests = app.take_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(is_start(&requests[0]));
}

/// What leaving field `a` for `b` did: the values of `a`'s focus over time, whether `a` is still
/// revealed, its composing range, and the platform requests.
type Left = (
    Vec<bool>,
    bool,
    Option<std::ops::Range<usize>>,
    Vec<PlatformRequest>,
);

fn leave_a(by_handle: bool) -> Left {
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let (mut app, focus, (a, a_buffer, revealed, hb)) = app(move |cx| {
        let focus = cx.env().focus;
        let a_buffer = signal(EditBuffer::new(""));
        let a = field(cx, a_buffer);
        let (b, hb) = bound_field(cx, "b");
        cx.on_tap(b, move || focus.set(Some(b)));
        // As the secret field does.
        let revealed = signal(false);
        effect(move || {
            let has_focus = focus.get() == Some(a);
            l.borrow_mut().push(has_focus);
            if !has_focus {
                revealed.set(false);
            }
        });
        (column(cx, &[a, b]), (a, a_buffer, revealed, hb))
    });
    app.update(|| focus.set(Some(a)));
    assert!(app.take_requests().iter().any(is_start));
    app.update(|| revealed.set(true));
    assert!(app.ime_edit(ImeEdit::Compose {
        text: "hel".into(),
        cursor: 1,
    }));
    app.take_requests();
    if by_handle {
        app.update(|| hb.focus());
    } else {
        // The middle of `b`, the second row of 40 dp.
        app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 150.0, 60.0, 0));
        app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 150.0, 60.0, 0));
    }
    assert_ne!(focused(&mut app, focus), Some(a));
    let still_revealed = app.update(|| revealed.get_untracked());
    let composing = app.update(|| a_buffer.with(EditBuffer::composing));
    let left = log.borrow().clone();
    (left, still_revealed, composing, app.take_requests())
}

#[test]
fn a_handle_move_blurs_the_field_it_leaves_as_a_tap_does() {
    let by_tap = leave_a(false);
    let by_handle = leave_a(true);
    assert_eq!(by_handle, by_tap);
    let (left, still_revealed, composing, requests) = by_handle;
    assert_eq!(left, [false, true, false], "`a` saw the focus go");
    assert!(!still_revealed, "re-masked");
    assert_eq!(composing, None, "its composition ended");
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(is_start(&requests[0]), "the keyboard restarts on `b`");
}
