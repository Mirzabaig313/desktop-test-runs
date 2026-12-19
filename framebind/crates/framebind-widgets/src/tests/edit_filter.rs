//! The heap cost of core's edit filter (`BuildCx::set_edit_filter`) on a keystroke, pinned with
//! the counting allocator, which core's own tests do not have: a field with a filter against
//! the same field without one.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    App, BuildCx, Capitalize, Dimension, EditBuffer, EditColors, EditFilter, ElementId,
    EnterAction, ImeEdit, InputConfig, InputKind, Key, KeyEvent, LayoutStyle, Modifiers,
    PlatformRequest, Rgba, Signal, TextInputConfig, TextStyle, signal,
};
use framebind_test::heap;

use super::painter;

const MS: i64 = 1_000_000;
const INK: Rgba = Rgba(20, 20, 20, 255);

/// The heap operations of a typed character a field without a filter takes, the key event
/// alone. Found by running the test once (19 before effect and memo reruns kept their lists'
/// room, 2026-12-17, and 20 for the commit below).
const PLAIN_KEY_OPS: u64 = 3;
/// The same with a digits-only filter and a limit the field is far from: the filter adds no
/// heap operation.
const FILTERED_KEY_OPS: u64 = PLAIN_KEY_OPS;
/// A typed character the filter refuses, at a caret: nothing changes, so nothing is written,
/// reported or laid out.
const REFUSED_KEY_OPS: u64 = 0;
/// The keyboard's commit of one character a field without a filter takes, the call alone (the
/// commit's `String` is made before the count).
const PLAIN_COMMIT_OPS: u64 = 4;
/// A commit the filter changes ("a4" to "4", in place): the restart it asks for in place of a
/// selection report costs no more.
const FILTERED_COMMIT_OPS: u64 = PLAIN_COMMIT_OPS;

/// A focused one-line field over "12", with `filter` when given; the keyboard started and one
/// key typed, so every kept buffer has its room.
fn field(filter: Option<fn() -> EditFilter>) -> (App, Signal<EditBuffer>) {
    let out: Rc<Cell<Option<Built>>> = Rc::default();
    let given = Rc::clone(&out);
    let mut app = App::new(painter(), move || {
        let buffer = signal(EditBuffer::new("12"));
        move |cx: &mut BuildCx| {
            let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
            cx.bind_layout(text, || LayoutStyle {
                width: Dimension::Dp(300.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            let editable = cx.editable(
                text,
                buffer,
                || false,
                || true,
                || EditColors::new(INK, INK, INK),
            );
            cx.text_input(
                text,
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(|| {
                        InputConfig::new(
                            InputKind::Text,
                            EnterAction::Done,
                            false,
                            Capitalize::None,
                        )
                    }),
                    on_action: None,
                    on_menu: None,
                },
            );
            if let Some(filter) = filter {
                cx.set_edit_filter(text, filter());
            }
            given.set(Some((buffer, cx.env().focus, text)));
            let root = cx.element();
            cx.set_children(root, &[text]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let (buffer, focus, id) = out.get().expect("built");
    app.update(|| focus.set(Some(id)));
    app.take_requests();
    assert!(app.key_event(key('3')));
    app.take_requests();
    app.frame(16 * MS);
    (app, buffer)
}

/// What the build hands out: the buffer, the focus signal and the field.
type Built = (Signal<EditBuffer>, Signal<Option<ElementId>>, ElementId);

fn digits() -> EditFilter {
    EditFilter::new()
        .with_accept(|c| c.is_ascii_digit())
        .with_max_chars(100)
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(Key::Char(c), Modifiers::default())
}

fn text(app: &mut App, buffer: Signal<EditBuffer>) -> String {
    app.update(move || buffer.with(|b| b.text().to_owned()))
}

#[test]
fn a_filtered_key_costs_a_plain_keys_count() {
    let (mut plain, buffer) = field(None);
    let (taken, ops) = heap::count(|| plain.key_event(key('4')));
    assert!(taken);
    assert_eq!(text(&mut plain, buffer), "1234");
    assert_eq!(ops, PLAIN_KEY_OPS, "a plain field's key");
    let (mut filtered, buffer) = field(Some(digits));
    let (taken, ops) = heap::count(|| filtered.key_event(key('4')));
    assert!(taken);
    assert_eq!(text(&mut filtered, buffer), "1234");
    assert_eq!(ops, FILTERED_KEY_OPS, "a filtered field's key");
    filtered.take_requests();
    filtered.frame(32 * MS);
    let (taken, ops) = heap::count(|| filtered.key_event(key('a')));
    assert!(taken);
    assert_eq!(text(&mut filtered, buffer), "1234");
    assert_eq!(ops, REFUSED_KEY_OPS, "a refused key");
}

#[test]
fn a_filtered_commit_costs_its_pinned_count() {
    let (mut plain, buffer) = field(None);
    let commit = ImeEdit::Commit {
        text: "4".to_owned(),
        cursor: 1,
    };
    let (ran, ops) = heap::count(|| plain.ime_edit(commit));
    assert!(ran);
    assert_eq!(text(&mut plain, buffer), "1234");
    assert_eq!(ops, PLAIN_COMMIT_OPS, "a plain commit");
    let (mut filtered, buffer) = field(Some(digits));
    let commit = ImeEdit::Commit {
        text: "a4".to_owned(),
        cursor: 1,
    };
    let (ran, ops) = heap::count(|| filtered.ime_edit(commit));
    assert!(ran);
    assert_eq!(text(&mut filtered, buffer), "1234");
    assert_eq!(ops, FILTERED_COMMIT_OPS, "a commit the filter changed");
    assert!(matches!(
        filtered.take_requests()[..],
        [PlatformRequest::StartInput {
            focus_moved: false,
            ..
        }]
    ));
}
