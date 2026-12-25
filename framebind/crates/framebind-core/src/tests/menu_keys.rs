//! The keys of a focused field's own menu ([`BuildCx::on_menu_key`]): which come, when, and what
//! never does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::{INK, body, painter, placed, slot, take};
use crate::{
    App, BuildCx, Capitalize, EditColors, ElementId, EnterAction, ImeEdit, InputConfig, InputKind,
    Key, KeyEvent, Modifiers, Role, Semantics, Signal, TextInputConfig, memo, signal,
};

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
/// The keys that work a menu; Escape last, as it hides the menu.
const MENU: [Key; 9] = [
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Home,
    Key::End,
    Key::Enter,
    Key::Char(' '),
    Key::Escape,
];

struct Menu {
    app: App,
    /// The field and a box after it that can take the focus.
    field: ElementId,
    next: ElementId,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
    shown: Signal<bool>,
    modal: Signal<bool>,
    /// The keys the menu's handler got, each with whether it repeats.
    got: Rc<RefCell<Vec<(Key, bool)>>>,
    /// What the handler answers.
    takes: Rc<Cell<bool>>,
    /// Whether a taken Escape hides the menu.
    hides: Rc<Cell<bool>>,
}

/// A focused field of `kind` whose menu is hidden, and a box beside it.
fn menu(kind: InputKind) -> Menu {
    type Made = (
        [ElementId; 2],
        Signal<EditBuffer>,
        Signal<Option<ElementId>>,
        Signal<bool>,
        Signal<bool>,
    );
    let made = slot::<Made>();
    let got = Rc::new(RefCell::new(Vec::new()));
    let takes = Rc::new(Cell::new(true));
    let hides = Rc::new(Cell::new(true));
    let (m, g, t, h) = (
        made.clone(),
        Rc::clone(&got),
        Rc::clone(&takes),
        Rc::clone(&hides),
    );
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (shown, modal) = (signal(false), signal(false));
            let buffer = signal(EditBuffer::new("hello"));
            let root = cx.element();
            let field = cx.text(String::new, body);
            cx.bind_layout(field, || placed(0.0, 0.0, 300.0, 40.0));
            let editable = cx.editable(
                field,
                buffer,
                || false,
                || true,
                || EditColors {
                    caret: INK,
                    selection: INK,
                    composing: INK,
                },
            );
            cx.text_input(
                field,
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(move || {
                        InputConfig::new(kind, EnterAction::Done, false, Capitalize::None)
                    }),
                    on_action: None,
                    on_menu: None,
                },
            );
            cx.on_menu_key(field, memo(move || shown.get()), move |e| {
                g.borrow_mut().push((e.key, e.repeat));
                if e.key == Key::Escape && t.get() && h.get() {
                    shown.set(false);
                }
                t.get()
            });
            let next = cx.element();
            cx.bind_layout(next, || placed(0.0, 60.0, 300.0, 40.0));
            cx.on_tap(next, || {});
            let dialog = cx.element();
            cx.bind_layout(dialog, || placed(0.0, 120.0, 300.0, 40.0));
            cx.bind_semantics(dialog, move || Semantics {
                role: Role::Dialog,
                modal: modal.get(),
                ..Semantics::default()
            });
            cx.set_children(root, &[field, next, dialog]);
            m.set(Some(([field, next], buffer, cx.env().focus, shown, modal)));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let ([field, next], buffer, focus, shown, modal) = take(&made);
    app.update(|| focus.set(Some(field)));
    Menu {
        app,
        field,
        next,
        buffer,
        focus,
        shown,
        modal,
        got,
        takes,
        hides,
    }
}

impl Menu {
    fn show(&mut self, shown: bool) {
        let s = self.shown;
        self.app.update(|| s.set(shown));
    }

    fn press(&mut self, key: Key, mods: Modifiers) -> bool {
        self.app.key_event(KeyEvent::new(key, mods))
    }

    /// The keys the handler got since the last call.
    fn got(&self) -> Vec<Key> {
        self.got
            .borrow_mut()
            .drain(..)
            .map(|(key, _)| key)
            .collect()
    }

    fn text(&mut self) -> String {
        let b = self.buffer;
        self.app.update(|| b.with(|b| b.text().to_owned()))
    }

    fn focused(&mut self) -> Option<ElementId> {
        let f = self.focus;
        self.app.update(|| f.get_untracked())
    }
}

#[test]
fn a_shown_menu_gets_its_keys_before_the_field() {
    let mut m = menu(InputKind::Text);
    m.show(true);
    assert!(m.app.menu_keys_wanted());
    for key in MENU {
        assert!(m.press(key, NONE), "{key:?} is taken");
    }
    assert_eq!(m.got(), MENU);
    assert!(!m.app.menu_keys_wanted(), "Escape hid it");
    assert_eq!(m.text(), "hello", "no space was typed");
    assert_eq!(m.focused(), Some(m.field), "the focus stays");
}

#[test]
fn a_hidden_menu_gets_no_key() {
    let mut m = menu(InputKind::Text);
    assert!(!m.app.menu_keys_wanted());
    for key in MENU {
        m.press(key, NONE);
    }
    assert_eq!(m.got(), []);
}

#[test]
fn a_typed_character_never_reaches_the_menu() {
    for kind in [InputKind::Text, InputKind::Secret { revealed: false }] {
        let mut m = menu(kind);
        m.show(true);
        for letter in ['p', 'A', '7', '-', '\u{e9}', '\u{a0}'] {
            assert!(m.press(Key::Char(letter), NONE), "the field types it");
        }
        m.app.ime_edit(ImeEdit::Commit {
            text: "x y".to_owned(),
            cursor: 1,
        });
        assert_eq!(m.got(), [], "{kind:?}");
        assert_eq!(m.text(), "hellopA7-\u{e9}\u{a0}x y");
    }
}

#[test]
fn a_key_with_a_modifier_is_the_fields() {
    let mut m = menu(InputKind::Text);
    m.show(true);
    let ctrl = Modifiers { ctrl: true, ..NONE };
    let alt = Modifiers { alt: true, ..NONE };
    for key in [Key::Left, Key::End, Key::Enter, Key::Char(' ')] {
        for mods in [ctrl, alt, SHIFT] {
            m.press(key, mods);
        }
    }
    m.press(Key::Backspace, NONE);
    m.press(Key::Delete, NONE);
    assert_eq!(m.got(), []);
}

#[test]
fn a_key_the_menu_leaves_goes_on() {
    let mut m = menu(InputKind::Text);
    m.show(true);
    m.takes.set(false);
    assert!(m.press(Key::Char(' '), NONE));
    assert_eq!(m.text(), "hello ", "the field types it");
    assert!(m.press(Key::Tab, NONE));
    assert_eq!(m.focused(), Some(m.next), "Tab moves on");
    assert_eq!(m.got(), [Key::Char(' ')]);
    // The field has no focus now, so its menu has no keys.
    assert!(!m.app.menu_keys_wanted());
    m.press(Key::Down, NONE);
    assert_eq!(m.got(), []);
}

#[test]
fn a_composition_keeps_the_keys() {
    let mut m = menu(InputKind::Text);
    m.show(true);
    m.app.ime_edit(ImeEdit::Compose {
        text: "ni".to_owned(),
        cursor: 1,
    });
    assert!(!m.app.menu_keys_wanted());
    m.press(Key::Escape, NONE);
    assert_eq!(m.got(), [], "Escape is the composition's");
    m.app.ime_edit(ImeEdit::FinishComposing);
    assert!(m.app.menu_keys_wanted());
    assert!(m.press(Key::Escape, NONE));
    assert_eq!(m.got(), [Key::Escape]);
}

#[test]
fn a_menu_behind_a_dialog_gets_no_key() {
    let mut m = menu(InputKind::Text);
    m.show(true);
    let modal = m.modal;
    m.app.update(|| modal.set(true));
    let _ = m.app.frame(1);
    assert!(!m.app.menu_keys_wanted());
    m.press(Key::Escape, NONE);
    assert_eq!(m.got(), []);
}

#[test]
fn a_held_key_comes_as_a_repeat() {
    let mut m = menu(InputKind::Text);
    m.show(true);
    let held = KeyEvent::new(Key::Down, NONE).with_repeat(true);
    assert!(m.app.key_event(held));
    assert_eq!(*m.got.borrow(), [(Key::Down, true)]);
}

#[test]
fn tab_always_leaves_a_field_whose_menu_takes_every_key() {
    let mut m = menu(InputKind::Text);
    m.show(true);
    assert!(m.press(Key::Tab, NONE));
    assert_eq!(m.focused(), Some(m.next), "Tab moves on");
    assert!(m.press(Key::Tab, SHIFT));
    assert_eq!(m.focused(), Some(m.field), "Shift-Tab comes back");
    assert!(m.app.menu_keys_wanted());
    assert!(m.press(Key::Tab, SHIFT));
    assert_ne!(m.focused(), Some(m.field), "Shift-Tab leaves too");
    assert_eq!(m.got(), [], "the menu never sees Tab");
}

#[test]
fn an_escape_that_leaves_the_menu_showing_goes_on() {
    let mut plain = menu(InputKind::Text);
    let without_menu = plain.press(Key::Escape, NONE);
    let mut m = menu(InputKind::Text);
    m.show(true);
    m.hides.set(false);
    for _ in 0..3 {
        assert_eq!(m.press(Key::Escape, NONE), without_menu);
        assert_eq!(m.got(), [Key::Escape], "the handler still ran once");
        assert!(m.app.menu_keys_wanted(), "the menu still shows");
    }
}
