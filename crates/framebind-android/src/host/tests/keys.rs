//! Hardware key tests: Tab with nothing focused, and D-pad centre, Enter and soft arrows
//! around a field.

use super::*;

#[test]
fn tab_with_nothing_focused_starts_keyboard_navigation() {
    let (mut host, probe, _) = attached();
    draw(&mut host, &probe, 0);
    let before = host.core.app.accessibility_tree();
    assert_eq!(before.focus, NodeId(0), "nothing focused: the root");
    let first = before
        .nodes
        .iter()
        .find(|(_, n)| n.supports_action(Action::Focus))
        .map(|(id, _)| *id)
        .expect("the gallery has controls");

    assert!(
        host.key(ime::KEYCODE_TAB, 0, '\t' as i32, false, false)
            .handled,
        "Tab is handled"
    );
    assert!(host.core.frame_due);
    assert_eq!(
        host.core.app.accessibility_tree().focus,
        first,
        "the first control"
    );
}

#[test]
fn tab_with_nothing_focusable_is_left_to_the_platform() {
    let (mut host, probe, _) = attached();
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    host.core.app = App::new(painter, framebind_widgets::spacer);
    host.core.apply_viewport();
    draw(&mut host, &probe, 0);
    assert!(
        !host
            .key(ime::KEYCODE_TAB, 0, '\t' as i32, false, false)
            .handled
    );
    assert!(
        !host
            .key(ime::KEYCODE_DPAD_CENTER, 0, 0, false, false)
            .handled
    );
    assert!(!host.core.frame_due);
}

type FieldKit = (
    Signal<EditBuffer>,
    Signal<Option<ElementId>>,
    ElementId,
    ElementId,
);

/// An attached host whose app is the gallery, then a field (multiline when asked), then a
/// button counting its taps (the gallery stays the host's, as in [`focused_field`]). The
/// field is focused, so the keyboard is started for it.
fn field_then_button(multiline: bool) -> (Host, Probe, FieldKit, Rc<Cell<u32>>) {
    let (mut host, probe, _) = attached();
    let made: Rc<Cell<Option<FieldKit>>> = Rc::default();
    let taps = Rc::new(Cell::new(0));
    let (m, t) = (Rc::clone(&made), Rc::clone(&taps));
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    host.core.app = App::new(painter, || {
        let view = framebind_gallery::gallery();
        move |cx: &mut BuildCx| {
            let focus = cx.env().focus;
            let buffer = signal(EditBuffer::new(""));
            let field_id = Rc::new(Cell::new(None));
            let f = Rc::clone(&field_id);
            let field = move |cx: &mut BuildCx| {
                let field = text_field(buffer);
                let field = if multiline {
                    field.multiline(3, None)
                } else {
                    field
                };
                let id = field.build(cx);
                f.set(Some(id));
                id
            };
            let (m, t) = (Rc::clone(&m), Rc::clone(&t));
            let button = move |cx: &mut BuildCx| {
                let t = Rc::clone(&t);
                let id = framebind_widgets::button(|| "Tap".to_owned())
                    .on_tap(move || t.set(t.get() + 1))
                    .build(cx);
                let field = field_id.get().expect("the field comes first");
                m.set(Some((buffer, focus, field, id)));
                id
            };
            column((view, field, button)).build(cx)
        }
    });
    host.core.apply_viewport();
    host.core.apply_insets();
    let kit = made.get().expect("built");
    let (_, focus, field, _) = kit;
    host.core.app.update(|| focus.set(Some(field)));
    draw(&mut host, &probe, 0);
    drop(drain(&mut host));
    (host, probe, kit, taps)
}

#[test]
fn dpad_center_in_a_field_neither_types_nor_submits() {
    for multiline in [true, false] {
        let (mut host, _probe, (buffer, focus, field, _), _) = field_then_button(multiline);
        assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("hi")), 1, 0));
        assert!(
            !host
                .key(ime::KEYCODE_DPAD_CENTER, 0, 0, false, false)
                .handled,
            "Kotlin shows the keyboard instead (multiline {multiline})"
        );
        assert_eq!(text_of(&mut host, buffer), "hi", "no newline, no action");
        assert_eq!(host.core.app.update(|| focus.get_untracked()), Some(field));
        // Enter itself still types or submits as before.
        if multiline {
            assert!(host.key(ime::KEYCODE_ENTER, 0, 10, false, false).handled);
            assert_eq!(text_of(&mut host, buffer), "hi\n");
        }
    }
}

#[test]
fn held_enter_clicks_once() {
    let (mut host, probe, (_, focus, _, button), taps) = field_then_button(false);
    assert!(
        host.key(ime::KEYCODE_TAB, 0, '\t' as i32, false, false)
            .handled
    );
    draw(&mut host, &probe, 1);
    assert_eq!(host.core.app.update(|| focus.get_untracked()), Some(button));
    assert!(host.key(ime::KEYCODE_ENTER, 0, 10, false, false).handled);
    assert_eq!(taps.get(), 1);
    for _ in 0..3 {
        assert!(
            host.key(ime::KEYCODE_ENTER, 0, 10, true, false).handled,
            "a repeat is taken"
        );
    }
    assert_eq!(taps.get(), 1, "one press, one click");
}

#[test]
fn soft_down_stays_in_a_one_line_field() {
    let (mut host, _probe, (_, focus, field, button), _) = field_then_button(false);
    assert!(
        host.key(ime::KEYCODE_DPAD_DOWN, 0, 0, false, true).handled,
        "taken as a caret move, so the platform does not navigate"
    );
    assert_eq!(
        host.core.app.update(|| focus.get_untracked()),
        Some(field),
        "a soft Down"
    );
    assert!(host.key(ime::KEYCODE_DPAD_DOWN, 0, 0, false, false).handled);
    assert_eq!(
        host.core.app.update(|| focus.get_untracked()),
        Some(button),
        "a hardware Down"
    );
}
