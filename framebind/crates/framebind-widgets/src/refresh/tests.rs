//! Pull to refresh through a real view: when a release asks for a refresh, what the indicator
//! shows, and what it costs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    BuildCx, FlingConfig, FlingCurve, LayoutStyle, PointerEvent, PointerPhase, Signal, View,
    signal, testing,
};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;
use framebind_test::accesskit::{Action, Role};
use framebind_test::{Finder, TestApp, heap};

use super::indicator::CIRCLE_DP;
use super::{MAX_PULL_DP, REFRESH_TRIGGER_DP, place_of, refresh};
use crate::{
    ContentInset, Material, ScrollPhase, column, default_theme, dialog, navigator, scroll_view,
    show_snackbar, snackbar_host, text, theme_source, virtual_list,
};

/// Physical pixels per dp of a `TestApp` made with the defaults.
const SCALE: f32 = 2.75;
/// The viewport of a `TestApp` made with the defaults: 1,080 by 2,400 px, in dp.
const VIEWPORT_DP: (f32, f32) = (1_080.0 / SCALE, 2_400.0 / SCALE);
/// Where a pull's finger goes down, in dp.
const FROM: (f32, f32) = (200.0, 200.0);
/// The finger's first move, which claims the drag and moves nothing.
const CLAIM_DP: f32 = 20.0;

type Slot<T> = Rc<Cell<Option<T>>>;

/// A screen with a refresh: how often it was asked for, whether one runs, the offset, the phases
/// heard and the taps on its rows.
struct Rig {
    app: TestApp,
    asked: Rc<Cell<u32>>,
    running: Signal<bool>,
    offset: Signal<f32>,
    heard: Rc<RefCell<Vec<ScrollPhase>>>,
    taps: Rc<Cell<u32>>,
}

/// What a [`Rig`]'s view is built from.
#[derive(Clone)]
struct Parts {
    asked: Rc<Cell<u32>>,
    running: Signal<bool>,
    offset: Signal<f32>,
    heard: Rc<RefCell<Vec<ScrollPhase>>>,
    taps: Rc<Cell<u32>>,
}

impl Parts {
    fn refresh(&self) -> super::Refresh {
        let (asked, running) = (self.asked.clone(), self.running);
        refresh(move || asked.set(asked.get() + 1)).refreshing(move || running.get())
    }

    fn listener(&self) -> impl FnMut(ScrollPhase) + 'static {
        let heard = self.heard.clone();
        move |phase| heard.borrow_mut().push(phase)
    }

    /// A scroll view over 40 rows of 100 dp that count their taps.
    fn rows(&self) -> crate::ScrollView {
        let rows: Vec<_> = (0..40).map(|_| row(self.taps.clone())).collect();
        scroll_view(rows)
            .offset(self.offset)
            .on_phase(self.listener())
    }

    fn list(&self, len: usize) -> crate::VirtualList {
        let taps = self.taps.clone();
        virtual_list(move || len, 100.0, move |_| row(taps.clone()))
            .offset(self.offset)
            .on_phase(self.listener())
            .refresh(self.refresh())
    }
}

/// A row 100 dp tall, with no paint, that counts its taps.
fn row(taps: Rc<Cell<u32>>) -> impl View + 'static {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            height: framebind_core::Dimension::Dp(100.0),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.on_tap(e, move || taps.set(taps.get() + 1));
        e
    }
}

impl Rig {
    fn of<V: View + 'static>(running: bool, build: impl FnOnce(&Parts) -> V + 'static) -> Rig {
        let slot: Slot<(Signal<bool>, Signal<f32>)> = Rc::default();
        let (asked, taps) = (Rc::<Cell<u32>>::default(), Rc::<Cell<u32>>::default());
        let heard = Rc::<RefCell<Vec<ScrollPhase>>>::default();
        let (keep, a, h, t) = (slot.clone(), asked.clone(), heard.clone(), taps.clone());
        let mut app = TestApp::new(move || {
            let (running, offset) = (signal(running), signal(0.0_f32));
            keep.set(Some((running, offset)));
            build(&Parts {
                asked: a,
                running,
                offset,
                heard: h,
                taps: t,
            })
        });
        app.app_mut()
            .set_fling_config(FlingConfig::new(FlingCurve::Spline, 20.0, 8_000.0));
        let (running, offset) = slot.get().expect("built");
        Rig {
            app,
            asked,
            running,
            offset,
            heard,
            taps,
        }
    }

    /// The rows with their refresh.
    fn rows() -> Rig {
        Rig::of(false, |p| p.rows().refresh(p.refresh()))
    }

    fn touch(&mut self, phase: PointerPhase, y_dp: f32) {
        let at = self.app.now_ns();
        let (x, y) = (FROM.0 * SCALE, y_dp * SCALE);
        self.app
            .app_mut()
            .pointer(PointerEvent::touch(phase, 0, x, y, at));
    }

    /// The finger, held since a [`Rig::pull`], pulls `dp` dp in all now, and a frame.
    fn pull_on(&mut self, dp: f32) {
        self.touch(PointerPhase::Move, FROM.1 + CLAIM_DP + dp);
        self.app.frame();
    }

    /// A finger goes down at the top and pulls `dp` dp, and holds.
    fn pull(&mut self, dp: f32) {
        self.touch(PointerPhase::Down, FROM.1);
        self.pull_on(0.0);
        self.pull_on(dp / 2.0);
        self.pull_on(dp);
    }

    /// The finger rests (so the release has no speed) and lifts, `dp` dp down.
    fn lift(&mut self, dp: f32) {
        self.app.frames(10);
        self.pull_on(dp);
        self.app.frames(10);
        self.touch(PointerPhase::Up, FROM.1 + CLAIM_DP + dp);
    }

    fn run(&mut self, on: bool) {
        let running = self.running;
        self.app.update(|| running.set(on));
    }

    fn offset(&mut self) -> f32 {
        let offset = self.offset;
        self.app.update(|| offset.get_untracked())
    }

    fn circle(&self) -> Option<QuadInstance> {
        circles(&self.app).pop()
    }

    /// How far down the circle's lower edge is, in dp from the top of the view; `None` when no
    /// circle is drawn.
    fn hangs(&self) -> Option<f32> {
        self.circle().map(|q| q.bounds[1] / SCALE + CIRCLE_DP)
    }

    fn hangs_at(&self, dp: f32) -> bool {
        self.hangs().is_some_and(|at| (at - dp).abs() < 0.2)
    }
}

/// The indicator's circles in the last frame: a filled quad of its size and radius.
fn circles(app: &TestApp) -> Vec<QuadInstance> {
    let size = CIRCLE_DP * SCALE;
    let quads = testing::instances(app.scene()).quads;
    let is_circle = |q: &QuadInstance| {
        (q.bounds[2] - size).abs() < 0.5
            && (q.bounds[3] - size).abs() < 0.5
            && (q.radii[0] - size / 2.0).abs() < 0.5
    };
    quads.into_iter().filter(is_circle).collect()
}

fn action() -> Finder {
    Finder::label("Refresh").and_role(Role::Button)
}

fn turning() -> Finder {
    Finder::label("Refresh").and_role(Role::ProgressIndicator)
}

use ScrollPhase::{Dragging, Idle};

/// Material 3's own arithmetic (`calculateVerticalOffset`): half the finger's move up to 80 dp,
/// then 80 · (t − t²/4) more, for the overshoot t up to 2.
#[test]
fn pull_follows_finger_with_resistance() {
    for (finger, place) in [
        (0.0, 0.0),
        (100.0, 50.0),
        (160.0, 80.0),
        (240.0, 80.0 + 80.0 * (0.5 - 0.0625)),
        (320.0, 140.0),
        (480.0, 160.0),
        (5_000.0, 160.0),
    ] {
        assert!((place_of(finger) - place).abs() < 1e-3, "{finger}");
    }
    assert_eq!(place_of(1e9), MAX_PULL_DP);

    let mut r = Rig::rows();
    r.pull(100.0);
    assert!(r.hangs_at(50.0), "{:?}", r.hangs());
    r.pull_on(320.0);
    assert!(r.hangs_at(140.0), "{:?}", r.hangs());
    assert_eq!(r.offset(), 0.0, "the content stays");
}

#[test]
fn release_past_trigger_calls_refresh_once() {
    let mut r = Rig::rows();
    r.pull(170.0);
    r.lift(170.0);
    assert_eq!(r.asked.get(), 1, "at the lift");
    r.app.settle();
    assert_eq!(r.asked.get(), 1);
    assert_eq!(*r.heard.borrow(), [Dragging, Idle]);
    // And once more for the next pull.
    r.pull(170.0);
    r.lift(170.0);
    assert_eq!(r.asked.get(), 2);
}

#[test]
fn release_short_of_trigger_calls_nothing() {
    let mut r = Rig::rows();
    r.pull(158.0);
    r.lift(158.0);
    r.app.settle();
    assert_eq!(r.asked.get(), 0);
    // Far enough on the way, but not at the lift.
    r.pull(300.0);
    r.lift(100.0);
    r.app.settle();
    assert_eq!(r.asked.get(), 0);
    assert_eq!(r.hangs(), None);
}

#[test]
fn a_cancelled_pull_calls_nothing() {
    let mut r = Rig::rows();
    r.pull(300.0);
    r.touch(PointerPhase::Cancel, FROM.1 + CLAIM_DP + 300.0);
    r.app.settle();
    assert_eq!((r.asked.get(), r.hangs()), (0, None));
}

#[test]
fn pull_while_refreshing_triggers_nothing() {
    let mut r = Rig::rows();
    r.run(true);
    r.app.settle();
    assert!(r.hangs_at(REFRESH_TRIGGER_DP), "{:?}", r.hangs());
    r.pull(160.0);
    assert!(
        r.hangs_at(REFRESH_TRIGGER_DP),
        "it stays in its place: {:?}",
        r.hangs()
    );
    r.lift(160.0);
    r.app.settle();
    assert_eq!(r.asked.get(), 0);
    assert!(r.hangs_at(REFRESH_TRIGGER_DP), "still: {:?}", r.hangs());
}

#[test]
fn a_refresh_ending_mid_pull_waits_for_a_pull() {
    let mut r = Rig::rows();
    r.run(true);
    r.app.settle();
    r.pull(300.0);
    r.run(false);
    r.app.settle();
    assert_eq!(r.hangs(), None, "the pull made meanwhile does not count");
    r.pull_on(340.0);
    r.app.settle();
    assert!(r.hangs_at(20.0), "only the way since: {:?}", r.hangs());
    r.lift(340.0);
    r.app.settle();
    assert_eq!(r.asked.get(), 0, "40 dp of the finger is no refresh");
    r.pull(170.0);
    r.lift(170.0);
    r.app.settle();
    assert_eq!(r.asked.get(), 1, "a new pull counts in full");
}

#[test]
fn fling_into_top_never_triggers() {
    let mut r = Rig::rows();
    let offset = r.offset;
    r.app.update(|| offset.set(300.0));
    r.app.drag((200.0, 200.0), (200.0, 400.0), 4);
    let mut lowest = 0.0_f32;
    for _ in 0..200 {
        r.app.frame();
        lowest = lowest.min(r.offset());
        assert_eq!(r.hangs(), None);
    }
    assert!(lowest < -5.0, "it bounced: {lowest}");
    assert_eq!((r.asked.get(), r.offset()), (0, 0.0));
}

#[test]
fn a_trackpad_scroll_pulls() {
    let mut r = Rig::rows();
    r.app.trackpad_scroll(FROM, &[(0.0, 60.0); 3], (0.0, 0.0));
    assert_eq!(r.asked.get(), 1);
    r.app.settle();
    r.app.trackpad_scroll(FROM, &[(0.0, 60.0); 2], (0.0, 0.0));
    r.app.settle();
    assert_eq!((r.asked.get(), r.hangs()), (1, None), "too short");
}

#[test]
fn wheel_steps_never_trigger() {
    let mut r = Rig::rows();
    for _ in 0..20 {
        r.app.wheel(FROM, (0.0, 120.0));
        assert_eq!(r.hangs(), None);
    }
    r.app.assert_at_rest();
    assert_eq!((r.asked.get(), r.offset()), (0, 0.0));
}

#[test]
fn an_empty_list_can_be_pulled() {
    let mut r = Rig::of(false, |p| p.list(0));
    r.pull(170.0);
    assert!(r.hangs().is_some(), "the circle shows");
    r.lift(170.0);
    assert_eq!(r.asked.get(), 1);
    // It shows still when content shorter than the view is held dragged past its end.
    let mut r = Rig::of(true, |p| p.list(1));
    r.app.frame();
    r.touch(PointerPhase::Down, 800.0);
    for y in [780.0, 400.0, 0.0] {
        r.touch(PointerPhase::Move, y);
        r.app.frame();
    }
    assert!(r.offset() > 100.0, "past the end: {}", r.offset());
    assert!(r.hangs_at(REFRESH_TRIGGER_DP), "{:?}", r.hangs());
}

#[test]
fn a_sideways_view_ignores_its_refresh() {
    let mut r = Rig::of(false, |p| p.rows().horizontal().refresh(p.refresh()));
    assert!(!r.app.shows(&action()));
    r.app.drag((100.0, 200.0), (380.0, 200.0), 8);
    r.app.settle();
    assert_eq!(r.asked.get(), 0);
}

/// What `on_refresh` creates outlives the touches after it: the timer it sets fires.
#[test]
fn a_timer_of_on_refresh_survives_touches() {
    let fired = Rc::new(Cell::new(false));
    let f = fired.clone();
    let mut r = Rig::of(false, move |p| {
        let start = move || {
            let f = f.clone();
            framebind_core::after(500, move || f.set(true));
        };
        p.rows().refresh(refresh(start))
    });
    r.pull(170.0);
    r.lift(170.0);
    r.app.drag((200.0, 600.0), (200.0, 400.0), 4);
    r.app.advance_ms(700);
    r.app.frame();
    assert!(fired.get());
}

#[test]
fn refresh_action_calls_the_app_once() {
    for list in [false, true] {
        let mut r = Rig::of(false, move |p| -> Box<dyn View> {
            if list {
                Box::new(p.list(100))
            } else {
                Box::new(p.rows().refresh(p.refresh()))
            }
        });
        assert!(r.app.accessibility_action(&action(), Action::Click));
        assert_eq!(r.asked.get(), 1, "list: {list}");
    }
}

#[test]
fn refresh_action_absent_while_refreshing() {
    let mut r = Rig::rows();
    let stale = r.app.node(&action()).id;
    r.run(true);
    r.app.frame();
    assert!(!r.app.shows(&action()));
    let sent = r
        .app
        .app_mut()
        .accessibility_action(framebind_test::accesskit::ActionRequest {
            action: Action::Click,
            target_tree: framebind_test::accesskit::TreeId::ROOT,
            target_node: stale,
            data: None,
        });
    assert_eq!((sent, r.asked.get()), (false, 0), "an old request");
    r.run(false);
    r.app.settle();
    assert!(r.app.shows(&action()), "back once it ended");
}

#[test]
fn the_label_names_action_and_spinner() {
    let mut r = Rig::of(false, |p| p.rows().refresh(p.refresh().label("Nachladen")));
    assert!(
        r.app
            .shows(&Finder::label("Nachladen").and_role(Role::Button))
    );
    r.run(true);
    r.app.settle();
    let spinner = Finder::label("Nachladen").and_role(Role::ProgressIndicator);
    assert!(r.app.shows(&spinner));
}

// The indicator.

#[test]
fn indicator_follows_pull_and_grows() {
    let mut r = Rig::rows();
    // The longest reach of the arrow's lines from the circle's middle, and their ink.
    let arrow = |r: &Rig| {
        let lines = testing::instances(r.app.scene()).lines;
        (lines.len(), lines.last().map(|l| l.color))
    };
    r.pull(60.0);
    let circle = r.circle().expect("drawn");
    let middle = (circle.bounds[0] + circle.bounds[2] / 2.0) / SCALE;
    assert!((middle - VIEWPORT_DP.0 / 2.0).abs() < 0.5, "centred");
    assert_eq!(arrow(&r).0, 0, "the first 40 percent show no arrow");
    r.pull_on(120.0);
    let c = default_theme(false).colors;
    assert_eq!(arrow(&r).1, Some(to_linear_premul(c.on_surface_muted)));
    assert!(r.hangs_at(60.0));
    r.pull_on(162.0);
    assert_eq!(arrow(&r).1, Some(to_linear_premul(c.primary)), "armed");
    r.pull_on(150.0);
    assert_eq!(arrow(&r).1, Some(to_linear_premul(c.on_surface_muted)));
}

#[test]
fn refreshing_shows_the_spinner_at_rest_spot() {
    let mut r = Rig::rows();
    r.pull(200.0);
    r.lift(200.0);
    r.run(true);
    r.app.settle();
    assert!(r.hangs_at(REFRESH_TRIGGER_DP), "{:?}", r.hangs());
    assert!(r.app.shows(&turning()));
    // It stays under the top of the view while the content scrolls.
    let offset = r.offset;
    r.app.update(|| offset.set(1_500.0));
    r.app.frame();
    assert!(r.hangs_at(REFRESH_TRIGGER_DP), "{:?}", r.hangs());
}

#[test]
fn a_running_refresh_shows_from_the_start() {
    let r = Rig::of(true, |p| p.list(100));
    assert!(r.hangs_at(REFRESH_TRIGGER_DP), "{:?}", r.hangs());
}

#[test]
fn spinner_steps_touch_no_heap() {
    let mut r = Rig::of(true, |p| p.list(100));
    // The first steps warm the scene's room.
    r.app.frames(30);
    let mut drawn = 0;
    let mut ops = Vec::new();
    // Two seconds of a 60 Hz display: the spinner steps 8 times a second.
    for _ in 0..120 {
        let app = &mut r.app;
        let (drew, count) = heap::count(|| app.frame());
        drawn += u32::from(drew);
        ops.push(count);
    }
    assert!((15..=17).contains(&drawn), "{drawn} frames in two seconds");
    assert_eq!(ops.iter().sum::<u64>(), 0, "{ops:?}");
}

#[test]
fn indicator_slides_out_when_done() {
    let mut r = Rig::of(true, |p| p.list(100));
    r.run(false);
    let mut last = r.hangs().expect("still there");
    let mut frames = 0;
    while let Some(at) = {
        r.app.frame();
        r.hangs()
    } {
        assert!(at <= last, "only upwards: {at} after {last}");
        (last, frames) = (at, frames + 1);
        assert!(frames < 60, "it goes within a second");
    }
    assert!(frames > 5, "it moved out, in {frames} frames");
    r.app.settle();
    r.app.assert_at_rest();
}

#[test]
fn reduce_motion_hides_it_at_once() {
    let mut r = Rig::of(true, |p| p.list(100));
    r.app.app_mut().set_reduce_motion(true);
    r.run(false);
    r.app.frame();
    assert_eq!(r.hangs(), None);
    // The finger still moves it; the release and a refresh put it in place at once.
    r.pull(100.0);
    assert!(r.hangs_at(50.0), "{:?}", r.hangs());
    r.lift(100.0);
    r.app.frame();
    assert_eq!(r.hangs(), None);
    r.run(true);
    r.app.frame();
    assert!(r.hangs_at(REFRESH_TRIGGER_DP), "{:?}", r.hangs());
}

#[test]
fn hidden_indicator_builds_nothing() {
    let mut r = Rig::rows();
    let before = r.app.counts();
    r.pull(170.0);
    let during = r.app.counts();
    assert!(during.live_elements >= before.live_elements + 3);
    r.lift(170.0);
    r.app.settle();
    assert_eq!(r.app.counts().live_elements, before.live_elements);
    assert_eq!(
        r.app.counts().live_reactive_nodes,
        before.live_reactive_nodes
    );
    // What the refresh adds to a view at rest: its strip, with nothing in it.
    let plain = Rig::of(false, |p| p.rows()).app.counts();
    assert_eq!(before.live_elements, plain.live_elements + 1);
}

#[test]
fn indicator_reads_theme_roles_in_dark() {
    let mut r = Rig::of(true, |p| p.list(100));
    for dark in [false, true] {
        r.app.app_mut().set_system_dark(dark);
        r.app.settle_within(4);
        let theme = default_theme(dark);
        let Material::Solid(sheet) = theme.materials.sheet else {
            panic!("the default look's sheet is solid");
        };
        let circle = r.circle().expect("drawn");
        assert_eq!(circle.fill, to_linear_premul(theme.colors.get(sheet)));
        let dots = testing::instances(r.app.scene()).quads;
        let primary = to_linear_premul(theme.colors.primary);
        assert!(dots.iter().any(|q| q.fill == primary), "dark: {dark}");
    }
    assert_eq!(r.asked.get(), 0);
}

#[test]
fn indicator_passes_touches_through() {
    let mut r = Rig::of(true, |p| p.list(100));
    let c = r.circle().expect("drawn").bounds;
    let middle = ((c[0] + c[2] / 2.0) / SCALE, (c[1] + c[3] / 2.0) / SCALE);
    r.app.tap_at(middle.0, middle.1);
    assert_eq!(r.taps.get(), 1, "the row under it");
}

#[test]
fn indicator_starts_under_the_top_inset() {
    let mut r = Rig::of(true, |p| {
        let inset = signal(ContentInset::new(100.0, 0.0));
        p.list(100).content_inset(inset)
    });
    assert!(r.hangs_at(100.0 + REFRESH_TRIGGER_DP), "{:?}", r.hangs());
    r.run(false);
    r.app.settle();
    r.pull(30.0);
    let circle = r.circle().expect("drawn");
    assert!(
        (circle.clip[1] - 100.0 * SCALE).abs() < 0.5,
        "cut off at the bar's edge: {:?}",
        circle.clip
    );
}

/// The quads painted after the circle, at the end of the last frame.
fn after_circle(app: &TestApp) -> Vec<QuadInstance> {
    let circle = circles(app).pop().expect("the circle is drawn");
    let quads = testing::instances(app.scene()).quads;
    let at = quads
        .iter()
        .rposition(|q| q.bounds == circle.bounds)
        .expect("there");
    quads[at + 1..].to_vec()
}

#[test]
fn dialog_snackbar_and_pushed_page_cover_indicator() {
    let whole = |q: &QuadInstance| {
        q.bounds[2] >= VIEWPORT_DP.0 * SCALE - 1.0 && q.bounds[3] >= VIEWPORT_DP.1 * SCALE - 1.0
    };
    let slot: Slot<Signal<bool>> = Rc::default();
    let keep = slot.clone();
    let mut r = Rig::of(true, move |p| {
        let open = signal(false);
        keep.set(Some(open));
        let body = text("It cannot be undone.");
        let screen = column((
            p.list(100),
            dialog(open, "Delete?", body).button("OK", || {}),
        ));
        snackbar_host(screen.grow(1.0))
    });
    r.app.update(|| {
        show_snackbar("Saved");
    });
    r.app.frame();
    let snackbar = to_linear_premul(default_theme(false).colors.get(snackbar_role()));
    assert!(
        after_circle(&r.app).iter().any(|q| q.fill == snackbar),
        "the snackbar paints after it"
    );
    let open = slot.get().expect("built");
    r.app.update(|| open.set(true));
    r.app.settle();
    assert!(
        after_circle(&r.app).iter().any(whole),
        "the scrim covers the window after it"
    );

    let slot: Slot<crate::Navigator> = Rc::default();
    let keep = slot.clone();
    let mut r = Rig::of(true, move |p| {
        let p = p.clone();
        let (nav, view) = navigator(move |_| p.list(100));
        keep.set(Some(nav));
        view
    });
    let nav = slot.get().expect("built");
    r.app.update(|| {
        nav.push(|| {
            |cx: &mut BuildCx| {
                let source = theme_source(cx);
                let e = cx.element();
                cx.bind_visual(e, move || {
                    framebind_core::Visual::default().background(source.get().colors.background)
                });
                e
            }
        });
    });
    let mut over = 0;
    for _ in 0..60 {
        r.app.frame();
        if r.circle().is_none() {
            break;
        }
        // The page's own background, as soon as part of it is in view.
        over += usize::from(!after_circle(&r.app).is_empty());
    }
    assert!(over > 0, "the page slides in over it");
    r.app.settle();
    assert_eq!(r.hangs(), None, "a covered page draws nothing");
}

/// The role of the snackbar's fill in the default look.
fn snackbar_role() -> crate::ColorRole {
    match default_theme(false).materials.snackbar {
        Material::Solid(role) => role,
        _ => panic!("the default look's snackbar is solid"),
    }
}

// What it costs.

/// The heap operations of a pull's move and its frame.
const PULL_FRAME_OPS: u64 = 0;
/// The release that asks for a refresh the app starts, and the frame after it: the action's
/// name goes, and the spinner is built in the arrow's place.
const TRIGGER_OPS: u64 = 91;
/// The frame in which the indicator is gone: its window, circle and arrow are dropped.
const GONE_FRAME_OPS: u64 = 75;

/// The heap operations of a move of 2 dp and its frame, after ten such moves from `dp` dp on.
fn move_ops(r: &mut Rig, dp: f32) -> u64 {
    r.pull(dp);
    for n in 1..=10_u8 {
        r.pull_on(dp + 2.0 * f32::from(n));
    }
    let (_, ops) = heap::count(|| r.pull_on(dp + 22.0));
    ops
}

#[test]
fn pull_frames_cost_a_plain_drags() {
    assert!(heap::is_installed(), "the counting allocator counts");
    let mut plain = Rig::of(false, |p| p.rows());
    let stretched = move_ops(&mut plain, 100.0);
    assert!(plain.offset() < 0.0, "a stretch past the edge");
    let pulled = move_ops(&mut Rig::rows(), 100.0);
    assert_eq!((pulled, stretched), (PULL_FRAME_OPS, PULL_FRAME_OPS));
}

/// A drag of a view with a refresh, away from its top, costs what one without costs.
#[test]
fn a_hidden_refresh_adds_nothing_to_scrolls() {
    let scrolled = |mut r: Rig| {
        let offset = r.offset;
        r.app.update(|| offset.set(1_000.0));
        r.app.frame();
        let ops = move_ops(&mut r, 100.0);
        assert!(r.offset() > 0.0);
        ops
    };
    let plain = scrolled(Rig::of(false, |p| p.rows()));
    assert_eq!(scrolled(Rig::rows()), plain);
}

#[test]
fn trigger_frame_costs_its_pinned_count() {
    let mut r = Rig::of(false, |p| {
        let running = p.running;
        let runs = refresh(move || running.set(true)).refreshing(move || running.get());
        p.rows().refresh(runs)
    });
    r.pull(170.0);
    r.app.frames(10);
    let (_, ops) = heap::count(|| {
        r.touch(PointerPhase::Up, FROM.1 + CLAIM_DP + 170.0);
        r.app.frame();
    });
    assert!(r.app.shows(&turning()));
    assert_eq!(ops, TRIGGER_OPS);
}

#[test]
fn refresh_end_frames_cost_their_pinned_count() {
    let mut r = Rig::of(true, |p| p.list(100));
    r.run(false);
    r.app.frame();
    let mut moving = Vec::new();
    loop {
        let (_, ops) = heap::count(|| r.app.frame());
        if r.hangs().is_none() {
            assert_eq!(ops, GONE_FRAME_OPS);
            break;
        }
        moving.push(ops);
    }
    assert!(moving.len() > 5, "{moving:?}");
    // The first frames grow the scene's room for the arrow's lines.
    assert_eq!(moving[3..].iter().sum::<u64>(), 0, "{moving:?}");
}

#[test]
fn pull_return_ends_at_rest() {
    let mut r = Rig::rows();
    r.pull(100.0);
    r.lift(100.0);
    r.app.settle();
    assert_eq!(r.hangs(), None);
    r.app.assert_at_rest();
    r.app.assert_steady();
    // A finger held still asks for no frame either.
    r.pull(100.0);
    r.app.settle();
    assert!(r.hangs_at(50.0));
}
