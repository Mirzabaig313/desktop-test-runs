//! Keys of a hardware keyboard: what the app takes wants a frame, what it leaves does not, and
//! the mark of the field they go to changes with everything that happens to it.

use super::*;
use crate::testing::heap;
use framebind_core::{
    Capitalize, EditColors, EnterAction, FieldKeyRules, ImeEdit, InputConfig, InputKind, Key,
    KeyEvent, Modifiers, Rgba, TextInputConfig,
};
use framebind_text::{EditBuffer, TextStyle};

const INK: Rgba = Rgba(20, 20, 20, 255);

/// A field's buffer and config, and the focus.
#[derive(Clone, Copy)]
struct Parts {
    field: ElementId,
    buffer: Signal<EditBuffer>,
    config: Signal<InputConfig>,
    focus: Signal<Option<ElementId>>,
}

/// A host drawn once whose root is a field, not focused.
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
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(move || config.get()),
                    on_action: None,
                    on_menu: None,
                },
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
    // The app rewrites the field with the caret and the composing text in the same place.
    host.core.app.update(|| {
        buffer.update(|b| {
            b.set_text("two´");
            b.set_composing_region(3, 4);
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

/// A field with no action leaves a held Enter's repeats to the platform, as it does the press.
#[test]
fn a_held_enter_with_no_action_is_left() {
    let (mut host, _) = focused();
    let enter = key(Key::Enter);
    assert!(!host.core.key_event(enter));
    assert!(!host.core.key_event(enter.with_repeat(true)));
}
