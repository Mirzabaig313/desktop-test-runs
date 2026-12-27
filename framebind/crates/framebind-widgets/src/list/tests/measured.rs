//! Measured rows: each row as tall as its content, placed at the sum of the heights above it,
//! settled inside one frame's layout rounds, bounded, cut and pinned.
//!
//! No test here scrolls so that a row above the viewport changes height: those corrections are
//! in `anchor`.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{
    App, BuildCx, Dimension, ElementId, LayoutStyle, MAX_DP, PointerPhase, Rgba, Signal, TextStyle,
    View, Visual, on_cleanup, signal,
};
use framebind_test::heap;

use super::super::heights::{HeightIndex, MAX_MEASURED_ROWS};
use super::super::measured::measured_range;
use super::super::visible_range;
use super::{BUFFER, Fixture, MS, Probe, ROW, ROW_FILL, Signals, painter};
use crate::tests::accessibility::tree;
use crate::tests::warm_arena;
use crate::{ScrollHandle, virtual_list};

/// Heights from half to three times the 100 dp estimate, in a repeating pattern.
pub(super) fn mixed(i: usize) -> f32 {
    50.0 + (i % 6) as f32 * 50.0
}

/// The top of row `i` in dp when every row above it was measured.
pub(super) fn sum_above(i: usize, height: impl Fn(usize) -> f32) -> f32 {
    (0..i).map(|r| f64::from(height(r))).sum::<f64>() as f32
}

/// A row's height in dp: its pattern's, or what a test grew it to.
pub(super) type Heights = Rc<dyn Fn(usize) -> f32>;

/// The rows a test grew (or shrank) by item, and their new heights in dp.
pub(super) type Grown = Signal<Vec<(usize, f32)>>;

/// A row as tall as `height(i)` (or the height a test grew row `i` to), filled with `fill`; a
/// tap logs `tap {i}`.
pub(super) fn sized_row(
    i: usize,
    probe: &Rc<Probe>,
    height: &Heights,
    grown: Grown,
    fill: Rgba,
) -> impl View + 'static + use<> {
    let (probe, height) = (probe.clone(), height.clone());
    move |cx: &mut BuildCx| {
        *probe.builds.borrow_mut().entry(i).or_default() += 1;
        probe.live.borrow_mut().insert(i);
        let p = probe.clone();
        on_cleanup(move || {
            p.live.borrow_mut().remove(&i);
        });
        let r = cx.element();
        cx.bind_layout(r, move || LayoutStyle {
            height: Dimension::Dp(
                grown
                    .with(|rows| rows.iter().find(|r| r.0 == i).map(|r| r.1))
                    .unwrap_or_else(|| height(i)),
            ),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(r, move || Visual::default().background(fill));
        let p = probe.clone();
        cx.on_tap(r, move || p.log.borrow_mut().push(format!("tap {i}")));
        r
    }
}

/// Which list a fixture holds, and how a measured one is keyed.
#[derive(Clone, Copy)]
enum Keys {
    /// Not measured: every row in a box of the estimate, keyed by index.
    Fixed,
    Index,
    /// `.key(..)` before `.measured()`.
    ItemFirst,
    /// `.measured()` before `.key(..)`.
    ItemLast,
}

/// What a test changes in a measured list besides its length and offset.
#[derive(Clone, Copy)]
struct Knobs {
    grown: Grown,
    /// The item in row 0: row `i` holds item `first + i`.
    first: Signal<usize>,
}

/// A fixture over a measured list.
struct MeasuredList {
    f: Fixture,
    knobs: Knobs,
}

/// A 400 × 800 dp screen filled by a measured list of `len` rows, estimated `estimate` dp tall,
/// each `height(i)` tall. The first frame, at 0, is drawn.
fn measured(len: usize, estimate: f32, height: fn(usize) -> f32) -> MeasuredList {
    measured_with(len, estimate, Rc::new(height), Keys::Index)
}

fn measured_with(len: usize, estimate: f32, height: Heights, keys: Keys) -> MeasuredList {
    let mut m = undrawn(len, estimate, height, keys, false);
    let first = m.f.app.frame(0).expect("the first frame is drawn");
    assert!(!first.effects_capped, "the first frame settles");
    m
}

/// [`measured_with`] before its first frame, its reactive arena warmed first when `warm`.
fn undrawn(len: usize, estimate: f32, height: Heights, keys: Keys, warm: bool) -> MeasuredList {
    let probe: Rc<Probe> = Rc::default();
    let slots: Rc<Cell<Option<(Signals, Knobs)>>> = Rc::default();
    let (p, s) = (probe.clone(), slots.clone());
    let mut app = App::new(painter(), move || {
        if warm {
            warm_arena();
        }
        let (len, offset) = (signal(len), signal(0.0_f32));
        let knobs = Knobs {
            grown: signal(Vec::new()),
            first: signal(0),
        };
        s.set(Some(((len, offset), knobs)));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let first = knobs.first;
            let row = move |i| {
                sized_row(
                    first.get_untracked() + i,
                    &p,
                    &height,
                    knobs.grown,
                    ROW_FILL,
                )
            };
            let list = virtual_list(move || len.get(), estimate, row);
            let item = move |i| first.get() + i;
            let list = match keys {
                Keys::Fixed => list,
                Keys::Index => list.measured(),
                Keys::ItemFirst => list.key(item).measured(),
                Keys::ItemLast => list.measured().key(item),
            };
            let list = list.offset(offset).build(cx);
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let ((len, offset), knobs) = slots.take().expect("built");
    MeasuredList {
        f: Fixture {
            app,
            probe,
            len,
            offset,
            now: 0,
        },
        knobs,
    }
}

/// Each painted quad's fill, screen top and height in dp, repainted at `ms`, in order.
pub(super) fn quads(app: &mut App, ms: i64) -> Vec<([f32; 4], f32, f32)> {
    app.repaint_all();
    let frame = app.frame(ms * MS).expect("invalidated");
    framebind_core::testing::instances(&frame.scene)
        .quads
        .iter()
        .map(|q| (q.fill, q.bounds[1], q.bounds[3]))
        .collect()
}

/// Each painted row's screen top and height in dp, repainted at `ms`, in order.
fn painted_boxes(app: &mut App, ms: i64) -> Vec<(f32, f32)> {
    let fill = framebind_render::color::to_linear_premul(ROW_FILL);
    quads(app, ms)
        .into_iter()
        .filter(|q| q.0 == fill)
        .map(|q| (q.1, q.2))
        .collect()
}

/// Draws a frame at `ms`, failing if its layout was capped; whether another is wanted.
fn settled(app: &mut App, ms: i64) -> bool {
    let out = app.frame(ms * MS);
    assert!(
        !out.as_ref().is_some_and(|o| o.effects_capped),
        "the frame at {ms} ms settles"
    );
    out.is_some_and(|o| o.wants_next)
}

impl Fixture {
    /// Each painted row's screen top and height in dp, repainted now, in order.
    fn row_boxes(&mut self) -> Vec<(f32, f32)> {
        painted_boxes(&mut self.app, self.now)
    }

    /// Scrolls down to `to` in jumps of at most 100 dp, a frame each, so every row comes in
    /// from below and no row above the viewport is measured late.
    fn step_to(&mut self, to: f32) {
        while self.offset() < to {
            let next = (self.offset() + 100.0).min(to);
            self.jump(next);
        }
    }

    /// Draws a frame at `ms`, failing if its layout was capped; whether another is wanted.
    fn settled_frame(&mut self, ms: i64) -> bool {
        self.now = ms;
        settled(&mut self.app, ms)
    }

    /// The list's scroll range from its accessibility node: the content height less the
    /// viewport's.
    fn scroll_max(&mut self) -> f64 {
        let u = tree(&mut self.app);
        let (_, list) = u
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::List)
            .expect("the list");
        list.scroll_y_max().expect("it tells its range")
    }
}

/// The row that covers `offset` dp when every row above it was measured.
fn row_over(offset: f32, height: impl Fn(usize) -> f32) -> usize {
    (0..)
        .find(|&i| sum_above(i + 1, &height) > offset)
        .expect("the rows have no end")
}

/// The boxes the rows from `first` take on screen at `offset`, down to the viewport's
/// bottom, when every row is measured.
fn boxes_from(first: usize, offset: f32, height: impl Fn(usize) -> f32) -> Vec<(f32, f32)> {
    let mut boxes = Vec::new();
    let mut top = sum_above(first, &height) - offset;
    for i in first.. {
        if top >= 800.0 {
            break;
        }
        boxes.push((top, height(i)));
        top += height(i);
    }
    boxes
}

#[test]
fn measured_rows_take_their_content_height() {
    let mut m = measured(100, ROW, mixed);
    assert_eq!(m.f.row_boxes(), boxes_from(0, 0.0, mixed));
    // Rows 0 to 4 are 750 dp tall and row 5 ends at 1,050: rows 0 to 5 show, and 4 more are
    // built below.
    assert_eq!(m.f.live(), (0..10).collect::<Vec<_>>());
}

#[test]
fn rows_sit_at_the_sum_above_them() {
    let mut m = measured(100, ROW, mixed);
    m.f.step_to(3_000.0);
    // 3,000 dp lies in row 17 (2,850 to 3,150: two runs of 1,050, then 50 + .. + 250 above it).
    assert_eq!(row_over(3_000.0, mixed), 17);
    assert_eq!(m.f.row_boxes(), boxes_from(17, 3_000.0, mixed));
    // Hit where drawn: y 400 is 3,400 dp in the list.
    let hit = row_over(3_400.0, mixed);
    m.f.at(PointerPhase::Down, 200.0, 400.0, 1_000);
    m.f.at(PointerPhase::Up, 200.0, 400.0, 1_020);
    assert_eq!(m.f.take(), [format!("tap {hit}")]);
}

#[test]
fn content_height_is_the_index_total() {
    let mut m = measured(100, ROW, mixed);
    // Before scrolling: rows 0 to 11 were laid out (the 8 that 800 dp holds at the estimate, and
    // 4 more); the other 88 count the estimate.
    let total = f64::from(sum_above(12, mixed)) + 88.0 * f64::from(ROW);
    assert_eq!(m.f.scroll_max(), total - 800.0);
    // Down every row from below, then past the end: the content is the sum of every height.
    let all = sum_above(100, mixed);
    m.f.step_to(all - 800.0);
    m.f.jump(1e9);
    assert_eq!(m.f.offset(), all - 800.0);
    assert_eq!(m.f.scroll_max(), f64::from(all) - 800.0);
    let boxes = m.f.row_boxes();
    let (top, h) = *boxes.last().expect("rows show");
    assert_eq!(top + h, 800.0, "the last row ends at the bottom");
}

#[test]
fn content_height_stops_at_max_dp() {
    // 8 rows fit at the estimate; the first ones are twice as tall, past `MAX_DP` together.
    let mut m = measured(8, 1_000_000.0, |_| 2_000_000.0);
    assert_eq!(m.f.scroll_max(), f64::from(MAX_DP) - 800.0);
}

#[test]
fn unmeasured_range_is_the_fixed_one() {
    for len in [0, 50, 100] {
        let mut index = HeightIndex::new(ROW);
        index.set_len(len);
        for offset in [
            0.0,
            50.0,
            800.0,
            1_234.0,
            -150.0,
            4_950.0,
            9_000.0,
            f32::MAX,
        ] {
            for viewport in [0.0, 800.0, 750.5] {
                assert_eq!(
                    measured_range(&index, offset, viewport),
                    visible_range(offset, viewport, ROW, len),
                    "{viewport} dp at {offset} of {len} rows"
                );
            }
        }
        for broken in [f32::NAN, f32::INFINITY] {
            let range = measured_range(&index, broken, broken);
            assert_eq!(range, visible_range(broken, broken, ROW, len), "{broken}");
        }
    }
}

#[test]
fn handle_jumps_to_the_sum_above() {
    let handle: Rc<Cell<Option<ScrollHandle>>> = Rc::default();
    let h = handle.clone();
    let mut app = App::new(painter(), move || {
        let handle = ScrollHandle::new();
        h.set(Some(handle));
        virtual_list(
            || 10,
            ROW,
            |i| {
                move |cx: &mut BuildCx| {
                    let r = cx.element();
                    cx.bind_layout(r, move || LayoutStyle {
                        height: Dimension::Dp(mixed(i)),
                        shrink: 0.0,
                        ..LayoutStyle::default()
                    });
                    cx.bind_visual(r, || Visual::default().background(ROW_FILL));
                    r
                }
            },
        )
        .measured()
        .handle(handle)
    });
    app.set_viewport(400, 800, 1.0);
    // All 10 rows are in the first range, so every row is measured.
    settled(&mut app, 0);
    let handle = handle.take().expect("built");
    app.update(|| handle.jump_to_row(4));
    assert_eq!(
        painted_boxes(&mut app, 16),
        boxes_from(4, sum_above(4, mixed), mixed)
    );
    // The last row's top is past the end of the range: it stops there.
    app.update(|| handle.jump_to_row(99));
    let boxes = painted_boxes(&mut app, 32);
    let &(top, h) = boxes.last().expect("rows show");
    assert_eq!((top + h, h), (800.0, mixed(9)));
}

#[test]
fn rounding_never_moves_rows_below() {
    let mut m = measured(100, ROW, mixed);
    let before = m.f.row_boxes();
    let grown = m.knobs.grown;
    m.f.app.update(|| grown.set(vec![(2, mixed(2) + 0.005)]));
    let ms = m.f.now + 16;
    m.f.settled_frame(ms);
    assert_eq!(m.f.row_boxes()[3..], before[3..]);
}

#[test]
fn a_row_growing_later_moves_rows_below() {
    let mut m = measured(100, ROW, mixed);
    let before = m.f.row_boxes();
    let grown = m.knobs.grown;
    m.f.app.update(|| grown.set(vec![(2, 260.0)]));
    let ms = m.f.now + 16;
    assert!(!m.f.settled_frame(ms), "one frame places it");
    let grow = 260.0 - mixed(2);
    let after = m.f.row_boxes();
    assert_eq!(after[..2], before[..2], "the rows above stay");
    assert_eq!(after[2], (before[2].0, 260.0));
    for (a, b) in after[3..].iter().zip(&before[3..]) {
        assert_eq!(*a, (b.0 + grow, b.1), "a row below moves by the growth");
    }
    assert_eq!(m.f.builds(3), 1, "moved, not rebuilt");
}

#[test]
fn first_frame_settles_short_rows_after_tall() {
    // Rows at the estimate, then rows of half: the first layout measures a window's worth, so
    // the rows still missing are built and measured within the first frame, which `measured`
    // checks was not capped.
    let height = |i| if i < 7 { ROW } else { 50.0 };
    let mut m = measured(10_000, ROW, height);
    assert_eq!(m.f.row_boxes(), boxes_from(0, 0.0, height));
}

#[test]
fn mixed_heights_settle_without_capped_layout() {
    let mut m = measured(10_000, ROW, mixed);
    let mut ms = 100;
    let mut frames = 0;
    for _ in 0..12 {
        m.f.flick(60.0, ms);
        ms += 50;
        while m.f.settled_frame(ms + 16) {
            ms += 16;
            frames += 1;
        }
        ms += 100;
    }
    assert!(frames > 100, "the flings ran: {frames} frames");
    assert!(m.f.offset() > 10_000.0, "far down: {}", m.f.offset());
}

#[test]
fn tenfold_misestimate_fills_within_two_frames() {
    // Rows a tenth of the estimate, then ten times it: either way the second frame (and here
    // the first) shows rows from the top of the viewport to its bottom, each at the sum above
    // it, and no more rows built than those and 4 on each side.
    for (estimate, height) in [(100.0, (|_| 10.0) as fn(usize) -> f32), (10.0, |_| 100.0)] {
        let mut m = measured(10_000, estimate, height);
        let ms = m.f.now + 16;
        m.f.settled_frame(ms);
        let boxes = m.f.row_boxes();
        assert_eq!(boxes, boxes_from(0, 0.0, height), "estimate {estimate}");
        assert!(m.f.live().len() <= boxes.len() + 4, "estimate {estimate}");
    }
}

#[test]
fn measured_list_builds_bounded_rows() {
    // 100,000 rows of 36 to 216 dp, estimated 72 (so `MAX_DP` holds them all).
    fn rows(i: usize) -> f32 {
        36.0 + (i % 6) as f32 * 36.0
    }
    let mut m = measured(100_000, 72.0, rows);
    let check = |f: &mut Fixture| {
        let shown = f.row_boxes().len();
        let built = f.live().len();
        assert!(built <= shown + BUFFER, "{built} built for {shown} shown");
    };
    check(&mut m.f);
    for to in [5_000.0, 400_000.0, 3_000_000.0, 7_000_000.0] {
        m.f.jump(to);
        let ms = m.f.now;
        m.f.run(ms, |_| {});
        check(&mut m.f);
    }
    let u = tree(&mut m.f.app);
    let list = u.nodes.iter().find(|(_, n)| n.role() == Role::List);
    assert_eq!(list.and_then(|(_, n)| n.size_of_set()), Some(100_000));
}

/// A measured list whose length starts at `start`, estimated `estimate` dp, grown to `to`;
/// the warnings that leaves.
fn cut_warnings(estimate: f32, start: usize, to: usize) -> Vec<framebind_core::Warning> {
    let len = Rc::new(Cell::new(None::<Signal<usize>>));
    let l = len.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let n = signal(start);
            l.set(Some(n));
            virtual_list(
                move || n.get(),
                estimate,
                |_| |cx: &mut BuildCx| cx.element(),
            )
            .measured()
            .build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    assert_eq!(app.take_warnings(), [], "{start} rows fit");
    let n = len.get().expect("built");
    // Debug builds also assert; the warning is queued first either way.
    let grew = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.update(|| n.set(to))));
    assert_eq!(grew.is_err(), cfg!(debug_assertions));
    app.take_warnings()
}

#[test]
fn rows_past_bounds_are_cut_and_logged() {
    let cut = |count| vec![framebind_core::Warning::new("ListRowsCut", count)];
    // Rows estimated 1,000,000 dp: the content holds 8 of them.
    assert_eq!(cut_warnings(1_000_000.0, 8, 11), cut(3));
    // Rows estimated 1 dp: `MAX_DP` would hold 8,388,608; the index holds 1,048,576.
    let most = MAX_MEASURED_ROWS;
    assert_eq!(cut_warnings(1.0, most, most + 5), cut(5));
}

#[test]
fn one_short_row_never_builds_a_screenful() {
    // An empty row alone (a collapsed banner), then the data comes: the new rows count at the
    // estimate, not at the 1 dp of the one row measured. The sum of builds, since the rows built
    // too many are gone by the end of the frame.
    let mut m = measured(1, 72.0, |i| if i == 0 { 0.0 } else { 72.0 });
    m.f.set_len(10_000);
    let built: usize = m.f.probe.builds.borrow().values().sum();
    assert_eq!(built, m.f.live().len(), "no row is built and dropped");
}

#[test]
fn rows_at_the_estimate_count_as_measured() {
    // Four rows of 1 dp, then rows exactly as tall as the estimate: once laid out, those count
    // their own height, not the mean of the four.
    let mut m = measured(10_000, ROW, |i| if i < 4 { 1.0 } else { ROW });
    let shown = m.f.row_boxes().len();
    assert_eq!(m.f.live().len(), shown + 4);
}

#[test]
fn rows_under_one_dp_count_as_one() {
    // Empty rows: each takes 1 dp in the index, so the viewport builds 800 of them and 4 more
    // below, not all 80,000.
    let mut m = measured(80_000, ROW, |_| 0.0);
    m.f.run(0, |_| {});
    assert_eq!(m.f.live().len(), 804);
}

#[test]
fn measured_list_rests_after_a_fling() {
    let mut m = measured(1_000, ROW, mixed);
    m.f.flick(60.0, 100);
    let end = m.f.run(150, |_| {});
    assert!(m.f.offset() > 1_000.0, "it flung: {}", m.f.offset());
    assert!(m.f.app.frame((end + 16) * MS).is_none(), "at rest");
    assert_eq!(m.f.app.next_deadline_ns(), None);
}

#[test]
fn measured_and_key_combine_in_either_order() {
    for keys in [Keys::ItemFirst, Keys::ItemLast] {
        let mut m = measured_with(100, ROW, Rc::new(mixed), keys);
        assert_eq!(m.f.row_boxes(), boxes_from(0, 0.0, mixed));
        m.f.step_to(1_000.0);
        let first = row_over(1_000.0, mixed);
        assert_eq!(m.f.row_boxes(), boxes_from(first, 1_000.0, mixed));
    }
}

#[test]
fn moved_keyed_rows_keep_their_heights() {
    // The first item goes: every kept row moves up one index, and its height goes with it,
    // though its own size never changed.
    let mut m = measured_with(100, ROW, Rc::new(mixed), Keys::ItemLast);
    let first = m.knobs.first;
    m.f.app.update(|| first.set(1));
    let ms = m.f.now + 16;
    m.f.settled_frame(ms);
    let top = sum_above(1, mixed);
    let want: Vec<(f32, f32)> = boxes_from(1, top, mixed);
    assert_eq!(m.f.row_boxes(), want);
    assert_eq!(m.f.builds(2), 1, "placed again, not rebuilt");
}

/// A frame whose layout still moves after its 3 rounds asks for the next one, which goes on
/// with the rows built last, so the list fills with no other input and then rests.
#[test]
fn capped_layout_fills_then_rests() {
    // Rows 0 to 3 at the estimate, then rows of 1 dp: each round finds the rows it built far
    // shorter than it counted them.
    let height = |i| if i < 4 { ROW } else { 1.0 };
    let mut m = undrawn(10_000, ROW, Rc::new(height), Keys::Index, false);
    let first = m.f.app.frame(0).expect("the first frame is drawn");
    assert!(first.effects_capped, "3 rounds are not enough");
    assert!(first.wants_next, "the next frame goes on");
    let filled = |f: &mut Fixture| f.row_boxes() == boxes_from(0, 0.0, height);
    assert!(!filled(&mut m.f), "rows sit at their estimated tops");
    let mut continued = 0;
    let end = m.f.run(0, |_| continued += 1);
    assert!(filled(&mut m.f), "filled");
    assert_eq!(continued, 3, "under the 8 that core allows");
    assert!(m.f.app.frame((end + 16) * MS).is_none(), "at rest");
    assert_eq!(m.f.app.next_deadline_ns(), None);
}

#[test]
fn row_coming_in_keeps_content_under_finger() {
    // Moves of 10 dp until rows 12 and 13 came in and were measured, each changing the content's
    // height: every frame moves the content by exactly the finger's move.
    let mut m = measured(100, ROW, mixed);
    let f = &mut m.f;
    f.at(PointerPhase::Down, 200.0, 790.0, 100);
    f.at(PointerPhase::Move, 200.0, 770.0, 116);
    f.frame(116);
    let (from, max) = (f.offset(), f.scroll_max());
    for k in 1..=60 {
        let ms = 116 + 16 * k;
        f.at(PointerPhase::Move, 200.0, 770.0 - 10.0 * k as f32, ms);
        f.settled_frame(ms);
        let at = from + 10.0 * k as f32;
        assert_eq!(f.row_boxes(), boxes_from(row_over(at, mixed), at, mixed));
    }
    assert!(f.live().contains(&13), "rows came in: {:?}", f.live());
    assert_ne!(f.scroll_max(), max, "and were measured");
}

/// Heap operations of one drag move by `dy` dp and the frame after it, in a list that built
/// no row for it.
fn drag_move_ops(f: &mut Fixture, dy: f32) -> u64 {
    f.at(PointerPhase::Down, 200.0, 600.0, 100);
    let mut y = 600.0;
    for k in 1..=4 {
        y -= 20.0;
        f.at(PointerPhase::Move, 200.0, y, 100 + 16 * k);
        f.frame(100 + 16 * k);
    }
    let built = f.probe.builds.borrow().values().sum::<usize>();
    let (ms, to) = (100 + 16 * 5, y - dy);
    let (_, ops) = heap::count(|| {
        f.at(PointerPhase::Move, 200.0, to, ms);
        f.frame(ms);
    });
    let after = f.probe.builds.borrow().values().sum::<usize>();
    assert_eq!(after, built, "the move builds no row");
    ops
}

#[test]
fn measured_drag_frame_costs_a_fixed_ones() {
    assert!(heap::is_installed(), "the counting allocator counts");
    // The same rows, 90 dp tall, in a list that knows it and one that estimates 100.
    let mut fixed = measured_with(100, 90.0, Rc::new(|_| 90.0), Keys::Fixed);
    let mut m = measured(100, ROW, |_| 90.0);
    let fixed_ops = drag_move_ops(&mut fixed.f, 3.0);
    let measured_ops = drag_move_ops(&mut m.f, 3.0);
    assert!(fixed_ops > 0, "a drag frame writes the offset");
    assert_eq!(measured_ops, fixed_ops);
}

#[test]
fn measured_fling_frame_costs_a_fixed_ones() {
    let mut fixed = measured_with(1_000, 90.0, Rc::new(|_| 90.0), Keys::Fixed);
    let mut m = measured(1_000, ROW, |_| 90.0);
    let frame_ops = |f: &mut Fixture, ms: i64| {
        let live = f.live();
        let (more, ops) = heap::count(|| f.frame(ms));
        (more, (f.live() == live).then_some(ops))
    };
    fixed.f.flick(40.0, 100);
    m.f.flick(40.0, 100);
    let (mut ms, mut compared) = (150, 0);
    loop {
        ms += 16;
        let (more, of_fixed) = frame_ops(&mut fixed.f, ms);
        let (_, of_measured) = frame_ops(&mut m.f, ms);
        assert_eq!(of_measured, of_fixed, "the frame at {ms} ms");
        compared += u32::from(of_fixed.is_some());
        if !more {
            break;
        }
    }
    assert!(compared > 20, "{compared} fling frames built no row");
}

/// The heap operations of the drag frame in which row 12 comes in, below the 12 rows built.
fn row_entry_ops(m: &mut MeasuredList) -> u64 {
    let f = &mut m.f;
    f.at(PointerPhase::Down, 200.0, 790.0, 100);
    // Steps of 2 dp, a frame each, until the row comes in.
    let (mut y, mut ms) = (790.0, 100);
    for _ in 0..390 {
        let live = f.live().len();
        (y, ms) = (y - 2.0, ms + 16);
        let (_, ops) = heap::count(|| {
            f.at(PointerPhase::Move, 200.0, y, ms);
            f.frame(ms);
        });
        if f.live().contains(&12) {
            assert_eq!((live, f.live().len()), (12, 13), "one row came in");
            return ops;
        }
    }
    panic!("no row came in");
}

/// The frame in which a row comes in, in a fixed list: the move and the frame, the row's scope
/// and elements, and one layout. These counts were recorded again on 2026-12-17, when effect
/// and memo reruns stopped allocating (134, 139, 47 and 106 before), and on 2026-12-22 with the
/// reactive arena warmed (96 and 43 before): its amortized growth fell in one of the two frames
/// by how many nodes the app made at start-up, so a new start-up signal moved one operation from
/// one pin to the other. Warmed, a node leaked per row entry would land in a warmed free slot, so
/// these pins do not show such a leak.
const FIXED_ENTRY_OPS: u64 = 95;
/// What measuring that row adds in a measured list: its frame signal and effect, the write to
/// the index, the range, content and slots that follow it, and the second layout
/// (`measuring_shares_one_cost_per_frame` splits it). With the arena warmed, as above (2026-12-22).
///
/// Two values, and the cause of the difference is unknown: 44 on an Apple silicon Mac and 46 on
/// x86_64 Linux, the same in every run (2026-12-26). No other system was measured, so that the
/// processor decides, and not the system, is an assumption. Ruled out with a counter that names
/// the caller, on Linux: the hash tables (the fixed list's frame, whose count is equal on both,
/// makes the same six operations on them, the growth of the element table among them) and the box
/// of Apple's `Mutex`, which would add to the Mac's count.
const MEASURING_OPS: u64 = if cfg!(target_arch = "x86_64") { 46 } else { 44 };

/// [`measured_with`] with its reactive arena warmed: the pins below then hold however many nodes
/// the app makes at start-up.
fn warmed(len: usize, estimate: f32, height: Heights, keys: Keys) -> MeasuredList {
    let mut m = undrawn(len, estimate, height, keys, true);
    let first = m.f.app.frame(0).expect("the first frame is drawn");
    assert!(!first.effects_capped, "the first frame settles");
    m
}

#[test]
fn measured_row_entry_frame_costs_its_pin() {
    let mut fixed = warmed(100, ROW, Rc::new(|_| ROW), Keys::Fixed);
    assert_eq!(row_entry_ops(&mut fixed), FIXED_ENTRY_OPS);
    // Row 12, not measured before, comes in once the viewport's bottom passes 1,200 dp.
    let mut m = warmed(100, ROW, Rc::new(mixed), Keys::Index);
    assert_eq!(row_entry_ops(&mut m), FIXED_ENTRY_OPS + MEASURING_OPS);
}

/// The heap operations of one drag move of `step` dp and its frame, from 50 dp down a list of
/// 90 dp rows, and how many rows it brings in.
fn step_ops(estimate: f32, keys: Keys, step: f32) -> (u64, usize) {
    let mut m = measured_with(100, estimate, Rc::new(|_| 90.0), keys);
    let f = &mut m.f;
    f.at(PointerPhase::Down, 200.0, 790.0, 100);
    let (mut y, mut ms) = (790.0, 100);
    while f.offset() < 50.0 {
        (y, ms) = (y - 2.0, ms + 16);
        f.at(PointerPhase::Move, 200.0, y, ms);
        f.frame(ms);
    }
    let live = f.live().len();
    let (_, ops) = heap::count(|| {
        f.at(PointerPhase::Move, 200.0, y - step, ms + 16);
        f.frame(ms + 16);
    });
    (ops, f.live().len() - live)
}

/// What measuring adds to a frame for each row that comes in: the row's frame signal and effect,
/// and the write of its height.
const MEASURING_ROW_OPS: u64 = 23;
/// What measuring adds once to a frame, however many rows come in, with 14 rows built: the
/// range, the content's height and the second layout. The slots built read the index again and
/// rerun off the heap (before 2026-12-17 each added about 4).
const MEASURING_FRAME_OPS: u64 = 26;

#[test]
fn measuring_shares_one_cost_per_frame() {
    // The same frame of the same rows in a fixed list and in one that measures them.
    let added = |step, rows| {
        let (fixed, came) = step_ops(90.0, Keys::Fixed, step);
        assert_eq!(came, rows);
        let (measured, came) = step_ops(ROW, Keys::Index, step);
        assert_eq!(came, rows);
        measured - fixed
    };
    let (one, two) = (added(60.0, 1), added(160.0, 2));
    assert_eq!(one, MEASURING_FRAME_OPS + MEASURING_ROW_OPS);
    assert_eq!(two, MEASURING_FRAME_OPS + 2 * MEASURING_ROW_OPS);
}

#[test]
fn font_scale_remeasures_rows_without_rebuild() {
    let builds = Rc::new(Cell::new(0_u32));
    let reference: Rc<Cell<Option<ElementId>>> = Rc::default();
    let (b, r) = (builds.clone(), reference.clone());
    let style = || {
        (
            TextStyle::new(16.0).with_line_height(1.25),
            Rgba(0, 0, 0, 255),
        )
    };
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let label = cx.text(|| "row".to_string(), style);
            r.set(Some(label));
            let list = virtual_list(
                || 100,
                ROW,
                move |_| {
                    let b = b.clone();
                    move |cx: &mut BuildCx| {
                        b.set(b.get() + 1);
                        let row = cx.element();
                        cx.bind_visual(row, || Visual::default().background(ROW_FILL));
                        let t = cx.text(|| "row".to_string(), style);
                        cx.set_children(row, &[t]);
                        row
                    }
                },
            )
            .measured()
            .build(cx);
            cx.set_children(root, &[label, list]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let label = reference.get().expect("built");
    let built = builds.get();
    for (scale, ms) in [(1.0, 16), (2.0, 32)] {
        app.set_font_scale(scale);
        settled(&mut app, ms);
        let line = app.layout_of(label).expect("laid out").h;
        let boxes = painted_boxes(&mut app, ms);
        assert!(boxes.len() > 3, "rows show");
        for (k, &(top, height)) in boxes.iter().enumerate() {
            assert_eq!(height, line, "row {k} at {scale}: the reference's height");
            assert_eq!(
                top,
                line * (k + 1) as f32,
                "row {k} at {scale}: the sum above"
            );
        }
    }
    assert_eq!(builds.get(), built, "measured again, not rebuilt");
}
