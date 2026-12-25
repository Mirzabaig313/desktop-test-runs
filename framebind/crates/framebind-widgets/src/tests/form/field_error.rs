//! `TextField::error`: a message under the field in `Danger` caption type that pushes what is
//! below it down, is the field's error in the accessibility tree, is announced once per new
//! message, takes no touch, and changes with no rebuild and nothing allocated at rest.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, Invalid, Live, Role, TreeUpdate};
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, EditBuffer, ElementId, Env, LayoutFrame, PlatformRequest, Signal, View, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::GlyphInstance;

use super::{assert_steady, tap};
use crate::tests::accessibility::{act, all, labelled, only, shown, summary, tree};
use crate::tests::{Slot, painter, probe};
use crate::{SPACE, button, column, default_theme, secret_field, text_field};

const SCALE: f32 = 2.0;
const MESSAGE: &str = "Enter an email address";
const OTHER: &str = "Use the form name@example.com";
/// One caption line at font scale 1: 13 dp on an 18 dp line.
const CAPTION_LINE: f32 = 18.0;
/// What the secret test types.
const SECRET: &str = "hunter2";

/// Which field the form holds.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A text field that never calls `error`.
    NoSlot,
    /// A text field with an error slot.
    Plain,
    /// A secret field with an error slot.
    Secret,
}

/// Handles made inside the root's build, handed out to the test.
type Made = Rc<Cell<Option<(Signal<Option<&'static str>>, Signal<EditBuffer>, Env)>>>;

/// A column holding the field (placeholder "Email") and a "Below" button that counts its taps,
/// at a scale of 2, so layout numbers are dp.
struct Form {
    app: App,
    message: Signal<Option<&'static str>>,
    buffer: Signal<EditBuffer>,
    env: Env,
    builds: Rc<Cell<u32>>,
    taps: Rc<Cell<u32>>,
    field: ElementId,
    below: ElementId,
}

impl Form {
    fn new(kind: Kind, initial: EditBuffer, start: Option<&'static str>) -> Self {
        let (builds, taps) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let made: Made = Rc::default();
        let (field, below) = (Slot::default(), Slot::default());
        let (b, t, m, fs, bs) = (
            builds.clone(),
            taps.clone(),
            made.clone(),
            field.clone(),
            below.clone(),
        );
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                b.set(b.get() + 1);
                let (message, buffer) = (signal(start), signal(initial));
                m.set(Some((message, buffer, cx.env())));
                let error = move || message.get().map(str::to_owned);
                let field = match kind {
                    Kind::NoSlot => text_field(buffer),
                    Kind::Plain => text_field(buffer).error(error),
                    Kind::Secret => secret_field(buffer).error(error),
                };
                let below = button(|| "Below".to_owned()).on_tap(move || t.set(t.get() + 1));
                column((probe(field.placeholder("Email"), &fs), probe(below, &bs))).build(cx)
            }
        });
        app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
        let first = app.frame(0).expect("first frame");
        assert!(!first.effects_capped, "the first layout settles");
        let (message, buffer, env) = made.get().expect("built");
        Form {
            app,
            message,
            buffer,
            env,
            builds,
            taps,
            field: field.get().expect("built"),
            below: below.get().expect("built"),
        }
    }

    fn plain(start: Option<&'static str>) -> Self {
        Self::new(Kind::Plain, EditBuffer::new(""), start)
    }

    /// Sets the message (no frame drawn).
    fn set(&mut self, m: Option<&'static str>) {
        let message = self.message;
        self.app.update(move || message.set(m));
    }

    /// Sets the message and draws the frame it lays out in, which must settle.
    fn show(&mut self, m: Option<&'static str>) {
        self.set(m);
        let drawn = self.app.frame(0).expect("the change draws");
        assert!(!drawn.effects_capped, "the layout settles in the frame");
    }

    fn frame_of(&self, e: ElementId) -> LayoutFrame {
        self.app.layout_of(e).expect("alive")
    }

    /// The space between the field's box and the button below it, in dp.
    fn gap(&self) -> f32 {
        let (field, below) = (self.frame_of(self.field), self.frame_of(self.below));
        below.y - (field.y + field.h)
    }

    fn focused(&mut self) -> Option<ElementId> {
        let focus = self.env.focus;
        self.app.update(move || focus.get_untracked())
    }
}

/// The glyphs of a frame drawn now in the theme's `Danger`: the error line's.
fn line_glyphs(app: &mut App, dark: bool) -> Vec<GlyphInstance> {
    app.repaint_all();
    let drawn = app.frame(0).expect("drawn");
    let ink = to_linear_premul(default_theme(dark).colors.danger);
    let glyphs = testing::instances(&drawn.scene).glyphs;
    glyphs.iter().filter(|g| g.color == ink).copied().collect()
}

/// The box around `glyphs`, in dp: left, top, right, bottom.
fn extent(glyphs: &[GlyphInstance]) -> [f32; 4] {
    assert!(!glyphs.is_empty(), "the line is drawn");
    let mut e = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for g in glyphs {
        let [x, y, w, h] = g.bounds.map(|v| v / SCALE);
        e = [e[0].min(x), e[1].min(y), e[2].max(x + w), e[3].max(y + h)];
    }
    e
}

/// Whether any node of `u` says `text` as its name, value or description.
fn saying(u: &TreeUpdate, text: &str) -> usize {
    u.nodes
        .iter()
        .filter(|(_, n)| [n.label(), n.value(), n.description()].contains(&Some(text)))
        .count()
}

/// The announcements in `u`: each live node's text and politeness.
fn announced(u: &TreeUpdate) -> Vec<(&str, Live)> {
    u.nodes
        .iter()
        .filter_map(|(_, n)| Some((n.value()?, n.live()?)))
        .collect()
}

/// The field's text input node (masked or not): its description and invalid state.
fn field_error(u: &TreeUpdate) -> (Option<&str>, Option<Invalid>) {
    let inputs: Vec<_> = [Role::TextInput, Role::PasswordInput]
        .into_iter()
        .flat_map(|r| all(u, r))
        .collect();
    assert_eq!(inputs.len(), 1, "one field in {:?}", summary(u));
    (inputs[0].1.description(), inputs[0].1.invalid())
}

#[test]
fn an_error_shows_under_the_field_in_danger() {
    let mut without = Form::new(Kind::NoSlot, EditBuffer::new(""), None);
    let mut with = Form::plain(Some(MESSAGE));
    let field = with.frame_of(with.field);
    assert_eq!(
        field,
        without.frame_of(without.field),
        "the box is unchanged"
    );
    assert_eq!(field.h, 44.0);
    assert_eq!(without.gap(), 0.0);
    assert!(
        (with.gap() - (CAPTION_LINE + SPACE.xs)).abs() < 0.01,
        "{}",
        with.gap()
    );
    assert!(line_glyphs(&mut without.app, false).is_empty());

    let [left, top, right, bottom] = extent(&line_glyphs(&mut with.app, false));
    let below = with.frame_of(with.below);
    assert!(
        (field.x..field.x + 2.0).contains(&left),
        "from the box's left edge: {left}"
    );
    assert!(
        right <= field.x + field.w,
        "within the box's width: {right}"
    );
    assert!(top >= field.y + field.h + SPACE.xs, "under the box: {top}");
    assert!(bottom <= below.y, "above what follows: {bottom}");
}

#[test]
fn a_long_error_wraps_to_the_boxs_width() {
    let long = "This message is far too long to fit on one line under the field, so it \
                wraps onto a second line and pushes what follows further down";
    let mut f = Form::plain(Some(long));
    let field = f.frame_of(f.field);
    let [left, _, right, _] = extent(&line_glyphs(&mut f.app, false));
    assert!(
        left >= field.x && right <= field.x + field.w,
        "{left}..{right}"
    );
    let lines = (f.gap() - SPACE.xs) / CAPTION_LINE;
    assert!(lines >= 1.99, "it wraps and pushes on: {lines} lines");
}

#[test]
fn the_error_is_the_fields_error_in_the_tree_and_read_once() {
    let mut f = Form::plain(Some(MESSAGE));
    let u = tree(&mut f.app);
    assert_eq!(field_error(&u), (Some(MESSAGE), Some(Invalid::True)));
    let (_, input) = only(&u, Role::TextInput);
    assert_eq!(
        input.label(),
        Some("Email"),
        "still named by its placeholder"
    );
    assert_eq!(saying(&u, MESSAGE), 1, "only the field says it");
    assert!(all(&u, Role::Label).is_empty(), "{:?}", summary(&u));
    assert!(
        !shown(&u).iter().any(|(_, l)| l.as_deref() == Some(MESSAGE)),
        "no node of its own"
    );

    f.show(None);
    let u = tree(&mut f.app);
    assert_eq!(field_error(&u), (None, None));
    assert_eq!(saying(&u, MESSAGE), 0);
}

#[test]
fn the_error_is_announced_once_per_message() {
    let mut f = Form::plain(None);
    f.app.set_accessibility_active(true);
    f.set(Some(MESSAGE));
    assert_eq!(
        AppCounts::of(&f.app).pending_announcements,
        1,
        "when it appears"
    );
    let u = tree(&mut f.app);
    assert_eq!(announced(&u), [(MESSAGE, Live::Assertive)]);

    f.set(Some(MESSAGE));
    for _ in 0..5 {
        f.app.repaint_all();
        f.app.frame(0);
    }
    assert_eq!(
        AppCounts::of(&f.app).pending_announcements,
        0,
        "not again, nor per frame"
    );

    f.set(Some(OTHER));
    assert_eq!(
        AppCounts::of(&f.app).pending_announcements,
        1,
        "a new message"
    );
    let u = tree(&mut f.app);
    assert!(announced(&u).contains(&(OTHER, Live::Assertive)));

    f.set(None);
    assert_eq!(
        AppCounts::of(&f.app).pending_announcements,
        0,
        "clearing says nothing"
    );
    f.set(Some(OTHER));
    assert_eq!(
        AppCounts::of(&f.app).pending_announcements,
        1,
        "it returns: said again"
    );
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn clearing_the_error_removes_the_line_and_its_space() {
    let mut f = Form::plain(None);
    let field = f.frame_of(f.field);
    assert_eq!(f.gap(), 0.0);
    assert!(line_glyphs(&mut f.app, false).is_empty());

    f.show(Some(MESSAGE));
    assert!((f.gap() - (CAPTION_LINE + SPACE.xs)).abs() < 0.01);
    assert!(!line_glyphs(&mut f.app, false).is_empty());

    f.show(None);
    assert_eq!(f.gap(), 0.0, "its space goes with it");
    assert_eq!(f.frame_of(f.field), field);
    assert!(line_glyphs(&mut f.app, false).is_empty());
    assert_eq!(field_error(&tree(&mut f.app)), (None, None));
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn a_tap_on_or_below_the_line_reaches_the_widget_below() {
    let mut f = Form::plain(Some(MESSAGE));
    let [left, top, right, bottom] = extent(&line_glyphs(&mut f.app, false));
    let on_line = ((left + right) / 2.0, (top + bottom) / 2.0);
    tap(&mut f.app, on_line.0 * SCALE, on_line.1 * SCALE);
    f.app.frame(0);
    assert_ne!(f.focused(), Some(f.field), "the line is not the field");
    assert_eq!(f.taps.get(), 0);

    let below = f.frame_of(f.below);
    let middle = (below.x + below.w / 2.0, below.y + below.h / 2.0);
    tap(&mut f.app, middle.0 * SCALE, middle.1 * SCALE);
    assert_eq!(f.taps.get(), 1, "the button below");

    // With no message the button sits right under the box, where the line would be.
    f.show(None);
    let field = f.frame_of(f.field);
    let where_the_line_was = field.y + field.h + SPACE.xs + CAPTION_LINE / 2.0;
    tap(&mut f.app, on_line.0 * SCALE, where_the_line_was * SCALE);
    assert_eq!(f.taps.get(), 2, "the button gets it");
    f.app.frame(0);
    assert_ne!(f.focused(), Some(f.field));
}

#[test]
fn build_still_returns_the_box() {
    let mut f = Form::plain(Some(MESSAGE));
    assert_eq!(
        f.frame_of(f.field).h,
        44.0,
        "the box, not a column around it"
    );
    f.app.take_requests();
    let (focus, field) = (f.env.focus, f.field);
    f.app.update(move || focus.set(Some(field)));
    f.app.frame(0);
    let started = f
        .app
        .take_requests()
        .into_iter()
        .filter(|r| matches!(r, PlatformRequest::StartInput { .. }))
        .count();
    assert_eq!(started, 1, "focusing the returned id starts input");
    let u = tree(&mut f.app);
    assert_eq!(
        u.focus,
        only(&u, Role::TextInput).0,
        "the field has the focus"
    );
}

#[test]
fn the_error_follows_dark_mode_font_scale_and_bold_without_a_rebuild() {
    let mut f = Form::plain(Some(MESSAGE));
    let light = line_glyphs(&mut f.app, false);
    assert!(!light.is_empty());

    f.app.set_system_dark(true);
    let dark = line_glyphs(&mut f.app, true);
    assert_eq!(dark.len(), light.len(), "the same line in the dark danger");
    assert!(
        line_glyphs(&mut f.app, false).is_empty(),
        "none in the light one"
    );

    f.app.set_font_scale(2.0);
    for _ in 0..3 {
        f.app.repaint_all();
        let drawn = f.app.frame(0).expect("drawn");
        assert!(!drawn.effects_capped, "the new scale settles");
    }
    let gap = f.gap();
    assert!(
        (gap - (2.0 * CAPTION_LINE + SPACE.xs)).abs() < 0.01,
        "the line and its space follow the scale: {gap}"
    );
    let grown = extent(&line_glyphs(&mut f.app, true));
    let small = extent(&dark);
    assert!(
        grown[3] - grown[1] > 1.5 * (small[3] - small[1]),
        "bigger glyphs"
    );

    let uvs = |app: &mut App| {
        let glyphs = line_glyphs(app, true);
        glyphs.iter().map(|g| g.uv).collect::<Vec<_>>()
    };
    let regular = uvs(&mut f.app);
    f.app.set_font_weight_adjustment(300);
    assert_ne!(uvs(&mut f.app), regular, "bold glyphs");
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn a_field_with_an_error_at_rest_allocates_nothing() {
    let mut f = Form::plain(Some(MESSAGE));
    assert_steady(&mut f.app);
    f.show(None);
    assert_steady(&mut f.app);
    f.show(Some(OTHER));
    assert_steady(&mut f.app);
    // The same message set again does no work.
    f.set(Some(OTHER));
    assert_steady(&mut f.app);

    let mut slot_only = Form::plain(None);
    assert_steady(&mut slot_only.app);
    let mut secret = Form::new(Kind::Secret, EditBuffer::new_secret(), Some(MESSAGE));
    assert_steady(&mut secret.app);
}

#[test]
fn a_secret_field_error_never_holds_the_secret() {
    let mut f = Form::new(Kind::Secret, EditBuffer::new_secret(), None);
    let b = f.buffer;
    f.app.update(move || b.update(|b| b.insert(SECRET)));
    f.app.frame(0);
    f.app.set_accessibility_active(true);
    f.show(Some(MESSAGE));
    let held = |u: &TreeUpdate| {
        let words = u.nodes.iter().flat_map(|(_, n)| {
            [n.label(), n.value(), n.description(), n.placeholder()]
                .into_iter()
                .flatten()
        });
        words.filter(|w| w.contains("hunter")).count()
            + usize::from(format!("{u:?}").contains("hunter"))
    };

    let u = tree(&mut f.app);
    assert_eq!(field_error(&u), (Some(MESSAGE), Some(Invalid::True)));
    assert_eq!(only(&u, Role::PasswordInput).1.value(), Some("•••••••"));
    assert_eq!(
        announced(&u),
        [(MESSAGE, Live::Assertive)],
        "the message only"
    );
    assert_eq!(held(&u), 0);

    // The line draws the message, whatever the field holds.
    let mut empty = Form::new(Kind::Secret, EditBuffer::new_secret(), Some(MESSAGE));
    // Where each glyph is drawn (its place in the atlas depends on what was drawn before).
    let line = |g: Vec<GlyphInstance>| g.iter().map(|g| g.bounds).collect::<Vec<_>>();
    assert_eq!(
        line(line_glyphs(&mut f.app, false)),
        line(line_glyphs(&mut empty.app, false))
    );

    // Revealed, the field's value is its text, as without an error; the error and the
    // announcements still hold the message only.
    let u = tree(&mut f.app);
    let eye = labelled(&u, Role::Button, "Show password").0;
    assert!(act(&mut f.app, eye, Action::Click));
    f.app.frame(0);
    let u = tree(&mut f.app);
    assert_eq!(field_error(&u), (Some(MESSAGE), Some(Invalid::True)));
    for (text, _) in announced(&u) {
        assert_eq!(text, MESSAGE);
    }
    for (_, n) in &u.nodes {
        let described = n.description().is_some_and(|d| d.contains("hunter"));
        assert!(!described, "no description holds it");
        if n.live().is_some() {
            assert_eq!(
                n.value(),
                Some(MESSAGE),
                "announcements say the message only"
            );
        }
        if n.value() == Some(SECRET) {
            let role = n.role();
            assert!(
                matches!(role, Role::TextInput | Role::TextRun),
                "only the shown field and its text run: {role:?}"
            );
        }
    }
}

/// An app at scale 2 whose field (with `MESSAGE` set from its build) is built only once the
/// returned switch is set: a screen that opens with an error already showing.
fn field_built_later() -> (App, Signal<bool>) {
    let made: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let on = signal(false);
        m.set(Some(on));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                if !on.get() {
                    return Vec::new();
                }
                let buffer = signal(EditBuffer::new(""));
                let field = text_field(buffer).error(|| Some(MESSAGE.to_owned()));
                vec![column((field.placeholder("Email"),)).build(cx)]
            });
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    (app, made.get().expect("built"))
}

#[test]
fn build_time_error_is_announced_once_with_accessibility() {
    let (mut app, on) = field_built_later();
    app.set_accessibility_active(true);
    app.update(move || on.set(true));
    app.frame(0).expect("the field draws");
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        1,
        "said when it appears"
    );
    let u = tree(&mut app);
    assert_eq!(field_error(&u), (Some(MESSAGE), Some(Invalid::True)));
    assert_eq!(announced(&u), [(MESSAGE, Live::Assertive)]);
    for _ in 0..3 {
        app.repaint_all();
        app.frame(0);
    }
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        0,
        "not again, nor per frame"
    );
}

/// An app at scale 2 over `root`, drawn once; its field and the element after it.
fn form_in<V: View + 'static>(root: impl FnOnce(Slot, Slot) -> V + 'static) -> (App, Slot, Slot) {
    let (field, after) = (Slot::default(), Slot::default());
    let (f, a) = (field.clone(), after.clone());
    let mut app = App::new(painter(), move || root(f, a));
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    let first = app.frame(0).expect("first frame");
    assert!(!first.effects_capped, "the first layout settles");
    (app, field, after)
}

/// A field with `MESSAGE` under it, placeholder "Email".
fn email_with_error() -> crate::TextField {
    text_field(signal(EditBuffer::new("")))
        .placeholder("Email")
        .error(|| Some(MESSAGE.to_owned()))
}

#[test]
fn in_a_row_the_error_sits_under_the_box_and_pushes_the_next_row_down() {
    let (mut app, field, after) = form_in(|f, a| {
        column((
            crate::row((probe(email_with_error(), &f), button("Go"))),
            probe(button("Next"), &a),
        ))
    });
    let field = app.layout_of(field.get().expect("built")).expect("alive");
    let next = app.layout_of(after.get().expect("built")).expect("alive");
    let [left, top, right, bottom] = extent(&line_glyphs(&mut app, false));
    assert!(top >= field.y + field.h + SPACE.xs, "under the box: {top}");
    assert!(
        left >= field.x && right <= field.x + field.w,
        "{left}..{right}"
    );
    assert!(
        bottom <= next.y,
        "the next row starts below the line: {bottom} {}",
        next.y
    );
}

#[test]
fn in_a_fixed_height_parent_the_box_keeps_its_height_and_the_line_still_draws() {
    let (mut app, field, _) = form_in(|f, _| {
        move |cx: &mut BuildCx| {
            let parent = cx.element();
            let inner = column((probe(email_with_error(), &f),)).build(cx);
            cx.set_children(parent, &[inner]);
            cx.bind_layout(parent, || framebind_core::LayoutStyle {
                height: framebind_core::Dimension::Dp(56.0),
                ..framebind_core::LayoutStyle::default()
            });
            parent
        }
    });
    let field = app.layout_of(field.get().expect("built")).expect("alive");
    assert_eq!(field.h, 44.0, "the box is not squeezed");
    let [_, top, _, _] = extent(&line_glyphs(&mut app, false));
    assert!(top >= field.y + field.h + SPACE.xs, "under the box: {top}");
}

#[test]
fn at_font_scale_2_the_box_grows_and_the_error_stays_under_it() {
    let mut f = Form::plain(Some(MESSAGE));
    f.app.set_font_scale(2.0);
    for _ in 0..3 {
        f.app.repaint_all();
        let drawn = f.app.frame(0).expect("drawn");
        assert!(!drawn.effects_capped, "the new scale settles");
    }
    let field = f.frame_of(f.field);
    // One body line at font scale 2 (16 dp on a 24 dp line × 2 = 48 dp) and the box's padding no
    // longer fit in 48 dp.
    assert!(field.h > 48.0, "the box grows: {}", field.h);
    let [_, top, _, bottom] = extent(&line_glyphs(&mut f.app, false));
    assert!(
        top >= field.y + field.h + SPACE.xs,
        "under the grown box: {top}"
    );
    assert!(bottom <= f.frame_of(f.below).y, "above what follows");
    assert_eq!(f.builds.get(), 1, "no rebuild");
}
