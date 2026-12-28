use super::*;
use crate::testing::heap;
use framebind_core::{
    Capitalize, EditColors, EnterAction, FieldKeyRules, ImeEdit, InputConfig, InputKind, Key,
    KeyEvent, Modifiers, Rgba, TextInputConfig,
};
use framebind_text::{EditBuffer, TextStyle};

const INK: Rgba = Rgba(20, 20, 20, 255);

#[derive(Clone, Copy)]
struct Parts {
    field: ElementId,
    buffer: Signal<EditBuffer>,
    config: Signal<InputConfig>,
    focus: Signal<Option<ElementId>>,
}

fn field_host() -> (TestHost, Parts) {
    let parts: Rc<Cell<Option<Parts>>> = Rc::default();
    let kept = Rc::clone(&parts);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let buffer = signal(EditBuffer::new("one"));
            let config = signal(InputConfig::new(
                InputKind::Text,
                EnterAction::Done,
                false,
                Capitalize::None,
            ));
            let field = cx.text(String::new, || (TextStyle::new(16.0), INK));
            let editable = cx.editable(
                field,
                buffer,
                move || config.get().kind == InputKind::Secret { revealed: false },
                || true,
                || EditColors::new(INK, INK, INK),
            );
            cx.text_input(
                field,
                TextInputConfig::new(editable, buffer, move || config.get()),
            );
            kept.set(Some(Parts {
                field,
                buffer,
                config,
                focus: cx.env().focus,
            }));
            field
        }
    });
    let (mut host, probe, _) = attached_with(config);
    draw(&mut host, &probe, 0);
    (host, parts.get().expect("the root was built"))
}

fn focused() -> (TestHost, Parts) {
    let (mut host, parts) = field_host();
    host.core.app.update(|| parts.focus.set(Some(parts.field)));
    (host, parts)
}

fn key(key: Key) -> KeyEvent {
    KeyEvent::new(key, Modifiers::default())
}

#[test]
fn a_key_the_app_takes_wants_a_frame() {
    let (mut host, parts) = focused();
    host.core.frame_due = false;
    assert!(!host.core.key_event(key(Key::F(5))));
    assert!(!host.core.frame_due, "the app left it");
    assert!(host.core.key_event(key(Key::Char('x'))));
    assert!(host.core.frame_due);
    let text = host
        .core
        .app
        .update(|| parts.buffer.with(|b| b.text().to_owned()));
    assert_eq!(text, "onex");
}

#[test]
fn the_rules_of_a_platform_reach_the_field() {
    let (mut host, _) = focused();
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let typed = KeyEvent::new(Key::Char('x'), alt);
    assert!(host.core.key_event(typed), "text without the rule");
    host.core
        .field_key_rules(FieldKeyRules::new().with_alt_shortcuts(true));
    assert!(!host.core.key_event(typed));
}

#[test]
fn typing_goes_to_a_field_that_takes_it() {
    let (mut host, parts) = field_host();
    assert_eq!(host.core.typing_field(), None, "nothing has the focus");
    let (focus, config) = (parts.focus, parts.config);
    host.core.app.update(|| focus.set(Some(parts.field)));
    let field = host.core.typing_field().expect("a field has the focus");
    assert!(!field.is_secret());
    for revealed in [false, true] {
        let kind = InputKind::Secret { revealed };
        host.core
            .app
            .update(|| config.set(config.get_untracked().with_kind(kind)));
        let field = host.core.typing_field().expect("it still has it");
        assert!(field.is_secret(), "revealed {revealed}");
        assert_eq!(format!("{field:?}"), "TypingField { secret: true, .. }");
    }
    host.core
        .app
        .update(|| config.set(config.get_untracked().with_read_only(true)));
    assert_eq!(host.core.typing_field(), None, "a read-only field");
}

#[test]
fn the_mark_changes_with_the_field() {
    let (mut host, parts) = focused();
    let buffer = parts.buffer;
    let mark = host.core.typing_field();
    host.core.key_event(key(Key::F(5)));
    assert_eq!(host.core.typing_field(), mark, "nothing happened to it");
    host.core.ime_edit(ImeEdit::Compose {
        text: "´".into(),
        cursor: 1,
    });
    let composing = host.core.typing_field();
    assert_ne!(composing, mark);
    assert!(composing.is_some_and(|field| field.is_composing()));
    assert!(mark.is_some_and(|field| !field.is_composing()));
    // The caret and the composing text stay in the same place.
    host.core.app.update(|| {
        buffer.update(|b| {
            b.set_text("two´");
            b.set_composing_region_utf16(3, 4);
        });
    });
    let rewritten = host.core.typing_field();
    assert_ne!(rewritten, composing);
    host.core.key_event(key(Key::Left));
    assert_ne!(host.core.typing_field(), rewritten, "the caret moved");
}

#[test]
fn reading_the_field_makes_no_heap_operation() {
    let (host, parts) = focused();
    let _serial = heap::exclusive();
    let (mut field, mut focus) = (None, None);
    let ops = heap::ops_here(|| {
        field = host.core.typing_field();
        focus = host.core.focused_element();
    });
    assert_eq!(ops, 0);
    assert!(field.is_some());
    assert_eq!(focus, Some(parts.field));
}

#[test]
fn the_focus_is_read_as_it_moves() {
    let (mut host, parts) = field_host();
    assert_eq!(host.core.focused_element(), None);
    host.core.app.update(|| parts.focus.set(Some(parts.field)));
    assert_eq!(host.core.focused_element(), Some(parts.field));
}

#[test]
fn a_held_enter_with_no_action_is_left() {
    let (mut host, _) = focused();
    let enter = key(Key::Enter);
    assert!(!host.core.key_event(enter));
    assert!(!host.core.key_event(enter.with_repeat(true)));
}

/// A host whose app counts the backs it gets. `claims` makes Escape a shortcut of the app's, and
/// `field` gives the focus to a text field.
fn back_host(can_go_back: bool, claims: bool, field: bool) -> (TestHost, Rc<Cell<u32>>) {
    let backs: Rc<Cell<u32>> = Rc::default();
    let counted = Rc::clone(&backs);
    let made: Rc<Cell<Option<Parts>>> = Rc::default();
    let kept = Rc::clone(&made);
    let config = AppConfig::new(move || {
        let (backs, kept) = (Rc::clone(&counted), Rc::clone(&kept));
        move |cx: &mut BuildCx| {
            let e = cx.text(String::new, || (TextStyle::new(16.0), INK));
            let buffer = signal(EditBuffer::new(""));
            let input =
                InputConfig::new(InputKind::Text, EnterAction::Done, false, Capitalize::None);
            let editable = cx.editable(
                e,
                buffer,
                || false,
                || true,
                || EditColors::new(INK, INK, INK),
            );
            cx.text_input(e, TextInputConfig::new(editable, buffer, move || input));
            kept.set(Some(Parts {
                field: e,
                buffer,
                config: signal(input),
                focus: cx.env().focus,
            }));
            let backs = Rc::clone(&backs);
            cx.on_back(e, signal(can_go_back), move |_| {
                backs.set(backs.get() + 1);
                true
            });
            if claims {
                cx.on_shortcut(e, Key::Escape, Modifiers::default(), || {});
            }
            e
        }
    });
    let (mut host, probe, _) = attached_with(config);
    draw(&mut host, &probe, 0);
    let parts = made.get().expect("the root was built");
    if field {
        host.core.app.update(|| parts.focus.set(Some(parts.field)));
    }
    host.core.frame_due = false;
    (host, backs)
}

#[test]
fn an_escape_that_nobody_takes_goes_back() {
    let (mut host, backs) = back_host(true, false, false);
    assert!(host.core.key_or_back(key(Key::Escape)));
    assert_eq!(backs.get(), 1);
    assert!(host.core.frame_due);
}

#[test]
fn an_escape_is_not_back_when_the_app_or_a_field_has_it() {
    for (name, claims, field) in [("claimed", true, false), ("in a field", false, true)] {
        let (mut host, backs) = back_host(true, claims, field);
        assert_eq!(host.core.typing_field().is_some(), field, "{name}");
        assert_eq!(host.core.key_or_back(key(Key::Escape)), claims, "{name}");
        assert_eq!(backs.get(), 0, "{name}");
    }
}

#[test]
fn only_a_plain_first_escape_goes_back() {
    let held = |modifiers| KeyEvent::new(Key::Escape, modifiers);
    let none = Modifiers::default();
    let (mut host, backs) = back_host(true, false, false);
    for event in [
        held(Modifiers {
            shift: true,
            ..none
        }),
        held(Modifiers { ctrl: true, ..none }),
        held(Modifiers { alt: true, ..none }),
        held(Modifiers { meta: true, ..none }),
        key(Key::Escape).with_repeat(true),
        key(Key::F(5)),
    ] {
        assert!(!host.core.key_or_back(event), "{event:?}");
    }
    assert_eq!(backs.get(), 0);
}

#[test]
fn an_escape_with_nowhere_to_go_is_the_platforms() {
    let (mut host, backs) = back_host(false, false, false);
    assert!(!host.core.key_or_back(key(Key::Escape)));
    assert_eq!(backs.get(), 0);
    assert!(!host.core.frame_due);
}
