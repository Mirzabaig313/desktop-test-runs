//! Swipe rows inside a virtual list, driven through an `App` with pointer events: commits,
//! spring-backs, the resisted edge, and arbitration with the list's vertical scroll.

use framebind_core::testing;
use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    App, BuildCx, Dimension, FlingConfig, FlingCurve, LayoutStyle, PointerEvent, PointerPhase,
    Rgba, Signal, TextPainter, View, Visual, signal,
};
use framebind_text::Font;

use super::{Motion, Step, Swipe};
use crate::{SwipeEdge, swipe_row, virtual_list};

const FONT: &[u8] =
    include_bytes!("../../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;
const ROW: f32 = 100.0;
const ROW_FILL: Rgba = Rgba(200, 200, 200, 255);

type Log = Rc<RefCell<Vec<String>>>;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// A 100 dp row that logs its taps, in a swipe row that can only be swiped towards the start.
/// With `items`, the swipe removes item `id` from them.
fn swipe_list_row(
    id: usize,
    log: &Log,
    items: Option<Signal<Vec<usize>>>,
) -> impl View + 'static + use<> {
    let (tap, swiped) = (log.clone(), log.clone());
    let content = move |cx: &mut BuildCx| {
        let r = cx.element();
        cx.bind_layout(r, || LayoutStyle {
            height: Dimension::Dp(ROW),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(r, || Visual::default().background(ROW_FILL));
        cx.on_tap(r, move || tap.borrow_mut().push(format!("tap {id}")));
        r
    };
    swipe_row(content).on_swipe(SwipeEdge::Start, move || {
        swiped.borrow_mut().push(format!("swiped {id}"));
        if let Some(items) = items {
            items.update(|v| v.retain(|&x| x != id));
        }
    })
}

/// The list's offset and items.
type Signals = (Signal<f32>, Signal<Vec<usize>>);

struct Fixture {
    app: App,
    log: Log,
    offset: Signal<f32>,
    /// The items' ids, in order (0..50 at first).
    items: Signal<Vec<usize>>,
    now: i64,
}

/// A 400 × 800 dp screen filled by a virtual list of 50 swipe rows of 100 dp, keyed by index,
/// whose swipes keep their items. The first frame, at 0, is drawn.
fn fixture() -> Fixture {
    fixture_with(false)
}

/// As [`fixture`]; with `removing`, rows are keyed by item id and a swipe removes its item.
fn fixture_with(removing: bool) -> Fixture {
    fixture_at(removing, 1.0)
}

/// As [`fixture_with`], drawn at `scale` physical pixels per dp: the viewport is as many pixels,
/// and the pointer events the tests send are in pixels.
fn fixture_at(removing: bool, scale: f32) -> Fixture {
    let log: Log = Rc::default();
    let slot: Rc<RefCell<Option<Signals>>> = Rc::default();
    let (l, s) = (log.clone(), slot.clone());
    let mut app = App::new(painter(), move || {
        let offset = signal(0.0_f32);
        let items = signal((0..50).collect::<Vec<usize>>());
        *s.borrow_mut() = Some((offset, items));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let mut list = virtual_list(
                move || items.with(Vec::len),
                ROW,
                move |i| {
                    let id = items.with(|v| v.get(i).copied().unwrap_or(usize::MAX));
                    swipe_list_row(id, &l, removing.then_some(items))
                },
            )
            .offset(offset);
            if removing {
                list = list.key(move |i| items.with(|v| v.get(i).copied()));
            }
            let list = list.build(cx);
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let (offset, items) = slot.borrow_mut().take().expect("built");
    Fixture {
        app,
        log,
        offset,
        items,
        now: 0,
    }
}

impl Fixture {
    fn at(&mut self, phase: PointerPhase, x: f32, y: f32, ms: i64) {
        self.now = ms;
        self.app
            .pointer(PointerEvent::touch(phase, 0, x, y, ms * MS));
    }

    fn down(&mut self, x: f32, y: f32, ms: i64) {
        self.at(PointerPhase::Down, x, y, ms);
    }

    fn mv(&mut self, x: f32, y: f32, ms: i64) {
        self.at(PointerPhase::Move, x, y, ms);
    }

    fn up(&mut self, x: f32, y: f32, ms: i64) {
        self.at(PointerPhase::Up, x, y, ms);
    }

    fn offset(&mut self) -> f32 {
        let s = self.offset;
        self.app.update(|| s.get_untracked())
    }

    /// The painted rows, repainted at `ms`: (screen x, screen y) of each one's top-left corner.
    fn rows_at(&mut self, ms: i64) -> Vec<(f32, f32)> {
        self.now = ms;
        self.app.repaint_all();
        let frame = self.app.frame(ms * MS).expect("invalidated");
        let fill = framebind_render::color::to_linear_premul(ROW_FILL);
        testing::instances(&frame.scene)
            .quads
            .iter()
            .filter(|q| q.fill == fill)
            .map(|q| (q.bounds[0], q.bounds[1]))
            .collect()
    }

    /// The screen x of the row whose top is drawn at `top` (screen dp), or None when it is not
    /// painted (wholly outside the clip), from the frame at `ms`.
    fn row_x(&mut self, top: f32, ms: i64) -> Option<f32> {
        self.rows_at(ms)
            .into_iter()
            .find(|&(_, y)| y == top)
            .map(|(x, _)| x)
    }

    /// Frames every 16 ms from `ms` while they are wanted, with row 2's x after each (None when
    /// it is not painted). Returns them and the time of the last frame.
    fn run(&mut self, mut ms: i64) -> (Vec<Option<f32>>, i64) {
        let mut xs = Vec::new();
        for _ in 0..500 {
            ms += 16;
            self.now = ms;
            let more = self.app.frame(ms * MS).is_some_and(|f| f.wants_next);
            let top = 200.0 - self.offset();
            xs.push(self.row_x(top, ms));
            if !more {
                return (xs, ms);
            }
        }
        panic!("never settled: {:?}", &xs[xs.len() - 5..]);
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

#[test]
fn swipe_past_threshold_commits() {
    let mut f = fixture();
    // A slow drag left on row 2 (y 200..300), 190 dp past the claim: 47.5% of 400.
    f.down(300.0, 250.0, 0);
    f.mv(290.0, 250.0, 10);
    assert_eq!(
        f.row_x(200.0, 10),
        Some(0.0),
        "the claim itself does not move it"
    );
    f.mv(200.0, 250.0, 20);
    assert_eq!(f.row_x(200.0, 20), Some(-90.0), "it follows the finger");
    f.mv(100.0, 250.0, 30);
    assert_eq!(f.row_x(200.0, 30), Some(-190.0));
    // The other rows stay.
    assert_eq!(f.row_x(100.0, 30), Some(0.0));
    // Released after holding still: it slides out to the left, then the handler runs once.
    f.up(100.0, 250.0, 300);
    assert!(f.take().is_empty(), "not before it is out");
    let (xs, end) = f.run(300);
    // Out to the edge first (wholly outside the clip there, so not painted), within the time a
    // platform list takes to swipe a row away…
    let k = xs
        .iter()
        .position(Option::is_none)
        .unwrap_or_else(|| panic!("never out: {xs:?}"));
    let out: Vec<f32> = xs[..k].iter().map(|x| x.expect("painted")).collect();
    assert!(out.windows(2).all(|w| w[1] < w[0]), "{xs:?}");
    assert!(out[0] < -190.0 && out[k - 1] < -399.0, "{xs:?}");
    assert!(k * 16 <= 320, "out after {} ms: {xs:?}", k * 16);
    // …where the handler ran once. The handler kept the item, so the row springs back in.
    assert_eq!(f.take(), ["swiped 2"]);
    let back: Vec<f32> = xs[k + 1..].iter().map(|x| x.expect("painted")).collect();
    assert!(back.windows(2).all(|w| w[1] > w[0]), "{xs:?}");
    assert!(
        back.iter().filter(|&&x| x > -400.0 && x < 0.0).count() >= 5,
        "a visible spring: {xs:?}"
    );
    assert_eq!(back.last().copied(), Some(0.0));
    assert!(f.app.frame((end + 16) * MS).is_none(), "idle");
    assert!(f.take().is_empty(), "called once");

    // A short fast flick also commits: 45 dp at 1500 dp/s.
    f.down(300.0, 350.0, 1_000);
    for i in 1..=4 {
        f.mv(300.0 - 15.0 * i as f32, 350.0, 1_000 + 10 * i);
    }
    f.up(240.0, 350.0, 1_040);
    f.run(1_040);
    assert_eq!(f.take(), ["swiped 3"]);
}

/// A release is capped at `Env::fling`'s `max_speed`, the value the host sets and a scroll view
/// reads: under a cap below the commit speed a fast short flick springs back, and under one
/// above it the same flick commits.
#[test]
fn a_release_is_capped_at_the_hosts_fling_speed() {
    let mut f = fixture();
    // The flick of `swipe_past_threshold_commits`: 45 dp at 1500 dp/s, short of the 40% share.
    let flick = |f: &mut Fixture, start: i64| {
        f.down(300.0, 250.0, start);
        for i in 1..=4 {
            f.mv(300.0 - 15.0 * i as f32, 250.0, start + 10 * i);
        }
        f.up(240.0, 250.0, start + 40);
        f.run(start + 40);
    };
    f.app
        .set_fling_config(FlingConfig::new(FlingCurve::Spline, 20.0, 900.0));
    flick(&mut f, 0);
    assert!(f.take().is_empty(), "capped at 900 dp/s: springs back");
    f.app
        .set_fling_config(FlingConfig::new(FlingCurve::Spline, 20.0, 2_000.0));
    flick(&mut f, 2_000);
    assert_eq!(f.take(), ["swiped 2"], "capped at 2000 dp/s: commits");
}

#[test]
fn flung_back_past_threshold_springs_back() {
    let mut f = fixture();
    // Dragged to 75%, held, then flung back at 3000 dp/s: released at 52.5%.
    f.down(350.0, 250.0, 0);
    f.mv(340.0, 250.0, 10);
    f.mv(40.0, 250.0, 20);
    f.mv(40.0, 250.0, 200);
    for i in 1..=3 {
        f.mv(40.0 + 30.0 * i as f32, 250.0, 200 + 10 * i);
    }
    assert_eq!(f.row_x(200.0, 230), Some(-210.0));
    f.up(130.0, 250.0, 230);
    let (xs, _) = f.run(230);
    assert_eq!(xs.last().copied(), Some(Some(0.0)));
    assert!(
        xs.iter().flatten().all(|&x| x > -400.0),
        "never slid out: {xs:?}"
    );
    assert!(f.take().is_empty(), "no commit");
    // Without the flick back it commits.
    f.down(350.0, 250.0, 1_000);
    f.mv(340.0, 250.0, 1_010);
    f.mv(130.0, 250.0, 1_020);
    f.up(130.0, 250.0, 1_300);
    f.run(1_300);
    assert_eq!(f.take(), ["swiped 2"]);
}

#[test]
fn commit_that_removes_the_row() {
    let mut f = fixture_with(true);
    f.down(300.0, 250.0, 0);
    f.mv(290.0, 250.0, 10);
    f.mv(100.0, 250.0, 20);
    f.up(100.0, 250.0, 300);
    let (_, end) = f.run(300);
    assert_eq!(f.take(), ["swiped 2"]);
    assert!(f.app.frame((end + 16) * MS).is_none(), "idle");
    let items = f.items;
    assert_eq!(f.app.update(|| items.with(Vec::len)), 49);
    // The rows below moved up, in place: item 3 is now at y 200.
    let rows = f.rows_at(end + 32);
    let want: Vec<(f32, f32)> = (0..8).map(|i| (0.0, i as f32 * ROW)).collect();
    assert_eq!(rows, want);
    f.down(300.0, 250.0, end + 100);
    f.up(300.0, 250.0, end + 120);
    assert_eq!(f.take(), ["tap 3"]);
}

#[test]
fn row_removed_mid_slide() {
    let mut f = fixture_with(true);
    f.down(300.0, 250.0, 0);
    f.mv(290.0, 250.0, 10);
    f.mv(100.0, 250.0, 20);
    f.up(100.0, 250.0, 300);
    f.app.frame(316 * MS);
    f.app.frame(332 * MS);
    let x = f.row_x(200.0, 332).expect("sliding");
    assert!(x < -190.0 && x > -400.0, "mid-slide: {x}");
    // Removed from elsewhere while it slides: its handler never runs, and nothing breaks.
    let items = f.items;
    f.app.update(|| items.update(|v| v.retain(|&id| id != 2)));
    let (_, end) = f.run(332);
    assert!(f.take().is_empty(), "no callback on a removed row");
    assert!(f.app.frame((end + 16) * MS).is_none(), "idle");
    let rows = f.rows_at(end + 32);
    assert!(rows.iter().all(|&(x, _)| x == 0.0), "{rows:?}");
}

#[test]
fn swipe_while_the_list_flings() {
    let mut f = fixture();
    // A fast vertical flick, then a touch on a row while it flings.
    f.down(200.0, 700.0, 0);
    for i in 1..=5 {
        f.mv(200.0, 700.0 - 40.0 * i as f32, 10 * i);
    }
    f.up(200.0, 500.0, 50);
    f.app.frame(66 * MS);
    f.app.frame(82 * MS);
    let before = f.offset();
    f.app.frame(98 * MS);
    let flinging = f.offset();
    assert!(flinging > before, "flinging: {before} → {flinging}");
    // The touch stops the fling; the horizontal drag then swipes the row under the finger.
    f.down(300.0, 250.0, 100);
    let stopped = f.offset();
    let row = ((250.0 + stopped) / ROW) as usize;
    f.mv(290.0, 252.0, 110);
    f.mv(100.0, 255.0, 120);
    assert_eq!(f.offset(), stopped, "the list does not move");
    f.up(100.0, 255.0, 400);
    f.run(400);
    assert_eq!(f.offset(), stopped);
    assert_eq!(f.take(), [format!("swiped {row}")], "one swipe, no tap");
}

#[test]
fn short_swipe_springs_back() {
    let mut f = fixture();
    // 100 dp past the claim (25%), released held still.
    f.down(300.0, 250.0, 0);
    f.mv(290.0, 250.0, 10);
    f.mv(190.0, 250.0, 20);
    assert_eq!(f.row_x(200.0, 20), Some(-100.0));
    f.up(190.0, 250.0, 300);
    let (xs, end) = f.run(300);
    let shown: Vec<f32> = xs.iter().map(|x| x.expect("painted")).collect();
    assert!(
        shown.windows(2).all(|w| w[1] >= w[0]),
        "back towards 0: {shown:?}"
    );
    assert!(shown.iter().all(|&x| x <= 0.0), "never past it: {shown:?}");
    assert_eq!(shown.last().copied(), Some(0.0));
    assert!(f.app.frame((end + 16) * MS).is_none(), "idle");
    assert!(f.take().is_empty(), "no swipe, no tap");

    // Dragged to 35%, then flicked back to 20% at 1500 dp/s: no commit.
    f.down(300.0, 250.0, 2_000);
    f.mv(290.0, 250.0, 2_010);
    f.mv(150.0, 250.0, 2_020);
    f.mv(150.0, 250.0, 2_200);
    for i in 1..=4 {
        f.mv(150.0 + 15.0 * i as f32, 250.0, 2_200 + 10 * i);
    }
    f.up(210.0, 250.0, 2_240);
    assert_eq!(f.row_x(200.0, 2_240), Some(-80.0));
    f.run(2_240);
    assert!(f.take().is_empty(), "flung back at 20%: no commit");

    // Towards the end, which has no handler: resisted, at most 15% of the width, and back.
    f.down(100.0, 250.0, 4_000);
    f.mv(110.0, 250.0, 4_010);
    f.mv(400.0, 250.0, 4_020);
    let x = f.row_x(200.0, 4_020).expect("painted");
    assert!(x > 0.0 && x < 60.0, "resisted: {x}");
    // A fast flick that way does not commit either.
    for i in 1..=4 {
        f.mv(400.0 + 20.0 * i as f32, 250.0, 4_020 + 10 * i);
    }
    let pulled = f.row_x(200.0, 4_060).expect("painted");
    assert!(pulled < 60.0, "capped: {pulled}");
    f.up(480.0, 250.0, 4_060);
    let (xs, _) = f.run(4_060);
    assert_eq!(xs.last().copied(), Some(Some(0.0)));
    assert!(f.take().is_empty(), "the end edge has no handler");
}

#[test]
fn swipe_and_vertical_scroll_arbitrate() {
    let mut f = fixture();
    // Mostly horizontal on row 2: the row swipes, the list does not scroll.
    f.down(300.0, 250.0, 0);
    f.mv(288.0, 253.0, 10);
    f.mv(240.0, 262.0, 20);
    assert_eq!(f.offset(), 0.0, "the list stays");
    assert_eq!(f.row_x(200.0, 20), Some(-48.0), "the row follows");
    f.up(240.0, 262.0, 300);
    f.run(300);
    assert!(f.take().is_empty());

    // Mostly vertical on the same row: the list scrolls, the row stays in place.
    f.down(300.0, 650.0, 1_000);
    f.mv(303.0, 638.0, 1_010);
    f.mv(330.0, 450.0, 1_020);
    assert_eq!(f.offset(), 188.0);
    let rows = f.rows_at(1_020);
    assert!(
        rows.iter().all(|&(x, _)| x == 0.0),
        "no row moved sideways: {rows:?}"
    );
    f.up(330.0, 450.0, 1_300);
    f.run(1_300);
    assert!(f.take().is_empty(), "no swipe, no tap");

    // Scrolled, a horizontal swipe still finds the row under the finger: y 250 is 438 in the
    // list, row 4 (drawn at 400 − 188 = 212).
    f.down(300.0, 250.0, 2_000);
    f.mv(290.0, 250.0, 2_010);
    f.mv(80.0, 250.0, 2_020);
    assert_eq!(f.row_x(212.0, 2_020), Some(-210.0));
    f.up(80.0, 250.0, 2_300);
    f.run(2_300);
    assert_eq!(f.take(), ["swiped 4"]);
    assert_eq!(f.offset(), 188.0, "the list never moved");

    // A tap without movement still taps the row.
    f.down(300.0, 250.0, 3_000);
    f.up(300.0, 250.0, 3_020);
    assert_eq!(f.take(), ["tap 4"]);
}

/// Steps `s` in 16 ms frames until it stops; what it ended in.
fn settle(s: &mut Swipe) -> Step {
    for _ in 0..500 {
        match s.step(16.0) {
            Step::Moving => {}
            done => return done,
        }
    }
    panic!("never settled: {s:?}");
}

#[test]
fn swipe_physics_edges() {
    // Not laid out yet (width 0): nothing commits, however far or fast.
    let mut s = Swipe::new(true, true);
    assert!(s.drag_start(0.0));
    s.drag_to(-300.0);
    assert_eq!(s.x, 0.0, "a 0-wide row cannot move");
    assert!(!s.release(-5_000.0, FlingConfig::default()) || settle(&mut s) == Step::Stopped);

    // Broken input is ignored.
    let mut s = Swipe::new(true, false);
    s.set_width(f32::NAN);
    assert_eq!(s.width, 0.0);
    s.set_width(400.0);
    s.drag_start(f32::NAN);
    s.drag_to(f32::INFINITY);
    s.drag_to(-100.0);
    assert_eq!(s.x, -100.0);
    s.drag_to(f32::NAN);
    assert_eq!(s.x, -100.0);
    // A NaN velocity counts as 0: 25% held still springs back.
    assert!(s.release(f32::NAN, FlingConfig::default()));
    assert_eq!(settle(&mut s), Step::Stopped);
    assert_eq!(s.x, 0.0);

    // Dragged out of the row's width: at most the width.
    s.drag_start(0.0);
    s.drag_to(-5_000.0);
    assert_eq!(s.x, -400.0);
    // A cancel springs back without committing.
    assert!(s.cancel());
    assert_eq!(settle(&mut s), Step::Stopped);

    // A fast release towards the end, which has no handler, never commits; a fast one towards
    // the start does, but not when the content moved 8 dp or less.
    s.drag_start(0.0);
    s.drag_to(50.0);
    assert!(s.x > 0.0 && s.x < 60.0, "resisted: {}", s.x);
    s.release(8_000.0, FlingConfig::default());
    assert_eq!(settle(&mut s), Step::Stopped);
    s.drag_start(0.0);
    s.drag_to(-8.0);
    s.release(-8_000.0, FlingConfig::default());
    assert_eq!(settle(&mut s), Step::Stopped);
    s.drag_start(0.0);
    s.drag_to(-9.0);
    s.release(-1_001.0, FlingConfig::default());
    assert_eq!(settle(&mut s), Step::Committed(SwipeEdge::Start));
    assert_eq!(
        (s.x, s.motion),
        (-400.0, Motion::Returning),
        "out, then back in"
    );
    assert_eq!(settle(&mut s), Step::Stopped);
    assert_eq!((s.x, s.motion), (0.0, Motion::Idle));

    grabs_while_moving(&mut s);
}

/// A release starts at the finger's speed capped at the given config's `max_speed`; a config
/// with broken limits caps at the default's.
#[test]
fn a_release_starts_at_the_capped_speed() {
    let released = |fling: FlingConfig| {
        let mut s = Swipe::new(true, true);
        s.set_width(400.0);
        s.drag_start(0.0);
        s.drag_to(-50.0);
        s.release(-9_000.0, fling);
        s.v
    };
    let cap = |max| FlingConfig::new(FlingCurve::Spline, 20.0, max);
    assert_eq!(released(cap(2_000.0)), -2_000.0);
    assert_eq!(
        released(cap(12_000.0)),
        -9_000.0,
        "under the cap: as released"
    );
    assert_eq!(
        released(cap(f32::NAN)),
        -FlingConfig::default().max_speed,
        "a NaN cap: the default's"
    );
}

/// [`swipe_physics_edges`]: a grab while sliding out is ignored; one while springing back
/// catches the row where it is.
fn grabs_while_moving(s: &mut Swipe) {
    s.drag_start(0.0);
    s.drag_to(-200.0);
    s.release(0.0, FlingConfig::default());
    s.step(16.0);
    assert!(!s.drag_start(0.0), "committing");
    assert_eq!(settle(s), Step::Committed(SwipeEdge::Start));
    assert_eq!(settle(s), Step::Stopped);
    s.drag_start(0.0);
    s.drag_to(-100.0);
    s.release(0.0, FlingConfig::default());
    s.step(16.0);
    let x = s.x;
    assert!(x > -100.0 && x < 0.0);
    assert!(s.drag_start(30.0));
    s.drag_to(30.0);
    assert_eq!(s.x, x, "grabbed where it was");
    s.drag_to(20.0);
    assert_eq!(s.x, x - 10.0);
}

#[test]
fn panicking_handler_leaves_the_row_in_place() {
    let (mut app, calls) = row_with_a_panicking_handler();
    let touch = |app: &mut App, phase, x: f32, ms: i64| {
        app.pointer(PointerEvent::touch(phase, 0, x, 50.0, ms * MS));
    };
    touch(&mut app, PointerPhase::Down, 300.0, 0);
    touch(&mut app, PointerPhase::Move, 290.0, 10);
    touch(&mut app, PointerPhase::Move, 100.0, 20);
    touch(&mut app, PointerPhase::Up, 100.0, 300);
    let mut panicked = 0;
    let mut ms = 300;
    for _ in 0..100 {
        ms += 16;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.frame(ms * MS))) {
            Err(_) => panicked += 1,
            Ok(None) => break,
            Ok(Some(_)) => {}
        }
    }
    assert_eq!(panicked, 1);
    assert_eq!(app.update(|| calls.get_untracked()), 1);
    // Back in place, idle, and swipeable again (the handler was kept).
    app.repaint_all();
    let frame = app.frame((ms + 16) * MS).expect("invalidated");
    let fill = framebind_render::color::to_linear_premul(ROW_FILL);
    let xs: Vec<f32> = testing::instances(&frame.scene)
        .quads
        .iter()
        .filter(|q| q.fill == fill)
        .map(|q| q.bounds[0])
        .collect();
    assert_eq!(xs, [0.0]);
    assert!(app.frame((ms + 32) * MS).is_none(), "idle");
    touch(&mut app, PointerPhase::Down, 300.0, 2_000);
    touch(&mut app, PointerPhase::Move, 290.0, 2_010);
    touch(&mut app, PointerPhase::Move, 100.0, 2_020);
    touch(&mut app, PointerPhase::Up, 100.0, 2_300);
    let mut ms = 2_300;
    for _ in 0..100 {
        ms += 16;
        if let Ok(None) =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.frame(ms * MS)))
        {
            break;
        }
    }
    assert_eq!(app.update(|| calls.get_untracked()), 2);
}

/// A row whose start handler counts its calls and panics; the app and the call count.
fn row_with_a_panicking_handler() -> (App, Signal<u32>) {
    let slot: Rc<RefCell<Option<Signal<u32>>>> = Rc::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        let calls = signal(0_u32);
        *s.borrow_mut() = Some(calls);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let content = |cx: &mut BuildCx| {
                let r = cx.element();
                cx.bind_layout(r, || LayoutStyle {
                    height: Dimension::Dp(ROW),
                    ..LayoutStyle::default()
                });
                cx.bind_visual(r, || Visual::default().background(ROW_FILL));
                r
            };
            let row = swipe_row(content)
                .on_swipe(SwipeEdge::Start, move || {
                    calls.update(|n| *n += 1);
                    panic!("handler failed");
                })
                .build(cx);
            cx.set_children(root, &[row]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let calls = slot.borrow_mut().take().expect("built");
    (app, calls)
}

/// Clicks row `top`'s (screen dp) "Swipe start" action through the accessibility tree.
fn click_swipe_action(f: &mut Fixture, top: f64) -> bool {
    use accesskit::{Action, ActionRequest, Role, TreeId};
    let update = crate::tests::accessibility::tree(&mut f.app);
    let id = update
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == Role::Button
                && n.label() == Some("Swipe start")
                && n.bounds().is_some_and(|b| b.y0 == top)
        })
        .map(|(id, _)| *id)
        .expect("the row's action");
    f.app.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: None,
    })
}

#[test]
fn accessibility_action_runs_the_swipe_once() {
    let mut f = fixture();
    // Every row offers its one swipe; row 2's runs its handler at once, with no slide.
    assert!(click_swipe_action(&mut f, 200.0));
    assert_eq!(f.take(), ["swiped 2"]);
    assert_eq!(f.row_x(200.0, 16), Some(0.0));

    // While row 2 slides out after a touch swipe, the action does not run it a second time.
    f.down(300.0, 250.0, 100);
    f.mv(290.0, 250.0, 110);
    f.mv(100.0, 250.0, 130);
    f.up(100.0, 250.0, 400);
    f.app.frame(416 * MS);
    assert!(click_swipe_action(&mut f, 200.0));
    assert!(f.take().is_empty(), "not while it slides out");
    f.run(416);
    assert_eq!(f.take(), ["swiped 2"], "once, from the touch swipe");
}

mod background;
mod scaled;
mod settle;
