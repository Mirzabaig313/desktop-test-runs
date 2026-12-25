//! `TextField::enabled`: a disabled field (and secret field) takes no focus and no edit by
//! touch, keyboard, IME, paste, its menu, its handles or an accessibility action; it gives up
//! the focus when it becomes disabled, stays masked, is dimmed, and changes with no rebuild.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::{
    Action, ActionData, ActionRequest, NodeId, Role, TextPosition, TextSelection, Toggled, TreeId,
    TreeUpdate,
};
use framebind_core::{
    App, BuildCx, EditBuffer, ElementId, EnterAction, Env, FocusHandle, ImeEdit, Key, KeyEvent,
    MenuAction, Modifiers, PlatformRequest, PointerEvent, PointerPhase, Rgba, Signal, TextStyle,
    View, memo, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::GlyphInstance;

use super::{assert_steady, eye_middle};
use crate::button::DISABLED_OPACITY;
use crate::tests::accessibility::{act, all, labelled, only, summary, tree};
use crate::tests::painter;
use crate::{button, column, default_theme, secret_field, text_field};

const SCALE: f32 = 2.0;
const MS: i64 = 1_000_000;
const TEXT: &str = "hello world";
const SECRET: &str = "hunter2";
const MESSAGE: &str = "Enter an email address";
/// The field's left padding, in dp.
const PAD_X: f32 = 16.0;
/// One body line: 16 dp on a 24 dp line.
const LINE: f32 = 24.0;
/// The bottom of the text's one line in a 48 dp box, from the box's top: where handles hang.
const LINE_BOTTOM: f32 = (48.0 - LINE) / 2.0 + LINE;
const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// What the form is built with.
#[derive(Clone, Copy, Default)]
struct Setup {
    secret: bool,
    /// The enabled value at the start.
    enabled: bool,
    /// The field follows a memo over the switch rather than the switch itself.
    memo: bool,
    /// The field shows [`MESSAGE`] as its error.
    error: bool,
}

/// Handles made inside the root's build, handed out to the test.
type Made = Rc<Cell<Option<(Signal<bool>, Signal<EditBuffer>, Env, FocusHandle)>>>;

/// A column of a "Before" button, the field (placeholder "Email", enabled while `on` reads
/// true, with a focus handle bound to its box) and an "After" button, at a scale of 2.
struct Form {
    app: App,
    on: Signal<bool>,
    buffer: Signal<EditBuffer>,
    env: Env,
    handle: FocusHandle,
    builds: Rc<Cell<u32>>,
    /// How many times the keyboard's Enter action ran.
    actions: Rc<Cell<u32>>,
    field: ElementId,
    /// The time of the last event or frame, in ms.
    now: i64,
}

/// The field `s` asks for, over `buffer`, enabled while `on` (or a memo of it) reads true,
/// whose Enter action counts in `actions`.
fn make_field(
    s: Setup,
    buffer: Signal<EditBuffer>,
    on: Signal<bool>,
    actions: Rc<Cell<u32>>,
) -> crate::TextField {
    let field = if s.secret {
        secret_field(buffer)
    } else {
        text_field(buffer)
    };
    let field = field
        .placeholder("Email")
        .on_enter(EnterAction::Done, move || actions.set(actions.get() + 1));
    let field = if s.error {
        field.error(|| Some(MESSAGE.to_owned()))
    } else {
        field
    };
    if s.memo {
        // Two inputs, as a sign-in form's "no request running" and another condition.
        let other = signal(true);
        field.enabled(memo(move || on.get() && other.get()))
    } else {
        field.enabled(on)
    }
}

impl Form {
    fn new(s: Setup) -> Self {
        let (builds, actions) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let made: Made = Rc::default();
        let slot: Rc<Cell<Option<ElementId>>> = Rc::default();
        let (b, a, m, sl) = (builds.clone(), actions.clone(), made.clone(), slot.clone());
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                b.set(b.get() + 1);
                let initial = if s.secret {
                    let mut e = EditBuffer::new_secret();
                    e.insert(SECRET);
                    e
                } else {
                    EditBuffer::new(TEXT)
                };
                let (on, buffer, handle) = (signal(s.enabled), signal(initial), FocusHandle::new());
                m.set(Some((on, buffer, cx.env(), handle)));
                let field = make_field(s, buffer, on, a.clone());
                let boxed = move |cx: &mut BuildCx| {
                    let id = field.build(cx);
                    cx.bind_focus_handle(id, &handle);
                    sl.set(Some(id));
                    id
                };
                column((
                    button(|| "Before".to_owned()).on_tap(|| {}),
                    boxed,
                    button(|| "After".to_owned()).on_tap(|| {}),
                ))
                .build(cx)
            }
        });
        app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
        app.frame(0).expect("first frame");
        let (on, buffer, env, handle) = made.get().expect("built");
        Form {
            app,
            on,
            buffer,
            env,
            handle,
            builds,
            actions,
            field: slot.get().expect("built"),
            now: 0,
        }
    }

    fn plain(enabled: bool) -> Self {
        Self::new(Setup {
            enabled,
            ..Setup::default()
        })
    }

    fn secret(enabled: bool) -> Self {
        Self::new(Setup {
            secret: true,
            enabled,
            ..Setup::default()
        })
    }

    /// Sets the enabled value, then draws a frame.
    fn set(&mut self, enabled: bool) {
        let on = self.on;
        self.app.update(move || on.set(enabled));
        self.frames(1);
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

    /// Two taps at `at`, the second 60 ms after the first one's frame.
    fn double_tap(&mut self, at: (f32, f32)) {
        self.tap(at);
        self.now += 60;
        self.pointer(PointerPhase::Down, at);
        self.now += 40;
        self.pointer(PointerPhase::Up, at);
        self.frames(1);
    }

    /// A finger down at `at`, held until its long press fires (500 ms, in a frame).
    fn hold(&mut self, at: (f32, f32)) {
        self.now += 400;
        self.pointer(PointerPhase::Down, at);
        self.now += 500;
        self.app.frame(self.now * MS);
    }

    /// The finger moves to `at` 16 ms later, then a frame.
    fn drag_to(&mut self, at: (f32, f32)) {
        self.now += 16;
        self.pointer(PointerPhase::Move, at);
        self.frames(1);
    }

    /// The finger lifts at `at` 16 ms later, then two frames.
    fn lift(&mut self, at: (f32, f32)) {
        self.now += 16;
        self.pointer(PointerPhase::Up, at);
        self.frames(2);
    }

    /// A point on the text, `dx` dp from its start, in the middle of the box (dp).
    fn on_text(&self, dx: f32) -> (f32, f32) {
        let f = self.app.layout_of(self.field).expect("alive");
        (f.x + PAD_X + dx, f.y + f.h / 2.0)
    }

    fn focused(&mut self) -> Option<ElementId> {
        let focus = self.env.focus;
        self.app.update(move || focus.get_untracked())
    }

    fn write_focus(&mut self, to: Option<ElementId>) {
        let focus = self.env.focus;
        self.app.update(move || focus.set(to));
        self.frames(1);
    }

    fn text(&mut self) -> String {
        let b = self.buffer;
        self.app.update(move || b.with(|b| b.text().to_owned()))
    }

    fn selection(&mut self) -> std::ops::Range<usize> {
        let b = self.buffer;
        self.app.update(move || b.with(EditBuffer::selection))
    }

    fn composing(&mut self) -> Option<std::ops::Range<usize>> {
        let b = self.buffer;
        self.app.update(move || b.with(EditBuffer::composing))
    }

    /// The text and the selection: what an edit would change.
    fn state(&mut self) -> (String, std::ops::Range<usize>) {
        (self.text(), self.selection())
    }

    fn key(&mut self, k: Key) -> bool {
        self.app.key_event(KeyEvent::new(k, NONE))
    }

    /// The menu buttons in the accessibility tree.
    fn menu_buttons(&mut self) -> Vec<String> {
        let u = tree(&mut self.app);
        all(&u, Role::Button)
            .into_iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .filter(|l| ["Cut", "Copy", "Paste", "Select all"].contains(&l.as_str()))
            .collect()
    }

    /// The middle of the button labelled `name`, in dp.
    fn button_middle(&mut self, name: &str) -> (f32, f32) {
        let u = tree(&mut self.app);
        let b = labelled(&u, Role::Button, name).1.bounds().expect("bounds");
        (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    }
}

/// How many times the keyboard was (re)started in `requests`.
fn starts(requests: &[PlatformRequest]) -> usize {
    requests
        .iter()
        .filter(|r| matches!(r, PlatformRequest::StartInput { .. }))
        .count()
}

/// The field's text input node: masked or not.
fn input(u: &TreeUpdate) -> (NodeId, &accesskit::Node) {
    let inputs: Vec<_> = [Role::TextInput, Role::PasswordInput]
        .into_iter()
        .flat_map(|r| all(u, r))
        .collect();
    assert_eq!(inputs.len(), 1, "one field in {:?}", summary(u));
    inputs[0]
}

/// An accessibility service's request to select `start..end` of the field's one text run.
fn select_request(u: &TreeUpdate, start: usize, end: usize) -> ActionRequest {
    let (field, _) = input(u);
    let run = all(u, Role::TextRun)[0].0;
    let at = |character_index| TextPosition {
        node: run,
        character_index,
    };
    ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: field,
        data: Some(ActionData::SetTextSelection(TextSelection {
            anchor: at(start),
            focus: at(end),
        })),
    }
}

/// The serial of the copy in `requests`.
fn copy_serial(requests: &[PlatformRequest]) -> u64 {
    requests
        .iter()
        .find_map(|r| match r {
            PlatformRequest::Copy { serial, .. } => Some(*serial),
            _ => None,
        })
        .expect("a copy")
}

/// The x (dp, from the text's start) of the caret before `byte` of `text` in body type.
fn caret_x(text: &str, byte: usize) -> f32 {
    let style = TextStyle::new(16.0 * SCALE)
        .with_line_height(1.3)
        .with_editable(true);
    painter().layout(text, &style, None).caret(byte).x / SCALE
}

/// How many glyphs `s` draws: one per character but spaces.
fn inked(s: &str) -> usize {
    s.chars().filter(|c| !c.is_whitespace()).count()
}

/// `c` with its alpha scaled as the paint walk scales it for [`DISABLED_OPACITY`].
fn dimmed(c: Rgba) -> Rgba {
    let alpha = (f32::from(c.3) * DISABLED_OPACITY).round() as u8;
    Rgba(c.0, c.1, c.2, alpha)
}

/// The glyphs of a frame drawn now.
fn glyphs(app: &mut App) -> Vec<GlyphInstance> {
    app.repaint_all();
    let drawn = app.frame(0).expect("drawn");
    testing::instances(&drawn.scene).glyphs.clone()
}

/// How many of `glyphs` are in colour `c`.
fn in_colour(glyphs: &[GlyphInstance], c: Rgba) -> usize {
    let ink = to_linear_premul(c);
    glyphs.iter().filter(|g| g.color == ink).count()
}

#[test]
fn a_disabled_field_ignores_touch() {
    let mut f = Form::plain(false);
    f.app.take_requests();
    let before = f.state();
    let on_hello = f.on_text(10.0);

    f.tap(on_hello);
    assert_eq!(f.focused(), None, "a tap focuses nothing");
    f.double_tap(f.on_text(caret_x(TEXT, 8)));
    assert_eq!(f.state(), before, "a double tap selects nothing");
    f.hold(on_hello);
    f.drag_to(f.on_text(60.0));
    f.lift(f.on_text(60.0));
    assert_eq!(
        f.state(),
        before,
        "a long press and its drag select nothing"
    );
    assert_eq!(f.focused(), None);
    assert!(f.menu_buttons().is_empty(), "no menu");
    assert_eq!(starts(&f.app.take_requests()), 0, "no keyboard");
}

#[test]
fn a_disabled_field_is_skipped_by_the_keyboard() {
    let mut f = Form::secret(false);
    let u = tree(&mut f.app);
    let (before, after) = (
        labelled(&u, Role::Button, "Before").0,
        labelled(&u, Role::Button, "After").0,
    );
    assert!(f.key(Key::Tab));
    assert_eq!(tree(&mut f.app).focus, before);
    assert!(f.key(Key::Tab));
    assert_eq!(
        tree(&mut f.app).focus,
        after,
        "Tab skips the field and its eye"
    );
    let shift = Modifiers {
        shift: true,
        ..NONE
    };
    assert!(f.app.key_event(KeyEvent::new(Key::Tab, shift)));
    assert_eq!(tree(&mut f.app).focus, before, "and so does Shift+Tab");
    assert_ne!(f.focused(), Some(f.field));
}

#[test]
fn a_disabled_field_refuses_accessibility_actions() {
    let mut f = Form::plain(false);
    let before = f.state();
    let u = tree(&mut f.app);
    let (field, node) = input(&u);
    assert!(node.is_disabled());
    assert!(!act(&mut f.app, field, Action::Click));
    assert!(!act(&mut f.app, field, Action::Focus));
    let select = select_request(&u, 0, 5);
    assert!(!f.app.accessibility_action(select));
    assert_eq!(f.state(), before);
    assert_eq!(f.focused(), None);
}

#[test]
fn disabling_the_focused_field_hides_the_keyboard_and_drops_its_edits() {
    let mut f = Form::plain(true);
    f.tap(f.on_text(200.0));
    assert_eq!(f.focused(), Some(f.field));
    assert!(f.app.ime_edit(ImeEdit::Compose {
        text: "wor".to_owned(),
        cursor: 1,
    }));
    assert!(f.composing().is_some());
    f.app.take_requests();

    f.set(false);
    let requests = f.app.take_requests();
    assert!(
        requests.contains(&PlatformRequest::HideKeyboard),
        "{requests:?}"
    );
    assert_eq!(f.focused(), None, "it gives up the focus");
    assert_eq!(f.composing(), None, "its composition ends");
    let before = f.state();
    let commit = ImeEdit::Commit {
        text: "x".to_owned(),
        cursor: 1,
    };
    assert!(!f.app.ime_edit(commit));
    assert!(!f.app.ime_edit(ImeEdit::DeleteSurrounding {
        before: 1,
        after: 0
    }));
    for m in [MenuAction::SelectAll, MenuAction::Cut, MenuAction::Paste] {
        assert!(!f.app.ime_edit(ImeEdit::Menu(m)));
    }
    f.key(Key::Char('x'));
    f.key(Key::Backspace);
    assert!(!f.app.ime_edit(ImeEdit::Action(EnterAction::Done)));
    assert!(!f.key(Key::Enter), "Enter goes to the system");
    f.frames(1);
    assert_eq!(f.state(), before, "no edit from the keyboard or the IME");
    assert_eq!(f.actions.get(), 0, "no Enter action");
    assert!(
        f.app.take_requests().is_empty(),
        "nothing asked of the host"
    );
}

#[test]
fn a_disabled_field_refuses_the_keyboards_region_selection_and_code_point_edits() {
    let mut f = Form::plain(true);
    f.tap(f.on_text(200.0));
    assert_eq!(f.focused(), Some(f.field));
    f.set(false);
    f.app.take_requests();
    let before = f.state();
    for edit in [
        ImeEdit::ComposeRegion { start: 0, end: 2 },
        ImeEdit::SetSelection { start: 0, end: 1 },
        ImeEdit::FinishComposing,
        ImeEdit::DeleteSurroundingCodePoints {
            before: 1,
            after: 1,
        },
    ] {
        assert!(!f.app.ime_edit(edit.clone()), "{edit:?} is refused");
    }
    f.frames(1);
    assert_eq!(f.state(), before, "nothing changed");
    assert_eq!(f.composing(), None, "no region set");
    assert!(
        f.app.take_requests().is_empty(),
        "nothing asked of the host"
    );
}

#[test]
fn the_apps_own_edit_and_selection_stay_when_a_disabled_field_is_set_disabled_again() {
    let mut f = Form::plain(false);
    let b = f.buffer;
    f.app.update(move || b.update(|b| b.insert("!")));
    f.frames(1);
    assert!(f.text().ends_with('!'), "the app's edit applies");
    let u = tree(&mut f.app);
    let value = input(&u).1.value().map(str::to_owned);
    assert_eq!(value, Some(f.text()), "and shows");
    assert_eq!(f.builds.get(), 1, "no rebuild");
    // The app selects while the field is disabled, then writes the same enabled value again:
    // only the change from enabled to disabled collapses a selection, so the app's stays.
    f.app.update(move || b.update(EditBuffer::select_all));
    f.set(false);
    assert_eq!(
        f.selection(),
        0..f.text().len(),
        "the app's selection stays"
    );
}

#[test]
fn a_disabled_field_refuses_paste() {
    let mut f = Form::plain(true);
    f.tap(f.on_text(200.0));
    // A paste asked for while enabled, answered once disabled.
    assert!(f.app.ime_edit(ImeEdit::Menu(MenuAction::Paste)));
    assert!(f.app.take_requests().contains(&PlatformRequest::Paste));
    f.set(false);
    let before = f.state();
    assert!(!f.app.paste("pasted"));
    assert_eq!(f.state(), before);
}

#[test]
fn a_cut_confirmed_after_disabling_deletes_nothing() {
    let mut f = Form::plain(true);
    f.tap(f.on_text(200.0));
    assert!(f.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll)));
    f.app.take_requests();
    assert!(f.app.ime_edit(ImeEdit::Menu(MenuAction::Cut)));
    let serial = copy_serial(&f.app.take_requests());
    f.set(false);
    f.app.confirm_copy(serial);
    assert_eq!(f.text(), TEXT, "the cut text stays");
}

#[test]
fn the_menu_and_the_handles_run_nothing_once_disabled() {
    let mut f = Form::plain(true);
    // A long press on "hello" selects it and shows the menu.
    let on_hello = f.on_text(10.0);
    f.hold(on_hello);
    f.lift(on_hello);
    assert_eq!(f.selection(), 0..5);
    assert!(f.menu_buttons().contains(&"Cut".to_owned()));
    let cut = f.button_middle("Cut");

    f.set(false);
    assert!(f.menu_buttons().is_empty(), "the menu goes");
    f.app.take_requests();
    let before = f.state();
    f.tap(cut);
    assert_eq!(f.state(), before, "a tap where Cut was cuts nothing");
    assert!(f.app.take_requests().is_empty(), "nothing copied");
    // Where the end handle hung: a tap there reaches the disabled box, which takes nothing.
    let field = f.app.layout_of(f.field).expect("alive");
    f.tap((
        f.on_text(caret_x(TEXT, 5)).0 + 11.0,
        field.y + LINE_BOTTOM + 11.0,
    ));
    assert_eq!(f.state(), before, "nor does a tap where a handle was");
    assert_eq!(f.focused(), None);
    assert!(f.menu_buttons().is_empty());
}

#[test]
fn a_handle_drag_under_way_when_disabled_changes_nothing() {
    let mut f = Form::plain(true);
    let on_hello = f.on_text(10.0);
    f.hold(on_hello);
    f.lift(on_hello);
    assert_eq!(f.selection(), 0..5);
    // The end handle hangs from the bottom of the line at the end of "hello": grab its
    // teardrop and drag it right.
    let field = f.app.layout_of(f.field).expect("alive");
    let tip = (f.on_text(caret_x(TEXT, 5)).0, field.y + LINE_BOTTOM);
    let grab = (tip.0 + 11.0, tip.1 + 11.0);
    f.now += 400;
    f.pointer(PointerPhase::Down, grab);
    f.drag_to((grab.0 + 20.0, grab.1));
    f.drag_to((grab.0 + 40.0, grab.1));
    assert_ne!(f.selection(), 0..5, "the handle drags while enabled");

    f.set(false);
    let disabled = f.selection();
    f.drag_to((grab.0 + 120.0, grab.1));
    f.drag_to((grab.0 + 160.0, grab.1));
    assert_eq!(f.selection(), disabled, "nothing once disabled");
    f.lift((grab.0 + 160.0, grab.1));
    assert_eq!(f.selection(), disabled);

    // Nothing is left dragging: a long press shows the menu again once enabled.
    f.set(true);
    f.hold(on_hello);
    f.lift(on_hello);
    assert!(!f.menu_buttons().is_empty(), "the menu shows again");
}

#[test]
fn a_long_press_drag_under_way_when_disabled_ends_cleanly() {
    let mut f = Form::plain(true);
    let on_hello = f.on_text(10.0);
    f.hold(on_hello);
    f.drag_to(f.on_text(12.0));
    assert_eq!(f.selection(), 0..5);
    f.set(false);
    let disabled = f.selection();
    f.drag_to(f.on_text(70.0));
    assert_eq!(
        f.selection(),
        disabled,
        "the drag extends nothing once disabled"
    );
    f.lift(f.on_text(70.0));

    f.set(true);
    f.hold(on_hello);
    f.lift(on_hello);
    assert!(
        !f.menu_buttons().is_empty(),
        "nothing stuck: the menu shows"
    );
}

#[test]
fn writing_the_focus_to_a_disabled_field_is_undone() {
    let mut f = Form::plain(false);
    f.app.take_requests();
    let field = f.field;
    let focus = f.env.focus;
    f.app.update(move || focus.set(Some(field)));
    let requests = f.app.take_requests();
    assert_eq!(f.focused(), None, "undone in the same flush");
    assert_eq!(starts(&requests), 0, "no keyboard: {requests:?}");
    f.frames(1);
    assert_eq!(starts(&f.app.take_requests()), 0);
}

#[test]
fn disabled_secret_field_stays_masked_with_eye_disabled() {
    let mut f = Form::secret(true);
    let at = eye_middle(&mut f.app);
    f.tap(at);
    let eye = f.focused().expect("the eye takes the focus");
    let u = tree(&mut f.app);
    assert_eq!(input(&u).1.value(), Some(SECRET), "revealed");

    f.set(false);
    assert_eq!(f.focused(), None, "the eye gives up the focus");
    let u = tree(&mut f.app);
    assert_eq!(only(&u, Role::PasswordInput).1.value(), Some("•••••••"));
    let (eye_node, node) = labelled(&u, Role::Button, "Show password");
    assert!(node.is_disabled());
    assert_eq!(node.toggled(), Some(Toggled::False), "masked again");

    let at = eye_middle(&mut f.app);
    f.tap(at);
    assert!(!act(&mut f.app, eye_node, Action::Click));
    f.write_focus(Some(eye));
    assert_eq!(f.focused(), None, "a focus written to the eye is undone");
    let u = tree(&mut f.app);
    assert_eq!(
        only(&u, Role::PasswordInput).1.value(),
        Some("•••••••"),
        "the eye reveals nothing"
    );
}

#[test]
fn the_handle_of_a_disabled_field_does_nothing() {
    let mut f = Form::plain(false);
    f.app.take_requests();
    let handle = f.handle;
    f.app.update(move || handle.focus());
    f.frames(1);
    assert_eq!(f.focused(), None);
    assert_eq!(starts(&f.app.take_requests()), 0);

    f.set(true);
    f.app.update(move || handle.focus());
    f.frames(1);
    assert_eq!(f.focused(), Some(f.field), "enabled, it works");
    assert_eq!(starts(&f.app.take_requests()), 1);
}

/// Every path works again once `f` is enabled: touch, the keyboard, the IME, paste and the
/// accessibility actions, with no rebuild.
fn assert_works_again(f: &mut Form) {
    let u = tree(&mut f.app);
    let (field, node) = input(&u);
    assert!(!node.is_disabled());
    assert!(f.app.accessibility_action(select_request(&u, 0, 5)));
    assert_eq!(f.selection(), 0..5, "an accessibility selection");
    assert!(act(&mut f.app, field, Action::Focus));
    assert_eq!(f.focused(), Some(f.field), "an accessibility focus");
    f.write_focus(None);
    assert!(act(&mut f.app, field, Action::Click));
    assert_eq!(f.focused(), Some(f.field), "an accessibility click");
    f.write_focus(None);

    f.hold(f.on_text(10.0));
    f.lift(f.on_text(10.0));
    assert_eq!(f.selection(), 0..5, "a long press selects a word");
    assert!(!f.menu_buttons().is_empty(), "and shows the menu");
    f.write_focus(None);
    // Inside "world": the same point `a_disabled_field_ignores_touch` double-taps.
    f.double_tap(f.on_text(caret_x(TEXT, 8)));
    assert_eq!(f.selection(), 6..11, "a double tap selects a word");
    f.write_focus(None);

    f.app.take_requests();
    f.tap(f.on_text(200.0));
    assert_eq!(f.focused(), Some(f.field), "a tap");
    assert_eq!(starts(&f.app.take_requests()), 1, "the keyboard");
    f.app.ime_edit(ImeEdit::Commit {
        text: "!".to_owned(),
        cursor: 1,
    });
    assert!(f.app.paste("?"));
    assert_eq!(f.text(), format!("{TEXT}!?"), "the IME and paste");
    assert!(f.key(Key::Backspace));
    assert_eq!(f.text(), format!("{TEXT}!"), "a key");
    assert!(f.key(Key::Enter));
    assert_eq!(f.actions.get(), 1, "the Enter action");
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn enabling_again_needs_no_rebuild() {
    let mut f = Form::plain(false);
    f.set(true);
    assert_works_again(&mut f);

    let mut m = Form::new(Setup {
        memo: true,
        ..Setup::default()
    });
    assert!(
        input(&tree(&mut m.app)).1.is_disabled(),
        "the memo reads false"
    );
    m.set(true);
    assert_works_again(&mut m);

    let mut s = Form::secret(false);
    s.set(true);
    let at = eye_middle(&mut s.app);
    s.tap(at);
    assert_eq!(
        input(&tree(&mut s.app)).1.value(),
        Some(SECRET),
        "the eye reveals"
    );
    assert_eq!(s.builds.get(), 1, "no rebuild");
}

#[test]
fn a_disabled_field_is_dimmed_in_both_themes_and_follows_font_scale_and_bold() {
    let mut f = Form::new(Setup {
        secret: true,
        error: true,
        ..Setup::default()
    });
    let mut plain = Form::new(Setup {
        error: true,
        ..Setup::default()
    });
    for dark in [false, true] {
        f.app.set_system_dark(dark);
        plain.app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        let g = glyphs(&mut plain.app);
        assert_eq!(
            in_colour(&g, dimmed(c.on_surface)),
            inked(TEXT),
            "dark={dark}"
        );
        assert_eq!(in_colour(&g, c.on_surface), 0, "dark={dark}: the text dims");
        assert_eq!(
            in_colour(&g, dimmed(c.danger)),
            inked(MESSAGE),
            "the error too"
        );
        assert_eq!(in_colour(&g, c.danger), 0, "dark={dark}");
        let g = glyphs(&mut f.app);
        assert_eq!(
            in_colour(&g, dimmed(c.primary)),
            inked("Show"),
            "the eye dims"
        );
        assert_eq!(in_colour(&g, c.primary), 0, "dark={dark}");
    }

    let tallest = |app: &mut App| glyphs(app).iter().map(|g| g.bounds[3]).fold(0.0, f32::max);
    let small = tallest(&mut plain.app);
    plain.app.set_font_scale(2.0);
    plain.frames(3);
    assert!(
        tallest(&mut plain.app) > small * 1.5,
        "the text follows the scale"
    );
    let uvs = |app: &mut App| glyphs(app).iter().map(|g| g.uv).collect::<Vec<_>>();
    let regular = uvs(&mut plain.app);
    plain.app.set_font_weight_adjustment(300);
    assert_ne!(uvs(&mut plain.app), regular, "bold glyphs");
    let c = default_theme(true).colors;
    assert_eq!(
        in_colour(&glyphs(&mut plain.app), c.on_surface),
        0,
        "still dimmed"
    );
    assert_eq!(f.builds.get(), 1, "no rebuild");
    assert_eq!(plain.builds.get(), 1, "no rebuild");
}

#[test]
fn a_disabled_field_at_rest_allocates_nothing() {
    let mut f = Form::plain(false);
    assert_steady(&mut f.app);
    // A refused touch leaves nothing behind.
    f.tap(f.on_text(10.0));
    assert_steady(&mut f.app);
    f.set(true);
    f.set(false);
    assert_steady(&mut f.app);

    let mut secret = Form::secret(false);
    assert_steady(&mut secret.app);
    let mut derived = Form::new(Setup {
        memo: true,
        ..Setup::default()
    });
    assert_steady(&mut derived.app);
}
