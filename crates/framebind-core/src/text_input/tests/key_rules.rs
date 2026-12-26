//! What keys do in a field where platforms differ ([`FieldKeyRules`]): the older clipboard keys,
//! and a character with Alt.

use super::*;
use crate::FieldKeyRules;

const ALT: Modifiers = Modifiers { alt: true, ..NONE };
const CLIPBOARD_KEYS: FieldKeyRules = FieldKeyRules::new().with_clipboard_keys(true);
const ALT_SHORTCUTS: FieldKeyRules = FieldKeyRules::new().with_alt_shortcuts(true);

/// Each older key and its Ctrl twin.
const TWINS: [(KeyEvent, KeyEvent); 3] = [
    (
        KeyEvent::new(Key::Insert, SHIFT),
        KeyEvent::new(Key::Char('v'), CTRL),
    ),
    (
        KeyEvent::new(Key::Insert, CTRL),
        KeyEvent::new(Key::Char('c'), CTRL),
    ),
    (
        KeyEvent::new(Key::Delete, SHIFT),
        KeyEvent::new(Key::Char('x'), CTRL),
    ),
];

/// The text `one`, in a secret buffer or a plain one.
fn one(secret: bool) -> EditBuffer {
    let mut buffer = if secret {
        EditBuffer::new_secret()
    } else {
        EditBuffer::new("")
    };
    buffer.set_text("one");
    buffer
}

/// Field a over `buffer`, focused with all its text selected, with `rules` set.
fn selected(buffer: EditBuffer, kind: InputKind, rules: FieldKeyRules) -> Fields {
    let mut f = fields(buffer, kind);
    f.app.set_field_key_rules(rules);
    f.focus_a();
    f.edit(f.a, EditBuffer::select_all);
    f.app.take_requests();
    f
}

/// What `key` did to a field selected so: whether it was taken, what the menu handler got, the
/// requests and the text after.
fn pressed(mut f: Fields, key: KeyEvent) -> (bool, Vec<String>, Vec<PlatformRequest>, String) {
    let taken = f.app.key_event(key);
    (taken, f.log(), f.app.take_requests(), f.text(f.a))
}

#[test]
fn the_older_clipboard_keys_act() {
    for (key, log) in [
        (TWINS[0].0, "a Paste"),
        (TWINS[1].0, "a Copy"),
        (TWINS[2].0, "a Cut"),
    ] {
        let f = selected(EditBuffer::new("one"), InputKind::Text, CLIPBOARD_KEYS);
        let (taken, seen, _, text) = pressed(f, key);
        assert!(taken);
        assert_eq!(seen, [log]);
        assert_eq!(text, "one", "the menu handler decides, not the key");
    }
}

/// The same handler, the same requests and the same text as Ctrl+V, Ctrl+C and Ctrl+X, over a
/// secret buffer and under a secret kind too, so a field that refuses one refuses the other.
#[test]
fn the_older_keys_take_the_ctrl_path() {
    let secret = |revealed| InputKind::Secret { revealed };
    for (older, ctrl) in TWINS {
        for kind in [InputKind::Text, secret(false), secret(true)] {
            for secret_buffer in [false, true] {
                let field = || selected(one(secret_buffer), kind, CLIPBOARD_KEYS);
                assert_eq!(pressed(field(), older), pressed(field(), ctrl));
            }
        }
    }
}

#[test]
fn a_secret_field_refuses_the_older_cut() {
    // A widget's cut: `clipboard_cut`, which refuses a secret.
    let cut = |secret: bool| {
        let mut f = selected(one(secret), InputKind::Text, CLIPBOARD_KEYS);
        let buffer = f.a.buffer;
        assert!(f.app.key_event(TWINS[2].0));
        assert_eq!(f.log(), ["a Cut"]);
        f.app.update(|| clipboard_cut(buffer));
        let copies = f.app.take_requests();
        copies
            .iter()
            .filter(|request| matches!(request, PlatformRequest::Copy { .. }))
            .count()
    };
    assert_eq!((cut(false), cut(true)), (1, 0));
}

#[test]
fn other_modifiers_are_not_the_older_keys() {
    let both = Modifiers {
        ctrl: true,
        ..SHIFT
    };
    for mods in [NONE, both, ALT] {
        let f = selected(EditBuffer::new("one"), InputKind::Text, CLIPBOARD_KEYS);
        let (taken, log, _, text) = pressed(f, KeyEvent::new(Key::Insert, mods));
        assert!(!taken && log.is_empty() && text == "one");
    }
    for mods in [NONE, CTRL, both, ALT] {
        let f = selected(EditBuffer::new("one"), InputKind::Text, CLIPBOARD_KEYS);
        let (taken, log, _, text) = pressed(f, KeyEvent::new(Key::Delete, mods));
        assert!(taken && log.is_empty());
        assert_eq!(text, "", "it deletes the selection");
    }
}

#[test]
fn a_host_that_says_nothing_keeps_its_keys() {
    let f = selected(
        EditBuffer::new("one"),
        InputKind::Text,
        FieldKeyRules::default(),
    );
    let (taken, log, _, text) = pressed(f, TWINS[2].0);
    assert!(taken && log.is_empty());
    assert_eq!(text, "", "Shift+Delete deletes");

    let mut f = fields(EditBuffer::new(""), InputKind::Text);
    f.focus_a();
    for key in [TWINS[0].0, TWINS[1].0] {
        assert!(!f.app.key_event(key), "{key:?}");
    }
    // Option, which is Alt to the app, has made the character.
    assert!(f.app.key_event(KeyEvent::new(Key::Char('å'), ALT)));
    assert_eq!(f.text(f.a), "å");
}

/// A focused field, and a shortcut of Alt and `a`, one of Ctrl, Alt and `c` beside it. The count
/// is of both.
fn shortcuts(rules: FieldKeyRules) -> (App, Field, Rc<Cell<u32>>) {
    let ran = Rc::new(Cell::new(0));
    let built = Rc::new(Cell::new(None));
    let (count, out) = (ran.clone(), built.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let text = EditBuffer::new("one");
            let a = field(cx, text, InputKind::Text, TOP_A, "a", &Log::default());
            cx.set_children(root, &[a.id]);
            for (c, mods) in [('a', ALT), ('c', Modifiers { ctrl: true, ..ALT })] {
                let count = count.clone();
                cx.on_shortcut(root, Key::Char(c), mods, move || count.set(count.get() + 1));
            }
            out.set(Some((a, cx.env().focus)));
            root
        }
    });
    app.set_viewport(800, 1_600, 2.0);
    app.frame(0).expect("the first frame");
    app.set_field_key_rules(rules);
    let (a, focus) = built.get().expect("built");
    app.update(|| focus.set(Some(a.id)));
    (app, a, ran)
}

#[test]
fn a_character_with_alt_types_nothing() {
    let (mut app, a, ran) = shortcuts(ALT_SHORTCUTS);
    let text = |app: &mut App| app.update(|| a.buffer.with(|b| b.text().to_owned()));
    assert!(app.key_event(KeyEvent::new(Key::Char('a'), ALT)));
    assert_eq!(ran.get(), 1, "the app's shortcut takes it");
    let with_ctrl = Modifiers { ctrl: true, ..ALT };
    assert!(app.key_event(KeyEvent::new(Key::Char('c'), with_ctrl)));
    assert_eq!(ran.get(), 2, "with Ctrl too, where Ctrl+C alone copies");
    for mods in [ALT, with_ctrl, Modifiers { shift: true, ..ALT }] {
        for c in ['b', 'v'] {
            assert!(!app.key_event(KeyEvent::new(Key::Char(c), mods)));
        }
    }
    assert_eq!(text(&mut app), "one", "the platform gets it back");
    assert_eq!(ran.get(), 2);
}

#[test]
fn text_a_layout_made_stays_text() {
    let (mut app, a, _) = shortcuts(ALT_SHORTCUTS);
    // AltGr made it: the host sends no Alt with it.
    assert!(app.key_event(KeyEvent::new(Key::Char('€'), NONE)));
    let (mut option, b, ran) = shortcuts(FieldKeyRules::new());
    assert!(option.key_event(KeyEvent::new(Key::Char('a'), ALT)));
    assert_eq!(ran.get(), 0, "the field comes before a shortcut");
    let read = |app: &mut App, f: Field| app.update(|| f.buffer.with(|b| b.text().to_owned()));
    assert_eq!(read(&mut app, a), "one€");
    assert_eq!(read(&mut option, b), "onea");
}

#[test]
fn alt_leaves_the_other_keys_alone() {
    let mut f = fields(EditBuffer::new("one"), InputKind::Text);
    f.app.set_field_key_rules(ALT_SHORTCUTS);
    f.focus_a();
    assert!(f.app.key_event(KeyEvent::new(Key::Backspace, ALT)));
    assert_eq!(f.text(f.a), "on");
}
