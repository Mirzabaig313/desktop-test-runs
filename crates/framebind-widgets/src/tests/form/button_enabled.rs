//! `Button::enabled`: a disabled button runs nothing by touch, keyboard or accessibility
//! action, leaves the focus order, is dimmed, and changes with no rebuild.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, NodeId, Role};
use framebind_core::{
    App, BuildCx, ElementId, Env, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Rgba,
    Signal, View, memo, signal,
};
use framebind_render::color::to_linear_premul;

use super::{app_at, assert_steady, bounds, middle, tap};
use crate::button::DISABLED_OPACITY;
use crate::tests::accessibility::{act, labelled, tree};
use crate::tests::{Slot, probe};
use crate::{ButtonVariant, button, column, default_theme};

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// Handles made inside the root's build, handed out to the test.
type Made<T> = Rc<Cell<Option<T>>>;

fn label(s: &'static str) -> impl Fn() -> String + 'static {
    move || s.to_owned()
}

fn key(app: &mut App, k: Key) -> bool {
    app.key_event(KeyEvent::new(k, NONE))
}

/// `c` with its alpha scaled as the paint walk scales it for an opacity of
/// [`DISABLED_OPACITY`].
fn dimmed(c: Rgba) -> Rgba {
    let alpha = (f32::from(c.3) * DISABLED_OPACITY).round() as u8;
    Rgba(c.0, c.1, c.2, alpha)
}

/// The fills of a frame drawn now (after a `repaint_all`, so it always draws).
fn fills(app: &mut App) -> Vec<[f32; 4]> {
    app.repaint_all();
    let f = app.frame(0).expect("drawn");
    testing::instances(&f.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

/// Three buttons in a column, "Before", "Send" and "After"; "Send" counts its taps and is
/// enabled while `on` is true. Everything is in dp at a scale of 2.
struct Form {
    app: App,
    on: Signal<bool>,
    env: Env,
    taps: Rc<Cell<u32>>,
    builds: Rc<Cell<u32>>,
    send: ElementId,
}

impl Form {
    fn new(start: bool) -> Self {
        let (taps, builds) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let made: Made<(Signal<bool>, Env)> = Rc::default();
        let send = Slot::default();
        let (t, b, m, s) = (taps.clone(), builds.clone(), made.clone(), send.clone());
        let app = app_at(400, 2.0, move || {
            move |cx: &mut BuildCx| {
                b.set(b.get() + 1);
                let on = signal(start);
                m.set(Some((on, cx.env())));
                let send = button(label("Send"))
                    .on_tap(move || t.set(t.get() + 1))
                    .enabled(on);
                column((
                    button(label("Before")).on_tap(|| {}),
                    probe(send, &s),
                    button(label("After")).on_tap(|| {}),
                ))
                .build(cx)
            }
        });
        let (on, env) = made.get().expect("built");
        let send = send.get().expect("built");
        Form {
            app,
            on,
            env,
            taps,
            builds,
            send,
        }
    }

    fn set(&mut self, enabled: bool) {
        let on = self.on;
        self.app.update(move || on.set(enabled));
        self.app.frame(0);
    }

    fn node(&mut self, name: &str) -> NodeId {
        labelled(&tree(&mut self.app), Role::Button, name).0
    }

    fn focus(&mut self) -> NodeId {
        tree(&mut self.app).focus
    }

    /// Puts the keyboard focus on "Send", as an app does through `Env::focus`.
    fn focus_send(&mut self) {
        let (focus, send) = (self.env.focus, self.send);
        self.app.update(move || focus.set(Some(send)));
        self.app.frame(0);
    }

    /// A touch on the middle of "Send", in pixels.
    fn send_middle(&mut self) -> (f32, f32) {
        let u = tree(&mut self.app);
        let (x, y) = middle(bounds(&u, labelled(&u, Role::Button, "Send").0));
        (x * 2.0, y * 2.0)
    }
}

#[test]
fn a_disabled_button_ignores_touch() {
    let mut f = Form::new(false);
    let (x, y) = f.send_middle();
    let c = default_theme(false).colors;
    let at_rest = [c.primary_fill, dimmed(c.primary_fill), c.primary_fill].map(to_linear_premul);
    assert_eq!(fills(&mut f.app), at_rest);

    f.app
        .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    assert_eq!(fills(&mut f.app), at_rest, "no pressed colour");
    f.app
        .pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
    tap(&mut f.app, x, y);
    assert_eq!(f.taps.get(), 0, "no tap");
}

#[test]
fn a_disabled_button_ignores_enter_and_space() {
    let mut f = Form::new(false);
    let after = f.node("After");
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(f.focus(), f.node("Before"));
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(f.focus(), after, "Tab skips the disabled button");

    f.focus_send();
    assert!(!key(&mut f.app, Key::Enter), "Enter goes to the system");
    assert!(!key(&mut f.app, Key::Char(' ')), "Space goes to the system");
    f.app.frame(0);
    assert_eq!(f.taps.get(), 0, "nothing ran");
}

#[test]
fn a_disabled_button_refuses_the_accessibility_click() {
    let mut f = Form::new(false);
    let u = tree(&mut f.app);
    let (send, node) = labelled(&u, Role::Button, "Send");
    assert!(node.is_disabled());
    assert!(!node.supports_action(Action::Click));
    assert!(!act(&mut f.app, send, Action::Click));
    assert_eq!(f.taps.get(), 0);
}

#[test]
fn disabling_the_focused_button_stops_it() {
    let mut f = Form::new(true);
    let (send, after) = (f.node("Send"), f.node("After"));
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(f.focus(), send);
    assert!(key(&mut f.app, Key::Enter));
    assert_eq!(f.taps.get(), 1);

    f.set(false);
    assert!(!key(&mut f.app, Key::Enter), "Enter goes to the system");
    assert!(!key(&mut f.app, Key::Char(' ')));
    assert_eq!(f.taps.get(), 1, "nothing ran");
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(f.focus(), after, "Tab moves on");
}

#[test]
fn enabling_again_needs_no_rebuild() {
    let mut f = Form::new(false);
    f.set(true);
    let c = default_theme(false).colors;
    assert_eq!(fills(&mut f.app), [c.primary_fill; 3].map(to_linear_premul));
    let u = tree(&mut f.app);
    let (send, node) = labelled(&u, Role::Button, "Send");
    assert!(!node.is_disabled());

    let (x, y) = f.send_middle();
    tap(&mut f.app, x, y);
    assert_eq!(f.taps.get(), 1, "touch");
    assert!(act(&mut f.app, send, Action::Click));
    assert_eq!(f.taps.get(), 2, "accessibility click");
    f.focus_send();
    assert!(key(&mut f.app, Key::Enter));
    assert!(key(&mut f.app, Key::Char(' ')));
    assert_eq!(f.taps.get(), 4, "Enter and Space");
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn a_button_follows_a_memo() {
    let taps = Rc::new(Cell::new(0));
    let made: Made<(Signal<bool>, Signal<bool>)> = Rc::default();
    let (t, m) = (taps.clone(), made.clone());
    let mut app = app_at(400, 2.0, move || {
        let (email, password) = (signal(true), signal(false));
        m.set(Some((email, password)));
        let ready = memo(move || email.get() && password.get());
        column((button(label("Sign in"))
            .on_tap(move || t.set(t.get() + 1))
            .enabled(ready),))
    });
    let (email, password) = made.get().expect("built");
    let disabled = |app: &mut App| {
        labelled(&tree(app), Role::Button, "Sign in")
            .1
            .is_disabled()
    };
    let sign_in = labelled(&tree(&mut app), Role::Button, "Sign in").0;
    assert!(disabled(&mut app), "one of two inputs");
    assert!(!act(&mut app, sign_in, Action::Click));

    app.update(move || password.set(true));
    app.frame(0);
    assert!(!disabled(&mut app), "both inputs");
    assert!(act(&mut app, sign_in, Action::Click));
    assert_eq!(taps.get(), 1);

    app.update(move || email.set(false));
    app.frame(0);
    assert!(disabled(&mut app));
    assert!(!act(&mut app, sign_in, Action::Click));
    assert_eq!(taps.get(), 1);
}

#[test]
fn a_disabled_button_is_dimmed_in_both_themes() {
    let mut f = Form::new(false);
    for dark in [false, true] {
        f.app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        let want = [c.primary_fill, dimmed(c.primary_fill), c.primary_fill].map(to_linear_premul);
        assert_eq!(fills(&mut f.app), want, "dark={dark}");
    }
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn disabled_button_keeps_height_and_follows_text_scale() {
    let mut f = Form::new(false);
    let height = |f: &Form| f.app.layout_of(f.send).expect("alive").h;
    let tallest_glyph = |app: &mut App| {
        app.repaint_all();
        let drawn = app.frame(0).expect("drawn");
        let glyphs = testing::instances(&drawn.scene).glyphs;
        glyphs.iter().map(|g| g.bounds[3]).fold(0.0_f32, f32::max)
    };
    assert_eq!(height(&f), 44.0, "44 dp, whatever the scale");
    let glyph = tallest_glyph(&mut f.app);

    // A one-line label at font scale 2 (14 dp × 1.3 × 2 ≈ 36 dp) still fits in the 44 dp
    // control height, so the button keeps its height while its label grows.
    f.app.set_font_scale(2.0);
    f.app.frame(0).expect("font scale relayout");
    let grown = tallest_glyph(&mut f.app);
    assert!(
        grown > glyph * 1.5,
        "the label follows the scale: {glyph} → {grown}"
    );
    assert_eq!(height(&f), 44.0, "never under the control height");

    let uvs = |app: &mut App| {
        app.repaint_all();
        let drawn = app.frame(0).expect("drawn");
        let glyphs = testing::instances(&drawn.scene).glyphs;
        glyphs.iter().map(|g| g.uv).collect::<Vec<_>>()
    };
    let regular = uvs(&mut f.app);
    f.app.set_font_weight_adjustment(300);
    assert_ne!(uvs(&mut f.app), regular, "bold glyphs");
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn a_button_at_rest_allocates_nothing_while_disabled() {
    let mut f = Form::new(false);
    assert_steady(&mut f.app);
    // A refused touch leaves nothing behind.
    let (x, y) = f.send_middle();
    tap(&mut f.app, x, y);
    assert_steady(&mut f.app);
}

#[test]
fn a_button_without_enabled_is_unchanged() {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app = app_at(400, 1.0, move || {
        column((
            button(label("Off")).variant(ButtonVariant::Tonal),
            button(label("Go")).on_tap(move || t.set(t.get() + 1)),
        ))
    });
    let c = default_theme(false).colors;
    assert_eq!(
        fills(&mut app),
        [c.surface, c.primary_fill].map(to_linear_premul),
        "neither is dimmed"
    );
    let u = tree(&mut app);
    assert!(labelled(&u, Role::Button, "Off").1.is_disabled());
    let (go, node) = labelled(&u, Role::Button, "Go");
    assert!(!node.is_disabled());
    assert!(act(&mut app, go, Action::Click));
    assert_eq!(taps.get(), 1);
}

/// The glyph tints of a frame drawn now: the labels' text, in order.
fn glyph_tints(app: &mut App) -> Vec<[f32; 4]> {
    app.repaint_all();
    let f = app.frame(0).expect("drawn");
    testing::instances(&f.scene)
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

#[test]
fn a_press_under_way_when_disabled_neither_taps_nor_stays_pressed() {
    let mut f = Form::new(true);
    let (x, y) = f.send_middle();
    let c = default_theme(false).colors;
    f.app
        .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    let pressed = [c.primary_fill, c.primary_pressed, c.primary_fill].map(to_linear_premul);
    assert_eq!(fills(&mut f.app), pressed, "pressed while enabled");

    f.set(false);
    f.app
        .pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
    f.app.frame(0);
    assert_eq!(f.taps.get(), 0, "the release does not tap");
    let at_rest = [c.primary_fill, dimmed(c.primary_fill), c.primary_fill].map(to_linear_premul);
    assert_eq!(fills(&mut f.app), at_rest, "no pressed colour left behind");
}

#[test]
fn a_disabled_button_dims_its_label_too() {
    let mut f = Form::new(true);
    let enabled = glyph_tints(&mut f.app);
    f.set(false);
    let disabled = glyph_tints(&mut f.app);
    assert_eq!(enabled.len(), disabled.len(), "the same glyphs");
    let on_primary = to_linear_premul(default_theme(false).colors.on_primary);
    let dim_on_primary = to_linear_premul(dimmed(default_theme(false).colors.on_primary));
    // "Send" is the middle label: its glyphs are dimmed, the others keep their tint.
    assert!(
        enabled.iter().all(|&t| t == on_primary),
        "all labels in OnPrimary"
    );
    let dimmed_count = disabled.iter().filter(|&&t| t == dim_on_primary).count();
    assert_eq!(dimmed_count, 4, "the four glyphs of \"Send\"");
    assert_eq!(
        disabled.iter().filter(|&&t| t == on_primary).count(),
        enabled.len() - 4,
        "\"Before\" and \"After\" unchanged"
    );
}
