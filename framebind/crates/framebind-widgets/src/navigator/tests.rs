//! The navigator driven through an `App`: pushes, pops, predictive back in any order, and
//! input while screens move. Positions are read from the painted quads (1 px per dp).

use framebind_core::testing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BackEdge, BackEvent, BuildCx, EditBuffer, ElementId, ImeEdit, LayoutStyle,
    PlatformRequest, PointerEvent, PointerPhase, Rgba, Signal, TextPainter, View, Visual,
    on_cleanup, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_test::heap;
use framebind_text::Font;

use super::{DIM, Look, Stack, UNDER_SHIFT};
use crate::{Navigator, default_theme, navigator, navigator_with_blended_dim};

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const W: f32 = 400.0;
const H: f32 = 800.0;
const FRAME_NS: i64 = 16_666_667;
const RED: Rgba = Rgba(200, 0, 0, 255);
const GREEN: Rgba = Rgba(0, 200, 0, 255);
const BLUE: Rgba = Rgba(0, 0, 200, 255);

type Log = Rc<RefCell<Vec<String>>>;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// A screen that fills the navigator with `color` and logs its taps. Sets `dropped` when its
/// scope is disposed.
fn screen(
    name: &'static str,
    color: Rgba,
    log: &Log,
    dropped: Option<Rc<Cell<bool>>>,
) -> Box<dyn View> {
    let log = log.clone();
    Box::new(move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || Visual::default().background(color));
        cx.on_tap(e, move || log.borrow_mut().push(format!("tap {name}")));
        if let Some(d) = dropped {
            on_cleanup(move || d.set(true));
        }
        e
    })
}

/// One painted quad.
struct Quad {
    /// x, y, w, h.
    bounds: [f32; 4],
    radii: [f32; 4],
    /// Linear premultiplied, as the scene darkened it.
    fill: [f32; 4],
}

/// What a frame painted.
struct Drawn {
    quads: Vec<Quad>,
    wants_next: bool,
}

/// The factor `k` in (0, 1] when `fill` is `c`'s linear premultiplied colour with its red,
/// green and blue times `k` and its alpha as it is: how the scene draws `c` under a darken.
fn dark_factor(fill: [f32; 4], c: Rgba) -> Option<f32> {
    let plain = to_linear_premul(c);
    if fill[3] != plain[3] {
        return None;
    }
    let mut factor: Option<f32> = None;
    for i in 0..3 {
        if plain[i] == 0.0 {
            if fill[i] != 0.0 {
                return None;
            }
            continue;
        }
        let k = fill[i] / plain[i];
        if !(k > 0.0 && k <= 1.0 + 1e-5) || factor.is_some_and(|f| (f - k).abs() > 1e-5) {
            return None;
        }
        factor = Some(k.min(1.0));
    }
    factor
}

impl Drawn {
    /// The x of the quad filled with `c` (darkened or not), or None when it is not painted.
    fn x(&self, c: Rgba) -> Option<f32> {
        let found: Vec<f32> = self
            .quads
            .iter()
            .filter(|q| dark_factor(q.fill, c).is_some())
            .map(|q| q.bounds[0])
            .collect();
        assert!(found.len() <= 1, "one quad per screen color: {found:?}");
        found.first().copied()
    }

    /// The dims drawn: the x and the amount `1 − k` of each screen colour painted darkened.
    /// The dim is in the colour of the page below, not in a black quad over it.
    fn dims(&self) -> Vec<(f32, f32)> {
        let screens = [RED, GREEN, BLUE];
        self.quads
            .iter()
            .flat_map(|q| {
                screens
                    .iter()
                    .filter_map(|&c| dark_factor(q.fill, c))
                    .filter(|&k| k < 0.999)
                    .map(move |k| (q.bounds[0], 1.0 - k))
            })
            .collect()
    }
}

struct Fixture {
    app: App,
    nav: Navigator,
    log: Log,
    now: i64,
    /// How many times the root screen was built.
    root_builds: Rc<Cell<u32>>,
    /// Set when the root screen's scope is disposed.
    root_dropped: Rc<Cell<bool>>,
    /// A signal made inside the root screen, holding 7.
    root_state: Rc<Cell<Option<Signal<u32>>>>,
}

/// A 400 × 800 dp navigator whose root screen is red, settled.
fn fixture() -> Fixture {
    let log: Log = Rc::default();
    let slot: Rc<Cell<Option<Navigator>>> = Rc::default();
    let root_builds: Rc<Cell<u32>> = Rc::default();
    let root_dropped: Rc<Cell<bool>> = Rc::default();
    let root_state: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let (l, s) = (log.clone(), slot.clone());
    let (builds, dropped, state) = (
        root_builds.clone(),
        root_dropped.clone(),
        root_state.clone(),
    );
    let mut app = App::new(painter(), move || {
        let (nav, view) = navigator(move |_| {
            builds.set(builds.get() + 1);
            let inner = screen("A", RED, &l, Some(dropped.clone()));
            let state = state.clone();
            move |cx: &mut BuildCx| {
                state.set(Some(signal(7_u32)));
                inner.build(cx)
            }
        });
        s.set(Some(nav));
        view
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    let mut f = Fixture {
        app,
        nav: slot.get().expect("built"),
        log,
        now: 0,
        root_builds,
        root_dropped,
        root_state,
    };
    f.settle();
    f
}

impl Fixture {
    /// The next frame, painted whether or not anything changed.
    fn draw(&mut self) -> Drawn {
        self.now += FRAME_NS;
        self.app.repaint_all();
        let frame = self.app.frame(self.now).expect("invalidated");
        Drawn {
            quads: testing::instances(&frame.scene)
                .quads
                .iter()
                .map(|q| Quad {
                    bounds: q.bounds,
                    radii: q.radii,
                    fill: q.fill,
                })
                .collect(),
            wants_next: frame.wants_next,
        }
    }

    /// Frames until none is wanted; returns every one drawn.
    fn settle(&mut self) -> Vec<Drawn> {
        let mut frames = Vec::new();
        for _ in 0..600 {
            let d = self.draw();
            let more = d.wants_next;
            frames.push(d);
            if !more {
                return frames;
            }
        }
        panic!("never settled");
    }

    fn push(&mut self, name: &'static str, color: Rgba, dropped: Option<Rc<Cell<bool>>>) {
        let (nav, log) = (self.nav, self.log.clone());
        self.app
            .update(move || nav.push(move || screen(name, color, &log, dropped)));
    }

    fn pop(&mut self) -> bool {
        let nav = self.nav;
        self.app.update(move || nav.pop())
    }

    fn depth(&mut self) -> usize {
        let nav = self.nav;
        self.app.update(move || nav.depth())
    }

    fn can_pop(&mut self) -> bool {
        let nav = self.nav;
        self.app.update(move || nav.can_pop().get_untracked())
    }

    fn tap(&mut self, x: f32, y: f32) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            self.app
                .pointer(PointerEvent::touch(phase, 0, x, y, self.now));
        }
    }

    fn taps(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// The resting state: only `top` is painted, at 0, with no dim.
fn assert_rest(d: &Drawn, top: Rgba, hidden: &[Rgba]) {
    assert_eq!(d.x(top), Some(0.0), "the top screen is in place");
    for &c in hidden {
        assert_eq!(d.x(c), None, "{c:?} is not painted");
    }
    assert!(d.dims().is_empty(), "no dim: {:?}", d.dims());
}

#[test]
fn push_then_pop_disposes_screen_after_animation() {
    let mut f = fixture();
    let (elements, nodes) = (
        AppCounts::of(&f.app).live_elements,
        AppCounts::of(&f.app).live_reactive_nodes,
    );
    assert_rest(&f.draw(), RED, &[]);

    let dropped = Rc::new(Cell::new(false));
    f.push("B", GREEN, Some(dropped.clone()));
    assert_eq!(f.depth(), 2);
    assert!(f.can_pop());
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(xs.len() > 5, "it slides in over several frames: {xs:?}");
    assert!(
        xs.windows(2).all(|w| w[1] <= w[0]),
        "from the end edge: {xs:?}"
    );
    assert!(xs[0] > W / 2.0, "starts near the end edge: {xs:?}");
    // Mid-way, the screen below shows dimmed and shifted towards the start.
    let mid = frames
        .iter()
        .find(|d| d.x(GREEN).is_some_and(|x| x > 100.0 && x < 300.0))
        .expect("a frame mid-way");
    let below = mid.x(RED).expect("the screen below is painted");
    assert!(below < 0.0 && below > -W * 0.25, "{below}");
    let dims = mid.dims();
    assert_eq!(dims.len(), 1, "{dims:?}");
    assert!(
        dims[0].0 == below && dims[0].1 > 0.0 && dims[0].1 <= 0.31,
        "{dims:?}"
    );
    assert_rest(frames.last().expect("frames"), GREEN, &[RED]);

    assert!(f.pop());
    assert_eq!(f.depth(), 1, "the popped screen no longer counts");
    assert!(!f.can_pop());
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(xs.len() > 5, "it slides out over several frames: {xs:?}");
    assert!(
        xs.windows(2).all(|w| w[1] >= w[0]),
        "towards the end edge: {xs:?}"
    );
    assert!(xs.iter().all(|&x| x < W));
    assert!(dropped.get(), "disposed once the exit settled");
    assert_rest(frames.last().expect("frames"), RED, &[GREEN]);
    assert_eq!(
        AppCounts::of(&f.app).live_elements,
        elements,
        "its elements are gone"
    );
    assert_eq!(
        AppCounts::of(&f.app).live_reactive_nodes,
        nodes,
        "its scope is gone"
    );
    assert!(!f.pop(), "the root screen stays");
    // The root screen lived through it all: built once, its scope and state kept.
    assert_eq!(f.root_builds.get(), 1);
    assert!(!f.root_dropped.get());
    let state = f.root_state.get().expect("root built");
    assert_eq!(f.app.update(move || state.get_untracked()), 7);
}

#[test]
fn screen_is_disposed_only_after_its_exit() {
    let mut f = fixture();
    let dropped = Rc::new(Cell::new(false));
    f.push("B", GREEN, Some(dropped.clone()));
    f.settle();
    assert!(f.pop());
    for _ in 0..3 {
        let d = f.draw();
        assert!(d.x(GREEN).is_some(), "still sliding out");
        assert!(!dropped.get(), "alive while it is painted");
    }
    f.settle();
    assert!(dropped.get());
}

#[test]
fn back_on_root_not_handled() {
    let mut f = fixture();
    assert!(!f.app.can_go_back());
    for e in [
        BackEvent::Started {
            edge: BackEdge::Left,
        },
        BackEvent::Progress { fraction: 0.5 },
        BackEvent::Cancelled,
        BackEvent::Invoked,
    ] {
        assert!(!f.app.back(e), "{e:?}");
    }
    assert_eq!(f.depth(), 1);
    assert!(f.app.frame(f.now + FRAME_NS).is_none(), "nothing moved");

    f.push("B", GREEN, None);
    f.settle();
    assert!(f.app.can_go_back());
    assert!(f.app.back(BackEvent::Invoked));
    assert!(
        !f.app.can_go_back(),
        "the screen being popped does not count"
    );
    assert!(
        !f.app.back(BackEvent::Invoked),
        "a second back is the platform's"
    );
    let frames = f.settle();
    assert_rest(frames.last().expect("frames"), RED, &[GREEN]);
    assert_eq!(f.depth(), 1);
}

#[test]
fn predictive_back_progress_then_cancel_restores() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();

    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    let d = f.draw();
    assert_eq!(d.x(GREEN), Some(0.0), "Started alone moves nothing");
    assert_eq!(d.x(RED), Some(-100.0), "the screen below shows, shifted");
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    let d = f.draw();
    // 8% of the width at full progress, towards the end edge for a swipe from the left.
    assert!(close(d.x(GREEN).expect("top"), 16.0), "{:?}", d.x(GREEN));
    assert!(close(d.x(RED).expect("below"), -96.0), "{:?}", d.x(RED));
    assert!(f.app.back(BackEvent::Progress { fraction: 1.0 }));
    assert!(close(f.draw().x(GREEN).expect("top"), 32.0));
    assert!(f.app.back(BackEvent::Progress { fraction: 7.0 }), "clamped");
    assert!(close(f.draw().x(GREEN).expect("top"), 32.0));
    assert!(!f.app.back(BackEvent::Progress { fraction: f32::NAN }));
    assert!(
        close(f.draw().x(GREEN).expect("top"), 32.0),
        "NaN is dropped"
    );

    assert!(f.app.back(BackEvent::Cancelled));
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(xs.len() > 3, "springs back over frames: {xs:?}");
    assert!(xs.windows(2).all(|w| w[1] <= w[0]), "{xs:?}");
    assert_rest(frames.last().expect("frames"), GREEN, &[RED]);
    assert_eq!(f.depth(), 2);
    assert!(f.can_pop());
    f.tap(200.0, 400.0);
    assert_eq!(f.taps(), ["tap B"], "the screen works again");

    // From the right edge it moves towards the start.
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Right
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    let d = f.draw();
    assert!(close(d.x(GREEN).expect("top"), -16.0), "{:?}", d.x(GREEN));
    assert!(f.app.back(BackEvent::Cancelled));
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED]);
    assert!(!f.app.back(BackEvent::Cancelled), "nothing left to cancel");
}

#[test]
fn predictive_back_invoked_pops() {
    let mut f = fixture();
    let dropped = Rc::new(Cell::new(false));
    f.push("B", GREEN, Some(dropped.clone()));
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.6 }));
    let d = f.draw();
    let start = d.x(GREEN).expect("top");
    let below = d.x(RED).expect("below");
    assert!(close(start, 19.2), "{start}");

    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 1);
    assert!(!f.can_pop());
    let frames = f.settle();
    // From where the gesture left it: no jump back to 0, and the one below never jumps.
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(xs[0] >= start - 1e-3, "{start} then {xs:?}");
    assert!(xs.windows(2).all(|w| w[1] >= w[0]), "{xs:?}");
    let below_xs: Vec<f32> = frames.iter().filter_map(|d| d.x(RED)).collect();
    assert!(below_xs[0] >= below - 1e-3, "{below} then {below_xs:?}");
    assert!(below_xs.windows(2).all(|w| w[1] >= w[0]), "{below_xs:?}");
    assert!(dropped.get());
    assert_rest(frames.last().expect("frames"), RED, &[GREEN]);

    // Invoked without Started is a plain pop.
    f.push("C", BLUE, None);
    f.settle();
    assert!(f.app.back(BackEvent::Invoked));
    assert_rest(f.settle().last().expect("frames"), RED, &[BLUE]);

    // Progress without Started counts as a start from the left edge.
    f.push("C", BLUE, None);
    f.settle();
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(close(f.draw().x(BLUE).expect("top"), 16.0));
    assert!(f.app.back(BackEvent::Invoked));
    assert_rest(f.settle().last().expect("frames"), RED, &[BLUE]);
    assert_eq!(f.depth(), 1);
}

#[test]
fn back_during_push_animation_is_sane() {
    let mut f = fixture();
    // A gesture during a push: the push carries on, and the back pops from where it is
    // (`back_during_push_reverses_from_where_it_is` checks the motion).
    f.push("B", GREEN, None);
    for _ in 0..3 {
        f.draw();
    }
    let x = f.draw().x(GREEN).expect("sliding in");
    assert!(x > 0.0 && x < W, "{x}");
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    let x1 = f.draw().x(GREEN).expect("still sliding in");
    assert!(x1 > 0.0 && x1 < x, "no snap: {x} then {x1}");
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    f.draw();
    assert!(f.app.back(BackEvent::Invoked));
    assert_rest(f.settle().last().expect("frames"), RED, &[GREEN]);
    assert_eq!(f.depth(), 1);

    // A plain back during a push: in, then out, never stuck half-way.
    f.push("B", GREEN, None);
    f.draw();
    f.draw();
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 1);
    let frames = f.settle();
    assert_rest(frames.last().expect("frames"), RED, &[GREEN]);

    // Two backs in a row: the second pops the next screen while the first still slides out.
    f.push("B", GREEN, None);
    f.push("C", BLUE, None);
    f.settle();
    assert_eq!(f.depth(), 3);
    assert!(f.app.back(BackEvent::Invoked));
    f.draw();
    f.draw();
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 1);
    assert!(!f.app.back(BackEvent::Invoked), "nothing more to pop");
    assert_rest(f.settle().last().expect("frames"), RED, &[GREEN, BLUE]);

    // A push during a pop drops the screen sliding out at once.
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.pop());
    f.draw();
    f.push("C", BLUE, None);
    let d = f.draw();
    assert_eq!(d.x(GREEN), None, "the popped screen is gone");
    assert_eq!(f.depth(), 2);
    assert_rest(f.settle().last().expect("frames"), BLUE, &[RED, GREEN]);

    // A cancel with no gesture, and a progress after the pop, change nothing.
    assert!(!f.app.back(BackEvent::Cancelled));
    assert!(f.app.back(BackEvent::Invoked));
    assert!(!f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert_rest(f.settle().last().expect("frames"), RED, &[BLUE]);
}

#[test]
fn input_ignored_on_exiting_screen() {
    let mut f = fixture();
    // While B slides in, it takes input once it has been on the stack for 150 ms (not at
    // once: `double_tap_during_push_slide_misses_the_new_screen`); the screen below does
    // not.
    f.push("B", GREEN, None);
    for _ in 0..10 {
        f.draw();
    }
    let x = f.draw().x(GREEN).expect("sliding in");
    assert!(x > 20.0 && x < W - 20.0, "{x}");
    f.tap(x + 10.0, 400.0);
    assert_eq!(f.taps(), ["tap B"], "the entering screen takes input");
    f.tap(x - 10.0, 400.0);
    assert!(f.taps().is_empty(), "the covered screen ignores it");
    f.settle();

    // While B slides out, it ignores input; the screen it uncovers takes it.
    assert!(f.pop());
    for _ in 0..4 {
        f.draw();
    }
    let x = f.draw().x(GREEN).expect("sliding out");
    assert!(x > 20.0 && x < W - 20.0, "{x}");
    f.tap(x + 10.0, 400.0);
    assert!(f.taps().is_empty(), "the exiting screen ignores input");
    f.tap(x - 10.0, 400.0);
    assert_eq!(f.taps(), ["tap A"], "the uncovered screen takes it");
}

#[test]
fn width_changes_keep_screens_in_place() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();
    f.app.set_viewport(800, 400, 1.0);
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED]);
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(
        close(f.draw().x(GREEN).expect("top"), 32.0),
        "8% of the new width"
    );
}

#[test]
fn stack_survives_garbage_and_zero_width() {
    let mut s = Stack::new(0);
    // Not laid out yet: no width.
    s.push(1);
    assert!(s.back(BackEvent::Progress { fraction: f32::NAN }));
    assert!(s.back(BackEvent::Progress {
        fraction: f32::INFINITY
    }));
    for dt in [f32::NAN, -5.0, f32::INFINITY, 16.0] {
        s.step(dt);
    }
    assert!(
        s.looks()
            .iter()
            .all(|(_, l)| l.x.is_finite() && l.dim.is_finite())
    );
    assert!(s.back(BackEvent::Invoked));
    for _ in 0..200 {
        s.step(16.0);
    }
    assert_eq!(s.ids(), [0], "the root is all that is left");
    assert_eq!(
        s.looks(),
        [(
            0,
            Look {
                x: 0.0,
                dim: 0.0,
                blocking: false,
                hidden: false,
            }
        )]
    );
}

#[test]
fn dead_handle_is_harmless() {
    let log: Log = Rc::default();
    let handle: Rc<Cell<Option<(Navigator, framebind_core::Scope)>>> = Rc::default();
    let (l, h) = (log.clone(), handle.clone());
    let mut app = App::new(painter(), move || {
        let owner = framebind_core::create_scope(None);
        let (nav, view) = owner.run(|| navigator(move |_| screen("A", RED, &l, None)));
        h.set(Some((nav, owner)));
        view
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    let (nav, owner) = handle.get().expect("built");
    let l = log.clone();
    app.update(move || nav.push(move || screen("B", GREEN, &l, None)));
    let mut now = 0;
    for _ in 0..3 {
        now += FRAME_NS;
        app.frame(now);
    }
    app.update(move || owner.dispose());
    let l = log.clone();
    app.update(move || {
        nav.push(move || screen("C", BLUE, &l, None));
        assert!(!nav.pop());
        assert_eq!(nav.depth(), 0);
    });
    assert!(!app.can_go_back());
    for e in [
        BackEvent::Started {
            edge: BackEdge::Left,
        },
        BackEvent::Progress { fraction: 0.5 },
        BackEvent::Invoked,
    ] {
        assert!(
            !app.back(e),
            "a dead navigator leaves {e:?} to the platform"
        );
    }
    for _ in 0..100 {
        now += FRAME_NS;
        app.repaint_all();
        app.frame(now);
    }
}

/// Pushes B and draws frames until it is about half-way in; returns its x.
fn half_pushed(f: &mut Fixture) -> f32 {
    f.push("B", GREEN, None);
    for _ in 0..60 {
        let x = f.draw().x(GREEN);
        if let Some(x) = x
            && x < W * 0.6
        {
            assert!(x > W * 0.2, "{x}: frames are too far apart for this test");
            return x;
        }
    }
    panic!("never got half-way");
}

#[test]
fn back_during_push_reverses_from_where_it_is() {
    let mut f = fixture();
    let x0 = half_pushed(&mut f);
    let below0 = f.draw().x(RED).expect("the screen below shows");
    assert!(f.app.back(BackEvent::Invoked));
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    // It only ever moves out: no snap in first, no momentum carrying it further in.
    assert!(xs[0] >= x0 - W * 0.1, "no jump: {x0} then {xs:?}");
    assert!(xs.windows(2).all(|w| w[1] >= w[0]), "{xs:?}");
    let below: Vec<f32> = frames.iter().filter_map(|d| d.x(RED)).collect();
    assert!(below[0] >= below0 - W * 0.05, "{below0} then {below:?}");
    assert!(below.windows(2).all(|w| w[1] >= w[0]), "{below:?}");
    assert_rest(frames.last().expect("frames"), RED, &[GREEN]);
    assert_eq!(f.depth(), 1);
}

#[test]
fn predictive_back_during_push_keeps_moving_and_cancels_in() {
    let mut f = fixture();
    let x0 = half_pushed(&mut f);
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    let d = f.draw();
    let x1 = d.x(GREEN).expect("top");
    assert!(x1 > 0.0 && x1 <= x0, "no snap in: {x0} then {x1}");
    assert!(d.x(RED).is_some(), "the screen below shows");
    // The push carries on under the finger.
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    let mut last = f.draw().x(GREEN).expect("top");
    for _ in 0..40 {
        let x = f.draw().x(GREEN).expect("top");
        assert!(x <= last + 1e-3, "{last} then {x}");
        last = x;
    }
    assert!(close(last, 16.0), "in place but for the gesture: {last}");
    assert!(f.app.back(BackEvent::Cancelled));
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(xs.windows(2).all(|w| w[1] <= w[0]), "{xs:?}");
    assert_rest(frames.last().expect("frames"), GREEN, &[RED]);
    assert_eq!(f.depth(), 2);
}

#[test]
fn predictive_back_without_an_edge_only_dims() {
    // A back gesture with no edge (3-button navigation, Android 16): nothing shifts.
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::None
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.7 }));
    let d = f.draw();
    assert_eq!(d.x(GREEN), Some(0.0), "no horizontal shift");
    assert_eq!(d.x(RED), Some(-100.0), "the screen below shows");
    assert_eq!(d.dims().len(), 1, "dimmed: {:?}", d.dims());
    assert!(f.app.back(BackEvent::Invoked));
    assert_rest(f.settle().last().expect("frames"), RED, &[GREEN]);
}

#[test]
fn push_takes_the_focus_from_the_covered_screen() {
    type Made = Rc<Cell<Option<(Navigator, Signal<Option<ElementId>>, Signal<EditBuffer>)>>>;
    let made: Made = Rc::default();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let buffer = signal(EditBuffer::new("abc"));
        let (nav, view) = navigator(move |_| crate::text_field(buffer));
        move |cx: &mut BuildCx| {
            m.set(Some((nav, cx.env().focus, buffer)));
            view.build(cx)
        }
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    app.frame(0).expect("first frame");
    let (nav, focus, buffer) = made.get().expect("built");
    // Focus the field at the top of the root screen and type.
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        app.pointer(PointerEvent::touch(phase, 0, 100.0, 24.0, FRAME_NS));
    }
    app.frame(2 * FRAME_NS);
    assert!(app.update(move || focus.get_untracked()).is_some());
    app.take_requests();
    assert!(app.ime_edit(ImeEdit::Commit {
        text: "d".into(),
        cursor: 1,
    }));

    // A screen pushed over it takes the focus away, and the keyboard hides: typing can no
    // longer reach the covered field.
    app.update(move || nav.push(|| |cx: &mut BuildCx| cx.element()));
    assert_eq!(app.update(move || focus.get_untracked()), None);
    assert!(
        app.take_requests().contains(&PlatformRequest::HideKeyboard),
        "the keyboard hides"
    );
    assert!(!app.ime_edit(ImeEdit::Commit {
        text: "e".into(),
        cursor: 1,
    }));
    assert_eq!(
        app.update(move || buffer.with(|b| b.text().to_owned())),
        "abcd"
    );
}

#[test]
fn push_mid_gesture_ignores_the_rest_of_it() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(close(f.draw().x(GREEN).expect("top"), 16.0));

    // A push lands while the finger is still on the back gesture: the rest of that gesture
    // belongs to B, not to C, and is swallowed (not left to the platform).
    f.push("C", BLUE, None);
    assert!(f.app.back(BackEvent::Progress { fraction: 0.9 }));
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 3, "C stays");
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(BLUE)).collect();
    assert!(
        xs.windows(2).all(|w| w[1] <= w[0]),
        "C only slides in: {xs:?}"
    );
    assert_rest(frames.last().expect("frames"), BLUE, &[RED, GREEN]);

    // The next gesture is a new one, and works.
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(close(f.draw().x(BLUE).expect("top"), 16.0));
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 2);
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED, BLUE]);
}

#[test]
fn pop_mid_gesture_ignores_the_rest_of_it() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.push("C", BLUE, None);
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    f.draw();

    // The app pops C itself while the finger is on the gesture: the gesture was for C, so
    // it must not shift or pop B.
    assert!(f.pop());
    assert!(f.app.back(BackEvent::Progress { fraction: 0.8 }));
    f.draw();
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 2, "B stays");
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED, BLUE]);

    // A plain back afterwards is a new one, and pops B.
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 1);
    assert_rest(f.settle().last().expect("frames"), RED, &[GREEN]);

    // Popped down to the root mid-gesture: the end of the gesture is swallowed, not handed
    // to the platform (which would leave the app), and nothing moves.
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Right
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(f.pop());
    assert!(f.app.back(BackEvent::Progress { fraction: 0.6 }));
    assert!(f.app.back(BackEvent::Cancelled));
    assert_eq!(f.depth(), 1);
    assert_rest(f.settle().last().expect("frames"), RED, &[GREEN]);
    // The gesture is over: the root's back is the platform's again.
    assert!(!f.app.back(BackEvent::Invoked));
}

/// Pushes B, settles, and holds a predictive back from the left at half progress.
fn held_back(f: &mut Fixture) {
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    let d = f.draw();
    assert!(close(d.x(GREEN).expect("top"), 16.0), "{:?}", d.x(GREEN));
    assert!(!d.wants_next, "the finger holds it: no frames");
}

#[test]
fn unended_gesture_is_cleared_by_the_next_touch() {
    let mut f = fixture();
    held_back(&mut f);
    // The host never sent Cancelled or Invoked; a touch on the app means the gesture is over.
    f.tap(200.0, 400.0);
    assert_eq!(f.taps(), ["tap B"]);
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED]);
    assert_eq!(f.depth(), 2);
    // A later back is an ordinary one.
    assert!(f.app.back(BackEvent::Invoked));
    assert_rest(f.settle().last().expect("frames"), RED, &[GREEN]);
}

#[test]
fn unended_gesture_is_cleared_in_the_background() {
    let mut f = fixture();
    held_back(&mut f);
    f.app.set_foreground(false);
    f.app.set_foreground(true);
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED]);
    assert_eq!(f.depth(), 2);
}

#[test]
fn unended_gesture_is_cleared_after_a_timeout() {
    let mut f = fixture();
    held_back(&mut f);
    // Four seconds of silence: still held (a finger may rest).
    f.now += 4_000 * 1_000_000;
    assert!(close(f.draw().x(GREEN).expect("top"), 16.0));
    // Each back event restarts the wait.
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    f.draw();
    f.now += 4_000 * 1_000_000;
    assert!(close(f.draw().x(GREEN).expect("top"), 16.0));
    // Five seconds after the last event, it is dropped.
    f.now += 1_100 * 1_000_000;
    f.draw();
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED]);
    assert_eq!(f.depth(), 2);
}

#[test]
fn double_tap_during_push_slide_misses_the_new_screen() {
    let mut f = fixture();
    // The first tap of a double tap pushes B; the second lands where B is sliding in.
    f.tap(390.0, 400.0);
    assert_eq!(f.taps(), ["tap A"]);
    f.push("B", GREEN, None);
    let mut x = W;
    for _ in 0..3 {
        x = f.draw().x(GREEN).unwrap_or(W);
    }
    assert!(x < 380.0, "B is under the second tap: {x}");
    f.tap(390.0, 400.0);
    assert!(f.taps().is_empty(), "B ignores input for its first 150 ms");
    // Its shield does not show: B is not dimmed.
    assert!(f.draw().dims().iter().all(|&(dx, _)| dx < 0.0));
    // Past 150 ms it takes input, still sliding in.
    for _ in 0..7 {
        x = f.draw().x(GREEN).expect("sliding in");
    }
    assert!(x > 0.0, "{x}");
    f.tap(390.0, 400.0);
    assert_eq!(f.taps(), ["tap B"]);
}

#[test]
fn interrupted_gesture_outlives_the_timeout() {
    let mut f = fixture();
    held_back(&mut f);
    // A push mid-gesture, then the finger holds still for over 5 s.
    f.push("C", BLUE, None);
    f.settle();
    f.now += 5_100 * 1_000_000;
    f.draw();
    f.settle();
    // The late end is still the old gesture's: swallowed, C stays.
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 3);
    assert_rest(f.settle().last().expect("frames"), BLUE, &[RED, GREEN]);
    // That end closed it: the next back is an ordinary one.
    assert!(f.app.back(BackEvent::Invoked));
    assert_eq!(f.depth(), 2);
}

#[test]
fn timed_out_gesture_resumes_from_its_edge() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Right
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(close(f.draw().x(GREEN).expect("top"), -16.0));
    f.now += 5_100 * 1_000_000;
    f.draw();
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED]);
    // The host resumes the same gesture: it still comes from the right edge.
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    let x = f.draw().x(GREEN).expect("top");
    assert!(close(x, -16.0), "towards the start: {x}");
    assert!(f.app.back(BackEvent::Cancelled));
    assert_rest(f.settle().last().expect("frames"), GREEN, &[RED]);
    // After an end, a Progress with no Started is from the left again.
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(close(f.draw().x(GREEN).expect("top"), 16.0));
}

#[test]
fn dropped_gesture_frees_its_timer() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();
    let nodes = AppCounts::of(&f.app).live_reactive_nodes;
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    f.draw();
    f.tap(200.0, 400.0);
    f.settle();
    assert_eq!(
        AppCounts::of(&f.app).live_reactive_nodes,
        nodes,
        "the timeout went with it"
    );
}

#[test]
fn push_or_pop_mid_gesture_frees_its_timer() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();
    let with_b = AppCounts::of(&f.app).live_reactive_nodes;
    f.push("C", BLUE, None);
    f.settle();
    let with_c = AppCounts::of(&f.app).live_reactive_nodes;
    assert!(f.pop());
    f.settle();
    assert_eq!(AppCounts::of(&f.app).live_reactive_nodes, with_b);

    // A push mid-gesture: the gesture's timeout goes with it.
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    f.draw();
    f.push("C", BLUE, None);
    f.settle();
    assert_eq!(AppCounts::of(&f.app).live_reactive_nodes, with_c, "push");
    assert!(
        f.app.back(BackEvent::Cancelled),
        "the interrupted end is swallowed"
    );

    // A pop mid-gesture too.
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    f.draw();
    assert!(f.pop());
    f.settle();
    assert_eq!(AppCounts::of(&f.app).live_reactive_nodes, with_b, "pop");
}

/// A navigator whose red root screen pushes a blue screen `B` with the handle
/// the navigator hands it, on a tap. Also the handle the root received, kept by the test.
fn handle_fixture() -> (Fixture, Rc<Cell<Option<Navigator>>>) {
    let log: Log = Rc::default();
    let slot: Rc<Cell<Option<Navigator>>> = Rc::default();
    let received: Rc<Cell<Option<Navigator>>> = Rc::default();
    let root_builds: Rc<Cell<u32>> = Rc::default();
    let (l, s, r, builds) = (
        log.clone(),
        slot.clone(),
        received.clone(),
        root_builds.clone(),
    );
    let mut app = App::new(painter(), move || {
        let (nav, view) = navigator(move |nav: Navigator| {
            builds.set(builds.get() + 1);
            r.set(Some(nav));
            let l = l.clone();
            move |cx: &mut BuildCx| {
                let e = screen("A", RED, &l, None).build(cx);
                let l = l.clone();
                cx.on_tap(e, move || {
                    let l = l.clone();
                    nav.push(move || screen("B", BLUE, &l, None));
                });
                e
            }
        });
        s.set(Some(nav));
        view
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    let mut f = Fixture {
        app,
        nav: slot.get().expect("built"),
        log,
        now: 0,
        root_builds,
        root_dropped: Rc::default(),
        root_state: Rc::default(),
    };
    f.settle();
    (f, received)
}

#[test]
fn the_root_screen_pushes_with_its_handle() {
    let (mut f, _) = handle_fixture();
    assert_rest(&f.draw(), RED, &[BLUE]);
    f.tap(W / 2.0, H / 2.0);
    assert_eq!(f.depth(), 2, "the root's tap pushed");
    f.settle();
    assert_rest(&f.draw(), BLUE, &[RED]);
}

#[test]
fn the_root_handle_is_the_returned_handle() {
    let (mut f, received) = handle_fixture();
    let handed = received.get().expect("the root was built");
    f.push("C", GREEN, None);
    let seen = f.app.update(move || handed.depth());
    assert_eq!(seen, 2, "the handed handle sees the returned one's push");
    assert!(f.app.update(move || handed.pop()), "and pops it");
    assert_eq!(f.depth(), 1, "the returned handle sees the pop");
}

#[test]
fn the_root_is_built_once() {
    let (mut f, _) = handle_fixture();
    f.tap(W / 2.0, H / 2.0);
    f.settle();
    assert!(f.pop());
    f.settle();
    assert_eq!(
        f.root_builds.get(),
        1,
        "pushes and pops do not build the root again"
    );
}

/// A settled navigator whose root screen is what `root` builds; the fixture counts the root's
/// builds.
fn fixture_with<V: View + 'static>(root: impl FnOnce(Navigator) -> V + 'static) -> Fixture {
    let slot: Rc<Cell<Option<Navigator>>> = Rc::default();
    let root_builds: Rc<Cell<u32>> = Rc::default();
    let (s, builds) = (slot.clone(), root_builds.clone());
    let mut app = App::new(painter(), move || {
        let (nav, view) = navigator(move |nav| {
            builds.set(builds.get() + 1);
            root(nav)
        });
        s.set(Some(nav));
        view
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    let mut f = Fixture {
        app,
        nav: slot.get().expect("built"),
        log: Rc::default(),
        now: 0,
        root_builds,
        root_dropped: Rc::default(),
        root_state: Rc::default(),
    };
    f.settle();
    f
}

#[test]
fn a_push_during_the_root_build_is_applied() {
    let log: Log = Rc::default();
    let mut f = fixture_with(move |nav| {
        let l = log.clone();
        nav.push(move || screen("B", BLUE, &l, None));
        screen("A", RED, &log, None)
    });
    assert_eq!(f.depth(), 2, "the push is on the stack");
    assert_rest(&f.draw(), BLUE, &[RED]);
    assert_eq!(f.root_builds.get(), 1, "the root is built once");
}

#[test]
fn a_pop_during_the_root_build_does_nothing() {
    let log: Log = Rc::default();
    let popped: Rc<Cell<Option<bool>>> = Rc::default();
    let p = popped.clone();
    let mut f = fixture_with(move |nav| {
        p.set(Some(nav.pop()));
        screen("A", RED, &log, None)
    });
    assert_eq!(popped.get(), Some(false), "the root is never popped");
    assert_eq!(f.depth(), 1);
    assert_rest(&f.draw(), RED, &[]);
    assert_eq!(f.root_builds.get(), 1, "the root is built once");
}

#[test]
fn the_navigator_is_freed_with_its_app() {
    let sentinel = Rc::new(());
    let kept = Rc::clone(&sentinel);
    let log: Log = Rc::default();
    // The root runs once and is then dropped, so the sentinel lives in the root screen's
    // scope, which the navigator owns.
    let f = fixture_with(move |_| {
        let inner = screen("A", RED, &log, None);
        move |cx: &mut BuildCx| {
            on_cleanup(move || drop(kept));
            inner.build(cx)
        }
    });
    assert_eq!(
        Rc::strong_count(&sentinel),
        2,
        "the root screen's scope holds the sentinel"
    );
    let nav = f.nav;
    drop(f);
    assert_eq!(Rc::strong_count(&sentinel), 1, "the navigator is freed");
    // Past its app a handle is dead, and a call on it panics outside any runtime, as a call
    // on every reactive handle does.
    let used = std::panic::catch_unwind(move || nav.depth());
    assert!(used.is_err(), "a call past the app panics");
}

/// An app whose navigator is made only once `on` is set, so a panic in its root's build
/// comes from a flush the app lives through. Also the switch, the navigator once made, and
/// how many times the root was called; the root panics on its first call.
type Switched = (
    App,
    Signal<bool>,
    Rc<Cell<Option<Navigator>>>,
    Rc<Cell<u32>>,
);

fn navigator_after_a_switch() -> Switched {
    let calls: Rc<Cell<u32>> = Rc::default();
    let show: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let navs: Rc<Cell<Option<Navigator>>> = Rc::default();
    let (c, sh, ns) = (calls.clone(), show.clone(), navs.clone());
    let log: Log = Rc::default();
    let mut app = App::new(painter(), move || {
        let on = signal(false);
        sh.set(Some(on));
        move |cx: &mut BuildCx| {
            let e = cx.element();
            let (c, ns, log) = (c.clone(), ns.clone(), log.clone());
            cx.bind_children(e, move |cx| {
                if !on.get() {
                    return Vec::new();
                }
                let (c, log) = (c.clone(), log.clone());
                let (nav, view) = navigator(move |_| {
                    c.set(c.get() + 1);
                    assert!(c.get() > 1, "the root's first build");
                    screen("A", RED, &log, None)
                });
                ns.set(Some(nav));
                vec![view.build(cx)]
            });
            e
        }
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    app.frame(FRAME_NS);
    let on = show.get().expect("built");
    (app, on, navs, calls)
}

#[test]
fn a_panicking_root_is_not_called_again() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let (mut app, on, navs, calls) = navigator_after_a_switch();
    let shown = catch_unwind(AssertUnwindSafe(|| app.update(move || on.set(true))));
    assert!(shown.is_err(), "the root's panic reaches the caller");
    assert_eq!(calls.get(), 1);
    for n in 2..5 {
        app.repaint_all();
        app.frame(n * FRAME_NS);
    }
    assert_eq!(calls.get(), 1, "the root is not called again");
    let nav = navs.get().expect("made before the root's build");
    assert_eq!(app.update(move || nav.depth()), 1, "the navigator lives on");
    app.update(move || nav.push(crate::spacer));
    assert_eq!(app.update(move || nav.depth()), 2, "and pushes");
    // The push is a stack change, where a root that ran again would have built its screen.
    let mut now = 4 * FRAME_NS;
    let mut settle = |app: &mut App| -> bool {
        let mut red = false;
        for _ in 0..400 {
            now += FRAME_NS;
            app.repaint_all();
            let Some(frame) = app.frame(now) else { break };
            let fill = to_linear_premul(RED);
            red |= testing::instances(&frame.scene)
                .quads
                .iter()
                .any(|q| q.fill == fill);
            if !frame.wants_next {
                break;
            }
        }
        red
    };
    settle(&mut app);
    assert_eq!(calls.get(), 1, "still not called after the push");
    assert!(app.update(move || nav.pop()));
    assert!(!settle(&mut app), "the root screen is empty: no red");
    assert_eq!(calls.get(), 1, "nor after the pop");
}

/// The words an app over `navigator(root)` gives accessibility services, after `push`.
fn words_after_push<V: View + 'static, P: View + 'static>(
    root: impl FnOnce(Navigator) -> V + 'static,
    pushed: impl FnOnce() -> P + 'static,
) -> (usize, Vec<String>) {
    let slot: Rc<Cell<Option<Navigator>>> = Rc::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        let (nav, view) = navigator(root);
        s.set(Some(nav));
        view
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    app.frame(FRAME_NS);
    let nav = slot.get().expect("built");
    app.update(move || nav.push(pushed));
    for n in 2..400 {
        app.repaint_all();
        if !app.frame(n * FRAME_NS).is_some_and(|f| f.wants_next) {
            break;
        }
    }
    let depth = app.update(move || nav.depth());
    let u = crate::tests::accessibility::tree(&mut app);
    let words = crate::tests::accessibility::words(&u)
        .into_iter()
        .map(str::to_owned)
        .collect();
    (depth, words)
}

#[test]
fn a_pushed_screen_needs_no_box() {
    let (depth, words) = words_after_push(
        |_| crate::text("Root word"),
        || crate::column((crate::text("Pushed word"),)),
    );
    assert_eq!(depth, 2);
    assert!(words.iter().any(|w| w == "Pushed word"), "{words:?}");
}

#[test]
fn a_boxed_pushed_screen_still_works() {
    let (depth, words) = words_after_push(
        |_| crate::text("Root word"),
        || -> Box<dyn View> { Box::new(crate::text("Boxed word")) },
    );
    assert_eq!(depth, 2);
    assert!(words.iter().any(|w| w == "Boxed word"), "{words:?}");
}

#[test]
fn a_root_may_move_what_it_captured() {
    // Not `Clone` and moved into the view: an `Fn` root cannot do this, an `FnOnce` can.
    struct Greeting(String);
    let greeting = Greeting(String::from("Moved word"));
    let mut app = App::new(painter(), move || {
        navigator(move |_| {
            let Greeting(text) = greeting;
            crate::text(text)
        })
        .1
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    app.frame(FRAME_NS);
    let u = crate::tests::accessibility::tree(&mut app);
    let words = crate::tests::accessibility::words(&u);
    assert!(words.contains(&"Moved word"), "{words:?}");
}

/// A 120 Hz phone screen: 1080 × 2200 px at 2.75 px per dp, a navigator 392.7 dp wide.
const PHONE_FRAME_NS: i64 = 8_333_333;

/// A navigator on the phone screen with a red root, settled, and a clock at its last frame.
fn phone_navigator() -> (App, Navigator, i64) {
    let slot: Rc<Cell<Option<Navigator>>> = Rc::default();
    let s = slot.clone();
    let log: Log = Rc::default();
    let mut app = App::new(painter(), move || {
        let (nav, view) = navigator(move |_| screen("A", RED, &log, None));
        s.set(Some(nav));
        view
    });
    app.set_viewport(1080, 2200, 2.75);
    let mut now = 0;
    app.frame(now);
    let nav = slot.get().expect("built");
    // Past the first frames' layout, until nothing is wanted.
    for _ in 0..600 {
        now += PHONE_FRAME_NS;
        if !app.frame(now).is_some_and(|f| f.wants_next) {
            break;
        }
    }
    (app, nav, now)
}

/// Draws frames at 120 Hz from `now` until the app stops asking for the next one; returns the
/// green screen's x (px) in each frame drawn, and moves `now` on.
fn frames_until_still(app: &mut App, now: &mut i64) -> Vec<Option<f32>> {
    let mut xs = Vec::new();
    for _ in 0..600 {
        *now += PHONE_FRAME_NS;
        let Some(frame) = app.frame(*now) else {
            return xs;
        };
        let green = to_linear_premul(GREEN);
        let x = testing::instances(&frame.scene)
            .quads
            .iter()
            .find(|q| q.fill == green)
            .map(|q| q.bounds[0]);
        xs.push(x);
        if !frame.wants_next {
            return xs;
        }
    }
    panic!("never stopped asking for frames");
}

/// One push of a green screen and the pop after it, on the phone screen.
fn phone_push_and_pop() -> (Vec<Option<f32>>, Vec<Option<f32>>) {
    let (mut app, nav, mut now) = phone_navigator();
    let log: Log = Rc::default();
    app.update(move || nav.push(move || screen("B", GREEN, &log, None)));
    let push = frames_until_still(&mut app, &mut now);
    assert!(app.update(move || nav.pop()));
    let pop = frames_until_still(&mut app, &mut now);
    (push, pop)
}

#[test]
fn a_push_stops_asking_for_frames_within_half_a_pixel() {
    // A critically damped spring of stiffness 700 is half a pixel (0.5 / 1080.75 of the width)
    // from its end at (1 + u) * exp(-u) = 4.6e-4, u = 10.09, so after 0.38 s: about 46 frames
    // at 120 Hz, 47 drawn here. The old rule (0.01 dp) drew 77.
    let (push, _) = phone_push_and_pop();
    assert!(push.len() <= 48, "{} frames", push.len());
}

#[test]
fn a_push_ends_exactly_in_place() {
    let (push, _) = phone_push_and_pop();
    assert_eq!(push.last(), Some(&Some(0.0)), "the last frame: {push:?}");
    let moving: Vec<f32> = push.iter().rev().skip(1).filter_map(|x| *x).collect();
    assert!(
        moving.iter().all(|&x| x > 0.0),
        "only the last frame is in place"
    );
}

#[test]
fn a_pop_takes_no_more_frames_than_before() {
    // 42 frames at 120 Hz with the old rule: a pop ends when the screen is 0.5 dp from the
    // end edge, which comes before the half-pixel rule (0.18 dp here) would settle it.
    let (_, pop) = phone_push_and_pop();
    assert!(pop.len() <= 42, "{} frames", pop.len());
}

/// Every frame of a push, a pop, a cancelled predictive back and one that pops.
fn frames_of_every_motion(f: &mut Fixture) -> Vec<Drawn> {
    let mut frames = Vec::new();
    f.push("B", GREEN, None);
    frames.extend(f.settle());
    assert!(f.pop());
    frames.extend(f.settle());
    f.push("B", GREEN, None);
    f.settle();
    for event in [
        BackEvent::Started {
            edge: BackEdge::Left,
        },
        BackEvent::Progress { fraction: 0.3 },
        BackEvent::Progress { fraction: 0.7 },
        BackEvent::Cancelled,
        BackEvent::Started {
            edge: BackEdge::None,
        },
        BackEvent::Progress { fraction: 0.5 },
        BackEvent::Invoked,
    ] {
        assert!(f.app.back(event));
        frames.push(f.draw());
        frames.extend(f.settle());
    }
    frames
}

#[test]
fn no_translucent_black_quad_is_drawn() {
    let mut f = fixture();
    let frames = frames_of_every_motion(&mut f);
    for d in &frames {
        let layers = black_layers(d);
        assert!(layers.is_empty(), "a translucent black quad: {layers:?}");
    }
    assert!(
        frames.iter().any(|d| !d.dims().is_empty()),
        "some frame shows a darkened screen"
    );
}

#[test]
fn the_page_below_is_darkened_by_whole_bytes() {
    let mut f = fixture();
    let frames = frames_of_every_motion(&mut f);
    let mut seen = 0;
    for d in &frames {
        let Some(x) = d.x(RED) else { continue };
        // The screen below sits at `−25% × cover` of the width, so its x gives the cover.
        let cover = -x / (UNDER_SHIFT * W);
        let expected = (DIM * cover * 255.0).round() / 255.0;
        let dimmed = d.dims();
        if expected == 0.0 {
            assert!(dimmed.is_empty(), "{dimmed:?}");
            continue;
        }
        assert_eq!(dimmed.len(), 1, "cover {cover}: {dimmed:?}");
        assert!(
            (dimmed[0].1 - expected).abs() < 1e-5,
            "cover {cover}: dimmed {} expected {expected}",
            dimmed[0].1
        );
        seen += 1;
    }
    assert!(seen > 20, "{seen} darkened frames");
}

#[test]
fn the_darkened_page_is_opaque_with_square_corners() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    let background = default_theme(false).colors.background;
    let mut seen = 0;
    for d in f.settle() {
        for q in &d.quads {
            let Some(k) = dark_factor(q.fill, background) else {
                continue;
            };
            if k > 0.999 {
                continue;
            }
            // `dark_factor` matches only a quad with the background's alpha, which is 1: the page
            // is opaque by the match itself.
            assert_eq!(q.radii, [0.0; 4], "the page has square corners");
            seen += 1;
        }
    }
    assert!(seen > 5, "{seen} darkened page backgrounds");
}

#[test]
fn at_rest_no_page_is_darkened_or_drawn() {
    let mut f = fixture();
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.pop());
    f.settle();
    let background = default_theme(false).colors.background;
    for d in [f.draw(), f.settle().pop().expect("a frame")] {
        assert!(d.dims().is_empty(), "{:?}", d.dims());
        assert!(
            d.quads
                .iter()
                .all(|q| dark_factor(q.fill, background).is_none()),
            "the page background is the cleared surface, so it is not drawn"
        );
    }
}

/// A 400 × 800 dp navigator in the blended-dim mode whose root screen is red, settled.
fn blended_fixture() -> Fixture {
    let log: Log = Rc::default();
    let slot: Rc<Cell<Option<Navigator>>> = Rc::default();
    let (l, s) = (log.clone(), slot.clone());
    let mut app = App::new(painter(), move || {
        let (nav, view) = navigator_with_blended_dim(move |_| screen("A", RED, &l, None));
        s.set(Some(nav));
        view
    });
    app.set_viewport(W as u32, H as u32, 1.0);
    let mut f = Fixture {
        app,
        nav: slot.get().expect("built"),
        log,
        now: 0,
        root_builds: Rc::default(),
        root_dropped: Rc::default(),
        root_state: Rc::default(),
    };
    f.settle();
    f
}

/// The translucent black quads of a frame: x and alpha.
fn black_layers(d: &Drawn) -> Vec<(f32, f32)> {
    d.quads
        .iter()
        .filter(|q| q.fill[..3] == [0.0; 3] && q.fill[3] > 0.0 && q.fill[3] < 1.0)
        .map(|q| (q.bounds[0], q.fill[3]))
        .collect()
}

#[test]
fn blend_draws_a_black_layer_over_the_page() {
    let mut f = blended_fixture();
    let frames = frames_of_every_motion(&mut f);
    let mut seen = 0;
    for d in &frames {
        assert!(d.dims().is_empty(), "no page is darkened: {:?}", d.dims());
        let Some(x) = d.x(RED) else { continue };
        // The screen below sits at `−25% × cover` of the width, so its x gives the cover.
        let cover = -x / (UNDER_SHIFT * W);
        let alpha = (DIM * cover * 255.0).round();
        let layers = black_layers(d);
        if alpha == 0.0 {
            assert!(layers.is_empty(), "{layers:?}");
            continue;
        }
        assert_eq!(layers.len(), 1, "cover {cover}: {layers:?}");
        assert_eq!(layers[0].0, x, "the layer lies over the page below");
        assert!(
            (layers[0].1 - alpha / 255.0).abs() < 1e-5,
            "cover {cover}: alpha {} expected {}",
            layers[0].1,
            alpha / 255.0
        );
        seen += 1;
    }
    assert!(seen > 20, "{seen} frames with a black layer");
}

#[test]
fn blended_dim_moves_screens_as_the_default_does() {
    let (mut plain, mut blended) = (fixture(), blended_fixture());
    let (a, b) = (
        frames_of_every_motion(&mut plain),
        frames_of_every_motion(&mut blended),
    );
    assert_eq!(a.len(), b.len(), "the same frames are drawn");
    for (i, (p, q)) in a.iter().zip(&b).enumerate() {
        assert_eq!(p.wants_next, q.wants_next, "frame {i}");
        for c in [RED, GREEN] {
            assert_eq!(p.x(c), q.x(c), "frame {i}, {c:?}");
        }
    }
}

#[test]
fn blended_navigator_rests_without_frames_or_layers() {
    let mut f = blended_fixture();
    assert_eq!(f.app.next_deadline_ns(), None);
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.pop());
    f.settle();
    assert_eq!(f.app.next_deadline_ns(), None);
    let last = f.draw();
    assert!(!last.wants_next, "no frame is wanted at rest");
    assert!(black_layers(&last).is_empty(), "{:?}", black_layers(&last));
    assert_rest(&last, RED, &[GREEN]);
}

// Reduce motion: a push or pop is a 150 ms fade of the screen that comes or goes, in place.

/// The reduced setting on, with the fixture settled.
fn reduced_fixture() -> Fixture {
    let mut f = fixture();
    f.app.set_reduce_motion(true);
    f.settle();
    f
}

impl Drawn {
    /// The x and the opacity of the quad that is `c` drawn at an opacity below 1 (its red,
    /// green, blue and alpha all times the opacity), or None.
    fn faded(&self, c: Rgba) -> Option<(f32, f32)> {
        let plain = to_linear_premul(c);
        self.quads.iter().find_map(|q| {
            let k = q.fill[3] / plain[3];
            let uniform = (0..3).all(|i| (q.fill[i] - plain[i] * k).abs() < 1e-3);
            (k > 0.0 && k < 0.999 && uniform).then_some((q.bounds[0], k))
        })
    }

    /// The opacity `c` is drawn at (1 when it is not faded), and its x.
    fn opacity_and_x(&self, c: Rgba) -> Option<(f32, f32)> {
        self.faded(c)
            .map(|(x, k)| (k, x))
            .or_else(|| self.x(c).map(|x| (1.0, x)))
    }
}

/// Every frame of `frames` that paints `c`: its opacity and x.
fn fades(frames: &[Drawn], c: Rgba) -> Vec<(f32, f32)> {
    frames.iter().filter_map(|d| d.opacity_and_x(c)).collect()
}

/// Frames in 150 ms at 60 Hz, and one more for the one that snaps.
const REDUCED_FRAMES: usize = 11;

#[test]
fn reduced_push_is_a_short_crossfade() {
    let mut f = reduced_fixture();
    f.push("B", GREEN, None);
    let frames = f.settle();
    assert!(frames.len() <= REDUCED_FRAMES, "{} frames", frames.len());
    let new = fades(&frames, GREEN);
    assert!(new.len() > 5, "it fades in over several frames: {new:?}");
    assert!(new.iter().all(|&(_, x)| x == 0.0), "no slide: {new:?}");
    assert!(
        new.windows(2).all(|w| w[1].0 > w[0].0),
        "more opaque every frame: {new:?}"
    );
    assert!(
        new[0].0 < 0.5 && new.last().expect("frames").0 == 1.0,
        "{new:?}"
    );
    // The screen below stays where it is and is not dimmed: it shows through the new one.
    for (i, d) in frames[..frames.len() - 1].iter().enumerate() {
        assert_eq!(d.x(RED), Some(0.0), "frame {i}: no shift");
        assert!(d.dims().is_empty(), "frame {i}: no dim: {:?}", d.dims());
    }
    assert_rest(frames.last().expect("frames"), GREEN, &[RED]);
    f.tap(200.0, 400.0);
    assert_eq!(f.taps(), ["tap B"]);
}

#[test]
fn reduced_pop_is_a_short_crossfade() {
    let mut f = reduced_fixture();
    let dropped = Rc::new(Cell::new(false));
    f.push("B", GREEN, Some(dropped.clone()));
    f.settle();
    assert!(f.pop());
    assert_eq!(f.depth(), 1);
    let frames = f.settle();
    assert!(frames.len() <= REDUCED_FRAMES, "{} frames", frames.len());
    let old = fades(&frames, GREEN);
    assert!(old.len() > 5, "it fades out over several frames: {old:?}");
    assert!(old.iter().all(|&(_, x)| x == 0.0), "no slide: {old:?}");
    assert!(
        old.windows(2).all(|w| w[1].0 < w[0].0),
        "more transparent every frame: {old:?}"
    );
    for (i, d) in frames.iter().enumerate() {
        assert_eq!(
            d.x(RED),
            Some(0.0),
            "frame {i}: the screen below is in place"
        );
        assert!(d.dims().is_empty(), "frame {i}: no dim: {:?}", d.dims());
    }
    assert!(dropped.get(), "disposed once it has faded out");
    assert_rest(frames.last().expect("frames"), RED, &[GREEN]);
}

#[test]
fn reduce_motion_off_keeps_todays_transition() {
    let mut f = fixture();
    // A setting turned on and off again leaves the usual motion.
    f.app.set_reduce_motion(true);
    f.app.set_reduce_motion(false);
    f.settle();
    f.push("B", GREEN, None);
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(xs.len() > 5 && xs[0] > W / 2.0, "it slides in: {xs:?}");
    assert!(
        frames.iter().all(|d| d.faded(GREEN).is_none()),
        "and is never faded"
    );
    let mid = frames
        .iter()
        .find(|d| d.x(GREEN).is_some_and(|x| x > 100.0 && x < 300.0))
        .expect("a frame mid-way");
    assert!(
        mid.x(RED).is_some_and(|x| x < 0.0),
        "the screen below shifts"
    );
    assert_eq!(mid.dims().len(), 1, "and dims");
    assert!(f.pop());
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(
        xs.len() > 5 && xs.windows(2).all(|w| w[1] >= w[0]),
        "{xs:?}"
    );
    assert!(frames.iter().all(|d| d.faded(GREEN).is_none()));
}

#[test]
fn change_during_a_transition_waits_for_the_next() {
    // A fade that began under the setting ends as a fade when it is turned off.
    let mut f = reduced_fixture();
    f.push("B", GREEN, None);
    let mut frames = vec![f.draw(), f.draw(), f.draw()];
    f.app.set_reduce_motion(false);
    frames.extend(f.settle());
    let new = fades(&frames, GREEN);
    assert!(
        new.iter().all(|&(_, x)| x == 0.0),
        "still no slide: {new:?}"
    );
    assert!(new.windows(2).all(|w| w[1].0 >= w[0].0), "{new:?}");
    assert_rest(frames.last().expect("frames"), GREEN, &[RED]);
    // The next one takes the new setting.
    assert!(f.pop());
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(frames.iter().all(|d| d.faded(GREEN).is_none()), "no fade");
    assert!(
        xs.len() > 5 && xs.windows(2).all(|w| w[1] >= w[0]),
        "{xs:?}"
    );
    assert!(
        xs.last().is_some_and(|&x| x > W / 2.0),
        "it slides out: {xs:?}"
    );

    // A slide that began without it ends as a slide when it is turned on.
    let mut f = fixture();
    f.push("B", GREEN, None);
    let mut frames = vec![f.draw(), f.draw(), f.draw()];
    f.app.set_reduce_motion(true);
    frames.extend(f.settle());
    assert!(
        frames.iter().all(|d| d.faded(GREEN).is_none()),
        "never faded"
    );
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(
        xs[0] > W / 2.0 && xs.windows(2).all(|w| w[1] <= w[0]),
        "{xs:?}"
    );
    assert!(f.pop());
    let frames = f.settle();
    assert!(
        frames.iter().any(|d| d.faded(GREEN).is_some()),
        "the pop fades"
    );
}

#[test]
fn reduced_transition_settles_then_wants_no_frame() {
    let mut f = reduced_fixture();
    assert_eq!(f.app.next_deadline_ns(), None);
    f.push("B", GREEN, None);
    let frames = f.settle();
    assert!(!frames.last().expect("frames").wants_next);
    assert_eq!(f.app.next_deadline_ns(), None);
    assert!(f.app.frame(f.now + FRAME_NS).is_none(), "nothing is drawn");
    assert!(f.pop());
    f.settle();
    assert_eq!(f.app.next_deadline_ns(), None);
    assert!(f.app.frame(f.now + FRAME_NS).is_none(), "nothing is drawn");
    let last = f.draw();
    assert!(!last.wants_next, "no frame is wanted at rest");
    assert_rest(&last, RED, &[GREEN]);
}

/// The heap operations of one drawn frame.
fn frame_ops(f: &mut Fixture) -> u64 {
    f.now += FRAME_NS;
    let now = f.now;
    let (frame, ops) = heap::count(|| f.app.frame(now));
    f.app.recycle_scene(frame.expect("a frame").scene);
    ops
}

/// The heap operations of each frame of a reduced push: the first makes 30, each step after it
/// writes the opacity and runs the page's binding again (6; a slide's frame makes 8,
/// `PUSH_FRAME_OPS` in the gallery's `dim.rs`), and the last snaps the screen in
/// place and parks the one below (10). 15, 14 and 50 before effect reruns kept their lists'
/// room (2026-12-17). The first was 31 with `Env`'s `window_focused` and is 30 with `touch_input`
/// too (2026-12-27): one of the runtime's lists grows in that frame at some counts of signals only.
const REDUCED_PUSH_OPS: [u64; 10] = [30, 5, 4, 4, 4, 4, 4, 4, 4, 4];

#[test]
fn reduced_push_costs_its_pinned_count() {
    let mut f = reduced_fixture();
    f.push("B", GREEN, None);
    let ops: Vec<u64> = (0..REDUCED_PUSH_OPS.len())
        .map(|_| frame_ops(&mut f))
        .collect();
    assert_eq!(ops, REDUCED_PUSH_OPS);
    assert!(f.app.frame(f.now + FRAME_NS).is_none(), "and then none");
    assert_eq!(f.app.next_deadline_ns(), None);
}

#[test]
fn reduced_back_drag_follows_the_finger_and_a_cancel_returns_it() {
    let mut f = reduced_fixture();
    f.push("B", GREEN, None);
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    let d = f.draw();
    assert_eq!(d.x(GREEN), Some(0.0), "Started alone moves nothing");
    assert_eq!(d.x(RED), Some(0.0), "the screen below is not shifted");
    assert!(d.dims().is_empty(), "or dimmed");
    assert!(f.app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(
        close(f.draw().x(GREEN).expect("top"), 16.0),
        "it follows the finger"
    );
    assert!(f.app.back(BackEvent::Cancelled));
    let frames = f.settle();
    let xs: Vec<f32> = frames.iter().filter_map(|d| d.x(GREEN)).collect();
    assert!(xs.len() >= 2 && xs.len() <= REDUCED_FRAMES, "{xs:?}");
    assert!(xs.windows(2).all(|w| w[1] <= w[0]), "{xs:?}");
    assert!(frames.iter().all(|d| d.faded(GREEN).is_none()), "no fade");
    assert_rest(frames.last().expect("frames"), GREEN, &[RED]);
}

#[test]
fn reduced_back_invoked_fades_out_where_the_finger_left_it() {
    let mut f = reduced_fixture();
    let dropped = Rc::new(Cell::new(false));
    f.push("B", GREEN, Some(dropped.clone()));
    f.settle();
    assert!(f.app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert!(f.app.back(BackEvent::Progress { fraction: 1.0 }));
    f.draw();
    assert!(f.app.back(BackEvent::Invoked));
    let frames = f.settle();
    assert!(frames.len() <= REDUCED_FRAMES, "{} frames", frames.len());
    let old = fades(&frames, GREEN);
    assert!(old.len() > 5, "{old:?}");
    assert!(
        old.iter().all(|&(_, x)| close(x, 32.0)),
        "it stays put: {old:?}"
    );
    assert!(old.windows(2).all(|w| w[1].0 < w[0].0), "{old:?}");
    assert!(dropped.get());
    assert_rest(frames.last().expect("frames"), RED, &[GREEN]);
}
