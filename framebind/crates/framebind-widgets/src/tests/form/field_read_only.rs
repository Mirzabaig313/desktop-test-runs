//! `TextField::read_only`: a read-only field shows its text, takes the focus, selects and
//! copies, and says it is read-only to accessibility services; it takes no edit from any path,
//! starts no keyboard, and has no caret.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use accesskit::{Action, Role};
use framebind_core::testing;
use framebind_core::{
    BuildCx, EditBuffer, ElementId, EnterAction, ImeEdit, Key, KeyEvent, MenuAction, Modifiers,
    PlatformRequest, Signal, View, signal,
};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use crate::tests::premul;
use crate::{column, default_theme, secret_field, text_field};

/// Long enough that the middle of the field is on the text.
const TEXT: &str = "The quick brown fox jumps over the lazy dog and runs far away";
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
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

#[derive(Clone, Copy, Default)]
struct Options {
    secret: bool,
    multiline: bool,
    no_copy: bool,
    read_only: bool,
    disabled: bool,
}

/// What the build made, handed to the test.
type Made = (Signal<EditBuffer>, Signal<bool>, Signal<Option<ElementId>>);

struct Fixture {
    app: TestApp,
    buffer: Signal<EditBuffer>,
    read_only: Signal<bool>,
    focus: Signal<Option<ElementId>>,
    /// How often `on_change` and `on_enter` ran.
    changes: Rc<Cell<u32>>,
    enters: Rc<Cell<u32>>,
}

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    }
}

fn fixture(o: Options) -> Fixture {
    let slot: Rc<RefCell<Option<Made>>> = Rc::default();
    let (changes, enters) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (keep, c, e) = (slot.clone(), changes.clone(), enters.clone());
    let mut app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let buffer = if o.secret {
                let mut text = EditBuffer::new_secret();
                text.insert(TEXT);
                signal(text)
            } else {
                signal(EditBuffer::new(TEXT))
            };
            let (read_only, enabled) = (signal(o.read_only), signal(!o.disabled));
            keep.replace(Some((buffer, read_only, cx.env().focus)));
            let (c, e) = (c.clone(), e.clone());
            let field = if o.secret {
                secret_field(buffer)
            } else {
                text_field(buffer)
            };
            let mut field = field
                .placeholder("Note")
                .read_only(move || read_only.get())
                .enabled(enabled)
                .allow_copy(!o.no_copy)
                .on_change(move |_| c.set(c.get() + 1))
                .on_enter(EnterAction::Done, move || e.set(e.get() + 1));
            if o.multiline {
                field = field.multiline(1, None);
            }
            column((field,)).build(cx)
        }
    });
    app.settle();
    let (buffer, read_only, focus) = slot.take().expect("built");
    Fixture {
        app,
        buffer,
        read_only,
        focus,
        changes,
        enters,
    }
}

fn read_only() -> Fixture {
    fixture(Options {
        read_only: true,
        ..Options::default()
    })
}

fn field() -> Finder {
    Finder::label("Note")
}

impl Fixture {
    fn text(&mut self) -> String {
        let b = self.buffer;
        self.app.update(|| b.with(|b| b.text().to_owned()))
    }

    fn selection(&mut self) -> Range<usize> {
        let b = self.buffer;
        self.app.update(|| b.with(EditBuffer::selection))
    }

    fn focused(&mut self) -> bool {
        let focus = self.focus;
        self.app.update(|| focus.get_untracked()).is_some()
    }

    fn key(&mut self, key: Key, mods: Modifiers) -> bool {
        let handled = self.app.app_mut().key_event(KeyEvent::new(key, mods));
        self.app.frame();
        handled
    }

    fn ime(&mut self, edit: ImeEdit) -> bool {
        self.app.app_mut().ime_edit(edit)
    }

    fn requests(&mut self) -> Vec<PlatformRequest> {
        self.app.app_mut().take_requests()
    }

    fn set_read_only(&mut self, on: bool) {
        let read_only = self.read_only;
        self.app.update(|| read_only.set(on));
        self.app.settle();
    }

    /// The menu's buttons, in tree order.
    fn menu(&mut self) -> Vec<String> {
        self.app
            .nodes(&Finder::role(Role::Button))
            .into_iter()
            .filter_map(|n| n.label)
            .filter(|l| ["Cut", "Copy", "Paste", "Select all"].contains(&l.as_str()))
            .collect()
    }

    /// Whether the node named "Note" says it is read-only.
    fn node_says_read_only(&mut self) -> bool {
        let id = self.app.node(&field()).id;
        self.app
            .tree()
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, n)| n.is_read_only())
            .expect("the field's node")
    }

    /// Whether the node named "Note" offers `action`.
    fn node_offers(&mut self, action: Action) -> bool {
        let id = self.app.node(&field()).id;
        self.app
            .tree()
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, n)| n.supports_action(action))
            .expect("the field's node")
    }

    /// The handles' quads: 22 dp squares.
    fn handles(&self) -> usize {
        testing::instances(self.app.scene())
            .quads
            .iter()
            .filter(|q| q.bounds[2] == 22.0 && q.bounds[3] == 22.0)
            .count()
    }

    /// The caret's quads: 2 px wide, a text line tall.
    fn carets(&self) -> usize {
        testing::instances(self.app.scene())
            .quads
            .iter()
            .filter(|q| q.bounds[2] == 2.0 && q.bounds[3] < 40.0)
            .count()
    }

    /// The field's box.
    fn box_quad(&self) -> framebind_render::instances::QuadInstance {
        testing::instances(self.app.scene())
            .quads
            .into_iter()
            .find(|q| q.bounds[2] > 300.0)
            .expect("the box")
    }
}

#[test]
fn a_read_only_field_shows_its_text_and_takes_the_focus() {
    let mut f = read_only();
    let node = f.app.node(&field());
    assert_eq!(node.role, Role::TextInput);
    assert!(!node.disabled);
    assert_eq!(f.app.value_of(&field()).as_deref(), Some(TEXT));
    f.app.tap(&field());
    assert!(f.focused(), "a tap focuses it");
    // A keyboard user reaches it too.
    let mut g = read_only();
    assert!(g.key(Key::Tab, NONE));
    assert!(g.focused(), "Tab focuses it");
}

#[test]
fn a_read_only_field_refuses_every_edit() {
    let mut f = read_only();
    f.app.tap(&field());
    f.requests();
    for key in [Key::Char('x'), Key::Backspace, Key::Delete] {
        assert!(!f.key(key, NONE), "refused");
    }
    // Cut and Paste reach the field and do nothing.
    f.key(Key::Char('a'), CTRL);
    f.key(Key::Char('x'), CTRL);
    f.key(Key::Char('v'), CTRL);
    for edit in [
        ImeEdit::Commit {
            text: "x".into(),
            cursor: 1,
        },
        ImeEdit::Compose {
            text: "x".into(),
            cursor: 1,
        },
        ImeEdit::DeleteSurrounding {
            before: 1,
            after: 0,
        },
    ] {
        assert!(!f.ime(edit), "refused");
    }
    f.ime(ImeEdit::Menu(MenuAction::Paste));
    f.ime(ImeEdit::Menu(MenuAction::Cut));
    assert!(
        !f.app.app_mut().paste("pasted"),
        "a host's paste is refused"
    );
    assert_eq!(f.text(), TEXT);
    assert_eq!(f.changes.get(), 0, "on_change never ran");
    let asked = f.requests();
    assert!(
        asked
            .iter()
            .all(|r| !matches!(r, PlatformRequest::Paste | PlatformRequest::Copy { .. })),
        "no paste and no cut's copy: {asked:?}"
    );
}

#[test]
fn an_editable_field_takes_the_same_edits() {
    // The same steps as above, so the refusals are the option's.
    let mut f = fixture(Options::default());
    f.app.tap(&field());
    assert!(f.key(Key::Char('x'), NONE));
    assert!(f.key(Key::Backspace, NONE));
    assert!(f.ime(ImeEdit::Commit {
        text: "y".into(),
        cursor: 1,
    }));
    assert_eq!(
        f.text().len(),
        TEXT.len() + 1,
        "typed, then deleted, then committed"
    );
    assert!(f.app.app_mut().paste("z"));
    assert_eq!(f.text().len(), TEXT.len() + 2);
}

#[test]
fn a_read_only_field_starts_no_keyboard() {
    let mut f = read_only();
    f.app.tap(&field());
    assert_eq!(f.requests(), [], "no StartInput");
    f.app.tap(&field());
    assert_eq!(f.requests(), [], "a second tap shows none");
    f.app.accessibility_click(&field());
    assert_eq!(f.requests(), [], "nor does a screen reader's click");

    let mut g = fixture(Options::default());
    g.app.tap(&field());
    assert!(matches!(
        g.requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    g.app.tap(&field());
    assert_eq!(g.requests(), [PlatformRequest::ShowKeyboard]);
}

#[test]
fn a_read_only_field_selects_and_copies() {
    let mut f = read_only();
    f.app.long_press(&field());
    let word = f.selection();
    assert!(!word.is_empty() && word.len() < TEXT.len(), "a word");
    f.requests();
    assert!(f.key(Key::Char('c'), CTRL));
    assert!(
        matches!(
            f.requests()[..],
            [PlatformRequest::Copy {
                sensitive: false,
                ..
            }]
        ),
        "Ctrl+C copies"
    );
    assert!(f.key(Key::Char('a'), CTRL));
    assert_eq!(f.selection(), 0..TEXT.len(), "Select all");
    assert!(f.key(Key::Left, SHIFT));
    assert_eq!(f.selection().len(), TEXT.len() - 1, "Shift+Left extends");
    assert_eq!(f.text(), TEXT);
}

#[test]
fn a_read_only_menu_offers_copy_and_select_all() {
    let mut f = read_only();
    f.app.long_press(&field());
    assert_eq!(f.menu(), ["Copy", "Select all"]);
    f.requests();
    f.app.tap(&Finder::label("Copy"));
    assert!(
        f.requests()
            .iter()
            .any(|r| matches!(r, PlatformRequest::Copy { .. })),
        "its Copy copies"
    );
    f.app.long_press(&field());
    f.app.tap(&Finder::label("Select all"));
    assert_eq!(f.selection(), 0..TEXT.len());

    let mut no_copy = fixture(Options {
        read_only: true,
        no_copy: true,
        ..Options::default()
    });
    no_copy.app.long_press(&field());
    assert_eq!(no_copy.menu(), ["Select all"]);

    let mut editable = fixture(Options::default());
    editable.app.long_press(&field());
    assert_eq!(editable.menu(), ["Cut", "Copy", "Paste", "Select all"]);
}

#[test]
fn a_read_only_node_says_so_and_keeps_its_selection_action() {
    let mut f = read_only();
    assert!(f.node_says_read_only());
    assert!(f.node_offers(Action::SetTextSelection));
    f.set_read_only(false);
    assert!(!f.node_says_read_only(), "the flip reaches the tree");
    f.set_read_only(true);
    assert!(f.node_says_read_only());
    let mut plain = fixture(Options::default());
    assert!(!plain.node_says_read_only());
}

#[test]
fn a_read_only_field_draws_as_an_editable_one_at_rest() {
    let c = default_theme(false).colors;
    let (mut ro, plain) = (read_only(), fixture(Options::default()));
    let (a, b) = (ro.box_quad(), plain.box_quad());
    assert_eq!(a.fill, b.fill);
    assert_eq!((a.border, a.border_width), (b.border, b.border_width));
    assert_eq!(a.radii, b.radii);
    assert_eq!(a.fill, premul(c.surface), "not dimmed");
    assert_eq!(a.border, premul(c.field_border));
    // Focused, the 2 dp `Primary` border is the focus indicator.
    ro.app.tap(&field());
    ro.app.settle();
    let focused = ro.box_quad();
    assert_eq!(focused.border, premul(c.primary));
    assert_eq!(focused.border_width, 2.0);
}

#[test]
fn a_focused_read_only_field_has_no_caret_and_no_timer() {
    let mut editable = fixture(Options::default());
    editable.app.tap(&field());
    editable.app.settle();
    assert_eq!(editable.carets(), 1, "an editable field draws a caret");
    assert!(
        editable.app.app().next_deadline_ns().is_some(),
        "and blinks it on a timer"
    );

    let mut f = read_only();
    f.app.tap(&field());
    f.app.settle();
    assert_eq!(f.carets(), 0, "no caret");
    f.app.assert_at_rest();
    // A tap in the text places no caret handle either, which would hide again on a timer.
    f.app.tap_at(100.0, 20.0);
    assert_eq!(f.handles(), 0);
    f.app.settle();
    f.app.assert_at_rest();
    editable.app.tap_at(100.0, 20.0);
    assert_eq!(editable.handles(), 1, "an editable field shows its handle");
}

#[test]
fn turning_read_only_on_takes_the_caret_handle_away() {
    let mut f = fixture(Options::default());
    f.app.tap(&field());
    f.app.settle();
    f.app.tap_at(100.0, 20.0);
    assert_eq!(f.handles(), 1, "the tap placed the caret handle");
    let read_only = f.read_only;
    f.app.update(|| read_only.set(true));
    f.app.settle();
    assert_eq!(f.handles(), 0, "no caret to hold a handle");
}

#[test]
fn turning_read_only_on_while_composing_hides_the_keyboard() {
    let mut f = fixture(Options::default());
    f.app.tap(&field());
    f.requests();
    assert!(f.ime(ImeEdit::Compose {
        text: "x".into(),
        cursor: 1,
    }));
    f.requests();
    f.set_read_only(true);
    assert_eq!(f.requests(), [PlatformRequest::HideKeyboard]);
    assert_eq!(f.text().len(), TEXT.len() + 1, "the composed text stays");
    assert!(!f.key(Key::Char('y'), NONE));
    // Back to editable: typing works again.
    f.set_read_only(false);
    assert!(f.key(Key::Char('y'), NONE));
    assert_eq!(f.text().len(), TEXT.len() + 2);
}

#[test]
fn enter_runs_the_action_but_types_no_newline() {
    let mut f = read_only();
    f.app.tap(&field());
    assert!(f.key(Key::Enter, NONE));
    assert_eq!(f.enters.get(), 1, "on_enter runs");
    assert_eq!(f.text(), TEXT);

    let mut many = fixture(Options {
        read_only: true,
        multiline: true,
        ..Options::default()
    });
    many.app.tap(&field());
    assert!(!many.key(Key::Enter, NONE), "not handled");
    assert_eq!(many.text(), TEXT, "no newline");
}

#[test]
fn a_read_only_secret_stays_masked_and_copies_only_revealed() {
    let mut f = fixture(Options {
        secret: true,
        read_only: true,
        ..Options::default()
    });
    f.app.tap(&field());
    f.requests();
    let shown = f.app.value_of(&field()).expect("a value");
    assert!(shown.chars().all(|c| c == '\u{2022}'), "bullets only");
    f.key(Key::Char('a'), CTRL);
    f.key(Key::Char('c'), CTRL);
    assert_eq!(f.requests(), [], "a masked secret never copies");
    assert!(!f.key(Key::Char('x'), NONE), "and takes no edit");

    f.app.tap(&Finder::label("Show password"));
    f.app.tap(&field());
    f.key(Key::Char('a'), CTRL);
    f.requests();
    f.key(Key::Char('c'), CTRL);
    assert!(
        matches!(
            f.requests()[..],
            [PlatformRequest::Copy {
                sensitive: true,
                ..
            }]
        ),
        "a revealed one copies as sensitive"
    );
    f.key(Key::Char('x'), CTRL);
    assert_eq!(f.text(), TEXT, "and is never cut");
    assert_eq!(f.requests(), []);
}

#[test]
fn a_disabled_read_only_field_stays_disabled() {
    let mut f = fixture(Options {
        read_only: true,
        disabled: true,
        ..Options::default()
    });
    assert!(f.app.node(&field()).disabled);
    f.app.tap(&field());
    assert!(!f.focused(), "it cannot be focused");
}

/// The heap operations of the frame after a tap and after an arrow key, found by running them
/// once (59 each before effect and memo reruns kept their lists' room, 2026-12-17).
const TAP_OPS: u64 = 8;
const KEY_OPS: u64 = 8;

#[test]
fn a_read_only_field_costs_pinned_heap_operations() {
    let mut f = read_only();
    f.app.tap(&field());
    f.app.settle();
    f.app.app_mut().key_event(KeyEvent::new(Key::Left, NONE));
    let (_, key) = heap::count(|| f.app.frame());
    assert_eq!(key, KEY_OPS, "the frame after an arrow key");
    f.app.settle();
    f.app.tap_at(100.0, 20.0);
    let (_, tap) = heap::count(|| f.app.frame());
    assert_eq!(tap, TAP_OPS, "the frame after a tap in the text");
    f.app.settle();
    f.app.assert_steady();
}
