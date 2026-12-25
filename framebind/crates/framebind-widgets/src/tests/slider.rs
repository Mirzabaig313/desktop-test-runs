//! The slider: the tree and its range, the value model (snap, clamp, the keys and a service's
//! actions), drags and taps, the three disabled paths, the target, the track and the thumb, and
//! rule 11 at rest, on a drag move and on a key step.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use accesskit::{Action, ActionData, ActionRequest, Node, Role, TreeId};
use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, ElementId, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Signal,
    View, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{close_to, premul, quads};
use crate::slider::{BAD_RANGE, BAD_STEP};
use crate::{
    DEFAULT_LOOK, LookInput, SliderStyle, Theme, column, default_theme, scroll_view, set_look,
    slider, text,
};

const SCALE: f32 = 2.0;
/// Room around the control, so a tap over its outset lands on the column and not on the window's
/// edge.
const MARGIN: f32 = 20.0;
const NAME: &str = "Volume";
/// How far apart two values may be and still be one value, after `f32` sums.
const NEAR: f32 = 1e-4;

/// Which slider a fixture builds: 0 to 1 with no step, or 0 to 10 by 1.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Continuous,
    Stepped,
}

fn find() -> Finder {
    Finder::label(NAME).and_role(Role::Slider)
}

/// The value and the enabled flag of the fixture.
type Signals = (Signal<f32>, Signal<bool>);

/// The app of one slider, its value and enabled flag, what `on_change` and `on_change_end` were
/// given, and the count of its builds.
struct Fixture {
    app: TestApp,
    value: Signal<f32>,
    enabled: Signal<bool>,
    changes: Rc<RefCell<Vec<f32>>>,
    ends: Rc<RefCell<Vec<f32>>>,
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

fn fixture(kind: Kind, start: f32) -> Fixture {
    fixture_with(kind, start, |s| s)
}

/// The fixture with `adjust` applied to the slider before it is built.
fn fixture_with(kind: Kind, start: f32, adjust: fn(crate::Slider) -> crate::Slider) -> Fixture {
    // Room for every report a test makes, so the logs' growth is not counted with an event.
    let changes = Rc::new(RefCell::new(Vec::with_capacity(64)));
    let ends = Rc::new(RefCell::new(Vec::with_capacity(64)));
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, end_log, count, keep) = (changes.clone(), ends.clone(), builds.clone(), slot.clone());
    let app = TestApp::from_config(config(), move || {
        let (value, enabled) = (signal(start), signal(true));
        move |cx: &mut BuildCx| -> ElementId {
            keep.set(Some((value, enabled)));
            count.set(count.get() + 1);
            let (log, end_log) = (log.clone(), end_log.clone());
            let mut control = slider(NAME)
                .value(move || value.get())
                .on_change(move |v| {
                    log.borrow_mut().push(v);
                    value.set(v);
                })
                .on_change_end(move |v| end_log.borrow_mut().push(v))
                .enabled(enabled);
            if matches!(kind, Kind::Stepped) {
                control = control.range(0.0, 10.0).step(1.0);
            }
            column((adjust(control),)).padding(MARGIN).build(cx)
        }
    });
    let (value, enabled) = slot.get().expect("built");
    let mut f = Fixture {
        app,
        value,
        enabled,
        changes,
        ends,
        builds,
    };
    f.app.settle();
    f
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

/// Sends `action` with `data` to the slider's node; the app's answer.
fn act(f: &mut Fixture, action: Action, data: Option<ActionData>) -> bool {
    let id = f.app.node(&find()).id;
    f.app.app_mut().accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id,
        data,
    })
}

fn set_value(f: &mut Fixture, v: f64) -> bool {
    act(f, Action::SetValue, Some(ActionData::NumericValue(v)))
}

/// The slider's node as the tree holds it now.
fn slider_node(f: &mut Fixture) -> Node {
    let id = f.app.node(&find()).id;
    let tree = f.app.tree().clone();
    tree.nodes
        .into_iter()
        .find(|(n, _)| *n == id)
        .map(|(_, node)| node)
        .expect("in tree")
}

fn changes(f: &Fixture) -> Vec<f32> {
    f.changes.borrow().clone()
}

fn ends(f: &Fixture) -> Vec<f32> {
    f.ends.borrow().clone()
}

fn last_change(f: &Fixture) -> f32 {
    *f.changes.borrow().last().expect("a change")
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

fn theme_at(dark: bool, density: Density) -> Theme {
    DEFAULT_LOOK.theme(LookInput::new(dark, density, false, false, false))
}

fn style_at(density: Density) -> SliderStyle {
    theme_at(false, density).controls.slider
}

/// The x in dp where the thumb's centre sits at `fraction` of the range, from the node's bounds
/// and the style's thumb at `density`.
fn x_at(f: &mut Fixture, density: Density, fraction: f32) -> f32 {
    let b = f.app.node(&find()).bounds_dp;
    let half = style_at(density).thumb_width / 2.0;
    let travel = (b.x1 - b.x0) as f32 - 2.0 * half;
    b.x0 as f32 + half + fraction * travel
}

fn mid_y(f: &mut Fixture) -> f32 {
    let b = f.app.node(&find()).bounds_dp;
    ((b.y0 + b.y1) / 2.0) as f32
}

/// The quads `h` dp tall, in paint order.
fn quads_of_height(app: &TestApp, h: f32) -> Vec<QuadInstance> {
    quads(app)
        .into_iter()
        .filter(|q| close_to(q.bounds[3], h * SCALE, 0.01))
        .collect()
}

/// The thumb: the quad `side` dp tall and wide, filled in `fill` (linear premultiplied).
fn thumb(app: &TestApp, side: f32, fill: [f32; 4]) -> Option<QuadInstance> {
    quads(app).into_iter().find(|q| {
        close_to(q.bounds[2], side * SCALE, 0.01)
            && close_to(q.bounds[3], side * SCALE, 0.01)
            && q.fill == fill
    })
}

fn press(f: &mut Fixture, phase: PointerPhase, x: f32, y: f32) {
    let now = f.app.now_ns();
    f.app
        .app_mut()
        .pointer(PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, now));
}

// ---- the tree and the value model ----

#[test]
fn slider_is_a_slider_with_its_range() {
    let mut f = fixture(Kind::Continuous, 0.4);
    let n = slider_node(&mut f);
    assert_eq!(n.role(), Role::Slider);
    assert_eq!(n.label(), Some(NAME));
    assert!(close_to(
        n.numeric_value().expect("value") as f32,
        0.4,
        NEAR
    ));
    assert_eq!(n.min_numeric_value(), Some(0.0));
    assert_eq!(n.max_numeric_value(), Some(1.0));
    let step = n.numeric_value_step().expect("the key step") as f32;
    assert!(close_to(step, 0.05, NEAR), "a twentieth: {step}");
    assert_eq!(f.app.nodes(&Finder::role(Role::Slider)).len(), 1);
    assert_eq!(f.app.nodes(&Finder::role(Role::Label)).len(), 0, "no text");
    assert_eq!(f.app.nodes(&Finder::role(Role::Image)).len(), 0, "no thumb");
    let mut f = fixture(Kind::Stepped, 3.0);
    let n = slider_node(&mut f);
    assert_eq!(n.numeric_value(), Some(3.0));
    assert_eq!(n.max_numeric_value(), Some(10.0));
    assert_eq!(n.numeric_value_step(), Some(1.0), "its own step");
}

#[test]
fn value_text_is_the_spoken_value() {
    let mut f = fixture(Kind::Continuous, 0.4);
    assert_eq!(f.app.value_of(&find()).as_deref(), Some("40%"));
    let mut f = fixture(Kind::Stepped, 3.0);
    assert_eq!(
        f.app.value_of(&find()).as_deref(),
        Some("30%"),
        "of the range"
    );
    let mut f = fixture_with(Kind::Stepped, 3.0, |s| {
        s.value_text(|v| format!("{v} of 10"))
    });
    assert_eq!(f.app.value_of(&find()).as_deref(), Some("3 of 10"));
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Right));
    f.app.settle();
    assert_eq!(
        f.app.value_of(&find()).as_deref(),
        Some("4 of 10"),
        "follows"
    );
}

#[test]
fn a_drag_reports_snapped_values() {
    let mut f = fixture(Kind::Stepped, 0.0);
    let (from, to, y) = (
        x_at(&mut f, Density::Touch, 0.0),
        x_at(&mut f, Density::Touch, 0.52),
        mid_y(&mut f),
    );
    f.app.drag((from, y), (to, y), 12);
    let seen = changes(&f);
    assert!(seen.len() >= 3, "it moves along: {seen:?}");
    assert!(
        seen.iter().all(|v| v.fract() == 0.0),
        "whole steps: {seen:?}"
    );
    assert!(
        seen.windows(2).all(|w| w[0] < w[1]),
        "only changes: {seen:?}"
    );
    assert_eq!(last_change(&f), 5.0);
    assert_eq!(ends(&f), [5.0]);
    let value = f.value;
    assert_eq!(
        f.app.update(|| value.get_untracked()),
        5.0,
        "the app wrote it"
    );
}

#[test]
fn a_press_on_the_track_jumps_there() {
    let mut f = fixture(Kind::Continuous, 0.0);
    let y = mid_y(&mut f);
    let x = x_at(&mut f, Density::Touch, 0.75);
    f.app.tap_at(x, y);
    assert!(close_to(last_change(&f), 0.75, NEAR), "{:?}", changes(&f));
    assert_eq!(ends(&f).len(), 1);
    // Past the thumb's travel, inside the target: clamped to the end.
    let b = f.app.node(&find()).bounds_dp;
    f.app.tap_at(b.x1 as f32 + 2.0, y);
    assert_eq!(last_change(&f), 1.0, "clamped to the end");
    f.app.tap_at(b.x0 as f32 + 1.0, y);
    assert_eq!(last_change(&f), 0.0, "clamped to the start");
}

#[test]
fn release_reports_the_end_once() {
    let mut f = fixture(Kind::Continuous, 0.2);
    let (from, to, y) = (
        x_at(&mut f, Density::Touch, 0.2),
        x_at(&mut f, Density::Touch, 0.6),
        mid_y(&mut f),
    );
    f.app.drag((from, y), (to, y), 8);
    assert!(changes(&f).len() > 1, "{:?}", changes(&f));
    assert_eq!(ends(&f), [last_change(&f)], "once, at the release");
    let x = x_at(&mut f, Density::Touch, 0.9);
    f.app.tap_at(x, y);
    assert_eq!(ends(&f).len(), 2, "a tap ends once");
}

#[test]
fn a_vertical_drag_scrolls_the_page() {
    let changes: Rc<RefCell<Vec<f32>>> = Rc::default();
    let log = changes.clone();
    let mut app = TestApp::from_config(config(), move || {
        let value = signal(0.5_f32);
        let above: Vec<_> = (0..20).map(|_| text("Above")).collect();
        let below: Vec<_> = (0..60).map(|_| text("Below")).collect();
        scroll_view((
            column(above),
            slider(NAME).value(move || value.get()).on_change(move |v| {
                log.borrow_mut().push(v);
                value.set(v);
            }),
            column(below),
        ))
    });
    app.settle();
    let b = app.node(&find()).bounds_dp;
    let (x, y) = (
        ((b.x0 + b.x1) / 2.0) as f32 + 30.0,
        ((b.y0 + b.y1) / 2.0) as f32,
    );
    app.drag((x, y), (x + 20.0, y - 200.0), 10);
    app.settle();
    assert!(changes.borrow().is_empty(), "{:?}", changes.borrow());
    let moved = app.node(&Finder::role(Role::Slider)).bounds_dp;
    assert!(
        moved.y0 < b.y0 - 100.0,
        "the page scrolled: {moved:?} from {b:?}"
    );
}

#[test]
fn arrows_step_and_home_end_reach_the_ends() {
    let mut f = fixture(Kind::Stepped, 3.0);
    assert!(key(&mut f.app, Key::Tab), "a Tab stop");
    for (k, want) in [
        (Key::Right, 4.0),
        (Key::Up, 5.0),
        (Key::Left, 4.0),
        (Key::Down, 3.0),
        (Key::End, 10.0),
        (Key::Home, 0.0),
        (Key::PageUp, 1.0),
        (Key::PageDown, 0.0),
    ] {
        assert!(key(&mut f.app, k), "{k:?}");
        assert_eq!(last_change(&f), want, "{k:?}");
        f.app.settle();
    }
    assert_eq!(ends(&f), changes(&f), "each key ends");
    let mut f = fixture(Kind::Continuous, 0.4);
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Right));
    assert!(close_to(last_change(&f), 0.45, NEAR), "a twentieth");
    f.app.settle();
    assert!(key(&mut f.app, Key::PageUp));
    assert!(close_to(last_change(&f), 0.55, NEAR), "a tenth");
}

#[test]
fn a_key_at_the_end_changes_nothing() {
    let mut f = fixture(Kind::Stepped, 10.0);
    assert!(key(&mut f.app, Key::Tab));
    key(&mut f.app, Key::Right);
    assert_eq!(changes(&f), [], "already at the end");
    assert_eq!(ends(&f), [10.0], "the key still ends");
}

#[test]
fn increment_and_decrement_from_a_service() {
    let mut f = fixture(Kind::Stepped, 3.0);
    assert!(act(&mut f, Action::Increment, None));
    assert_eq!(last_change(&f), 4.0);
    f.app.settle();
    assert!(act(&mut f, Action::Decrement, None));
    assert_eq!(last_change(&f), 3.0);
    assert_eq!(ends(&f), [4.0, 3.0]);
    let mut f = fixture(Kind::Continuous, 0.4);
    assert!(act(&mut f, Action::Increment, None));
    assert!(close_to(last_change(&f), 0.45, NEAR));
}

#[test]
fn set_value_is_clamped_and_snapped() {
    let mut f = fixture(Kind::Stepped, 3.0);
    assert!(set_value(&mut f, 3.4));
    assert_eq!(changes(&f), [], "inside half a step: the same value");
    for (asked, want) in [(4.4, 4.0), (7.6, 8.0), (25.0, 10.0), (-3.0, 0.0)] {
        assert!(set_value(&mut f, asked), "{asked}");
        assert_eq!(last_change(&f), want, "{asked}");
        f.app.settle();
    }
    let mut f = fixture(Kind::Continuous, 0.4);
    assert!(set_value(&mut f, 0.333));
    assert!(close_to(last_change(&f), 0.333, NEAR), "no step, no snap");
    let mut f = fixture(Kind::Continuous, 0.98);
    assert!(act(&mut f, Action::Increment, None));
    assert_eq!(last_change(&f), 1.0, "a step past the end stops there");
}

/// A slider of 0 to 10 by 3: the steps do not reach the end, and one is wider than a page.
fn by_three(s: crate::Slider) -> crate::Slider {
    s.range(0.0, 10.0).step(3.0)
}

#[test]
fn a_coarse_step_still_moves_and_reaches_max() {
    let mut f = fixture_with(Kind::Continuous, 0.0, by_three);
    assert_eq!(slider_node(&mut f).numeric_value_step(), Some(3.0));
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::PageUp));
    assert_eq!(last_change(&f), 3.0, "a page below the step moves one step");
    f.app.settle();
    assert!(key(&mut f.app, Key::End));
    assert_eq!(last_change(&f), 10.0, "the end is a value");
    f.app.settle();
    assert!(key(&mut f.app, Key::Left));
    assert_eq!(last_change(&f), 9.0, "back onto the steps");
    let x = x_at(&mut f, Density::Touch, 0.97);
    let y = mid_y(&mut f);
    f.app.tap_at(x, y);
    assert_eq!(last_change(&f), 10.0, "nearer the end than 9");
    f.app.settle();
    let before = changes(&f).len();
    assert!(set_value(&mut f, 9.8));
    assert_eq!(
        changes(&f).len(),
        before,
        "a service's 9.8 snaps to the end"
    );
    assert!(set_value(&mut f, 9.2));
    assert_eq!(last_change(&f), 9.0, "the nearest step, none skipped");
}

/// Sends `k` `times` times and gives the values `on_change` got for them.
fn values_of_keys(f: &mut Fixture, k: Key, times: usize) -> Vec<f32> {
    let before = changes(f).len();
    for _ in 0..times {
        assert!(key(&mut f.app, k), "{k:?}");
        f.app.settle();
    }
    changes(f)[before..].to_vec()
}

#[test]
fn keys_visit_every_fine_step() {
    // A step of 0.01 is about 164 of the gaps between `f32` values at 1,000, so a value on a
    // step can be more than a thousandth of a step off it.
    let mut f = fixture_with(Kind::Continuous, 1000.0, |s| {
        s.range(1000.0, 1001.0).step(0.01)
    });
    let at = |k: usize| 1000.0 + k as f32 * 0.01;
    assert!(key(&mut f.app, Key::Tab));
    let up = values_of_keys(&mut f, Key::Right, 100);
    assert_eq!(up, (1..=100).map(at).collect::<Vec<_>>(), "Right");
    let down = values_of_keys(&mut f, Key::Left, 100);
    assert_eq!(down, (0..100).rev().map(at).collect::<Vec<_>>(), "Left");
}

#[test]
fn page_keys_reach_both_ends() {
    // A step wider than a page, where the page core asks for is a little under a tenth of the
    // range: 10,000 plus 0.1 is 10,000.0996 as an `f32`. Each key moves one step.
    let mut f = fixture_with(Kind::Continuous, 10_000.0, |s| {
        s.range(10_000.0, 10_001.0).step(0.5)
    });
    assert!(key(&mut f.app, Key::Tab));
    let up = values_of_keys(&mut f, Key::PageUp, 2);
    assert_eq!(up, [10_000.5, 10_001.0], "Page Up");
    let down = values_of_keys(&mut f, Key::PageDown, 2);
    assert_eq!(down, [10_000.5, 10_000.0], "Page Down");
    // A page of 10 over steps of 3: each key goes to the value nearest to a page away.
    let mut f = fixture_with(Kind::Continuous, 0.0, |s| s.range(0.0, 100.0).step(3.0));
    assert!(key(&mut f.app, Key::Tab));
    let up = values_of_keys(&mut f, Key::PageUp, 11);
    let nines = [9.0, 18.0, 27.0, 36.0, 45.0, 54.0, 63.0, 72.0, 81.0, 90.0];
    assert_eq!(up[..10], nines, "Page Up");
    assert_eq!(up[10..], [100.0], "to the end");
    let down = values_of_keys(&mut f, Key::PageDown, 11);
    assert!(
        down[..10].iter().eq(nines.iter().rev()),
        "Page Down: {down:?}"
    );
    assert_eq!(down[10..], [0.0], "to the start");
}

#[test]
fn setting_the_same_value_never_moves() {
    // At ten million the gap between `f32` values is 1, so a page of 0.2 is lost in the sum.
    let mut f = fixture_with(Kind::Continuous, 10_000_001.0, |s| {
        s.range(10_000_000.0, 10_000_002.0).step(1.0)
    });
    assert!(set_value(&mut f, 10_000_001.0));
    assert_eq!(changes(&f), [], "neither up nor down");
}

#[test]
fn a_step_past_the_range_keeps_both_ends() {
    let mut f = fixture_with(Kind::Continuous, 0.0, |s| s.step(5.0));
    assert!(key(&mut f.app, Key::Tab));
    for (k, want) in [
        (Key::Right, 1.0),
        (Key::Left, 0.0),
        (Key::End, 1.0),
        (Key::Home, 0.0),
    ] {
        assert_eq!(values_of_keys(&mut f, k, 1), [want], "{k:?}");
    }
    let (x, y) = (x_at(&mut f, Density::Touch, 0.6), mid_y(&mut f));
    f.app.tap_at(x, y);
    assert_eq!(last_change(&f), 1.0, "past the middle");
}

#[test]
fn a_cancelled_drag_ends_once() {
    let mut f = fixture(Kind::Continuous, 0.2);
    let (x, y) = (x_at(&mut f, Density::Touch, 0.2), mid_y(&mut f));
    press(&mut f, PointerPhase::Down, x, y);
    press(&mut f, PointerPhase::Move, x + 40.0, y);
    f.app.frame();
    assert_eq!(ends(&f), [], "still dragging");
    let moved = changes(&f);
    press(&mut f, PointerPhase::Cancel, x + 90.0, y);
    f.app.settle();
    assert_eq!(changes(&f), moved, "a cancel moves nothing");
    assert_eq!(ends(&f), [last_change(&f)], "and ends once");
    let style = style_at(Density::Touch);
    let accent = premul(default_theme(false).colors.control_accent);
    assert!(
        thumb(&f.app, style.thumb_height, accent).is_some(),
        "let go"
    );
}

#[test]
fn a_non_finite_value_reads_as_the_minimum() {
    for start in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut f = fixture(Kind::Stepped, start);
        assert_eq!(slider_node(&mut f).numeric_value(), Some(0.0), "{start}");
        assert_eq!(f.app.value_of(&find()).as_deref(), Some("0%"));
        assert!(key(&mut f.app, Key::Tab));
        assert!(key(&mut f.app, Key::Right));
        assert_eq!(last_change(&f), 1.0, "{start}: steps from the minimum");
    }
    let mut f = fixture(Kind::Stepped, 25.0);
    assert_eq!(slider_node(&mut f).numeric_value(), Some(10.0), "clamped");
    let mut f = fixture(Kind::Stepped, 3.4);
    assert_eq!(slider_node(&mut f).numeric_value(), Some(3.0), "snapped");
}

/// The message `f` panics with.
fn panic_message(f: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(f)).expect_err("it panics");
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .expect("a text message")
}

#[test]
fn a_bad_range_panics_with_its_message() {
    for (min, max) in [
        (1.0, 1.0),
        (2.0, 1.0),
        (f32::NAN, 1.0),
        (0.0, f32::INFINITY),
        (-3e38, 3e38),
    ] {
        let message = panic_message(|| drop(slider(NAME).range(min, max)));
        assert_eq!(message, BAD_RANGE, "{min} {max}");
    }
}

#[test]
fn a_bad_step_panics_with_its_message() {
    for step in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let message = panic_message(|| drop(slider(NAME).step(step)));
        assert_eq!(message, BAD_STEP, "{step}");
    }
}

// ---- disabled, and what a slider never does ----

#[test]
fn a_disabled_slider_ignores_touch() {
    let mut f = fixture(Kind::Continuous, 0.4);
    disable(&mut f);
    assert!(f.app.node(&find()).disabled);
    let (x, to, y) = (
        x_at(&mut f, Density::Touch, 0.9),
        x_at(&mut f, Density::Touch, 0.1),
        mid_y(&mut f),
    );
    f.app.tap_at(x, y);
    f.app.drag((x, y), (to, y), 6);
    assert_eq!(changes(&f), []);
    assert_eq!(ends(&f), []);
    // Without `on_change` it is disabled too, and a touch runs nothing.
    let ended: Rc<RefCell<Vec<f32>>> = Rc::default();
    let log = ended.clone();
    let mut app = TestApp::from_config(config(), move || {
        let log = log.clone();
        column((slider(NAME)
            .value(|| 0.5)
            .on_change_end(move |v| log.borrow_mut().push(v)),))
        .padding(MARGIN)
    });
    assert!(app.node(&find()).disabled, "no on_change");
    let b = app.node(&find()).bounds_dp;
    let y = ((b.y0 + b.y1) / 2.0) as f32;
    app.drag((b.x0 as f32 + 30.0, y), (b.x1 as f32 - 30.0, y), 6);
    app.tap_at(b.x0 as f32 + 30.0, y);
    app.settle();
    assert_eq!(*ended.borrow(), [], "no move started");
}

#[test]
fn a_slider_disabled_mid_drag_stops() {
    let mut f = fixture(Kind::Continuous, 0.2);
    let (x, y) = (x_at(&mut f, Density::Touch, 0.2), mid_y(&mut f));
    press(&mut f, PointerPhase::Down, x, y);
    press(&mut f, PointerPhase::Move, x + 40.0, y);
    f.app.frame();
    let before = changes(&f).len();
    assert!(before > 0, "the drag moved it");
    disable(&mut f);
    press(&mut f, PointerPhase::Move, x + 120.0, y);
    press(&mut f, PointerPhase::Up, x + 120.0, y);
    f.app.settle();
    assert_eq!(changes(&f).len(), before, "no value after it");
    assert_eq!(ends(&f), [], "and no end");
}

#[test]
fn a_disabled_slider_ignores_keys() {
    let mut f = fixture(Kind::Stepped, 3.0);
    assert!(key(&mut f.app, Key::Tab), "focused while enabled");
    disable(&mut f);
    for k in [Key::Right, Key::Left, Key::Home, Key::End, Key::PageUp] {
        key(&mut f.app, k);
    }
    assert!(!key(&mut f.app, Key::Tab), "nothing to focus");
    assert_eq!(changes(&f), []);
    assert_eq!(ends(&f), []);
}

#[test]
fn a_disabled_slider_refuses_every_action() {
    let mut f = fixture(Kind::Stepped, 3.0);
    disable(&mut f);
    let n = slider_node(&mut f);
    for action in [Action::Increment, Action::Decrement, Action::SetValue] {
        assert!(!n.supports_action(action), "{action:?} offered");
    }
    assert!(!act(&mut f, Action::Increment, None));
    assert!(!act(&mut f, Action::Decrement, None));
    assert!(!set_value(&mut f, 5.0));
    assert_eq!(changes(&f), []);
    assert_eq!(ends(&f), []);
}

#[test]
fn a_click_enter_and_space_change_nothing() {
    let mut f = fixture(Kind::Continuous, 0.2);
    assert!(
        !slider_node(&mut f).supports_action(Action::Click),
        "no click"
    );
    assert!(!act(&mut f, Action::Click, None), "refused");
    assert!(key(&mut f.app, Key::Tab));
    key(&mut f.app, Key::Enter);
    key(&mut f.app, Key::Char(' '));
    assert_eq!(changes(&f), []);
    assert_eq!(ends(&f), []);
    assert!(!key(&mut f.app, Key::Tab), "one Tab stop");
    assert_eq!(
        f.app.nodes(&Finder::role(Role::Button)).len(),
        0,
        "one node"
    );
}

// ---- the target ----

/// A tap at `(x, y)` dp; true when it reaches the slider.
fn tap_hits(f: &mut Fixture, x: f32, y: f32) -> bool {
    let before = f.ends.borrow().len();
    f.app.tap_at(x, y);
    f.app.settle();
    f.ends.borrow().len() > before
}

#[test]
fn the_thumb_meets_the_target_in_each_density() {
    for density in [Density::Touch, Density::Compact] {
        let mut f = fixture(Kind::Continuous, 0.0);
        set_density(&mut f, density);
        let (target, style) = (
            theme_at(false, density).controls.min_target,
            style_at(density),
        );
        let b = f.app.node(&find()).bounds_dp;
        assert!((b.y1 - b.y0) as f32 >= target, "{density:?}: {b:?}");
        assert!(
            (b.x1 - b.x0) as f32 > 300.0,
            "{density:?}: as wide as the column"
        );
        let reach = ((target - style.thumb_width) / 2.0).max(0.0);
        let y = mid_y(&mut f);
        assert!(
            tap_hits(&mut f, b.x1 as f32 + reach - 0.5, y),
            "{density:?}"
        );
        assert!(
            !tap_hits(&mut f, b.x1 as f32 + reach + 1.0, y),
            "{density:?}"
        );
        assert!(
            tap_hits(&mut f, b.x0 as f32 - reach + 0.5, y),
            "{density:?}"
        );
        assert!(
            tap_hits(&mut f, b.x0 as f32 + 5.0, b.y0 as f32 + 1.0),
            "{density:?}"
        );
    }
}

// ---- the track and the thumb ----

#[test]
fn soft_draws_the_track_and_the_thumb() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let mut f = fixture(Kind::Continuous, 0.4);
            f.app.app_mut().set_system_dark(dark);
            set_density(&mut f, density);
            let (c, s) = (theme_at(dark, density).colors, style_at(density));
            let b = f.app.node(&find()).bounds_dp;
            let tracks = quads_of_height(&f.app, s.track_height);
            assert_eq!(tracks.len(), 2, "{density:?} {dark}: the two parts");
            let (rest, active) = (tracks[0], tracks[1]);
            assert_eq!(rest.fill, premul(c.fill_pressed), "{density:?} {dark}");
            assert!(close_to(rest.bounds[0], b.x0 as f32 * SCALE, 0.01));
            assert!(close_to(rest.bounds[2], (b.x1 - b.x0) as f32 * SCALE, 0.01));
            assert_eq!(rest.radii, [s.track_height / 2.0 * SCALE; 4]);
            assert_eq!(active.fill, premul(c.control_accent));
            let centre = x_at(&mut f, density, 0.4);
            assert!(
                close_to(active.bounds[0] + active.bounds[2], centre * SCALE, 0.01),
                "{density:?}: the active part ends under the thumb"
            );
            let knob = thumb(&f.app, s.thumb_height, premul(c.control_accent)).expect("thumb");
            assert_centred(knob, centre, mid_y(&mut f));
            assert_eq!(knob.radii, [s.thumb_height / 2.0 * SCALE; 4], "a disc");
        }
    }
}

#[test]
fn the_thumb_grows_while_pressed_or_dragged() {
    let mut f = fixture(Kind::Continuous, 0.4);
    let (s, accent) = (
        style_at(Density::Touch),
        premul(default_theme(false).colors.control_accent),
    );
    let (x, y) = (x_at(&mut f, Density::Touch, 0.4), mid_y(&mut f));
    press(&mut f, PointerPhase::Down, x, y);
    f.app.settle();
    assert!(
        thumb(&f.app, s.thumb_pressed_height, accent).is_some(),
        "pressed"
    );
    press(&mut f, PointerPhase::Move, x + 30.0, y);
    f.app.settle();
    assert!(
        thumb(&f.app, s.thumb_pressed_height, accent).is_some(),
        "dragged"
    );
    press(&mut f, PointerPhase::Up, x + 30.0, y);
    f.app.settle();
    assert!(
        thumb(&f.app, s.thumb_height, accent).is_some(),
        "at rest again"
    );
}

#[test]
fn a_slider_without_on_change_shows_no_press() {
    let mut app = TestApp::from_config(config(), || {
        column((slider(NAME).value(|| 0.5),)).padding(MARGIN)
    });
    let s = style_at(Density::Touch);
    let b = app.node(&find()).bounds_dp;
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
    // Disabled, the thumb is the accent at 0.45 opacity.
    let mut accent = premul(default_theme(false).colors.control_accent);
    accent.iter_mut().for_each(|c| *c *= 0.45);
    let found = |side: f32| {
        testing::instances(app.scene()).quads.iter().any(|q| {
            close_to(q.bounds[3], side * SCALE, 0.01)
                && (0..4).all(|i| close_to(q.fill[i], accent[i], 0.01))
        })
    };
    assert!(found(s.thumb_height), "the thumb at rest");
    assert!(!found(s.thumb_pressed_height), "no pressed thumb");
}

#[test]
fn a_disabled_slider_is_drawn_at_45_percent() {
    let mut f = fixture(Kind::Continuous, 0.4);
    let s = style_at(Density::Touch);
    assert_eq!(quads_of_height(&f.app, s.track_height)[0].fill[3], 1.0);
    disable(&mut f);
    let alpha = quads_of_height(&f.app, s.track_height)[1].fill[3];
    assert!((alpha - 0.45).abs() < 0.01, "{alpha}");
}

/// Asserts that `q` is drawn around `(x, y)` dp.
fn assert_centred(q: QuadInstance, x: f32, y: f32) {
    let (cx, cy) = (
        q.bounds[0] + q.bounds[2] / 2.0,
        q.bounds[1] + q.bounds[3] / 2.0,
    );
    assert!(
        close_to(cx, x * SCALE, 0.01) && close_to(cy, y * SCALE, 0.01),
        "around ({cx}, {cy}) px, not ({x}, {y}) dp"
    );
}

/// Asserts that nothing the scene draws of the slider is cut by its clip.
fn assert_nothing_is_cut(app: &TestApp, what: &str) {
    for q in quads(app) {
        let (b, c) = (q.bounds, q.clip);
        let inside = b[0] >= c[0] - 0.01
            && b[1] >= c[1] - 0.01
            && b[0] + b[2] <= c[0] + c[2] + 0.01
            && b[1] + b[3] <= c[1] + c[3] + 0.01;
        assert!(inside, "{what}: {b:?} is cut by {c:?}");
    }
}

#[test]
fn nothing_the_slider_draws_is_cut() {
    for density in [Density::Touch, Density::Compact] {
        for at in [0.0, 1.0] {
            let what = format!("{density:?} at {at}");
            let mut f = fixture(Kind::Continuous, at);
            set_density(&mut f, density);
            let (x, y) = (x_at(&mut f, density, at), mid_y(&mut f));
            hover(&mut f, x, y);
            f.app.settle();
            assert_eq!(halos(&f), 1, "{what}: the halo");
            assert_nothing_is_cut(&f.app, &format!("{what}, hovered"));
            press(&mut f, PointerPhase::Down, x, y);
            f.app.settle();
            let side = style_at(density).thumb_pressed_height;
            let accent = premul(default_theme(false).colors.control_accent);
            assert_centred(thumb(&f.app, side, accent).expect("the thumb"), x, y);
            assert_nothing_is_cut(&f.app, &format!("{what}, pressed"));
        }
    }
}

/// A look whose thumb doubles while pressed, so it reaches farther than the halo.
fn doubling(_: LookInput, base: Theme) -> Theme {
    base.with_controls(base.controls.with_slider(SliderStyle::new(4.0, 20.0, 40.0)))
}

#[test]
fn a_thumb_that_doubles_is_not_cut() {
    let mut f = fixture(Kind::Continuous, 0.0);
    f.app
        .update(|| set_look(DEFAULT_LOOK.with_adjust(doubling)));
    f.app.settle();
    let (x, y) = (x_at(&mut f, Density::Touch, 0.0), mid_y(&mut f));
    press(&mut f, PointerPhase::Down, x, y);
    f.app.settle();
    let accent = premul(default_theme(false).colors.control_accent);
    assert_centred(thumb(&f.app, 40.0, accent).expect("the thumb"), x, y);
    assert_nothing_is_cut(&f.app, "doubled");
}

/// Moves the pointer, with no button down, to `(x, y)` dp.
fn hover(f: &mut Fixture, x: f32, y: f32) {
    f.app.hover(x, y);
}

/// The hover halos: the quads in the halo's colour, at any opacity, wider than a pressed thumb.
fn halos(f: &Fixture) -> usize {
    let tint = premul(default_theme(false).colors.accent_tint);
    let pressed = style_at(Density::Touch).thumb_pressed_height * SCALE;
    let same_hue = |q: &QuadInstance| {
        q.fill[3] > 0.0 && (0..3).all(|i| close_to(q.fill[i] / q.fill[3], tint[i] / tint[3], 1e-3))
    };
    quads(&f.app)
        .iter()
        .filter(|q| q.bounds[2] > pressed && q.bounds[3] > pressed && same_hue(q))
        .count()
}

#[test]
fn hovered_slider_draws_the_halo() {
    let mut f = fixture(Kind::Continuous, 0.4);
    assert_eq!(halos(&f), 0);
    let (x, y) = (x_at(&mut f, Density::Touch, 0.4), mid_y(&mut f));
    hover(&mut f, x, y);
    f.app.settle();
    assert_eq!(halos(&f), 1, "the halo");
    f.app.hover_end();
    f.app.settle();
    assert_eq!(halos(&f), 0);
    disable(&mut f);
    hover(&mut f, x, y);
    f.app.settle();
    assert_eq!(halos(&f), 0, "none while disabled");
}

#[test]
fn focused_slider_draws_the_look_ring() {
    let mut f = fixture(Kind::Continuous, 0.4);
    let (c, k) = (default_theme(false).colors, default_theme(false).controls);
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
    assert_eq!(rings[0].border_width, k.focus_ring_width * SCALE);
    let b = f.app.node(&find()).bounds_dp;
    let r = rings[0].bounds;
    assert!(
        r[0] < b.x0 as f32 * SCALE && r[0] + r[2] > b.x1 as f32 * SCALE,
        "around the slider: {r:?} around {b:?}"
    );
}

// ---- rule 11 ----

#[test]
fn slider_at_rest_wants_no_frame() {
    let mut f = fixture(Kind::Continuous, 0.4);
    f.app.assert_steady();
    f.app.assert_at_rest();
    assert!(key(&mut f.app, Key::Tab));
    f.app.settle();
    assert!(key(&mut f.app, Key::Right));
    assert!(f.app.frame(), "the step is drawn");
    assert!(!f.app.frame(), "and nothing animates after it");
    f.app.assert_steady();
    f.app.assert_at_rest();
}

/// The heap operations of one pointer move in a drag that changes the value, and of the frame
/// that draws it, once the drag has started and moved: core's step of the pan (1), the node's
/// label and spoken value `String`s (4), and the value's memo's new value (2); the app's signal
/// write reuses its box. The bindings they rerun (the node's, the
/// thumb's translation, the track canvas's dirty mark) touch no heap, and the track's repaint
/// in the frame keeps its read list. 37 and 1 before effect and memo reruns kept their lists'
/// room (2026-12-17), then 9 and 0 before a set reused its box (2026-12-18).
const DRAG_MOVE_OPS: u64 = 7;
const DRAG_FRAME_OPS: u64 = 0;
/// The heap operations of one pointer move in a drag whose snapped value stays the same: core's
/// dispatch of the pan's step, which a pan handler that does nothing costs as well.
const DRAG_SAME_OPS: u64 = 1;

#[test]
fn a_drag_move_costs_its_pinned_count() {
    let mut f = fixture(Kind::Continuous, 0.2);
    let (x, y) = (x_at(&mut f, Density::Touch, 0.2), mid_y(&mut f));
    press(&mut f, PointerPhase::Down, x, y);
    for step in 1..=3 {
        press(&mut f, PointerPhase::Move, x + 12.0 * step as f32, y);
        f.app.frame();
    }
    let ((), ops) = heap::count(|| press(&mut f, PointerPhase::Move, x + 60.0, y));
    assert_eq!(ops, DRAG_MOVE_OPS, "the move");
    let (drawn, ops) = heap::count(|| f.app.frame());
    assert!(drawn);
    assert_eq!(ops, DRAG_FRAME_OPS, "the frame of the move");
    press(&mut f, PointerPhase::Up, x + 60.0, y);
    f.app.settle();
    let mut f = fixture(Kind::Stepped, 2.0);
    let (x, y) = (x_at(&mut f, Density::Touch, 0.2), mid_y(&mut f));
    press(&mut f, PointerPhase::Down, x, y);
    for step in 1..=3 {
        press(&mut f, PointerPhase::Move, x + 12.0 * step as f32, y);
        f.app.frame();
    }
    let before = changes(&f).len();
    let ((), ops) = heap::count(|| press(&mut f, PointerPhase::Move, x + 37.0, y));
    assert_eq!(changes(&f).len(), before, "the same step");
    assert_eq!(ops, DRAG_SAME_OPS, "a move within one step");
}

/// The heap operations of one arrow key on the focused slider and of the frame that draws it,
/// once a first step has drawn: the key's route to `on_adjust` costs 0 in core, so the 8 are a
/// drag move's without the pan's 1, and the frame makes none, as a drag's (36 and 1 before
/// 2026-12-17, then 8 and 0 before 2026-12-18).
const KEY_STEP_OPS: u64 = 6;
const KEY_FRAME_OPS: u64 = 0;

#[test]
fn a_key_step_costs_its_pinned_count() {
    let mut f = fixture(Kind::Stepped, 2.0);
    assert!(key(&mut f.app, Key::Tab));
    f.app.settle();
    assert!(key(&mut f.app, Key::Right));
    f.app.settle();
    let (taken, ops) = heap::count(|| key(&mut f.app, Key::Right));
    assert!(taken);
    assert_eq!(last_change(&f), 4.0);
    assert_eq!(ops, KEY_STEP_OPS, "one step");
    let (drawn, ops) = heap::count(|| f.app.frame());
    assert!(drawn);
    assert_eq!(ops, KEY_FRAME_OPS, "the frame of the step");
    assert!(!f.app.frame(), "no motion after it");
}

#[test]
fn pointer_move_without_press_allocates_nothing() {
    let mut f = fixture(Kind::Continuous, 0.4);
    let (x, y) = (x_at(&mut f, Density::Touch, 0.1), mid_y(&mut f));
    hover(&mut f, x, y);
    f.app.settle();
    for step in 1..=4 {
        let ((), ops) = heap::count(|| {
            hover(&mut f, x + step as f32 * 30.0, y);
            while f.app.frame() {}
        });
        assert_eq!(ops, 0, "move {step}");
    }
    f.app.assert_at_rest();
}

#[test]
fn dark_mode_repaints_without_rebuild() {
    let mut f = fixture(Kind::Continuous, 0.4);
    let s = style_at(Density::Touch);
    let elements = f.app.counts().live_elements;
    let rest = |f: &Fixture| quads_of_height(&f.app, s.track_height)[0].fill;
    assert_eq!(rest(&f), premul(default_theme(false).colors.fill_pressed));
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    assert_eq!(rest(&f), premul(default_theme(true).colors.fill_pressed));
    // The canvas's tracker takes one node at its first repaint after a change; every change
    // after it takes none.
    let nodes = f.app.counts().live_reactive_nodes;
    set_density(&mut f, Density::Compact);
    f.app.app_mut().set_system_dark(false);
    set_density(&mut f, Density::Touch);
    assert_eq!(rest(&f), premul(default_theme(false).colors.fill_pressed));
    let after = f.app.counts();
    assert_eq!(after.live_reactive_nodes, nodes, "no node made");
    assert_eq!(after.live_elements, elements, "no element made");
    assert_eq!(f.builds.get(), 1, "built once");
}

#[test]
fn font_scale_and_bold_follow_without_rebuild() {
    // The slider draws no text: its size is the look's, whatever the text settings.
    let mut f = fixture(Kind::Continuous, 0.4);
    let before = f.app.node(&find()).bounds_dp;
    let elements = f.app.counts().live_elements;
    f.app.app_mut().set_font_scale(2.0);
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    assert_eq!(f.app.node(&find()).bounds_dp, before, "the same size");
    assert_eq!(f.app.counts().live_elements, elements);
    assert_eq!(f.builds.get(), 1);
}
