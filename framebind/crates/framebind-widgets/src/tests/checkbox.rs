//! The checkbox: the tree and its three states, taps and keys and the three disabled paths, the
//! target, the box and its marks by state, and rule 11 at rest and on a change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, Role, Toggled};
use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, ElementId, Env, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Signal,
    View, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{premul, quads};
use crate::{
    CheckboxStyle, DEFAULT_LOOK, Look, LookInput, Theme, checkbox, column, default_theme, set_look,
};

const SCALE: f32 = 2.0;
/// Room around the control, so a tap over its outset lands on the column and not on the window's
/// edge.
const MARGIN: f32 = 20.0;
const NAME: &str = "Remember me";

/// Which form a fixture builds: the box and its label on one line, or the box alone.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Line,
    BoxOnly,
}

fn find() -> Finder {
    Finder::label(NAME).and_role(Role::CheckBox)
}

/// The checked, mixed and enabled flags and the environment of the fixture.
type Signals = (Signal<bool>, Signal<bool>, Signal<bool>, Env);

/// The app of one checkbox, its state, the values `on_change` was given and the count of its
/// builds.
struct Fixture {
    app: TestApp,
    on: Signal<bool>,
    mixed: Signal<bool>,
    enabled: Signal<bool>,
    changes: Rc<RefCell<Vec<bool>>>,
    builds: Rc<Cell<u32>>,
}

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 1600,
        scale: SCALE,
        ..TestAppConfig::default()
    }
}

fn fixture(kind: Kind) -> Fixture {
    fixture_in(kind, DEFAULT_LOOK, config())
}

fn fixture_in(kind: Kind, look: Look, config: TestAppConfig) -> Fixture {
    // Room for every change a test makes, so the log's growth is not counted with the toggle.
    let changes = Rc::new(RefCell::new(Vec::with_capacity(16)));
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, keep) = (changes.clone(), builds.clone(), slot.clone());
    let mut app = TestApp::from_config(config, move || {
        let (on, mixed, enabled) = (signal(false), signal(false), signal(true));
        move |cx: &mut BuildCx| -> ElementId {
            keep.set(Some((on, mixed, enabled, cx.env())));
            count.set(count.get() + 1);
            let log = log.clone();
            let change = move |value: bool| {
                log.borrow_mut().push(value);
                on.set(value);
                mixed.set(false);
            };
            let mut control = checkbox(NAME)
                .toggled(move || on.get())
                .mixed(move || mixed.get())
                .on_change(change)
                .enabled(enabled);
            if matches!(kind, Kind::BoxOnly) {
                control = control.box_only();
            }
            column((control,)).padding(MARGIN).build(cx)
        }
    });
    app.update(|| set_look(look));
    app.settle();
    let (on, mixed, enabled, _env) = slot.get().expect("built");
    Fixture {
        app,
        on,
        mixed,
        enabled,
        changes,
        builds,
    }
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

fn glyphs(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.uv)
        .collect()
}

fn style_at(density: Density) -> CheckboxStyle {
    theme_at(false, density).controls.checkbox
}

fn theme_at(dark: bool, density: Density) -> Theme {
    DEFAULT_LOOK.theme(LookInput::new(dark, density, false, false, false))
}

/// The box: the quad of the style's side.
fn box_quad(app: &TestApp, density: Density) -> QuadInstance {
    let side = style_at(density).box_size * SCALE;
    quads(app)
        .into_iter()
        .find(|q| q.bounds[2..] == [side, side])
        .expect("the box")
}

fn toggled(f: &mut Fixture) -> Option<Toggled> {
    let node = f.app.node(&find());
    let tree = f.app.tree().clone();
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == node.id)
        .expect("in tree");
    n.toggled()
}

fn set(f: &mut Fixture, on: bool, mixed: bool) {
    let (s, m) = (f.on, f.mixed);
    f.app.update(|| {
        s.set(on);
        m.set(mixed);
    });
    f.app.settle();
}

fn disable(f: &mut Fixture) {
    let enabled = f.enabled;
    f.app.update(|| enabled.set(false));
    f.app.settle();
}

fn set_density(f: &mut Fixture, density: Density) {
    f.app.app_mut().set_density(density);
    f.app.settle();
}

// ---- the tree, taps and keys ----

#[test]
fn checkbox_is_a_checkbox_with_its_state() {
    let mut f = fixture(Kind::Line);
    assert_eq!(toggled(&mut f), Some(Toggled::False));
    assert!(!f.app.node(&find()).disabled);
    f.app.tap(&find());
    f.app.settle();
    assert_eq!(toggled(&mut f), Some(Toggled::True), "follows the app");
    assert_eq!(f.app.nodes(&Finder::role(Role::CheckBox)).len(), 1);
}

#[test]
fn mixed_is_read_as_mixed() {
    for kind in [Kind::Line, Kind::BoxOnly] {
        let mut f = fixture(kind);
        set(&mut f, false, true);
        assert_eq!(toggled(&mut f), Some(Toggled::Mixed), "{kind:?}");
        set(&mut f, true, true);
        assert_eq!(toggled(&mut f), Some(Toggled::Mixed), "{kind:?} on too");
        set(&mut f, true, false);
        assert_eq!(toggled(&mut f), Some(Toggled::True), "{kind:?}");
    }
}

#[test]
fn a_tap_on_mixed_reports_checked() {
    for on in [false, true] {
        let mut f = fixture(Kind::Line);
        set(&mut f, on, true);
        f.app.tap(&find());
        assert_eq!(*f.changes.borrow(), [true], "under it: {on}");
        f.app.settle();
        assert_eq!(toggled(&mut f), Some(Toggled::True));
    }
}

#[test]
fn tap_enter_and_space_toggle_it() {
    for kind in [Kind::Line, Kind::BoxOnly] {
        let mut f = fixture(kind);
        f.app.tap(&find());
        assert_eq!(*f.changes.borrow(), [true], "{kind:?} tap");
        assert!(key(&mut f.app, Key::Tab), "{kind:?} takes the focus");
        assert!(key(&mut f.app, Key::Enter));
        assert_eq!(*f.changes.borrow(), [true, false], "{kind:?} Enter");
        assert!(key(&mut f.app, Key::Char(' ')));
        assert_eq!(*f.changes.borrow(), [true, false, true], "{kind:?} Space");
        f.app.accessibility_click(&find());
        assert_eq!(*f.changes.borrow(), [true, false, true, false], "{kind:?}");
        assert!(!key(&mut f.app, Key::Tab), "{kind:?}: one Tab stop");
    }
}

#[test]
fn a_disabled_checkbox_ignores_touch() {
    for kind in [Kind::Line, Kind::BoxOnly] {
        let mut f = fixture(kind);
        disable(&mut f);
        f.app.tap(&find());
        assert_eq!(*f.changes.borrow(), [false; 0], "{kind:?}");
        assert!(f.app.node(&find()).disabled, "{kind:?}");
    }
}

#[test]
fn a_disabled_checkbox_ignores_enter_and_space() {
    let mut f = fixture(Kind::Line);
    assert!(key(&mut f.app, Key::Tab), "focused while enabled");
    disable(&mut f);
    assert!(!key(&mut f.app, Key::Enter));
    assert!(!key(&mut f.app, Key::Char(' ')));
    assert!(!key(&mut f.app, Key::Tab), "nothing to focus");
    assert_eq!(*f.changes.borrow(), [false; 0]);
}

#[test]
fn a_disabled_checkbox_refuses_the_accessibility_click() {
    let mut f = fixture(Kind::Line);
    disable(&mut f);
    assert!(
        !f.app.accessibility_action(&find(), Action::Click),
        "refused"
    );
    assert_eq!(*f.changes.borrow(), [false; 0]);
}

#[test]
fn enabling_again_needs_no_rebuild() {
    let mut f = fixture(Kind::Line);
    disable(&mut f);
    let enabled = f.enabled;
    f.app.update(|| enabled.set(true));
    f.app.settle();
    f.app.tap(&find());
    assert_eq!(*f.changes.borrow(), [true]);
    assert!(!f.app.node(&find()).disabled);
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn a_checkbox_without_on_change_is_disabled() {
    let mut app = TestApp::from_config(config(), || column((checkbox("Alone"),)));
    assert!(app.node(&Finder::label("Alone")).disabled);
}

#[test]
fn the_label_is_read_once() {
    for kind in [Kind::Line, Kind::BoxOnly] {
        let mut f = fixture(kind);
        assert_eq!(f.app.nodes(&Finder::label(NAME)).len(), 1, "{kind:?}");
        assert_eq!(f.app.nodes(&Finder::role(Role::Label)).len(), 0, "{kind:?}");
        assert_eq!(f.app.nodes(&Finder::role(Role::Image)).len(), 0, "{kind:?}");
    }
}

// ---- the target ----

/// A tap at `(x, y)` dp; true when it toggles the checkbox. The state goes back to off after.
fn tap_hits(f: &mut Fixture, x: f64, y: f64) -> bool {
    let before = f.changes.borrow().len();
    f.app.tap_at(x as f32, y as f32);
    let hit = f.changes.borrow().len() > before;
    set(f, false, false);
    hit
}

#[test]
fn the_line_is_one_target_in_each_density() {
    for density in [Density::Touch, Density::Compact] {
        let target = theme_at(false, density).controls.min_target;
        let mut f = fixture(Kind::Line);
        set_density(&mut f, density);
        let b = f.app.node(&find()).bounds_dp;
        assert!(b.y1 - b.y0 >= f64::from(target), "{density:?}: {b:?}");
        let mid = (b.y0 + b.y1) / 2.0;
        assert!(tap_hits(&mut f, b.x0 + 2.0, mid), "{density:?}: the box");
        assert!(tap_hits(&mut f, b.x1 - 4.0, mid), "{density:?}: the label");
        let mut f = fixture(Kind::BoxOnly);
        set_density(&mut f, density);
        let b = f.app.node(&find()).bounds_dp;
        let side = style_at(density).box_size;
        assert_eq!((b.x1 - b.x0) as f32, side, "{density:?}: the drawn box");
        let reach = f64::from((target - side) / 2.0);
        let mid = (b.y0 + b.y1) / 2.0;
        assert!(tap_hits(&mut f, b.x1 + reach - 0.5, mid), "{density:?}");
        assert!(!tap_hits(&mut f, b.x1 + reach + 1.0, mid), "{density:?}");
    }
}

// ---- the box and its marks ----

#[test]
fn soft_draws_the_box_fill_and_check() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let mut f = fixture(Kind::Line);
            f.app.app_mut().set_system_dark(dark);
            set_density(&mut f, density);
            let (c, s) = (theme_at(dark, density).colors, style_at(density));
            let off = box_quad(&f.app, density);
            assert_eq!(off.fill, premul(c.surface), "{density:?} {dark}");
            assert_eq!(off.border, premul(c.field_border));
            assert_eq!(off.border_width, s.line_width * SCALE);
            assert_eq!(off.radii, [s.radius * SCALE; 4]);
            let empty = glyphs(&f.app).len();
            set(&mut f, true, false);
            let on = box_quad(&f.app, density);
            assert_eq!(on.fill, premul(c.control_accent), "{density:?} {dark}");
            assert_eq!(on.border_width, 0.0, "no border while checked");
            assert_eq!(glyphs(&f.app).len(), empty + 1, "the check");
        }
    }
}

#[test]
fn mixed_draws_the_minus() {
    let mut f = fixture(Kind::Line);
    let c = default_theme(false).colors;
    let label = glyphs(&f.app);
    set(&mut f, true, false);
    let check: Vec<_> = glyphs(&f.app)
        .into_iter()
        .filter(|g| !label.contains(g))
        .collect();
    set(&mut f, false, true);
    let minus: Vec<_> = glyphs(&f.app)
        .into_iter()
        .filter(|g| !label.contains(g))
        .collect();
    assert_eq!((check.len(), minus.len()), (1, 1), "one mark each");
    assert_ne!(check, minus, "the minus is not the check");
    assert_eq!(
        box_quad(&f.app, Density::Touch).fill,
        premul(c.control_accent)
    );
    set(&mut f, true, true);
    let both: Vec<_> = glyphs(&f.app)
        .into_iter()
        .filter(|g| !label.contains(g))
        .collect();
    assert_eq!(both, minus, "mixed wins over checked");
}

#[test]
fn a_pressed_box_takes_the_pressed_fills() {
    let mut f = fixture(Kind::Line);
    let c = default_theme(false).colors;
    let b = f.app.node(&find()).bounds_dp;
    let (x, y) = (
        (b.x0 as f32 + 4.0) * SCALE,
        ((b.y0 + b.y1) / 2.0) as f32 * SCALE,
    );
    let now = f.app.now_ns();
    f.app
        .app_mut()
        .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, now));
    f.app.settle();
    assert_eq!(
        box_quad(&f.app, Density::Touch).fill,
        premul(c.fill_pressed)
    );
    let now = f.app.now_ns();
    f.app
        .app_mut()
        .pointer(PointerEvent::touch(PointerPhase::Cancel, 0, x, y, now));
    set(&mut f, true, false);
    let now = f.app.now_ns();
    f.app
        .app_mut()
        .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, now));
    f.app.settle();
    assert_eq!(
        box_quad(&f.app, Density::Touch).fill,
        premul(c.primary_pressed)
    );
}

#[test]
fn a_box_without_on_change_shows_no_press() {
    let mut app = TestApp::from_config(config(), || column((checkbox("Alone"),)).padding(MARGIN));
    let rest = box_quad(&app, Density::Touch).fill;
    let b = app.node(&Finder::label("Alone")).bounds_dp;
    let (x, y) = (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    let now = app.now_ns();
    app.app_mut().pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        x * SCALE,
        y * SCALE,
        now,
    ));
    app.settle();
    assert_eq!(
        box_quad(&app, Density::Touch).fill,
        rest,
        "a box that does nothing"
    );
}

#[test]
fn a_disabled_checkbox_is_drawn_at_45_percent() {
    let mut f = fixture(Kind::Line);
    assert_eq!(box_quad(&f.app, Density::Touch).fill[3], 1.0);
    disable(&mut f);
    let alpha = box_quad(&f.app, Density::Touch).border[3];
    assert!((alpha - 0.45).abs() < 0.01, "{alpha}");
}

/// Moves the pointer, with no button down, to `(x, y)` dp.
fn hover(f: &mut Fixture, x: f64, y: f64) {
    f.app.hover(x as f32, y as f32);
}

#[test]
fn hovered_box_draws_the_hover_border() {
    let mut f = fixture(Kind::Line);
    let c = default_theme(false).colors;
    let b = f.app.node(&find()).bounds_dp;
    hover(&mut f, b.x1 - 4.0, (b.y0 + b.y1) / 2.0);
    f.app.settle();
    let hovered = box_quad(&f.app, Density::Touch);
    assert_eq!(hovered.border, premul(c.on_surface), "the border");
    assert_eq!(hovered.fill, premul(c.hover), "the fill");
    set(&mut f, true, false);
    let on = box_quad(&f.app, Density::Touch);
    assert_eq!(on.fill, premul(c.control_accent), "a checked box keeps it");
    set(&mut f, false, false);
    f.app.hover_end();
    f.app.settle();
    let rest = box_quad(&f.app, Density::Touch);
    assert_eq!(
        (rest.border, rest.fill),
        (premul(c.field_border), premul(c.surface))
    );
}

#[test]
fn a_disabled_box_draws_no_hover() {
    let mut f = fixture(Kind::Line);
    disable(&mut f);
    let rest = box_quad(&f.app, Density::Touch);
    let b = f.app.node(&find()).bounds_dp;
    hover(&mut f, b.x1 - 4.0, (b.y0 + b.y1) / 2.0);
    f.app.settle();
    let hovered = box_quad(&f.app, Density::Touch);
    assert_eq!((hovered.fill, hovered.border), (rest.fill, rest.border));
}

/// A look whose checkbox has no line: a 20 dp box with a 0 dp border.
fn lineless(_: LookInput, base: Theme) -> Theme {
    let style = CheckboxStyle::new(20.0, 6.0, 0.0, 2.0);
    base.with_controls(base.controls.with_checkbox(style))
}

#[test]
fn a_zero_line_draws_no_border() {
    let mut f = fixture_in(Kind::Line, DEFAULT_LOOK.with_adjust(lineless), config());
    // At rest the empty box is the page's colour with no line, so the scene drops it.
    assert!(
        quads(&f.app).iter().all(|q| q.border_width == 0.0),
        "no line"
    );
    let b = f.app.node(&find()).bounds_dp;
    hover(&mut f, b.x1 - 4.0, (b.y0 + b.y1) / 2.0);
    f.app.settle();
    let hovered = box_quad(&f.app, Density::Touch);
    assert_eq!(hovered.fill, premul(default_theme(false).colors.hover));
    assert_eq!(hovered.border_width, 0.0, "hovered: still no line");
}

#[test]
fn focused_box_draws_the_look_ring() {
    for kind in [Kind::Line, Kind::BoxOnly] {
        let mut f = fixture(kind);
        let (c, k) = (default_theme(false).colors, default_theme(false).controls);
        let ring = |f: &Fixture| -> Vec<QuadInstance> {
            quads(&f.app)
                .into_iter()
                .filter(|q| q.fill[3] == 0.0 && q.border == premul(c.focus))
                .collect()
        };
        assert!(ring(&f).is_empty(), "{kind:?}: no ring before key input");
        assert!(key(&mut f.app, Key::Tab));
        f.app.settle();
        let rings = ring(&f);
        assert_eq!(rings.len(), 1, "{kind:?}: a Tab shows it");
        assert_eq!(rings[0].border_width, k.focus_ring_width * SCALE);
        let boxed = box_quad(&f.app, Density::Touch).bounds;
        let r = rings[0].bounds;
        assert!(
            r[0] < boxed[0] && r[0] + r[2] > boxed[0] + boxed[2],
            "{kind:?}: around the box: {r:?} around {boxed:?}"
        );
        if matches!(kind, Kind::BoxOnly) {
            let grow = 2.0 * (k.focus_ring_offset + k.focus_ring_width) * SCALE;
            assert!(r[2] <= boxed[2] + grow + 0.01, "{r:?} hugs {boxed:?}");
        }
    }
}

#[test]
fn the_label_wraps_at_font_scale_two() {
    let narrow = || TestAppConfig {
        width_px: 400,
        ..config()
    };
    let mut f = fixture_in(Kind::Line, DEFAULT_LOOK, narrow());
    let mut short = TestApp::from_config(narrow(), || {
        column((checkbox("Short").on_change(|_| {}),)).padding(MARGIN)
    });
    f.app.app_mut().set_font_scale(2.0);
    short.app_mut().set_font_scale(2.0);
    f.app.settle();
    short.settle();
    let one = short.node(&Finder::label("Short")).bounds_dp;
    let b = f.app.node(&find()).bounds_dp;
    assert!(
        b.x1 <= 200.0 - f64::from(MARGIN),
        "inside the column: {b:?}"
    );
    assert!(
        b.y1 - b.y0 > 1.5 * (one.y1 - one.y0),
        "two lines: {b:?} against {one:?}"
    );
    assert_eq!(f.builds.get(), 1);
}

// ---- rule 11 ----

#[test]
fn checkbox_at_rest_wants_no_frame() {
    for kind in [Kind::Line, Kind::BoxOnly] {
        let mut f = fixture(kind);
        f.app.assert_steady();
        f.app.assert_at_rest();
        f.app.tap(&find());
        assert!(f.app.frame(), "{kind:?}: the change is drawn");
        assert!(!f.app.frame(), "{kind:?}: and nothing animates after it");
        f.app.assert_steady();
        f.app.assert_at_rest();
    }
}

/// The heap operations of a press and a release that toggle the box (the signal writes, and the
/// node's semantics with its label `String`; the bindings the writes rerun touch no heap), and
/// of the frame that draws the change, once a first toggle has drawn each mark: none, as the
/// mark canvas's repaint keeps its read list. Found by running the test once. 47 before the box
/// read its hover strength only while it is empty, then 46 and 1 before effect and memo reruns
/// kept their lists' room (2026-12-17; the frame's 1 was the mark canvas's read list, dropped
/// by the canvas's rerun and grown again by its paint).
const TOGGLE_EVENT_OPS: u64 = 8;
const TOGGLE_FRAME_OPS: u64 = 0;

#[test]
fn a_toggle_costs_its_pinned_count() {
    let mut f = fixture(Kind::Line);
    let b = f.app.node(&find()).bounds_dp;
    let (x, y) = (
        (b.x0 as f32 + 4.0) * SCALE,
        ((b.y0 + b.y1) / 2.0) as f32 * SCALE,
    );
    // One toggle there and back first: the first press grows the app's kept lists once.
    for _ in 0..2 {
        f.app.tap(&find());
        f.app.settle();
    }
    for want in [true, false] {
        let now = f.app.now_ns();
        let ((), ops) = heap::count(|| {
            let app = f.app.app_mut();
            app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, now));
            app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, now));
        });
        assert_eq!(f.changes.borrow().last(), Some(&want));
        assert_eq!(ops, TOGGLE_EVENT_OPS, "the press and the release");
        let (drawn, ops) = heap::count(|| f.app.frame());
        assert!(drawn);
        assert_eq!(ops, TOGGLE_FRAME_OPS, "the frame of the toggle");
        assert!(!f.app.frame(), "no motion after it");
    }
}

#[test]
fn pointer_move_on_a_checkbox_allocates_nothing() {
    let mut f = fixture(Kind::Line);
    let b = f.app.node(&find()).bounds_dp;
    let mid = (b.y0 + b.y1) / 2.0;
    hover(&mut f, b.x0 + 4.0, mid);
    f.app.settle();
    for step in 1..=4 {
        let ((), ops) = heap::count(|| {
            hover(&mut f, b.x0 + 4.0 + f64::from(step) * 6.0, mid);
            while f.app.frame() {}
        });
        assert_eq!(ops, 0, "move {step}");
    }
    f.app.assert_at_rest();
}

#[test]
fn dark_mode_repaints_without_rebuild() {
    let mut f = fixture(Kind::Line);
    let elements = f.app.counts().live_elements;
    let surface = |dark: bool| premul(default_theme(dark).colors.surface);
    assert_eq!(box_quad(&f.app, Density::Touch).fill, surface(false));
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    assert_eq!(box_quad(&f.app, Density::Touch).fill, surface(true));
    // The canvas's tracker takes one node at its first repaint after a change; every change
    // after it takes none.
    let nodes = f.app.counts().live_reactive_nodes;
    set_density(&mut f, Density::Compact);
    f.app.app_mut().set_system_dark(false);
    set_density(&mut f, Density::Touch);
    assert_eq!(box_quad(&f.app, Density::Touch).fill, surface(false));
    let after = f.app.counts();
    assert_eq!(after.live_reactive_nodes, nodes, "no node made");
    assert_eq!(after.live_elements, elements, "no element made");
    assert_eq!(f.builds.get(), 1, "built once");
}

#[test]
fn font_scale_and_bold_follow_without_rebuild() {
    // At `Compact`, where the smallest target does not hold a doubled line up.
    let mut f = fixture(Kind::Line);
    set_density(&mut f, Density::Compact);
    let height = |f: &mut Fixture| {
        let b = f.app.node(&find()).bounds_dp;
        b.y1 - b.y0
    };
    let plain = height(&mut f);
    let regular = glyphs(&f.app);
    f.app.app_mut().set_font_scale(2.0);
    f.app.settle();
    assert!(height(&mut f) > plain, "the line grows with its text");
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    assert_ne!(regular, glyphs(&f.app), "bold glyphs");
    assert_eq!(f.builds.get(), 1);
}
