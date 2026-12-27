//! The handles and the touch menu of a field are a finger's and a pen's: a mouse, a trackpad and a
//! hardware key select with neither.

use framebind_core::{
    App, BuildCx, Density, EditBuffer, ImeEdit, Key, KeyEvent, MenuAction, Modifiers,
    PointerButton, PointerEvent, PointerKind, PointerPhase, View, signal,
};

use super::{Built, HANDLE, Harness, MS, NONE, SCALE, Slot, at, harness, painter, probe};
use crate::text_field;

const TEXT: &str = "hello brave world";
/// The middle of a one-line field at the window's top, in dp.
const MIDDLE: f32 = 24.0;
const ALL: [&str; 4] = ["Cut", "Copy", "Paste", "Select all"];
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

fn field() -> Harness {
    harness(800.0, EditBuffer::new(TEXT), text_field)
}

impl Harness {
    fn send(&mut self, kind: PointerKind, button: PointerButton, phase: PointerPhase, x: f32) {
        let e = PointerEvent::touch(phase, 0, x * SCALE, MIDDLE * SCALE, self.now * MS);
        self.app.pointer(e.with_kind(kind).with_button(button));
    }

    /// `count` clicks of `kind` at `x` dp, 100 ms apart, then two frames.
    fn clicks(&mut self, kind: PointerKind, x: f32, count: usize) {
        self.now += 1_000;
        for _ in 0..count {
            self.now += 100;
            self.send(kind, PointerButton::Primary, PointerPhase::Down, x);
            self.send(kind, PointerButton::Primary, PointerPhase::Up, x);
        }
        self.frames(2);
    }

    /// A press of `kind` at `x` dp held for 500 ms, and let go.
    fn held(&mut self, kind: PointerKind, x: f32) {
        self.now += 1_000;
        self.send(kind, PointerButton::Primary, PointerPhase::Down, x);
        self.now += 500;
        self.app.frame(self.now * MS);
        self.send(kind, PointerButton::Primary, PointerPhase::Up, x);
        self.frames(2);
    }

    fn mouse_right_click(&mut self, x: f32) {
        self.now += 1_000;
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            self.send(PointerKind::Mouse, PointerButton::Secondary, phase, x);
        }
        self.frames(2);
    }

    fn press(&mut self, key: Key, mods: Modifiers) {
        assert!(self.app.key_event(KeyEvent::new(key, mods)));
        self.frames(2);
    }

    /// The handles and the menu's items that show.
    fn tools(&mut self) -> (usize, Vec<&'static str>) {
        (self.handles().len(), self.labels())
    }
}

#[test]
fn a_mouse_selects_with_no_handles_and_no_menu() {
    let mut h = field();
    let x = at(TEXT, 8);
    h.clicks(PointerKind::Mouse, x, 1);
    assert_eq!(h.selection(), 8..8);
    assert_eq!(h.tools(), (0, vec![]), "a click");
    h.clicks(PointerKind::Mouse, x, 1);
    assert_eq!(h.tools(), (0, vec![]), "a click at the caret");
    h.clicks(PointerKind::Mouse, x, 2);
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.tools(), (0, vec![]), "a double click");
    h.held(PointerKind::Mouse, at(TEXT, 2));
    assert_eq!(h.selection(), 0..5);
    assert_eq!(h.tools(), (0, vec![]), "a press held");
    h.held(PointerKind::Mouse, 700.0);
    assert_eq!(h.selection(), TEXT.len()..TEXT.len());
    assert_eq!(h.tools(), (0, vec![]), "a press held off the text");
}

#[test]
fn a_finger_and_a_pen_have_both() {
    for kind in [PointerKind::Touch, PointerKind::Pen] {
        let mut h = field();
        h.clicks(kind, at(TEXT, 8), 1);
        assert_eq!(h.tools(), (1, vec![]), "{kind:?}: the caret's handle");
        h.clicks(kind, at(TEXT, 8), 2);
        assert_eq!(h.tools(), (2, ALL.to_vec()), "{kind:?}: a double tap");
        h.held(kind, at(TEXT, 2));
        assert_eq!(h.tools(), (2, ALL.to_vec()), "{kind:?}: a long press");
    }
}

#[test]
fn a_finger_on_the_word_a_mouse_selected_brings_them() {
    let mut h = field();
    h.clicks(PointerKind::Mouse, at(TEXT, 8), 2);
    h.held(PointerKind::Touch, at(TEXT, 8));
    assert_eq!(h.selection(), 6..11, "the same word");
    assert_eq!(h.tools(), (2, ALL.to_vec()));
    // And a mouse takes them away again.
    h.held(PointerKind::Mouse, at(TEXT, 8));
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.tools(), (0, vec![]));
}

#[test]
fn a_hardware_key_that_selects_takes_them_away() {
    let mut h = field();
    h.clicks(PointerKind::Touch, at(TEXT, 8), 2);
    h.press(Key::Right, SHIFT);
    assert_eq!(h.selection(), 6..12);
    assert_eq!(h.tools(), (0, vec![]));
    h.clicks(PointerKind::Touch, at(TEXT, 8), 2);
    assert_eq!(h.tools(), (2, ALL.to_vec()), "a finger brings them back");

    h.clicks(PointerKind::Touch, at(TEXT, 8), 1);
    assert_eq!(h.tools(), (1, vec![]));
    h.press(Key::Right, NONE);
    assert_eq!(h.tools(), (0, vec![]), "the caret's handle too");
    h.press(Key::Char('a'), CTRL);
    assert_eq!(h.selection(), 0..TEXT.len());
    assert_eq!(h.tools(), (0, vec![]), "Select all by its keys");
}

#[test]
fn a_soft_keyboards_selection_keeps_the_handles() {
    let mut h = field();
    h.clicks(PointerKind::Touch, at(TEXT, 8), 1);
    let shift_right = KeyEvent::new(Key::Right, SHIFT).with_soft(true);
    assert!(h.app.key_event(shift_right));
    h.frames(2);
    assert_eq!(h.selection(), 8..9);
    assert_eq!(h.handles().len(), 2);
    assert!(h.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll)));
    h.frames(2);
    assert_eq!(h.selection(), 0..TEXT.len());
    assert_eq!(h.handles().len(), 2);
}

#[test]
fn select_all_from_a_menu_follows_the_pointer() {
    let mut h = field();
    h.clicks(PointerKind::Mouse, at(TEXT, 8), 1);
    // A Mac's menu bar sends the action itself.
    assert!(h.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll)));
    h.frames(2);
    assert_eq!(h.selection(), 0..TEXT.len());
    assert_eq!(h.tools(), (0, vec![]));

    let mut h = field();
    h.clicks(PointerKind::Touch, at(TEXT, 8), 2);
    h.tap_menu("Select all");
    h.frames(2);
    assert_eq!(h.selection(), 0..TEXT.len());
    assert_eq!(h.handles().len(), 2, "a finger's choice");
}

#[test]
fn a_right_click_opens_its_menu_with_no_handles() {
    let mut h = field();
    h.mouse_right_click(at(TEXT, 8));
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.tools(), (0, ALL.to_vec()));
    h.held(PointerKind::Mouse, at(TEXT, 2));
    assert_eq!(h.selection(), 0..5);
    assert_eq!(h.tools(), (0, vec![]), "a press held elsewhere closes it");
    // On a finger's selection it keeps the selection, and the handles go.
    h.clicks(PointerKind::Touch, 700.0, 1);
    h.held(PointerKind::Touch, at(TEXT, 8));
    assert_eq!(h.handles().len(), 2);
    h.clicks(PointerKind::Touch, 700.0, 0);
    h.mouse_right_click(at(TEXT, 8));
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.tools(), (0, ALL.to_vec()));
}

#[test]
fn the_context_key_opens_its_menu_with_no_handles() {
    let mut h = field();
    h.clicks(PointerKind::Touch, at(TEXT, 8), 2);
    h.press(Key::ContextMenu, NONE);
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.tools(), (0, ALL.to_vec()));
}

#[test]
fn a_handle_dragged_with_a_mouse_stays() {
    let mut h = field();
    h.held(PointerKind::Touch, at(TEXT, 2));
    let mut handles = h.handles();
    handles.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let [x, y, ..] = handles[1];
    let (x, y) = (x + HANDLE / 2.0, y + HANDLE / 2.0);
    let mouse = |h: &mut Harness, phase, x: f32| {
        h.now += 100;
        let e = PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, h.now * MS);
        h.app.pointer(e.with_kind(PointerKind::Mouse));
        h.frames(2);
    };
    mouse(&mut h, PointerPhase::Down, x);
    mouse(&mut h, PointerPhase::Move, x + 40.0);
    assert!(h.selection().end > 5, "{:?}", h.selection());
    assert_eq!(h.handles().len(), 2);
    mouse(&mut h, PointerPhase::Up, x + 40.0);
    assert_eq!(h.handles().len(), 2);
}

/// The selection an app or a screen reader sets shows as the device's kind until the user acts.
#[test]
fn a_selection_nobody_pointed_at_follows_the_device() {
    for (density, handles) in [(Density::Touch, 2), (Density::Compact, 0)] {
        let mut h = field();
        h.app.set_density(density);
        let (buffer, focus, field) = (h.buffer, h.focus, h.field.get());
        h.app.update(move || focus.set(field));
        h.app.update(move || buffer.update(|b| b.select(0, 5)));
        h.frames(2);
        assert_eq!(h.handles().len(), handles, "{density:?}");
    }
}

/// A desktop's host tells the density after the app's view is built, before the first frame.
#[test]
fn a_field_built_with_the_focus_follows_the_density_told_after() {
    for (density, handles) in [(Density::Touch, 2), (Density::Compact, 0)] {
        let (field, built) = (Slot::default(), Built::default());
        let (f, b) = (field.clone(), built.clone());
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let mut text = EditBuffer::new(TEXT);
                text.select(0, 5);
                let (buffer, focus) = (signal(text), cx.env().focus);
                *b.borrow_mut() = Some((buffer, focus));
                let root = probe(text_field(buffer), &f).build(cx);
                focus.set(f.get());
                root
            }
        });
        app.set_density(density);
        app.set_viewport((800.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
        app.frame(0).expect("the first frame");
        let (buffer, focus) = built.borrow().expect("built");
        let mut h = Harness {
            app,
            buffer,
            focus,
            field,
            now: 0,
        };
        h.frames(2);
        assert_eq!(h.focused(), h.field.get());
        assert_eq!(h.handles().len(), handles, "{density:?}");
    }
}

#[test]
fn a_focus_that_tab_moves_in_shows_no_handles() {
    let mut h = field();
    let buffer = h.buffer;
    h.app.update(move || buffer.update(|b| b.select(0, 5)));
    h.press(Key::Tab, NONE);
    assert_eq!(h.focused(), h.field.get());
    assert_eq!(h.selection(), 0..5);
    assert_eq!(h.tools(), (0, vec![]));
}
