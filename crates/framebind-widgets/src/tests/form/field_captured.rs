//! A secret field while the screen is captured (`Env::secrets_hidden`): a shown secret is masked in
//! the next frame and stays so after, and the eye reveals nothing. The same after the app's choice
//! to hide more during a capture.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, Role, Toggled, TreeUpdate};
use framebind_core::testing;
use framebind_core::testing::AppCounts;
use framebind_core::{App, BuildCx, CaptureHiding, EditBuffer, Env, View, signal};
use framebind_render::color::to_linear_premul;

use super::{app_at, eye_middle, tap};
use crate::tests::accessibility::{act, all, labelled, tree};
use crate::{TextField, default_theme, secret_field, text_field};

const SECRET: &str = "hunter2";
const BULLETS: &str = "•••••••";
const REASON: &str = "Not shown while recording";
const EYE: &str = "Show password";

fn app_with(f: impl FnOnce(TextField) -> TextField + 'static) -> App {
    app_at(400, 1.0, move || {
        let mut held = EditBuffer::new_secret();
        held.insert(SECRET);
        f(secret_field(signal(held)).placeholder("Password"))
    })
}

/// What the field reads as: its bullets, or the text it shows.
fn value(app: &mut App) -> String {
    let u = tree(app);
    [Role::PasswordInput, Role::TextInput]
        .into_iter()
        .flat_map(|role| all(&u, role))
        .find_map(|(_, n)| n.value().map(str::to_owned))
        .expect("the field's value")
}

fn tap_eye(app: &mut App) {
    let (x, y) = eye_middle(app);
    tap(app, x, y);
    app.frame(0);
}

/// The glyphs the next frame draws in the theme's error colour and in its muted one.
fn line_glyphs(app: &mut App) -> (usize, usize) {
    app.repaint_all();
    let frame = app.frame(0).expect("drawn");
    let glyphs = testing::instances(&frame.scene).glyphs;
    let colors = default_theme(false).colors;
    let of = |c| {
        let ink = to_linear_premul(c);
        glyphs.iter().filter(|g| g.color == ink).count()
    };
    (of(colors.danger), of(colors.on_surface_muted))
}

fn says(u: &TreeUpdate, text: &str) -> bool {
    u.nodes
        .iter()
        .any(|(_, n)| [n.label(), n.value(), n.description()].contains(&Some(text)))
}

#[test]
fn a_shown_secret_is_masked_when_a_capture_starts() {
    let mut app = app_with(|f| f);
    tap_eye(&mut app);
    assert_eq!(value(&mut app), SECRET, "the user revealed it");
    app.set_screen_captured(true);
    assert!(app.frame(0).is_some(), "the capture asks for a frame");
    assert_eq!(value(&mut app), BULLETS);
    app.set_screen_captured(false);
    app.frame(0);
    assert_eq!(value(&mut app), BULLETS, "it stays masked after");
    tap_eye(&mut app);
    assert_eq!(value(&mut app), SECRET, "until the user reveals it again");
}

#[test]
fn a_masked_field_stays_in_sight() {
    let mut app = app_with(|f| f);
    let drawn = |app: &mut App| {
        app.repaint_all();
        testing::instances(&app.frame(0).expect("drawn").scene)
    };
    let before = drawn(&mut app);
    app.set_screen_captured(true);
    let after = drawn(&mut app);
    assert_eq!(format!("{:?}", after.quads), format!("{:?}", before.quads));
    assert_eq!(after.glyphs.len(), before.glyphs.len());
}

/// Without a reason of the app's the eye is disabled, and no word is made up.
#[test]
fn the_eye_reveals_nothing_in_a_capture() {
    let mut app = app_with(|f| f);
    app.set_accessibility_active(true);
    app.set_screen_captured(true);
    app.frame(0);
    let u = tree(&mut app);
    let (eye, node) = labelled(&u, Role::Button, EYE);
    assert!(node.is_disabled());
    assert_eq!(node.toggled(), Some(Toggled::False));
    act(&mut app, eye, Action::Click);
    tap_eye(&mut app);
    assert_eq!(value(&mut app), BULLETS);
    assert_eq!(AppCounts::of(&app).pending_announcements, 0);
    assert_eq!(
        line_glyphs(&mut app),
        (0, "Show".len()),
        "only the eye, dimmed"
    );
    app.set_screen_captured(false);
    app.frame(0);
    let u = tree(&mut app);
    assert!(!labelled(&u, Role::Button, EYE).1.is_disabled());
}

/// The reason goes when the capture ends and is not there when the next one starts.
#[test]
fn the_eye_says_why_in_the_apps_words() {
    let mut app = app_with(|f| f.reveal_blocked_text(REASON));
    app.set_accessibility_active(true);
    app.set_screen_captured(true);
    app.frame(0);
    let u = tree(&mut app);
    let (eye, node) = labelled(&u, Role::Button, EYE);
    assert!(!node.is_disabled(), "it has something to say");
    let (_, only_eye) = line_glyphs(&mut app);
    assert_eq!(only_eye, "Show".len(), "nothing before it is asked");
    act(&mut app, eye, Action::Click);
    app.frame(0);
    assert!(says(&tree(&mut app), REASON), "announced");
    assert_eq!(value(&mut app), BULLETS);
    let (danger, muted) = line_glyphs(&mut app);
    let ink = REASON.chars().filter(|c| *c != ' ').count();
    assert_eq!((danger, muted), (0, only_eye + ink));
    tap_eye(&mut app);
    let again = AppCounts::of(&app).pending_announcements;
    assert_eq!(again, 1, "each press announces it");
    for captured in [false, true] {
        app.set_screen_captured(captured);
        app.frame(0);
        let dimmed = if captured { only_eye } else { 0 };
        assert_eq!(line_glyphs(&mut app), (0, dimmed), "captured: {captured}");
    }
}

/// The reason takes the place of the app's error while it shows. The error stays the field's to
/// accessibility services.
#[test]
fn the_reason_is_no_error_of_the_field() {
    const ERROR: &str = "Wrong";
    let mut app = app_with(|f| {
        let f = f.error(|| Some(ERROR.to_owned()));
        f.reveal_blocked_text(REASON)
    });
    let invalid = |app: &mut App| {
        let u = tree(app);
        let (_, field) = all(&u, Role::PasswordInput)[0];
        field.description().map(str::to_owned)
    };
    assert_eq!(line_glyphs(&mut app), (ERROR.len(), 0));
    app.set_screen_captured(true);
    app.frame(0);
    assert_eq!(line_glyphs(&mut app).0, ERROR.len());
    tap_eye(&mut app);
    assert_eq!(line_glyphs(&mut app).0, 0);
    assert_eq!(invalid(&mut app).as_deref(), Some(ERROR));
    app.set_screen_captured(false);
    app.frame(0);
    assert_eq!(line_glyphs(&mut app), (ERROR.len(), 0));
}

#[test]
fn a_plain_field_has_no_use_for_a_reason() {
    let mut app = app_at(400, 1.0, || {
        text_field(signal(EditBuffer::new(SECRET))).reveal_blocked_text(REASON)
    });
    app.set_screen_captured(true);
    app.frame(0);
    assert_eq!(value(&mut app), SECRET, "plain text shows in a capture");
    assert!(all(&tree(&mut app), Role::Button).is_empty());
}

/// The app chooses while a capture runs. No choice shows a masked secret by itself.
#[test]
fn a_choice_masks_a_shown_secret_and_reveals_none() {
    let kept: Rc<Cell<Option<Env>>> = Rc::default();
    let keep = Rc::clone(&kept);
    let mut app = app_at(400, 1.0, move || {
        move |cx: &mut BuildCx| {
            keep.set(Some(cx.env()));
            let mut held = EditBuffer::new_secret();
            held.insert(SECRET);
            secret_field(signal(held)).placeholder("Password").build(cx)
        }
    });
    let choice = kept.get().expect("the root was built").hide_in_capture;
    let choose = |app: &mut App, hiding| {
        app.update(|| choice.set(hiding));
        app.frame(0);
        value(app)
    };
    choose(&mut app, CaptureHiding::Nothing);
    app.set_screen_captured(true);
    tap_eye(&mut app);
    assert_eq!(value(&mut app), SECRET, "nothing is hidden");
    assert_eq!(choose(&mut app, CaptureHiding::Secrets), BULLETS);
    assert_eq!(choose(&mut app, CaptureHiding::Nothing), BULLETS);
    tap_eye(&mut app);
    assert_eq!(value(&mut app), BULLETS, "the eye waits for the end too");
    app.set_screen_captured(false);
    app.frame(0);
    assert_eq!(value(&mut app), BULLETS, "until the user reveals it");
    tap_eye(&mut app);
    assert_eq!(value(&mut app), SECRET);
}
