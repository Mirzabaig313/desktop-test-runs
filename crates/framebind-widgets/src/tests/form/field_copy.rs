//! `TextField::allow_copy`: a field that refuses copy and cut leaves both out of its menu
//! (and so out of the accessibility tree) and refuses them from a hardware keyboard and from
//! the software keyboard's menu, a revealed secret too, and queues no copy for the platform;
//! selecting, pasting and typing still work, and a field without the option copies as before.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Role, TreeUpdate};
use framebind_core::{
    App, BuildCx, EditBuffer, ElementId, ImeEdit, Key, KeyEvent, MenuAction, Modifiers,
    PlatformRequest, PointerEvent, PointerPhase, Signal, View, signal,
};

use super::eye_middle;
use crate::tests::accessibility::{all, tree};
use crate::tests::painter;
use crate::{column, secret_field, text_field};

const SCALE: f32 = 2.0;
const MS: i64 = 1_000_000;
const TEXT: &str = "hello world";
const SECRET: &str = "hunter2";
/// The field's left padding, in dp.
const PAD_X: f32 = 16.0;
const CTRL: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: false,
};

/// Handles made inside the root's build, handed out to the test.
type Made = Rc<Cell<Option<(Signal<EditBuffer>, Signal<Option<ElementId>>, ElementId)>>>;

/// One field at the top of a column, at a scale of 2.
struct Field {
    app: App,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
    field: ElementId,
    /// The time of the last event or frame, in ms.
    now: i64,
}

impl Field {
    /// A plain field over [`TEXT`] or a secret one over [`SECRET`], with `allow_copy(a)` when
    /// `allow` is `Some(a)` and without the setter when it is `None`.
    fn new(secret: bool, allow: Option<bool>) -> Self {
        let made: Made = Rc::default();
        let m = made.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let buffer = if secret {
                    let mut e = EditBuffer::new_secret();
                    e.insert(SECRET);
                    signal(e)
                } else {
                    signal(EditBuffer::new(TEXT))
                };
                let field = if secret {
                    secret_field(buffer)
                } else {
                    text_field(buffer)
                };
                let field = field.placeholder("Email");
                let field = match allow {
                    Some(a) => field.allow_copy(a),
                    None => field,
                };
                let focus = cx.env().focus;
                let boxed = move |cx: &mut BuildCx| {
                    let id = field.build(cx);
                    m.set(Some((buffer, focus, id)));
                    id
                };
                column((boxed,)).build(cx)
            }
        });
        app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
        app.frame(0).expect("first frame");
        let (buffer, focus, field) = made.get().expect("built");
        Field {
            app,
            buffer,
            focus,
            field,
            now: 0,
        }
    }

    /// `n` frames, 16 ms apart.
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += 16;
            self.app.frame(self.now * MS);
        }
    }

    fn pointer(&mut self, phase: PointerPhase, (x, y): (f32, f32)) {
        let e = PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, self.now * MS);
        self.app.pointer(e);
    }

    /// A 40 ms tap at `at` (dp), 400 ms after the last event, then a frame.
    fn tap(&mut self, at: (f32, f32)) {
        self.now += 400;
        self.pointer(PointerPhase::Down, at);
        self.now += 40;
        self.pointer(PointerPhase::Up, at);
        self.frames(1);
    }

    /// A long press at `at` (dp): held until it fires, then lifted.
    fn long_press(&mut self, at: (f32, f32)) {
        self.now += 400;
        self.pointer(PointerPhase::Down, at);
        self.now += 500;
        self.app.frame(self.now * MS);
        self.now += 16;
        self.pointer(PointerPhase::Up, at);
        self.frames(2);
    }

    /// A point on the text, `dx` dp from its start, in the middle of the box (dp).
    fn on_text(&self, dx: f32) -> (f32, f32) {
        let f = self.app.layout_of(self.field).expect("alive");
        (f.x + PAD_X + dx, f.y + f.h / 2.0)
    }

    /// A tap on the field, which takes the focus; the requests it made are dropped.
    fn focus_by_tap(&mut self) {
        self.tap(self.on_text(10.0));
        let focus = self.focus;
        assert_eq!(
            self.app.update(move || focus.get_untracked()),
            Some(self.field),
            "the field has the focus"
        );
        self.app.take_requests();
    }

    fn text(&mut self) -> String {
        let b = self.buffer;
        self.app.update(move || b.with(|b| b.text().to_owned()))
    }

    fn selection(&mut self) -> std::ops::Range<usize> {
        let b = self.buffer;
        self.app.update(move || b.with(EditBuffer::selection))
    }

    /// Ctrl and `c`, from a hardware keyboard.
    fn ctrl(&mut self, c: char) -> bool {
        self.app.key_event(KeyEvent::new(Key::Char(c), CTRL))
    }

    /// The menu's buttons, as the accessibility tree has them.
    fn menu_buttons(&mut self) -> Vec<String> {
        let u = tree(&mut self.app);
        menu_buttons(&u)
    }

    /// The copies queued for the platform since the last call, as their `sensitive` flags.
    fn copies(&mut self) -> Vec<bool> {
        self.app
            .take_requests()
            .iter()
            .filter_map(|r| match r {
                PlatformRequest::Copy { sensitive, .. } => Some(*sensitive),
                _ => None,
            })
            .collect()
    }

    /// What the field's input shows to accessibility services: the text, or bullets.
    fn shown(&mut self) -> Option<String> {
        let u = tree(&mut self.app);
        [Role::TextInput, Role::PasswordInput]
            .into_iter()
            .flat_map(|r| all(&u, r))
            .find_map(|(_, n)| n.value().map(str::to_owned))
    }
}

/// The menu's buttons in `u`, in tree order.
fn menu_buttons(u: &TreeUpdate) -> Vec<String> {
    all(u, Role::Button)
        .into_iter()
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .filter(|l| ["Cut", "Copy", "Paste", "Select all"].contains(&l.as_str()))
        .collect()
}

/// A revealed secret field with all of its text selected by a long press, and its menu shown.
fn revealed_and_selected(allow: Option<bool>) -> Field {
    let mut f = Field::new(true, allow);
    f.focus_by_tap();
    let at = eye_middle(&mut f.app);
    f.tap(at);
    assert_eq!(f.shown().as_deref(), Some(SECRET), "revealed");
    f.long_press(f.on_text(10.0));
    assert_eq!(f.selection(), 0..SECRET.len(), "the word is all of it");
    assert_eq!(f.shown().as_deref(), Some(SECRET), "still revealed");
    f.app.take_requests();
    f
}

#[test]
fn a_field_without_copy_offers_no_copy_or_cut() {
    let mut f = Field::new(false, Some(false));
    f.long_press(f.on_text(10.0));
    assert_eq!(f.selection(), 0..5, "the long press selected \"hello\"");
    assert_eq!(f.menu_buttons(), ["Paste", "Select all"]);
}

#[test]
fn a_revealed_secret_without_copy_offers_no_copy() {
    let mut f = revealed_and_selected(Some(false));
    assert_eq!(f.menu_buttons(), ["Paste"]);
    // Nor from the keyboards.
    f.app.ime_edit(ImeEdit::Menu(MenuAction::Copy));
    f.app.ime_edit(ImeEdit::Menu(MenuAction::Cut));
    f.ctrl('c');
    f.ctrl('x');
    assert_eq!(f.copies(), [] as [bool; 0], "nothing for the clipboard");
    assert_eq!(f.text(), SECRET, "nothing cut");
}

#[test]
fn ctrl_c_and_ctrl_x_are_refused() {
    let mut f = Field::new(false, Some(false));
    f.focus_by_tap();
    f.ctrl('a');
    assert_eq!(f.selection(), 0..TEXT.len(), "Ctrl+A still selects");
    f.app.take_requests();
    f.ctrl('c');
    f.ctrl('x');
    f.frames(1);
    assert_eq!(f.copies(), [] as [bool; 0], "no copy queued");
    assert_eq!(f.text(), TEXT, "nothing cut");
    assert_eq!(f.selection(), 0..TEXT.len());
}

#[test]
fn the_keyboards_copy_is_refused() {
    let mut f = Field::new(false, Some(false));
    f.focus_by_tap();
    f.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll));
    assert_eq!(f.selection(), 0..TEXT.len(), "Select all still works");
    f.app.take_requests();
    f.app.ime_edit(ImeEdit::Menu(MenuAction::Copy));
    f.app.ime_edit(ImeEdit::Menu(MenuAction::Cut));
    f.frames(1);
    assert_eq!(f.copies(), [] as [bool; 0], "no copy queued");
    assert_eq!(f.text(), TEXT, "nothing cut");
}

#[test]
fn a_late_copied_confirmation_deletes_nothing() {
    // `allow_copy` is fixed at build, so this field never issued a serial: a confirmation
    // for any serial, after a refused cut, must change nothing.
    let mut f = Field::new(false, Some(false));
    f.focus_by_tap();
    f.ctrl('a');
    f.ctrl('x');
    f.app.take_requests();
    for serial in [0, 1, 2, 3, u64::MAX] {
        assert!(
            !f.app.confirm_copy(serial),
            "serial {serial} changed nothing"
        );
    }
    f.frames(1);
    assert_eq!(f.text(), TEXT, "nothing cut");
    assert_eq!(f.selection(), 0..TEXT.len());
    assert!(f.app.take_requests().is_empty(), "nothing queued");
}

#[test]
fn paste_still_works() {
    let mut f = Field::new(false, Some(false));
    f.focus_by_tap();
    f.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll));
    f.app.take_requests();
    assert!(f.app.ime_edit(ImeEdit::Menu(MenuAction::Paste)));
    assert!(f.app.take_requests().contains(&PlatformRequest::Paste));
    assert!(f.app.paste("pasted"));
    assert_eq!(f.text(), "pasted", "the paste replaced the selection");
    // Ctrl+V asks too, and typing still lands.
    f.ctrl('v');
    assert!(f.app.take_requests().contains(&PlatformRequest::Paste));
    f.app.ime_edit(ImeEdit::Commit {
        text: "!".to_owned(),
        cursor: 1,
    });
    assert_eq!(f.text(), "pasted!");
}

#[test]
fn copy_is_allowed_by_default() {
    // The same steps as the refusals above, without the option and with it set true.
    for allow in [None, Some(true)] {
        let mut f = Field::new(false, allow);
        f.long_press(f.on_text(10.0));
        assert_eq!(f.menu_buttons(), ["Cut", "Copy", "Paste", "Select all"]);
        f.app.take_requests();
        f.ctrl('c');
        assert_eq!(f.copies(), [false], "Ctrl+C copies");
        f.app.ime_edit(ImeEdit::Menu(MenuAction::Copy));
        assert_eq!(f.copies(), [false], "the keyboard's Copy copies");
        f.ctrl('x');
        assert_eq!(f.copies(), [false], "Ctrl+X queues the cut's copy");

        let mut f = revealed_and_selected(allow);
        assert_eq!(f.menu_buttons(), ["Copy", "Paste"]);
        f.ctrl('c');
        assert_eq!(f.copies(), [true], "a revealed secret copies as sensitive");
    }
}

#[test]
fn the_field_tells_the_host_about_copy() {
    for allow in [None, Some(true), Some(false)] {
        let mut f = Field::new(false, allow);
        f.focus_by_tap();
        let told = f.app.input_config().expect("a focused field");
        assert_eq!(told.copy_allowed, allow.unwrap_or(true), "{allow:?}");
    }
}

#[test]
fn a_refused_copy_runs_no_shortcut() {
    let mut f = Field::new(false, Some(false));
    f.focus_by_tap();
    f.ctrl('a');
    // The app's own meaning of Ctrl+C would be taken for the field's.
    assert!(f.ctrl('c') && f.ctrl('x'), "each key is taken");
    assert_eq!(f.copies(), [] as [bool; 0], "and does nothing");
    assert!(!f.app.ime_edit(ImeEdit::Menu(MenuAction::Copy)));
    assert!(!f.app.ime_edit(ImeEdit::Menu(MenuAction::Cut)));
}

#[test]
fn a_shown_secret_offers_no_copy_the_host_drops() {
    for (taken, menu) in [(true, vec!["Copy", "Paste"]), (false, vec!["Paste"])] {
        let mut f = revealed_and_selected(None);
        f.app.set_secret_copies(taken);
        f.frames(2);
        assert_eq!(f.menu_buttons(), menu, "taken {taken}");
    }
    // A field that holds no secret keeps both.
    let mut f = Field::new(false, None);
    f.app.set_secret_copies(false);
    f.long_press(f.on_text(10.0));
    assert_eq!(f.menu_buttons(), ["Cut", "Copy", "Paste", "Select all"]);
}
