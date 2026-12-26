//! Physical key codes, what a key press prints with `Debug` (rule 7), and Insert and the
//! function keys in a field.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::{CTRL, Log, NONE, SHIFT, TOP_A, field, fields, painter};
use crate::{App, BuildCx, InputKind, Key, KeyCode, KeyEvent};

#[test]
fn key_code_debug_prints_no_number() {
    for code in [KeyCode::UNKNOWN, KeyCode::A, KeyCode::DIGIT_7] {
        assert_eq!(format!("{code:?}"), "KeyCode(_)");
        assert_eq!(format!("{code:#?}"), "KeyCode(_)");
        assert_eq!(format!("{code:02x?}"), "KeyCode(_)");
    }
}

#[test]
fn key_event_debug_prints_no_code() {
    let event = KeyEvent::new(Key::Char('q'), NONE).with_code(KeyCode::from_usage(0x14));
    for shown in [format!("{event:?}"), format!("{event:#?}")] {
        assert!(!shown.contains(|c: char| c.is_ascii_digit()), "no number");
        assert!(shown.contains("KeyCode(_)"));
    }
}

#[test]
fn a_new_key_event_has_the_unknown_code() {
    assert!(KeyEvent::new(Key::Enter, NONE).code == KeyCode::UNKNOWN);
}

#[test]
fn with_code_sets_the_code() {
    let event = KeyEvent::new(Key::Char('q'), CTRL).with_repeat(true);
    let placed = event.with_code(KeyCode::A);
    assert!(placed.code == KeyCode::A);
    // The rest is as it was, and the flag builders keep the code.
    assert_eq!(placed.with_code(KeyCode::UNKNOWN), event);
    assert!(placed.with_repeat(false).with_soft(true).code == KeyCode::A);
}

#[test]
fn key_event_debug_prints_no_character() {
    let event = KeyEvent::new(Key::Char('Q'), SHIFT);
    for shown in [format!("{event:?}"), format!("{event:#?}")] {
        assert!(shown.contains("Char(_)"));
        assert!(!shown.contains('Q'), "the character is not shown");
    }
}

#[test]
fn a_usage_outside_the_keyboard_page_is_unknown() {
    for usage in [0, 1, 2, 3, 0xE8, 0xFF, 0x100, 0x104, u16::MAX] {
        assert!(KeyCode::from_usage(usage) == KeyCode::UNKNOWN);
    }
    assert_eq!(KeyCode::UNKNOWN.usage(), 0);
    // A key with no constant keeps its usage: the keypad's left parenthesis.
    for usage in [0x04, 0xB6, 0xE7] {
        assert_eq!(KeyCode::from_usage(usage).usage(), usage);
    }
    assert!(KeyCode::from_usage(0x04) == KeyCode::A);
    assert!(KeyCode::from_usage(0xE7) == KeyCode::META_RIGHT);
}

#[test]
fn the_iso_key_beside_enter_is_backslash() {
    let code = KeyCode::from_usage(0x32);
    assert!(code == KeyCode::BACKSLASH);
    assert_eq!(code.usage(), 0x31, "what an app saves");
}

#[test]
fn debug_names_insert_and_the_function_keys() {
    assert_eq!(format!("{:?}", Key::Insert), "Insert");
    assert_eq!(format!("{:?}", Key::F(1)), "F(1)");
    assert_eq!(format!("{:?}", Key::F(24)), "F(24)");
}

#[test]
fn a_field_leaves_insert_and_function_keys() {
    let mut f = fields(EditBuffer::new("one two"), InputKind::Text);
    f.focus_a();
    let selection = f.selection(f.a);
    for key in [Key::Insert, Key::F(1), Key::F(24)] {
        for mods in [NONE, SHIFT] {
            assert!(!f.app.key_event(KeyEvent::new(key, mods)), "{key:?}");
        }
    }
    assert_eq!(f.text(f.a), "one two");
    assert_eq!(f.selection(f.a), selection);
}

#[test]
fn a_shortcut_takes_a_function_key() {
    let taken = Rc::new(Cell::new(0));
    let count = taken.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            for key in [Key::F(5), Key::Insert] {
                let count = count.clone();
                cx.on_shortcut(root, key, NONE, move || count.set(count.get() + 1));
            }
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("the first frame");
    assert!(app.key_event(KeyEvent::new(Key::F(5), NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Insert, NONE)));
    assert_eq!(taken.get(), 2);
    assert!(!app.key_event(KeyEvent::new(Key::F(6), NONE)));
    assert_eq!(taken.get(), 2);
}

#[test]
fn shortcuts_run_while_a_field_has_focus() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let claimed = Rc::new(Cell::new(false));
    let built = Rc::new(Cell::new(None));
    let (log, asked, out) = (ran.clone(), claimed.clone(), built.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let text = EditBuffer::new("one two");
            let a = field(cx, text, InputKind::Text, TOP_A, "a", &Log::default());
            cx.set_children(root, &[a.id]);
            for (key, mods) in [(Key::F(5), NONE), (Key::Insert, SHIFT)] {
                let log = log.clone();
                cx.on_shortcut(root, key, mods, move || log.borrow_mut().push(key));
            }
            cx.on_key(root, move |_| {
                asked.set(true);
                true
            });
            out.set(Some((a, cx.env().focus)));
            root
        }
    });
    app.set_viewport(800, 1_600, 2.0);
    app.frame(0).expect("the first frame");
    let (a, focus) = built.get().expect("built");
    app.update(|| focus.set(Some(a.id)));
    assert!(app.key_event(KeyEvent::new(Key::F(5), NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Insert, SHIFT)));
    assert_eq!(*ran.borrow(), [Key::F(5), Key::Insert]);
    assert!(!app.key_event(KeyEvent::new(Key::F(6), NONE)));
    assert!(!claimed.get(), "a claim is not asked while a field has it");
    assert_eq!(app.update(|| focus.get_untracked()), Some(a.id));
    let text = app.update(|| a.buffer.with(|b| b.text().to_owned()));
    assert_eq!(text, "one two");
}

#[test]
fn a_claim_reads_the_code() {
    let seen = Rc::new(Cell::new(KeyCode::UNKNOWN));
    let code = seen.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.on_tap(root, || {});
            cx.on_key(root, move |event| {
                code.set(event.code);
                event.code == KeyCode::A
            });
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("the first frame");
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)), "focused");
    let french_q = KeyEvent::new(Key::Char('q'), NONE);
    assert!(app.key_event(french_q.with_code(KeyCode::A)));
    assert!(seen.get() == KeyCode::A);
    assert!(!app.key_event(french_q), "no place, so not the claim's key");
}
