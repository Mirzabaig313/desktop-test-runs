//! The switch and the switch row: the tree, taps and keys, targets, the look's tokens, the knob's
//! motion, and rule 11 at rest and on a change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Role, Toggled};
use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, ElementId, Env, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Rgba,
    Signal, View, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{premul, quads};
use crate::{
    ColorRole, DEFAULT_LOOK, Look, LookInput, SwitchStyle, Theme, ToggleShape, column,
    default_theme, set_look, switch, switch_row,
};

const SCALE: f32 = 2.0;
/// Room around the control, so a tap over its outset lands on the column and not on the window's
/// edge.
const MARGIN: f32 = 20.0;
const SWITCH_NAME: &str = "Wi-Fi";
const ROW_NAME: &str = "Reduce motion";
const SUBTITLE: &str = "Shorter, simpler transitions";

/// Which of the two widgets a fixture builds.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Switch,
    Row,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Switch => SWITCH_NAME,
            Kind::Row => ROW_NAME,
        }
    }

    fn find(self) -> Finder {
        Finder::label(self.name()).and_role(Role::Switch)
    }
}

/// The state, the enabled flag and the environment of the fixture.
type Signals = (Signal<bool>, Signal<bool>, Env);

/// The app of one switch or switch row, its state, the values `on_change` was given and the
/// count of its builds.
struct Fixture {
    app: TestApp,
    kind: Kind,
    on: Signal<bool>,
    enabled: Signal<bool>,
    env: Env,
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
    fixture_in(kind, DEFAULT_LOOK)
}

fn fixture_in(kind: Kind, look: Look) -> Fixture {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, keep) = (changes.clone(), builds.clone(), slot.clone());
    let mut app = TestApp::from_config(config(), move || {
        let (on, enabled) = (signal(false), signal(true));
        move |cx: &mut BuildCx| -> ElementId {
            keep.set(Some((on, enabled, cx.env())));
            count.set(count.get() + 1);
            let log = log.clone();
            let change = move |value: bool| {
                log.borrow_mut().push(value);
                on.set(value);
            };
            match kind {
                Kind::Switch => column((switch(SWITCH_NAME)
                    .toggled(move || on.get())
                    .on_change(change)
                    .enabled(enabled),))
                .padding(MARGIN)
                .build(cx),
                Kind::Row => column((switch_row(ROW_NAME)
                    .subtitle(SUBTITLE)
                    .toggled(move || on.get())
                    .on_change(change)
                    .enabled(enabled),))
                .padding(MARGIN)
                .build(cx),
            }
        }
    });
    app.update(|| set_look(look));
    app.settle();
    let (on, enabled, env) = slot.get().expect("built");
    Fixture {
        app,
        kind,
        on,
        enabled,
        env,
        changes,
        builds,
    }
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

/// The track's quad: the one in `fill`.
fn quad_of(app: &TestApp, fill: ColorRole, dark: bool) -> Option<QuadInstance> {
    let want = premul(default_theme(dark).colors.get(fill));
    quads(app).into_iter().find(|q| q.fill == want)
}

/// The knob's left edge in dp, from the quad in the knob's colour; `None` while none is drawn.
fn knob_x(app: &TestApp) -> Option<f32> {
    quad_of(app, ColorRole::SwitchKnob, false).map(|q| q.bounds[0] / SCALE)
}

/// Draws frames until none is wanted; the knob's left edge in dp after each, and the time the
/// motion took in ms.
fn play(app: &mut TestApp) -> (Vec<f32>, f32) {
    let mut xs = Vec::new();
    let start = app.now_ns();
    while app.frame() {
        xs.push(knob_x(app).expect("a knob"));
        assert!(xs.len() < 200, "the knob never settles");
    }
    (xs, (app.now_ns() - start) as f32 / 1e6)
}

fn toggled(f: &mut Fixture) -> Option<Toggled> {
    let node = f.app.node(&f.kind.find());
    let tree = f.app.tree().clone();
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == node.id)
        .expect("in tree");
    n.toggled()
}

// ---- the tree, taps and keys ----

#[test]
fn switch_is_a_switch_with_its_state() {
    let mut f = fixture(Kind::Switch);
    assert_eq!(toggled(&mut f), Some(Toggled::False));
    assert!(!f.app.node(&Kind::Switch.find()).disabled);
    f.app.tap(&Kind::Switch.find());
    f.app.settle();
    assert_eq!(toggled(&mut f), Some(Toggled::True), "follows the app");
    assert_eq!(
        f.app.nodes(&Finder::role(Role::Switch)).len(),
        1,
        "one node; the knob is not another"
    );
}

#[test]
fn row_is_one_node_named_by_its_title() {
    let mut f = fixture(Kind::Row);
    assert_eq!(toggled(&mut f), Some(Toggled::False));
    assert_eq!(f.app.nodes(&Finder::label(ROW_NAME)).len(), 1, "title");
    assert_eq!(
        f.app.nodes(&Finder::label(SUBTITLE)).len(),
        0,
        "the subtitle is not a node of its own"
    );
    assert_eq!(
        f.app.value_of(&Kind::Row.find()).as_deref(),
        Some(SUBTITLE),
        "it is read after the name"
    );
    assert_eq!(f.app.nodes(&Finder::role(Role::Switch)).len(), 1);
    assert_eq!(f.app.nodes(&Finder::role(Role::Label)).len(), 0);
}

#[test]
fn tap_enter_and_space_toggle_it() {
    for kind in [Kind::Switch, Kind::Row] {
        let mut f = fixture(kind);
        f.app.tap(&kind.find());
        assert_eq!(*f.changes.borrow(), [true], "{kind:?} tap");
        assert!(key(&mut f.app, Key::Tab), "{kind:?} takes the focus");
        assert!(key(&mut f.app, Key::Enter));
        assert_eq!(*f.changes.borrow(), [true, false], "{kind:?} Enter");
        assert!(key(&mut f.app, Key::Char(' ')));
        assert_eq!(*f.changes.borrow(), [true, false, true], "{kind:?} Space");
        f.app.accessibility_click(&kind.find());
        assert_eq!(f.changes.borrow().len(), 4, "{kind:?} a screen reader");
        assert!(!f.changes.borrow()[3]);
    }
}

#[test]
fn disabled_switch_ignores_taps_and_keys() {
    for kind in [Kind::Switch, Kind::Row] {
        let mut f = fixture(kind);
        let enabled = f.enabled;
        f.app.update(|| enabled.set(false));
        f.app.frame();
        f.app.tap(&kind.find());
        assert!(!key(&mut f.app, Key::Tab), "{kind:?}: nothing to focus");
        assert!(!key(&mut f.app, Key::Char(' ')));
        assert_eq!(*f.changes.borrow(), [false; 0], "{kind:?}");
        assert!(f.app.node(&kind.find()).disabled);
        f.app.update(|| enabled.set(true));
        f.app.frame();
        f.app.tap(&kind.find());
        assert_eq!(*f.changes.borrow(), [true], "{kind:?} enabled again");
    }
}

#[test]
fn a_disabled_switch_is_drawn_at_45_percent() {
    let mut f = fixture(Kind::Switch);
    let enabled = f.enabled;
    let rest = quad_of(&f.app, ColorRole::SwitchOff, false).expect("track");
    assert_eq!(rest.fill[3], 1.0);
    f.app.update(|| enabled.set(false));
    f.app.settle();
    let dimmed = quad_of(&f.app, ColorRole::SwitchOff, false);
    let alpha = quads(&f.app)
        .iter()
        .map(|q| q.fill[3])
        .fold(f32::MAX, f32::min);
    assert!(dimmed.is_none() && (alpha - 0.45).abs() < 0.01, "{alpha}");
}

#[test]
fn a_switch_without_on_change_is_disabled() {
    let mut app = TestApp::from_config(config(), || column((switch("Alone"),)));
    assert!(app.node(&Finder::label("Alone")).disabled);
}

#[test]
fn a_switch_without_on_change_shows_no_press() {
    let mut app = TestApp::from_config(config(), || column((switch("Alone"),)).padding(MARGIN));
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
    let widened = quads(&app)
        .iter()
        .any(|q| q.bounds[2] == 26.0 * SCALE && q.bounds[3] == 22.0 * SCALE);
    assert!(
        !widened,
        "the knob of a switch that does nothing stays 22 dp"
    );
}

// ---- targets ----

/// A tap `dx` dp right of and `dy` dp under the middle of the control's right-bottom corner, so
/// the column's margin takes the miss. True when it toggles the switch.
fn tap_beyond(f: &mut Fixture, dx: f32, dy: f32) -> bool {
    let b = f.app.node(&f.kind.find()).bounds_dp;
    let before = f.changes.borrow().len();
    f.app.tap_at(b.x1 as f32 + dx - 1.0, b.y1 as f32 + dy - 1.0);
    let hit = f.changes.borrow().len() > before;
    let on = f.on;
    f.app.update(|| on.set(false));
    f.app.frame();
    hit
}

#[test]
fn touch_switch_meets_the_touch_target() {
    // Soft at Touch: a 44 x 26 track in a 48 dp target, 2 dp beside and 11 dp over and under.
    let mut f = fixture(Kind::Switch);
    let b = f.app.node(&Kind::Switch.find()).bounds_dp;
    assert_eq!((b.x1 - b.x0, b.y1 - b.y0), (44.0, 26.0), "the drawn track");
    assert!(tap_beyond(&mut f, 1.5, 0.0), "2 dp to the side");
    assert!(!tap_beyond(&mut f, 3.0, 0.0), "past the target's side");
    assert!(tap_beyond(&mut f, 0.0, 10.5), "11 dp under");
    assert!(!tap_beyond(&mut f, 0.0, 12.0), "past the target's bottom");
}

#[test]
fn compact_switch_meets_the_compact_target() {
    // Soft at Compact: a 32 x 18 track in a 24 dp target: 3 dp over and under, none beside.
    let mut f = fixture(Kind::Switch);
    f.app.app_mut().set_density(Density::Compact);
    f.app.settle();
    let b = f.app.node(&Kind::Switch.find()).bounds_dp;
    assert_eq!((b.x1 - b.x0, b.y1 - b.y0), (32.0, 18.0), "the drawn track");
    assert!(tap_beyond(&mut f, 0.0, 2.5), "3 dp under");
    assert!(!tap_beyond(&mut f, 0.0, 4.0), "past the target");
    assert!(
        !tap_beyond(&mut f, 1.5, 0.0),
        "no reach beside a 32 dp track"
    );
}

// ---- the look's tokens ----

#[test]
fn soft_draws_the_track_the_knob_and_the_shadow() {
    for dark in [false, true] {
        let mut f = fixture(Kind::Switch);
        f.app.app_mut().set_system_dark(dark);
        f.app.settle();
        let (c, s) = (
            default_theme(dark).colors,
            default_theme(dark).controls.switch,
        );
        let off = quad_of(&f.app, ColorRole::SwitchOff, dark).expect("off track");
        assert_eq!(
            off.bounds[2..],
            [s.track_width * SCALE, s.track_height * SCALE]
        );
        assert_eq!(off.radii, [s.track_height / 2.0 * SCALE; 4], "full");
        let knob = quad_of(&f.app, ColorRole::SwitchKnob, dark).expect("knob");
        assert_eq!(
            knob.bounds[2..],
            [22.0 * SCALE, 22.0 * SCALE],
            "dark {dark}"
        );
        assert_eq!(knob.radii, [11.0 * SCALE; 4]);
        assert_eq!(
            knob.bounds[0] / SCALE - off.bounds[0] / SCALE,
            s.knob_inset,
            "off: the knob sits at the start"
        );
        let scene = testing::instances(f.app.scene());
        assert!(
            scene
                .shadows
                .iter()
                .any(|sh| sh.color == premul(s.knob_shadow.color)),
            "the knob's shadow, dark {dark}"
        );
        f.app.tap(&Kind::Switch.find());
        f.app.settle();
        let on = quad_of(&f.app, ColorRole::SwitchOn, dark).expect("on track");
        assert_eq!(on.fill, premul(c.switch_on));
        assert!(quad_of(&f.app, ColorRole::SwitchOff, dark).is_none());
    }
}

#[test]
fn the_accent_drives_the_on_track() {
    // The default look's `SwitchOn` follows the app's accent.
    let blue = crate::Accent::new(Rgba(0, 0, 255, 255), Rgba(0, 0, 255, 255));
    let mut f = fixture_in(Kind::Switch, DEFAULT_LOOK.with_accent(blue));
    f.app.tap(&Kind::Switch.find());
    f.app.settle();
    let fill = premul(Rgba(0, 0, 255, 255));
    assert!(quads(&f.app).iter().any(|q| q.fill == fill));
}

#[test]
fn focused_switch_draws_the_look_ring() {
    let mut f = fixture(Kind::Switch);
    let c = default_theme(false).colors;
    let ring = |f: &Fixture| -> Vec<QuadInstance> {
        quads(&f.app)
            .into_iter()
            .filter(|q| q.fill[3] == 0.0 && q.border == premul(c.focus))
            .collect()
    };
    assert!(ring(&f).is_empty(), "no ring before key input");
    assert!(key(&mut f.app, Key::Tab));
    f.app.settle();
    let rings = ring(&f);
    assert_eq!(rings.len(), 1, "a Tab shows it");
    let track = quad_of(&f.app, ColorRole::SwitchOff, false).expect("track");
    let width = default_theme(false).controls.focus_ring_width * SCALE;
    assert_eq!(rings[0].border_width, width);
    assert!(
        rings[0].bounds[2] > track.bounds[2],
        "outside the track: {:?} around {:?}",
        rings[0].bounds,
        track.bounds
    );
}

#[test]
fn pressed_knob_widens_toward_the_travel() {
    let mut f = fixture(Kind::Switch);
    let b = f.app.node(&Kind::Switch.find()).bounds_dp;
    let (x, y) = (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    let width = |f: &TestApp| {
        quad_of(f, ColorRole::SwitchKnob, false)
            .expect("knob")
            .bounds[2]
    };
    assert_eq!(width(&f.app), 22.0 * SCALE);
    let now = f.app.now_ns();
    f.app.app_mut().pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        x * SCALE,
        y * SCALE,
        now,
    ));
    f.app.settle();
    assert_eq!(width(&f.app), 26.0 * SCALE, "4 dp wider while pressed");
    let left = knob_x(&f.app).expect("knob");
    assert_eq!(left, b.x0 as f32 + 2.0, "off: the start edge stays");
    let now = f.app.now_ns();
    f.app.app_mut().pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        x * SCALE,
        y * SCALE,
        now,
    ));
    f.app.settle();
    assert_eq!(width(&f.app), 22.0 * SCALE, "back at the release");
    // On: the end edge stays and the knob grows toward the start.
    let (end, now) = (b.x1 as f32 - 2.0, f.app.now_ns());
    f.app.app_mut().pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        x * SCALE,
        y * SCALE,
        now,
    ));
    f.app.settle();
    let q = quad_of(&f.app, ColorRole::SwitchKnob, false).expect("knob");
    assert_eq!(
        (q.bounds[0] + q.bounds[2]) / SCALE,
        end,
        "on: the end edge stays"
    );
}

// ---- looks that differ from Soft's ----

/// A look with Glass's iPhone switch: a 61 x 28 track and a 38 dp pill knob that does not widen.
fn wide_pill(_: LookInput, base: Theme) -> Theme {
    let style = base.controls.switch;
    let pill = SwitchStyle::new(61.0, 28.0, 38.0, 2.0, 0.0, style.knob_shadow);
    base.with_controls(base.controls.with_switch(pill))
}

#[test]
fn the_style_sets_the_size_and_the_knob() {
    let mut f = fixture_in(Kind::Switch, DEFAULT_LOOK.with_adjust(wide_pill));
    let track = quad_of(&f.app, ColorRole::SwitchOff, false).expect("track");
    assert_eq!(track.bounds[2..], [61.0 * SCALE, 28.0 * SCALE]);
    let knob = quad_of(&f.app, ColorRole::SwitchKnob, false).expect("knob");
    assert_eq!(knob.bounds[2..], [38.0 * SCALE, 24.0 * SCALE], "a pill");
    f.app.tap(&Kind::Switch.find());
    let (xs, _) = play(&mut f.app);
    let end = *xs.last().expect("frames");
    let want = track.bounds[0] / SCALE + 61.0 - 2.0 - 38.0;
    assert!((end - want).abs() < 0.5, "{end} against {want}");
}

/// A look that draws a checkbox, as Glass does at `Compact`: a 16 x 16 box.
fn checkbox_look(_: LookInput, base: Theme) -> Theme {
    let style = SwitchStyle::new(16.0, 16.0, 16.0, 0.0, 0.0, base.controls.switch.knob_shadow);
    base.with_controls(
        base.controls
            .with_toggle_shape(ToggleShape::Checkbox)
            .with_switch(style),
    )
}

#[test]
fn a_checkbox_look_draws_a_box_and_a_check() {
    let mut f = fixture_in(Kind::Switch, DEFAULT_LOOK.with_adjust(checkbox_look));
    let c = default_theme(false).colors;
    let glyphs = |f: &Fixture| testing::instances(f.app.scene()).glyphs.len();
    let off = quads(&f.app)
        .into_iter()
        .find(|q| q.bounds[2..] == [16.0 * SCALE, 16.0 * SCALE])
        .expect("a 16 dp box");
    assert_eq!(
        off.border,
        premul(c.field_border),
        "an empty box with the field border"
    );
    assert!(
        !quads(&f.app)
            .iter()
            .any(|q| q.bounds[2..] == [22.0 * SCALE; 2]),
        "no knob of Soft's size"
    );
    let empty = glyphs(&f);
    f.app.tap(&Kind::Switch.find());
    f.app.settle();
    let on = quads(&f.app)
        .into_iter()
        .find(|q| q.bounds[2..] == [16.0 * SCALE, 16.0 * SCALE])
        .expect("the box");
    assert_eq!(on.fill, premul(c.control_accent), "the accent box");
    assert_eq!(glyphs(&f), empty + 1, "the check");
    f.app.assert_at_rest();
}

#[test]
fn a_checkbox_appears_at_once() {
    let mut f = fixture_in(Kind::Switch, DEFAULT_LOOK.with_adjust(checkbox_look));
    f.app.tap(&Kind::Switch.find());
    assert!(f.app.frame(), "the change is drawn");
    assert!(!f.app.frame(), "and nothing animates after it");
}

// ---- motion ----

#[test]
fn the_knob_springs_to_the_end_in_about_220_ms() {
    let mut f = fixture(Kind::Switch);
    let b = f.app.node(&Kind::Switch.find()).bounds_dp;
    let start = knob_x(&f.app).expect("a knob");
    f.app.tap(&Kind::Switch.find());
    let (xs, ms) = play(&mut f.app);
    let target = b.x1 as f32 - 2.0 - 22.0;
    assert!(xs.len() > 5, "it slides over frames: {xs:?}");
    assert!(xs[0] > start && xs[0] < target, "it starts moving: {xs:?}");
    assert!((150.0..=320.0).contains(&ms), "settles in {ms} ms");
    assert!((xs.last().expect("frames") - target).abs() < 0.5);
    f.app.assert_at_rest();
}

#[test]
fn reduce_motion_shortens_the_toggle() {
    let mut f = fixture(Kind::Switch);
    f.app.app_mut().set_reduce_motion(true);
    f.app.settle();
    let b = f.app.node(&Kind::Switch.find()).bounds_dp;
    f.app.tap(&Kind::Switch.find());
    let (xs, ms) = play(&mut f.app);
    let target = b.x1 as f32 - 2.0 - 22.0;
    assert!((100.0..=150.0).contains(&ms), "takes {ms} ms");
    assert!(
        xs.len() > 3 && xs[0] < target - 1.0,
        "it slides over frames: {xs:?}"
    );
    assert!(
        xs.iter().all(|x| *x <= target + 0.01),
        "no overshoot: {xs:?}"
    );
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "one way: {xs:?}");
    assert!((xs.last().expect("frames") - target).abs() < 0.5);
}

/// How long the knob takes to slide after one tap, in ms, and how far it moved in the first frame,
/// in dp, with the system's reduce motion and the app's override set as given.
fn slide_of(system: bool, app_override: Option<bool>) -> (f32, f32) {
    let mut f = fixture(Kind::Switch);
    f.app.app_mut().set_reduce_motion(system);
    let env = f.env;
    f.app
        .update(|| env.reduce_motion_override.set(app_override));
    f.app.settle();
    let start = knob_x(&f.app).expect("a knob");
    f.app.tap(&Kind::Switch.find());
    let (xs, ms) = play(&mut f.app);
    (ms, xs[0] - start)
}

#[test]
fn the_app_s_override_decides_the_motion() {
    let (spring, tween) = (slide_of(false, None), slide_of(true, None));
    assert!(spring.0 > tween.0 + 20.0, "{spring:?} against {tween:?}");
    assert!(tween.1 > spring.1 + 2.0, "the tween's first step is longer");
    assert_eq!(
        slide_of(true, Some(false)),
        spring,
        "the override keeps the spring"
    );
    assert_eq!(
        slide_of(false, Some(true)),
        tween,
        "the override shortens it"
    );
}

#[test]
fn the_row_toggles_by_a_tap_anywhere_on_it() {
    let mut f = fixture(Kind::Row);
    let b = f.app.node(&Kind::Row.find()).bounds_dp;
    f.app
        .tap_at(b.x0 as f32 + 30.0, ((b.y0 + b.y1) / 2.0) as f32);
    assert_eq!(*f.changes.borrow(), [true], "on the title");
    let knob = quad_of(&f.app, ColorRole::SwitchKnob, false).expect("knob");
    let (x, y) = (knob.bounds[0] / SCALE + 8.0, knob.bounds[1] / SCALE + 8.0);
    f.app.tap_at(x, y);
    assert_eq!(*f.changes.borrow(), [true, false], "on the switch");
}

#[test]
fn the_row_is_as_tall_as_the_list_row_tokens() {
    let mut f = fixture(Kind::Row);
    let height = |f: &mut Fixture| {
        let b = f.app.node(&Kind::Row.find()).bounds_dp;
        (b.y1 - b.y0) as f32
    };
    let list = default_theme(false).controls.list;
    assert_eq!(height(&mut f), list.two_line_height, "Touch, two lines");
    let mut plain = TestApp::from_config(config(), || {
        column((switch_row("Plain").toggled(|| false).on_change(|_| {}),))
    });
    let b = plain.node(&Finder::label("Plain")).bounds_dp;
    assert_eq!(
        (b.y1 - b.y0) as f32,
        list.one_line_height,
        "Touch, one line"
    );
    f.app.app_mut().set_density(Density::Compact);
    f.app.settle();
    assert_eq!(
        height(&mut f),
        theme_at(Density::Compact).controls.list.two_line_height
    );
}

fn theme_at(density: Density) -> Theme {
    DEFAULT_LOOK.theme(LookInput::new(false, density, false, false, false))
}

// ---- rule 11 ----

#[test]
fn switch_at_rest_wants_no_frame() {
    for kind in [Kind::Switch, Kind::Row] {
        let mut f = fixture(kind);
        f.app.settle();
        f.app.assert_steady();
        f.app.assert_at_rest();
    }
}

/// The knob's left and right edges and the track's, in dp, from the quads in `track`'s colour and
/// the knob's.
fn ends(app: &TestApp, track: ColorRole) -> ((f32, f32), (f32, f32)) {
    let edges = |q: QuadInstance| (q.bounds[0] / SCALE, (q.bounds[0] + q.bounds[2]) / SCALE);
    let track = quad_of(app, track, false).expect("the track");
    (
        edges(quad_of(app, ColorRole::SwitchKnob, false).expect("the knob")),
        edges(track),
    )
}

#[test]
fn toggle_spring_settles_then_wants_no_frame() {
    for kind in [Kind::Switch, Kind::Row] {
        let mut f = fixture(kind);
        let inset = default_theme(false).controls.switch.knob_inset;
        f.app.tap(&kind.find());
        let (xs, _) = play(&mut f.app);
        assert!(xs.len() > 5, "{kind:?}: {xs:?}");
        let (knob, track) = ends(&f.app, ColorRole::SwitchOn);
        assert!(
            (knob.1 - (track.1 - inset)).abs() < 0.01,
            "{kind:?} on: {knob:?} in {track:?}"
        );
        f.app.assert_steady();
        f.app.assert_at_rest();
        f.app.tap(&kind.find());
        let _ = play(&mut f.app);
        let (knob, track) = ends(&f.app, ColorRole::SwitchOff);
        assert!(
            (knob.0 - (track.0 + inset)).abs() < 0.01,
            "{kind:?} off: {knob:?} in {track:?}"
        );
        f.app.assert_steady();
        f.app.assert_at_rest();
    }
}

/// The heap operations of the frame that follows a toggle (the colours change), of each frame of
/// the knob's slide, and of the frames of the 120 ms slide with reduce motion. Found by running
/// the test once (10, 5, 12 and 12 before effect and memo reruns kept their lists' room,
/// 2026-12-17).
const TOGGLE_FRAME_OPS: u64 = 7;
const REDUCED_TOGGLE_FRAME_OPS: u64 = 2;
const SLIDE_FRAME_OPS: u64 = 2;
const REDUCED_SLIDE_FRAME_OPS: u64 = 2;

/// Operations of the frames after a tap, until none is wanted.
fn frame_costs(f: &mut Fixture) -> Vec<u64> {
    let mut costs = Vec::new();
    loop {
        let (drawn, ops) = heap::count(|| f.app.frame());
        if !drawn {
            return costs;
        }
        costs.push(ops);
        assert!(costs.len() < 100, "the slide never ends");
    }
}

#[test]
fn toggle_costs_its_pinned_count() {
    let mut f = fixture(Kind::Switch);
    f.app.settle();
    f.app.tap(&Kind::Switch.find());
    let costs = frame_costs(&mut f);
    assert_eq!(
        costs[0], TOGGLE_FRAME_OPS,
        "the frame of the toggle: {costs:?}"
    );
    assert!(costs.len() > 5, "{costs:?}");
    assert!(
        costs[1..].iter().all(|ops| *ops == SLIDE_FRAME_OPS),
        "{costs:?}"
    );
    f.app.app_mut().set_reduce_motion(true);
    f.app.settle();
    f.app.tap(&Kind::Switch.find());
    let costs = frame_costs(&mut f);
    assert_eq!(costs[0], REDUCED_TOGGLE_FRAME_OPS, "reduced: {costs:?}");
    assert!(costs.len() > 3, "{costs:?}");
    assert!(
        costs[1..].iter().all(|ops| *ops == REDUCED_SLIDE_FRAME_OPS),
        "{costs:?}"
    );
}

#[test]
fn a_press_and_a_release_cost_nothing_at_rest_after() {
    let mut f = fixture(Kind::Switch);
    f.app.tap(&Kind::Switch.find());
    f.app.settle();
    f.app.assert_steady();
}

// ---- theme, font and bold ----

#[test]
fn dark_mode_repaints_the_switch_without_rebuild() {
    for kind in [Kind::Switch, Kind::Row] {
        let mut f = fixture(kind);
        let elements = f.app.counts().live_elements;
        assert!(quad_of(&f.app, ColorRole::SwitchOff, false).is_some());
        f.app.app_mut().set_system_dark(true);
        f.app.settle();
        assert!(
            quad_of(&f.app, ColorRole::SwitchOff, true).is_some(),
            "{kind:?}"
        );
        // The canvas's tracker takes one node at its first repaint after a change; every change
        // after it takes none.
        let nodes = f.app.counts().live_reactive_nodes;
        f.app.app_mut().set_density(Density::Compact);
        f.app.settle();
        f.app.update(|| set_look(DEFAULT_LOOK));
        f.app.settle();
        f.app.app_mut().set_system_dark(false);
        f.app.settle();
        assert!(
            quad_of(&f.app, ColorRole::SwitchOff, false).is_some(),
            "{kind:?}"
        );
        let after = f.app.counts();
        assert_eq!(after.live_reactive_nodes, nodes, "{kind:?}: no node made");
        assert_eq!(after.live_elements, elements, "{kind:?}: no element made");
        assert_eq!(f.builds.get(), 1, "{kind:?}: built once");
    }
}

#[test]
fn switch_row_follows_font_scale_without_rebuild() {
    let mut f = fixture(Kind::Row);
    let height = |f: &mut Fixture| {
        let b = f.app.node(&Kind::Row.find()).bounds_dp;
        b.y1 - b.y0
    };
    let plain = height(&mut f);
    f.app.app_mut().set_font_scale(2.0);
    f.app.settle();
    assert!(height(&mut f) > plain, "the row grows with its text");
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn switch_row_follows_bold_text_without_rebuild() {
    let mut f = fixture(Kind::Row);
    let uvs = |f: &Fixture| -> Vec<[f32; 4]> {
        testing::instances(f.app.scene())
            .glyphs
            .iter()
            .map(|g| g.uv)
            .collect()
    };
    let regular = uvs(&f);
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    assert_ne!(regular, uvs(&f), "bold glyphs");
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn the_title_is_medium_and_the_subtitle_is_muted() {
    let f = fixture(Kind::Row);
    let c = default_theme(false).colors;
    let colors: Vec<[f32; 4]> = testing::instances(f.app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect();
    assert!(colors.contains(&premul(c.on_surface)), "the title");
    assert!(colors.contains(&premul(c.on_surface_muted)), "the subtitle");
}

#[test]
fn a_pressed_row_takes_the_pressed_fill() {
    let mut f = fixture(Kind::Row);
    let c = default_theme(false).colors;
    let fill = premul(c.fill_pressed);
    assert!(
        !quads(&f.app).iter().any(|q| q.fill == fill),
        "at rest: flat"
    );
    let b = f.app.node(&Kind::Row.find()).bounds_dp;
    let (x, y) = (b.x0 as f32 + 30.0, ((b.y0 + b.y1) / 2.0) as f32);
    let now = f.app.now_ns();
    f.app.app_mut().pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        x * SCALE,
        y * SCALE,
        now,
    ));
    f.app.settle();
    assert!(quads(&f.app).iter().any(|q| q.fill == fill), "pressed");
}
