//! A measured list keeps the rows on screen still when a row above them takes a new height,
//! whatever moves the content then, and a jump to a row holds that row. Rows are told apart by
//! their fill, one colour an item.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use accesskit::{Action, Role};
use framebind_core::{
    App, BuildCx, FlingConfig, FlingCurve, FlingId, PlatformRequest, PointerEvent, PointerPhase,
    Rgba, Signal, TextStyle, View, Visual, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_test::heap;

use super::super::anchor::{MAX_ITEM_SEARCH_ROWS, find_item};
use super::measured::{Grown, Heights, mixed, quads, sized_row, sum_above};
use super::{MS, Probe, ROW, painter};
use crate::scroll::tests::{fake_report, the_host_fling};
use crate::tests::accessibility::{act, only, tree};
use crate::{ScrollHandle, ScrollPhase, virtual_list};

use ScrollPhase::{Animating, Bouncing, Dragging, Flinging, Idle};

/// Both curves a host may set. Under `Host` the host runs a release's fling.
pub(super) const CURVES: [FlingCurve; 2] = [FlingCurve::Spline, FlingCurve::Host];
/// The frames a list may take to rest after one change: the change's own, and the 8 that core
/// lets go on with a layout cut off at its round limit.
pub(super) const MAX_REST_FRAMES: usize = 1 + 8;

/// The fill of item `id`'s row.
pub(super) fn fill(id: usize) -> Rgba {
    Rgba((id >> 16) as u8, (id >> 8) as u8, id as u8, 255)
}

/// What the list's root hands out to the test.
#[derive(Clone, Copy)]
pub(super) struct Handles {
    pub(super) items: Signal<Vec<usize>>,
    pub(super) grown: Grown,
    pub(super) offset: Signal<f32>,
    pub(super) handle: ScrollHandle,
}

/// A 400 x 800 dp screen filled by a measured list of items keyed by id, each as tall as its
/// height function says, with a handle, its offset and the phases it told.
pub(super) struct Rig {
    pub(super) app: App,
    pub(super) probe: Rc<Probe>,
    pub(super) h: Handles,
    pub(super) heard: Rc<RefCell<Vec<ScrollPhase>>>,
    /// How many times the list called its key function.
    keys: Rc<Cell<usize>>,
    /// The frames whose layout was cut off at its round limit.
    pub(super) capped: usize,
    pub(super) now: i64,
}

/// A rig of items `0..len`, estimated `estimate` dp tall, its first frame drawn.
pub(super) fn rig(len: usize, estimate: f32, height: impl Fn(usize) -> f32 + 'static) -> Rig {
    let mut r = undrawn(len, estimate, Rc::new(height));
    r.frame(0);
    r
}

/// [`rig`] before its first frame.
pub(super) fn undrawn(len: usize, estimate: f32, height: Heights) -> Rig {
    let (probe, heard): (Rc<Probe>, Rc<RefCell<Vec<ScrollPhase>>>) = Default::default();
    let slot: Rc<Cell<Option<Handles>>> = Rc::default();
    let keys: Rc<Cell<usize>> = Rc::default();
    let (p, s, told, calls) = (probe.clone(), slot.clone(), heard.clone(), keys.clone());
    let mut app = App::new(painter(), move || {
        let h = Handles {
            items: signal((0..len).collect()),
            grown: signal(Vec::new()),
            offset: signal(0.0),
            handle: ScrollHandle::new(),
        };
        s.set(Some(h));
        virtual_list(
            move || h.items.with(Vec::len),
            estimate,
            move |i| {
                let id = h.items.with(|v| v[i]);
                sized_row(id, &p, &height, h.grown, fill(id))
            },
        )
        .measured()
        .key(move |i| {
            calls.set(calls.get() + 1);
            h.items.with(|v| v[i])
        })
        .offset(h.offset)
        .handle(h.handle)
        .on_phase(move |phase| told.borrow_mut().push(phase))
    });
    app.set_viewport(400, 800, 1.0);
    Rig {
        app,
        probe,
        h: slot.get().expect("built"),
        heard,
        keys,
        capped: 0,
        now: 0,
    }
}

impl Rig {
    /// Draws the frame at `ms`; whether another is wanted.
    pub(super) fn frame(&mut self, ms: i64) -> bool {
        self.now = ms;
        let out = self.app.frame(ms * MS);
        self.capped += usize::from(out.as_ref().is_some_and(|f| f.effects_capped));
        out.is_some_and(|f| f.wants_next)
    }

    /// The next frame, 16 ms on.
    pub(super) fn next(&mut self) -> bool {
        self.frame(self.now + 16)
    }

    /// Frames until none is wanted; how many were drawn.
    pub(super) fn rest(&mut self) -> usize {
        for drawn in 1..1_000 {
            if !self.next() {
                return drawn;
            }
        }
        panic!("the list never rested");
    }

    /// Runs `f` in the app's runtime and draws the next frame.
    pub(super) fn change(&mut self, f: impl FnOnce(Handles)) -> bool {
        let h = self.h;
        self.app.update(|| f(h));
        self.next()
    }

    pub(super) fn grow(&mut self, rows: &[(usize, f32)]) -> bool {
        let rows = rows.to_vec();
        self.change(move |h| h.grown.set(rows))
    }

    pub(super) fn offset(&mut self) -> f32 {
        let offset = self.h.offset;
        self.app.update(|| offset.get_untracked())
    }

    /// Scrolls down to `to` in jumps of at most 100 dp, a frame each, so every row is measured.
    pub(super) fn step_to(&mut self, to: f32) {
        while self.offset() < to {
            let next = (self.offset() + 100.0).min(to);
            self.change(|h| h.offset.set(next));
        }
    }

    /// Each row that shows: its item, screen top and height in dp, from the top down.
    pub(super) fn shown(&mut self) -> Vec<(usize, f32, f32)> {
        let ids: HashMap<[u32; 4], usize> = self
            .probe
            .live
            .borrow()
            .iter()
            .map(|&id| (to_linear_premul(fill(id)).map(f32::to_bits), id))
            .collect();
        let mut rows: Vec<_> = quads(&mut self.app, self.now)
            .into_iter()
            .filter_map(|(f, top, h)| ids.get(&f.map(f32::to_bits)).map(|&id| (id, top, h)))
            .collect();
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        rows
    }

    /// Item `id`'s screen top in dp. Panics when it does not show.
    pub(super) fn top(&mut self, id: usize) -> f32 {
        let shown = self.shown();
        let row = shown.iter().find(|r| r.0 == id);
        row.unwrap_or_else(|| panic!("item {id} shows, not only {shown:?}"))
            .1
    }

    /// The last row that shows and its bottom on screen, in dp.
    pub(super) fn bottom(&mut self) -> (usize, f32) {
        let &(id, top, h) = self.shown().last().expect("rows show");
        (id, top + h)
    }

    pub(super) fn touch(&mut self, phase: PointerPhase, y: f32) {
        let at = self.now * MS;
        self.app
            .pointer(PointerEvent::touch(phase, 0, 200.0, y, at));
    }

    /// Down at `from`, then five moves of `step` dp up the screen, a frame after each, and the
    /// lift: a fling. Under `Host`, the id of the fling the host runs.
    pub(super) fn flick(&mut self, curve: FlingCurve, from: f32, step: f32) -> Option<FlingId> {
        self.app
            .set_fling_config(FlingConfig::new(curve, 20.0, 8_000.0));
        self.touch(PointerPhase::Down, from);
        for i in 1..=5 {
            self.next();
            self.touch(PointerPhase::Move, from - step * i as f32);
        }
        self.touch(PointerPhase::Up, from - step * 5.0);
        (curve == FlingCurve::Host).then(|| the_host_fling(&mut self.app))
    }

    /// Frame `n` after a release, with the host's report of a fling at 1,200 dp/s before it when
    /// the host runs one.
    pub(super) fn fling_frame(&mut self, host: Option<FlingId>, n: i64) -> bool {
        self.fling_frame_at(1_200.0, host, n)
    }

    /// [`Rig::fling_frame`] for a host's fling at `speed` dp/s.
    pub(super) fn fling_frame_at(&mut self, speed: f32, host: Option<FlingId>, n: i64) -> bool {
        if let Some(id) = host {
            let (travelled, speed, state) = fake_report(speed, n * 16);
            let at = (self.now + 16) * MS;
            self.app.report_fling(id, travelled, speed, state, at);
        }
        self.next()
    }

    /// An accessibility service pages the list back. The next frame shows it.
    pub(super) fn page_back(&mut self) {
        assert!(page_back(&mut self.app), "it pages");
    }

    pub(super) fn fling_stops(&mut self) -> usize {
        let asked = self.app.take_requests();
        asked
            .iter()
            .filter(|r| matches!(r, PlatformRequest::FlingStop { .. }))
            .count()
    }
}

/// An accessibility service pages the app's one list back; whether it moved.
pub(super) fn page_back(app: &mut App) -> bool {
    let (list, _) = only(&tree(app), Role::List);
    act(app, list, Action::ScrollUp)
}

/// `rows` moved by `by` dp on screen.
fn moved(rows: &[(usize, f32, f32)], by: f32) -> Vec<(usize, f32, f32)> {
    rows.iter().map(|r| (r.0, r.1 + by, r.2)).collect()
}

#[test]
fn correction_above_keeps_anchor_row_still() {
    let mut r = rig(100, ROW, mixed);
    r.step_to(3_030.0);
    let before = r.shown();
    assert_eq!(before[0], (17, -180.0, mixed(17)), "row 17 is the anchor");
    // Built above the viewport, taller and then shorter: the frame that shows the new height
    // shows every row where it was.
    for (height, offset) in [(320.0, 3_150.0), (60.0, 2_890.0)] {
        let more = r.grow(&[(15, height)]);
        assert_eq!(r.shown(), before, "row 15 at {height} dp");
        assert_eq!(r.offset(), offset, "the position took the change");
        assert!(!more, "one frame settles it");
    }
    assert_eq!(*r.heard.borrow(), [], "no phase is told");
    assert_eq!(r.capped, 0, "every layout settles");
}

/// Several rows above change in one go: the shift is their sum (made once:
/// `correction_frame_costs_its_pinned_count`).
#[test]
fn changes_in_one_flush_add_up() {
    let mut r = rig(100, ROW, mixed);
    r.step_to(3_030.0);
    let before = r.shown();
    r.grow(&[(13, 90.0), (14, 200.0), (15, 333.0), (16, 51.0)]);
    assert_eq!(r.shown(), before);
    let by = 674.0 - (13..17).map(mixed).sum::<f32>();
    assert_eq!(r.offset(), 3_030.0 + by);
    assert_eq!(r.capped, 0, "every layout settles");
}

/// A scroll that brings no row in or out changes the anchor too.
#[test]
fn anchor_follows_a_scroll_that_builds_nothing() {
    let mut r = rig(50, ROW, |i| if i == 4 { 2_000.0 } else { 50.0 });
    let built = r.probe.live.borrow().clone();
    r.change(|h| h.offset.set(120.0));
    assert_eq!(*r.probe.live.borrow(), built, "the same rows");
    let before = r.shown();
    assert_eq!(before[0], (2, -20.0, 50.0));
    r.grow(&[(0, 80.0), (1, 20.0)]);
    assert_eq!(r.shown(), before);
    r.grow(&[(0, 80.0), (1, 90.0)]);
    assert_eq!(r.shown(), before);
}

#[test]
fn correction_below_moves_only_the_end() {
    let mut r = rig(100, ROW, mixed);
    r.step_to(3_030.0);
    let before = r.shown();
    // The anchor row itself, then the row under it: what is below the change moves by it.
    for (k, id) in [(0, 17), (1, 18)] {
        let grow = 30.0;
        r.grow(&[(id, mixed(id) + grow)]);
        let after = r.shown();
        assert_eq!(after[..k], before[..k], "above it nothing moves");
        assert_eq!(after[k], (id, before[k].1, before[k].2 + grow));
        let below = moved(&before[k + 1..], grow);
        assert_eq!(after[k + 1..], below[..after.len() - k - 1]);
        assert_eq!(r.offset(), 3_030.0);
        r.grow(&[]);
        assert_eq!(r.shown(), before);
    }
    assert_eq!(r.capped, 0, "every layout settles");
}

/// The anchor row becomes shorter than how far the viewport's top was into it: it is above the
/// viewport from then on, and the row under it is the anchor.
#[test]
fn shrunk_anchor_hands_over_to_the_next() {
    let mut r = rig(100, ROW, mixed);
    r.step_to(3_030.0);
    r.grow(&[(17, 100.0)]);
    let before = r.shown();
    assert_eq!(before[0].0, 19, "rows 17 and 18 went above: {before:?}");
    for height in [60.0, 240.0] {
        r.grow(&[(17, height)]);
        assert_eq!(r.shown(), before, "row 17 at {height} dp");
    }
}

#[test]
fn corrections_at_top_shift_nothing() {
    let mut r = rig(100, ROW, mixed);
    r.grow(&[(0, 180.0)]);
    assert_eq!(r.offset(), 0.0);
    assert_eq!(r.shown()[..2], [(0, 0.0, 180.0), (1, 180.0, mixed(1))]);
    // An item put in at the top shows there.
    r.change(|h| h.items.update(|v| v.insert(0, 999)));
    assert_eq!(r.offset(), 0.0);
    assert_eq!(r.shown()[0].0, 999);
    assert_eq!(r.capped, 0, "every layout settles");
}

/// Two lists flung the same way, one with rows above the viewport changing height on the way:
/// frame by frame the one's rows are where the other's are, both move on the same frames, and
/// no `FlingStop` is queued.
#[test]
fn correction_mid_fling_keeps_the_fling() {
    for curve in CURVES {
        let (mut r, mut plain) = (rig(300, ROW, mixed), rig(300, ROW, mixed));
        let mut host = [None, None];
        for (k, list) in [&mut r, &mut plain].into_iter().enumerate() {
            list.step_to(3_030.0);
            host[k] = list.flick(curve, 600.0, 20.0);
        }
        let mut grown = Vec::new();
        for n in 1..400 {
            if n % 4 == 0 && n < 24 {
                // A row built above the viewport: two above the first that shows.
                let above = r.shown()[0].0 - 2;
                if grown.iter().all(|&(row, _)| row != above) {
                    grown.push((above, mixed(above) + 70.0));
                }
                let rows = grown.clone();
                let h = r.h;
                r.app.update(move || h.grown.set(rows));
            }
            let more = (r.fling_frame(host[0], n), plain.fling_frame(host[1], n));
            let at = format!("{curve:?} frame {n}");
            let (rows, same) = (r.shown(), plain.shown());
            assert_eq!(rows.len(), same.len(), "{at}");
            for (a, b) in rows.iter().zip(&same) {
                assert!(a.0 == b.0 && (a.1 - b.1).abs() < 0.01, "{at}: {a:?} {b:?}");
            }
            assert_eq!(more.0, more.1, "{at}: both move on, or neither");
            if !more.0 {
                break;
            }
        }
        assert!(
            grown.len() >= 3,
            "{curve:?}: corrected on the way: {grown:?}"
        );
        let by = r.offset() - plain.offset() - 70.0 * grown.len() as f32;
        assert!(by.abs() < 0.01, "{curve:?}: {by} off");
        assert_eq!(r.fling_stops(), 0, "{curve:?}");
        assert_eq!(r.capped, 0, "{curve:?}: every layout settles");
        assert_eq!(*r.heard.borrow(), [Dragging, Flinging, Idle], "{curve:?}");
        assert!(!r.next(), "{curve:?}: at rest");
    }
}

#[test]
fn correction_mid_drag_keeps_finger_content() {
    let mut r = rig(100, ROW, mixed);
    r.step_to(3_030.0);
    r.touch(PointerPhase::Down, 600.0);
    r.touch(PointerPhase::Move, 580.0);
    r.next();
    let start = r.shown();
    for (k, height) in [(1, 320.0), (2, 70.0), (3, 260.0)] {
        r.touch(PointerPhase::Move, 580.0 - 10.0 * k as f32);
        r.grow(&[(15, height)]);
        let rows = r.shown();
        let same = moved(&start, -10.0 * k as f32);
        assert_eq!(rows[..5], same[..5], "move {k}: by the finger alone");
    }
    assert_eq!(*r.heard.borrow(), [Dragging]);
    assert_eq!(r.capped, 0, "every layout settles");
}

/// Held past the end, the content shows as far out as before whichever way a row above the
/// viewport changes, also by more than the overscroll.
#[test]
fn correction_past_the_end_keeps_the_overscroll() {
    for height in [260.0, 100.0, 1_000.0] {
        let mut r = rig(100, ROW, mixed);
        r.step_to(sum_above(100, mixed) - 800.0);
        assert_eq!(r.bottom(), (99, 800.0), "at the end");
        r.touch(PointerPhase::Down, 700.0);
        r.touch(PointerPhase::Move, 680.0);
        r.touch(PointerPhase::Move, 580.0);
        r.next();
        let before = r.shown();
        let (_, bottom) = r.bottom();
        assert!(bottom < 770.0, "pulled past the end: {bottom}");
        let above = before[0].0 - 1;
        r.grow(&[(above, height)]);
        let after = r.shown();
        assert_eq!(after.len(), before.len());
        for (a, b) in after.iter().zip(&before) {
            assert!(
                a.0 == b.0 && (a.1 - b.1).abs() < 0.01,
                "{height}: {a:?} {b:?}"
            );
        }
        // Let go, it springs back to the end.
        r.next();
        r.touch(PointerPhase::Up, 580.0);
        r.rest();
        assert_eq!(r.bottom(), (99, 800.0), "{height}: back at the end");
        assert_eq!(*r.heard.borrow(), [Dragging, Bouncing, Idle]);
        assert_eq!(r.capped, 0, "{height}: every layout settles");
    }
}

/// A bounce at the end goes on over a correction above, and lands with the last row at the
/// viewport's bottom.
#[test]
fn correction_mid_bounce_moves_the_edge() {
    let mut lists = [rig(100, ROW, mixed), rig(100, ROW, mixed)];
    for r in &mut lists {
        r.step_to(sum_above(100, mixed) - 800.0);
        r.touch(PointerPhase::Down, 700.0);
        r.touch(PointerPhase::Move, 680.0);
        r.touch(PointerPhase::Move, 480.0);
        r.next();
        r.touch(PointerPhase::Up, 480.0);
        r.next();
    }
    let [mut r, mut plain] = lists;
    let above = r.shown()[0].0 - 1;
    let h = r.h;
    r.app.update(move || h.grown.set(vec![(above, 500.0)]));
    loop {
        let more = (r.next(), plain.next());
        let (a, b) = (r.bottom().1, plain.bottom().1);
        assert!((a - b).abs() < 0.01, "{a} {b}");
        assert_eq!(more.0, more.1);
        if !more.0 {
            break;
        }
    }
    assert_eq!(r.bottom(), (99, 800.0));
    assert_eq!(*r.heard.borrow(), [Dragging, Bouncing, Idle]);
    assert_eq!(r.capped, 0, "every layout settles");
}

/// Rows never measured come in above the viewport during a drag back up: every row that shows
/// moves by the finger's move and nothing else.
#[test]
fn rows_coming_in_above_move_nothing() {
    let mut r = rig(10_000, ROW, mixed);
    r.change(|h| h.handle.jump_to_row(500));
    r.rest();
    r.touch(PointerPhase::Down, 100.0);
    r.touch(PointerPhase::Move, 120.0);
    r.next();
    let mut last = r.shown();
    for k in 1..=60 {
        r.touch(PointerPhase::Move, 120.0 + 10.0 * k as f32);
        assert!(!r.next(), "move {k} settles in its frame");
        let now = r.shown();
        for &(id, top, _) in &last {
            if let Some(row) = now.iter().find(|row| row.0 == id) {
                assert_eq!(row.1, top + 10.0, "move {k}: item {id}");
            }
        }
        last = now;
    }
    assert!(last[0].0 < 497, "rows came in: {last:?}");
    assert_eq!(r.capped, 0, "every layout settles");
}

/// A fling back up through rows never measured goes frame by frame where it goes through rows
/// that all were.
#[test]
fn fling_up_through_unmeasured_rows_runs_on() {
    for curve in CURVES {
        let (mut r, mut measured) = (rig(1_000, ROW, mixed), rig(1_000, ROW, mixed));
        for row in (440..500).step_by(4) {
            measured.change(|h| h.handle.jump_to_row(row));
        }
        let mut host = [None, None];
        for (k, list) in [&mut r, &mut measured].into_iter().enumerate() {
            list.change(|h| h.handle.jump_to_row(500));
            list.rest();
            host[k] = list.flick(curve, 200.0, -20.0);
        }
        for n in 1..400 {
            let more = (r.fling_frame(host[0], n), measured.fling_frame(host[1], n));
            let at = format!("{curve:?} frame {n}");
            let (rows, same) = (r.shown(), measured.shown());
            assert_eq!(rows.len(), same.len(), "{at}");
            for (a, b) in rows.iter().zip(&same) {
                assert!(a.0 == b.0 && (a.1 - b.1).abs() < 0.05, "{at}: {a:?} {b:?}");
            }
            assert_eq!(more.0, more.1, "{at}: both move on, or neither");
            if !more.0 {
                break;
            }
        }
        assert!(r.shown()[0].0 < 498, "{curve:?}: it flung");
        assert_eq!(r.fling_stops(), 0, "{curve:?}");
        assert_eq!(r.capped, 0, "{curve:?}: every layout settles");
        assert_eq!(*r.heard.borrow(), [Dragging, Flinging, Idle], "{curve:?}");
    }
}

#[test]
fn jump_to_row_survives_later_measuring() {
    let mut r = rig(10_000, ROW, mixed);
    let more = r.change(|h| h.handle.jump_to_row(5_000));
    assert_eq!(r.top(5_000), 0.0, "the frame of the jump shows it");
    if more {
        r.rest();
    }
    assert_eq!(r.top(5_000), 0.0, "with the rows above it measured");
    let offset = r.offset();
    r.grow(&[(4_998, 777.0), (4_999, 1.0)]);
    assert_eq!(r.top(5_000), 0.0, "and measured again");
    assert_ne!(r.offset(), offset);
    // Again, to where it is.
    r.change(|h| h.handle.jump_to_row(5_000));
    r.grow(&[]);
    assert_eq!(r.top(5_000), 0.0);
    assert_eq!(r.capped, 0, "every layout settles");
}

/// Far down, an `f32` offset moves in steps of 0.25 dp and more, so the row jumped to has its
/// top at no offset: worked out again from the offset, the anchor is the row above.
#[test]
fn far_row_stays_still_at_a_fractional_top() {
    let estimate = 7.3_f32;
    let top = |i: usize| i as f64 * f64::from(estimate);
    let row = (547_900..548_000)
        .find(|&i| f64::from(top(i) as f32) < top(i) - 0.05)
        .expect("a top that rounds down");
    assert!((3_990_000.0..4_010_000.0).contains(&top(row)));
    let mut r = rig(1_000_000, estimate, move |_| estimate);
    r.change(|h| h.handle.jump_to_row(row));
    r.rest();
    assert_eq!(r.top(row), 0.0);
    for height in [19.7, 40.1, 2.6] {
        r.grow(&[(row - 1, height)]);
        assert_eq!(r.top(row), 0.0, "the row above at {height} dp");
    }
    // Drags away and back keep the anchor: the offset is the same again.
    for (k, away) in [560.0, 571.25, 543.5, 420.0].into_iter().enumerate() {
        r.touch(PointerPhase::Down, 600.0);
        for y in [580.0, away, 580.0] {
            r.touch(PointerPhase::Move, y);
            r.next();
        }
        assert_eq!(r.top(row), 0.0);
        r.grow(&[(row - 1, 11.0 + k as f32)]);
        assert_eq!(r.top(row), 0.0, "after a drag to {away}");
        r.frame(r.now + 200);
        r.touch(PointerPhase::Up, 580.0);
        r.rest();
    }
    // Back near the start, what rounding left of the position there is gone.
    r.grow(&[]);
    let left = top(row) - f64::from(r.offset());
    assert!(left > 0.05, "the row's top is {left} dp from the offset");
    r.change(|h| h.offset.set(1_000.0));
    r.rest();
    assert_eq!(r.offset(), 1_000.0);
    let before = r.shown();
    let above = before[0].0 - 1;
    r.grow(&[(above, 20.0)]);
    for (a, b) in r.shown().iter().zip(&before) {
        assert!(a.0 == b.0 && (a.1 - b.1).abs() < 0.001, "{a:?} {b:?}");
    }
}

#[test]
fn jump_near_the_end_shows_the_end() {
    // The last row's top is past the range: the jump ends at the end of the list, also once
    // the rows there are measured and take more room than the estimate.
    let mut r = rig(10_000, ROW, |i| 2.0 * mixed(i));
    r.change(|h| h.handle.jump_to_row(9_999));
    r.rest();
    assert_eq!(r.bottom(), (9_999, 800.0));
    // At rest there, a row in view that grows moves what is below it, as anywhere else.
    let before = r.shown();
    let (id, _, height) = before[1];
    r.grow(&[(id, height + 40.0)]);
    let after = r.shown();
    assert_eq!(after[..1], before[..1]);
    assert_eq!(after[1], (id, before[1].1, height + 40.0));
    // Before the first frame too.
    let mut r = undrawn(10_000, ROW, Rc::new(|i| 2.0 * mixed(i)));
    let handle = r.h.handle;
    r.app.update(|| handle.jump_to_row(9_999));
    r.rest();
    assert_eq!(r.bottom(), (9_999, 800.0));
}

#[test]
fn jump_to_an_item_just_added_shows_it() {
    let mut r = rig(1_000, ROW, mixed);
    r.change(|h| h.handle.jump_to_row(999));
    r.rest();
    r.change(|h| {
        h.items.update(|v| v.push(2_000));
        h.handle.jump_to_row(1_000);
    });
    r.rest();
    assert_eq!(r.bottom(), (2_000, 800.0));
    // One that comes with no call moves nothing: the list does not stick to its end.
    let before = r.shown();
    r.change(|h| h.items.update(|v| v.push(2_001)));
    r.rest();
    assert_eq!(r.shown(), before);
    // A screen of them, and a call to one in the middle.
    r.change(|h| {
        h.items.update(|v| v.extend(2_002..2_052));
        h.handle.jump_to_row(1_010);
    });
    r.rest();
    assert_eq!(r.top(2_010), 0.0);
    // The row a call names is in the new items: the row built there before shows another.
    r.change(|h| h.offset.set(150.0));
    r.change(|h| {
        h.items.update(|v| v.insert(0, 3_001));
        h.handle.jump_to_row(4);
    });
    r.rest();
    assert_eq!(r.top(3), 0.0);
    // And at the top.
    r.change(|h| {
        h.items.update(|v| v.insert(0, 3_000));
        h.handle.jump_to_row(0);
    });
    r.rest();
    assert_eq!(r.shown()[0].0, 3_000);
    assert_eq!(r.offset(), 0.0);
}

#[test]
fn animate_to_row_lands_on_measured_top() {
    // Down through rows not measured, in the three viewports and from further away, then back
    // up through rows a jump passed over.
    let height = |i: usize| 1.5 * mixed(i);
    for to in [10, 20, 400] {
        let mut r = rig(1_000, ROW, height);
        r.change(|h| h.handle.animate_to_row(to));
        let mut last = r.offset();
        while r.next() {
            let now = r.offset();
            assert!(now >= last, "row {to}: never back: {now} after {last}");
            last = now;
        }
        assert_eq!(r.top(to), 0.0, "row {to}");
        assert_eq!(*r.heard.borrow(), [Animating, Idle]);
        assert!(r.app.frame((r.now + 16) * MS).is_none(), "at rest");
    }
    let mut r = rig(1_000, ROW, height);
    r.change(|h| h.handle.jump_to_row(420));
    r.rest();
    r.change(|h| h.handle.animate_to_row(405));
    r.rest();
    assert_eq!(r.top(405), 0.0, "back up");
    r.grow(&[(404, 10.0)]);
    assert_eq!(r.top(405), 0.0, "and it is the anchor");
}

/// An animated scroll up to a place in the list, not a row, ends there: the rows measured on the
/// way lie below it.
#[test]
fn animate_to_start_reaches_the_start() {
    for to in [0.0, 1_000.0] {
        let mut r = rig(10_000, ROW, |_| 150.0);
        r.change(|h| h.handle.jump_to_row(5_000));
        r.rest();
        r.change(|h| h.handle.animate_to(to));
        r.rest();
        assert_eq!(r.offset(), to);
        assert_eq!(*r.heard.borrow(), [Animating, Idle]);
    }
    let mut r = rig(10_000, ROW, |_| 150.0);
    r.change(|h| h.handle.jump_to_row(5_000));
    r.change(|h| h.handle.animate_to(0.0));
    r.rest();
    assert_eq!(r.top(0), 0.0);
}

/// Items go above while the list animates to a row: it lands on the item it was sent to.
#[test]
fn animated_row_moves_with_its_item() {
    let mut r = rig(1_000, ROW, |i| 1.5 * mixed(i));
    r.change(|h| h.handle.jump_to_row(100));
    r.rest();
    r.change(|h| h.handle.animate_to_row(112));
    r.next();
    r.change(|h| h.items.update(|v| drop(v.drain(10..40))));
    r.rest();
    assert_eq!(r.top(112), 0.0);
}

#[test]
fn animate_to_last_row_shows_the_end() {
    let mut r = rig(1_000, ROW, |i| 2.0 * mixed(i));
    r.change(|h| h.handle.animate_to_row(999));
    r.rest();
    assert_eq!(r.bottom(), (999, 800.0));
    assert_eq!(*r.heard.borrow(), [Animating, Idle]);
}

/// A scroll that takes over from a row call drops its row: later measuring moves nothing
/// towards it.
#[test]
fn a_new_scroll_drops_the_row() {
    let mut r = rig(1_000, ROW, mixed);
    r.change(|h| h.handle.animate_to_row(30));
    r.next();
    // Far enough that rows are measured on the way.
    r.change(|h| h.handle.animate_to(3_400.0));
    r.rest();
    assert_eq!(r.offset(), 3_400.0);
    // A touch takes over, drags rows in from below, and lets go at rest.
    r.change(|h| h.handle.animate_to_row(60));
    r.next();
    r.touch(PointerPhase::Down, 700.0);
    r.touch(PointerPhase::Move, 680.0);
    let held = r.offset();
    for k in 1..=10 {
        r.touch(PointerPhase::Move, 680.0 - 50.0 * k as f32);
        r.next();
    }
    r.frame(r.now + 200);
    r.touch(PointerPhase::Up, 180.0);
    r.rest();
    assert_eq!(r.offset(), held + 500.0, "by the finger alone");
}

#[test]
fn deleting_above_keeps_the_viewport_still() {
    // Mixed heights, and rows all of one height, where only the indices move.
    for height in [mixed as fn(usize) -> f32, |_| ROW] {
        let mut r = rig(200, ROW, height);
        r.change(|h| h.handle.jump_to_row(100));
        r.change(|h| h.offset.update(|o| *o += 30.0));
        r.rest();
        let before = r.shown();
        let built = r.probe.builds.borrow().clone();
        assert_eq!(before[0].1, -30.0);
        // One above, out of range; one built above the viewport; twenty of them; then fifty put
        // in above.
        r.change(|h| h.items.update(|v| v.retain(|&id| id != 3)));
        assert_eq!(r.shown(), before, "item 3 goes");
        r.change(|h| h.items.update(|v| v.retain(|&id| id != 98)));
        assert_eq!(r.shown(), before, "item 98 goes");
        r.change(|h| h.items.update(|v| v.retain(|&id| !(20..40).contains(&id))));
        assert_eq!(r.shown(), before, "items 20 to 39 go");
        r.change(|h| h.items.update(|v| drop(v.splice(5..5, 1_000..1_050))));
        r.rest();
        assert_eq!(r.shown(), before, "items 1,000 to 1,049 come");
        for &(id, ..) in &before {
            assert_eq!(
                r.probe.builds.borrow()[&id],
                built[&id],
                "item {id} is kept"
            );
        }
    }
}

/// An item is looked for on both sides of where it was, the nearest first, and no further than
/// the limit. Without it, the nearest of the items built below it takes its place.
#[test]
fn item_search_stops_at_its_limit() {
    // `now` holds (the row an item is in, the row it was in).
    let find = |from, len, now: &[(usize, usize)]| {
        find_item(from, len, |row| {
            now.iter().find(|at| at.0 == row).map(|at| at.1)
        })
    };
    assert_eq!(find(50, 100, &[(50, 50)]), Some(50));
    assert_eq!(find(50, 100, &[(40, 50), (41, 51)]), Some(40));
    assert_eq!(find(50, 100, &[(60, 50), (59, 49)]), Some(60));
    assert_eq!(find(50, 60, &[(60, 50)]), None, "past the rows");
    assert_eq!(find(50, 20, &[(19, 50)]), Some(19), "the rows end above it");
    // Gone: rows 51 and 49 stayed, and 53.
    assert_eq!(find(50, 100, &[(48, 53), (47, 51), (46, 49)]), Some(47));
    assert_eq!(find(50, 100, &[(46, 49)]), None, "only rows above stayed");
    let (from, most) = (5_000, MAX_ITEM_SEARCH_ROWS);
    for at in [from + most, from - most] {
        assert_eq!(find(from, 10_000, &[(at, from)]), Some(at));
    }
    for at in [from + most + 1, from - most - 1] {
        assert_eq!(find(from, 10_000, &[(at, from)]), None);
    }
    assert_eq!(find(0, 0, &[(0, 0)]), None);
}

/// Through a list: an item that moved by the limit is followed, one that moved further is not.
#[test]
fn moved_item_is_followed_to_the_limit() {
    for (by, followed) in [
        (MAX_ITEM_SEARCH_ROWS, true),
        (MAX_ITEM_SEARCH_ROWS + 1, false),
    ] {
        let mut r = rig(5_000, ROW, |_| ROW);
        r.change(|h| h.handle.jump_to_row(2_000));
        r.rest();
        r.change(|h| {
            h.items.update(|v| {
                let item = v.remove(2_000);
                v.insert(2_000 + by, item);
            });
        });
        r.rest();
        assert_eq!(r.shown()[0].0 == 2_000, followed, "moved by {by} rows");
        // Not followed, it is taken as gone: the item that was below it is at the top.
        assert!(followed || r.top(2_001) == 0.0);
    }
}

/// The item at the viewport's top goes with items above and below it: the rows in view close up
/// over the ones that went, and none of those that stayed leaves the view.
#[test]
fn deleting_the_anchor_with_rows_above_closes_up() {
    for height in [mixed as fn(usize) -> f32, |_| ROW] {
        let mut r = rig(200, ROW, height);
        r.change(|h| h.handle.jump_to_row(50));
        r.change(|h| h.offset.update(|o| *o += 20.0));
        r.rest();
        let shown: Vec<usize> = r.shown().iter().map(|row| row.0).collect();
        assert_eq!(shown[0], 50);
        r.change(|h| h.items.update(|v| v.retain(|id| !(45..=52).contains(id))));
        r.rest();
        let after = r.shown();
        assert_eq!((after[0].0, after[0].1), (53, -20.0));
        let stayed: Vec<usize> = shown.into_iter().filter(|&id| id > 52).collect();
        let now: Vec<usize> = after.iter().map(|row| row.0).collect();
        assert_eq!(now[..stayed.len()], stayed[..]);
    }
}

/// A tall item goes with rows above it while the view is deep in it: the short one that takes its
/// place ends above the viewport, so it is above from then on, and what it does moves nothing.
#[test]
fn short_item_in_a_tall_ones_place_is_above() {
    let mut r = rig(200, ROW, |i| if i == 50 { 300.0 } else { 60.0 });
    r.change(|h| h.handle.jump_to_row(50));
    r.rest();
    r.change(|h| h.offset.update(|o| *o += 250.0));
    r.rest();
    r.change(|h| h.items.update(|v| v.retain(|id| !(46..=50).contains(id))));
    r.rest();
    let before = r.shown();
    assert_eq!(
        (before[0].0, before[0].1),
        (55, -10.0),
        "51 to 54 are above"
    );
    r.grow(&[(51, 140.0)]);
    assert_eq!(r.shown(), before);
}

/// The rows looked at for an item are not followed: a change of one far from the view runs no key.
#[test]
fn item_search_follows_no_row() {
    type Kept = (Signal<Vec<Signal<usize>>>, ScrollHandle);
    let (slot, calls): (Rc<Cell<Option<Kept>>>, Rc<Cell<usize>>) = Default::default();
    let (s, count) = (slot.clone(), calls.clone());
    let mut app = App::new(painter(), move || {
        let items = signal((0..3_000).map(signal).collect::<Vec<_>>());
        let handle = ScrollHandle::new();
        s.set(Some((items, handle)));
        virtual_list(
            move || items.with(Vec::len),
            ROW,
            |_| |cx: &mut BuildCx| cx.element(),
        )
        .measured()
        .key(move |i| {
            count.set(count.get() + 1);
            items.with(|v| v[i]).get()
        })
        .handle(handle)
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    let (items, handle) = slot.get().expect("built");
    app.update(|| handle.jump_to_row(1_500));
    let ms = rest_within_limit(&mut app, 0, "jumped");
    // The item at the top goes, so all 2,001 rows around it are looked at.
    app.update(|| {
        items.update(|v| {
            v.remove(1_500);
        })
    });
    rest_within_limit(&mut app, ms, "removed");
    assert!(calls.get() > 2_000, "it searched");
    let (far, before) = (app.update(|| items.with(|v| v[800])), calls.get());
    app.update(|| far.set(9_999));
    assert_eq!(calls.get(), before);
}

/// The key function runs once more than for the rows built in each run of the keys, and not at
/// all in a frame that builds no row; only the run after the anchor's item went looks further, at
/// most 2,001 rows.
#[test]
fn item_search_calls_the_key_once_a_run() {
    let mut r = rig(5_000, ROW, |_| ROW);
    r.change(|h| h.handle.jump_to_row(2_000));
    r.rest();
    let curve = FlingCurve::Spline;
    r.flick(curve, 600.0, 40.0);
    let (mut built, mut still) = (0, 0);
    for n in 1..400 {
        let (live, calls) = (r.probe.live.borrow().clone(), r.keys.get());
        let more = r.fling_frame(None, n);
        let calls = r.keys.get() - calls;
        let rows = r.probe.live.borrow().len();
        if *r.probe.live.borrow() == live {
            assert_eq!(calls, 0, "frame {n} builds no row");
            still += 1;
        } else {
            assert_eq!(calls, rows + 1, "frame {n} builds a row");
            built += 1;
        }
        if !more {
            break;
        }
    }
    assert!(built > 3 && still > 10, "{built} frames and {still}");
    let calls = r.keys.get();
    assert!(!r.next(), "at rest");
    assert_eq!(r.keys.get(), calls);
    // The top item goes, alone and with every other one built.
    for gone in [1, 40] {
        let first = r.shown()[0].0;
        let calls = r.keys.get();
        r.change(|h| {
            h.items
                .update(|v| v.retain(|id| !(first..first + gone).contains(id)))
        });
        r.rest();
        let calls = r.keys.get() - calls;
        let rows = r.probe.live.borrow().len();
        assert!(calls > 2_000, "it searched: {calls}");
        assert!(calls <= 2_001 + 2 * (rows + 1), "one search: {calls}");
    }
}

/// The item at the viewport's top goes: the rows below it move up and the rest stays, as in a
/// list of fixed rows.
#[test]
fn deleting_the_anchor_item_keeps_the_index() {
    let mut r = rig(200, ROW, |_| ROW);
    r.change(|h| h.offset.set(5_030.0));
    r.rest();
    let before = r.shown();
    assert_eq!(before[0], (50, -30.0, ROW));
    r.change(|h| h.items.update(|v| v.retain(|&id| id != 50)));
    let after = r.shown();
    assert_eq!(after[0], (51, -30.0, ROW));
    assert_eq!(r.offset(), 5_030.0);
}

/// An app that changes its items and writes the offset in one go gets its offset, not the kept
/// row.
#[test]
fn an_offset_write_wins_over_the_kept_row() {
    let mut r = rig(200, ROW, mixed);
    r.change(|h| h.handle.jump_to_row(100));
    r.rest();
    r.change(|h| {
        h.items.update(|v| drop(v.drain(..60)));
        h.offset.set(0.0);
    });
    r.rest();
    assert_eq!(r.offset(), 0.0);
    assert_eq!(r.shown()[0], (60, 0.0, mixed(60)));
}

/// The list shrinks under the position: it clamps to the new end, as a fixed list does, and
/// from there the rows that come in above move nothing.
#[test]
fn shrinking_under_the_position_clamps() {
    let mut r = rig(200, ROW, mixed);
    r.change(|h| h.handle.jump_to_row(150));
    r.rest();
    r.change(|h| h.items.update(|v| v.truncate(20)));
    r.rest();
    let shown = r.shown();
    assert!(shown[0].1 <= 0.0 && r.bottom().1 >= 800.0, "{shown:?}");
    r.change(|h| h.handle.jump_to_row(19));
    r.rest();
    assert_eq!(r.bottom(), (19, 800.0));
    r.grow(&[(14, 333.0)]);
    assert_eq!(r.bottom(), (19, 800.0));
    r.change(|h| h.items.update(Vec::clear));
    r.rest();
    assert_eq!((r.offset(), r.shown().len()), (0.0, 0));
}

/// A list of 1,000 rows of one to four lines of text (more on a narrower screen), with a handle,
/// whose rows hear the pointer. Returns the app, the handle and the count of hover changes told.
pub(super) fn text_rows() -> (App, ScrollHandle, Rc<Cell<u32>>) {
    let (slot, hovers): (Rc<Cell<Option<ScrollHandle>>>, Rc<Cell<u32>>) = Default::default();
    let (s, heard) = (slot.clone(), hovers.clone());
    let mut app = App::new(painter(), move || {
        let handle = ScrollHandle::new();
        s.set(Some(handle));
        virtual_list(|| 1_000, 60.0, move |i| text_row(i, heard.clone()))
            .measured()
            .handle(handle)
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    (app, slot.get().expect("built"), hovers)
}

/// Row `i` of [`text_rows`].
fn text_row(i: usize, hovers: Rc<Cell<u32>>) -> impl View {
    move |cx: &mut BuildCx| {
        let row = cx.element();
        cx.bind_visual(row, move || Visual::default().background(fill(i)));
        let style = || {
            let style = TextStyle::new(16.0).with_line_height(1.25);
            (style, Rgba(255, 255, 255, 255))
        };
        let label = cx.text(
            move || ["a line of a text row"; 4][..=i % 4].join("\n"),
            style,
        );
        cx.set_children(row, &[label]);
        cx.on_hover_change(row, move |_| hovers.set(hovers.get() + 1));
        row
    }
}

/// Each text row that shows: its index and screen top.
pub(super) fn text_tops(app: &mut App, ms: i64) -> HashMap<usize, f32> {
    let fills: HashMap<[u32; 4], usize> = (0..1_000)
        .map(|i| (to_linear_premul(fill(i)).map(f32::to_bits), i))
        .collect();
    quads(app, ms)
        .into_iter()
        .filter_map(|(f, top, _)| fills.get(&f.map(f32::to_bits)).map(|&i| (i, top)))
        .collect()
}

/// Draws frames from `ms` until none is wanted, at most [`MAX_REST_FRAMES`]; the last one's time.
pub(super) fn rest_within_limit(app: &mut App, mut ms: i64, what: &str) -> i64 {
    for _ in 0..MAX_REST_FRAMES {
        ms += 16;
        if !app.frame(ms * MS).is_some_and(|f| f.wants_next) {
            return ms;
        }
    }
    panic!("{what}: not at rest after {MAX_REST_FRAMES} frames");
}

/// After the font scale changes, the rows out of range keep their old heights until they are
/// built: each is corrected above the viewport on the way back up, and nothing else moves.
#[test]
fn rows_of_the_old_scale_move_nothing() {
    let (mut app, handle, _) = text_rows();
    // Down through every row, so all are measured at scale 1.
    let mut ms = 0;
    for row in (0..200).step_by(5) {
        app.update(|| handle.jump_to_row(row));
        ms = rest_within_limit(&mut app, ms, "down");
    }
    let anchor = text_tops(&mut app, ms)[&195];
    assert_eq!(anchor, 0.0);
    app.set_font_scale(1.6);
    ms = rest_within_limit(&mut app, ms, "scaled");
    assert_eq!(text_tops(&mut app, ms)[&195], 0.0, "the change keeps it");
    let mut last = text_tops(&mut app, ms);
    let touch = |app: &mut App, phase, y: f32, ms: i64| {
        app.pointer(PointerEvent::touch(phase, 0, 200.0, y, ms * MS));
    };
    touch(&mut app, PointerPhase::Down, 50.0, ms);
    touch(&mut app, PointerPhase::Move, 70.0, ms);
    for k in 1..=70 {
        ms += 16;
        touch(&mut app, PointerPhase::Move, 70.0 + 10.0 * k as f32, ms);
        app.frame(ms * MS);
        let now = text_tops(&mut app, ms);
        for (i, top) in &now {
            if let Some(was) = last.get(i) {
                assert!(
                    (top - was - 10.0).abs() < 0.01,
                    "move {k}, row {i}: {was} {top}"
                );
            }
        }
        last = now;
    }
    assert!(last.keys().min() < Some(&188), "rows came in above");
}

/// The end was measured before the font scale grew: a jump to the last row still ends with the
/// last row at the viewport's bottom, since the rows there are measured again as they are built.
#[test]
fn jump_to_last_row_after_font_change_shows_it() {
    let (mut app, handle, _) = text_rows();
    let mut ms = 0;
    for row in [999, 0] {
        app.update(|| handle.jump_to_row(row));
        ms = rest_within_limit(&mut app, ms, "before");
    }
    app.set_font_scale(2.0);
    ms = rest_within_limit(&mut app, ms, "scaled");
    app.update(|| handle.jump_to_row(999));
    ms = rest_within_limit(&mut app, ms, "after");
    let rows = quads(&mut app, ms);
    let last = to_linear_premul(fill(999));
    let shown = rows.iter().find(|r| r.0 == last).map(|r| r.1 + r.2);
    assert_eq!(shown, Some(800.0), "the last row ends at the bottom");
}

/// Far down the list the width changes, which wraps every row anew, and then the height: the row
/// at the top stays there.
#[test]
fn resize_keeps_the_top_row() {
    let (mut app, handle, _) = text_rows();
    app.update(|| handle.jump_to_row(500));
    let mut ms = rest_within_limit(&mut app, 0, "jumped");
    app.update(|| handle.jump_to_row(495));
    ms = rest_within_limit(&mut app, ms, "jumped back");
    let wide = text_tops(&mut app, ms);
    assert_eq!(wide[&495], 0.0);
    for (width, height) in [(120, 800), (120, 500), (400, 800)] {
        app.set_viewport(width, height, 1.0);
        ms = rest_within_limit(&mut app, ms, &format!("{width} x {height}"));
        let tops = text_tops(&mut app, ms);
        assert_eq!(tops[&495], 0.0, "{width} x {height}");
        assert_eq!(tops[&496] == wide[&496], width == 400, "the rows wrapped");
    }
}

/// Pulled past the start while the first rows change height: the overscroll stays, and let go
/// the list springs back to 0.
#[test]
fn correction_past_the_start_keeps_the_overscroll() {
    for curve in CURVES {
        let mut r = rig(100, ROW, mixed);
        r.app
            .set_fling_config(FlingConfig::new(curve, 20.0, 8_000.0));
        r.touch(PointerPhase::Down, 100.0);
        r.touch(PointerPhase::Move, 120.0);
        r.touch(PointerPhase::Move, 320.0);
        r.next();
        let (pulled, top) = (r.offset(), r.top(0));
        assert!(pulled < -30.0, "pulled past the start: {pulled}");
        for rows in [&[(0, 90.0)][..], &[(0, 90.0), (1, 260.0)], &[(0, 400.0)]] {
            r.grow(rows);
            assert_eq!((r.offset(), r.top(0)), (pulled, top), "{curve:?}: {rows:?}");
        }
        r.frame(r.now + 200);
        r.touch(PointerPhase::Up, 320.0);
        r.rest();
        assert_eq!((r.offset(), r.top(0)), (0.0, 0.0), "{curve:?}");
        assert_eq!(*r.heard.borrow(), [Dragging, Bouncing, Idle], "{curve:?}");
    }
}

/// With time moving and a pointer resting on a row, the list rests within the limit after a
/// jump into rows not measured and after a change of the font scale.
#[test]
fn list_rests_under_a_resting_pointer() {
    let (mut app, handle, hovers) = text_rows();
    let mut ms = 16;
    app.hover(200.0, 400.0, ms * MS);
    for row in [500, 20, 999, 0, 731] {
        app.update(|| handle.jump_to_row(row));
        ms = rest_within_limit(&mut app, ms, &format!("row {row}"));
        assert!(app.frame((ms + 16) * MS).is_none(), "at rest");
        if page_back(&mut app) {
            ms = rest_within_limit(&mut app, ms, &format!("a page back from row {row}"));
            assert!(app.frame((ms + 16) * MS).is_none(), "at rest");
        }
        app.update(|| handle.jump_to_row(row));
        ms = rest_within_limit(&mut app, ms, &format!("row {row} again"));
    }
    for scale in [2.0, 0.85, 1.3] {
        app.set_font_scale(scale);
        ms = rest_within_limit(&mut app, ms, &format!("scale {scale}"));
        assert_eq!(text_tops(&mut app, ms)[&731], 0.0, "scale {scale}");
        assert!(app.frame((ms + 16) * MS).is_none(), "at rest");
        assert_eq!(app.next_deadline_ns(), None);
    }
    assert!(hovers.get() > 5, "the pointer was on rows");
}

/// Jumps into rows of half to three times the estimate, never measured: each settles in its own
/// frame, with its row at the top and the viewport filled.
#[test]
fn jumps_into_unmeasured_rows_settle_at_once() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % below
    };
    let heights: Vec<f32> = (0..20_000).map(|_| 50.0 + random(251) as f32).collect();
    let mut r = rig(20_000, ROW, move |i| heights[i]);
    for _ in 0..200 {
        let row = random(19_900);
        let more = r.change(|h| h.handle.jump_to_row(row));
        assert!(!more, "row {row} rests after its frame");
        assert_eq!(r.top(row), 0.0);
        let (_, bottom) = r.bottom();
        assert!(bottom >= 800.0, "row {row}: the viewport is filled");
    }
}

/// The heap operations of a frame in which a row above the viewport takes a new height, with 17
/// rows built and 14 of them below it, from the write that grows the row on. All but
/// [`SHIFT_OPS`] of them are the new height's own, as for a row in view: the row's layout, the
/// slots that read the index again, [`MOVED_SLOT_OPS`] for each slot that moves, and the second
/// layout. 576 before effect reruns kept their lists' room (2026-12-17).
const CORRECTION_FRAME_OPS: u64 = 240;
/// What each slot below the row adds: its layout and its frame signal (the effect that reads it
/// reruns off the heap since the runtime keeps its lists' room; 20 before, 2026-12-17).
const MOVED_SLOT_OPS: u64 = 12;
/// What keeping the rows still adds to that frame, once however many rows changed: the two
/// offsets the effect that moves the view writes. The effect and what reads the offsets (the
/// range, the rows' keys, the content's translation, the scroll position) rerun off the heap
/// (30 before, 2026-12-17).
const SHIFT_OPS: u64 = 0;

/// The heap operations of the frame in which `rows` take new heights, in a list of 90 dp rows
/// that shows row 11 at its top.
fn correction_ops(rows: &[usize]) -> u64 {
    let mut r = rig(100, ROW, |_| 90.0);
    r.step_to(1_000.0);
    assert_eq!(r.probe.live.borrow().len(), 17);
    let (h, built) = (r.h, r.probe.builds.borrow().len());
    let rows: Vec<_> = rows.iter().map(|&row| (row, 95.0)).collect();
    let (app, at) = (&mut r.app, (r.now + 16) * MS);
    let (_, ops) = heap::count(move || {
        app.update(move || h.grown.set(rows));
        app.frame(at);
    });
    assert_eq!(r.probe.builds.borrow().len(), built, "no row comes in");
    ops
}

#[test]
fn correction_frame_costs_its_pinned_count() {
    assert!(heap::is_installed(), "the counting allocator counts");
    let above = correction_ops(&[9]);
    assert_eq!(above, CORRECTION_FRAME_OPS);
    // Rows 12 and 13 show: a change there moves no view.
    let (at_12, at_13) = (correction_ops(&[12]), correction_ops(&[13]));
    assert_eq!(at_12 - at_13, MOVED_SLOT_OPS);
    assert_eq!(above - at_12, 3 * MOVED_SLOT_OPS + SHIFT_OPS);
    // A second changed row adds its own moved slot. A shift costs no heap operation, so one
    // shift and two read the same here: `changes_in_one_flush_add_up` checks where the view is.
    let second_row = correction_ops(&[8, 9]) - correction_ops(&[8]);
    assert_eq!(second_row, MOVED_SLOT_OPS, "one shift for both");
}

/// What a row call's animated scroll adds to a frame that brings one row in, to the same frame of
/// an animated scroll to a place: the correction that moves its target on, which reruns off the
/// heap (6 before, 2026-12-17).
const GOAL_OPS: u64 = 0;
/// The heap operations of that frame of the row call, with 14 rows built (268 before,
/// 2026-12-17).
const ROW_CALL_ENTRY_OPS: u64 = 124;

/// The heap operations of the first frame of an animated scroll down in which one row comes in.
fn animated_entry_ops(scroll: impl FnOnce(Handles)) -> u64 {
    let mut r = rig(100, ROW, |_| 90.0);
    let h = r.h;
    r.app.update(|| scroll(h));
    loop {
        let live = r.probe.live.borrow().len();
        let at = (r.now + 16) * MS;
        let app = &mut r.app;
        let (more, ops) = heap::count(|| app.frame(at).is_some_and(|f| f.wants_next));
        r.now += 16;
        assert!(more, "a row comes in on the way");
        let now = r.probe.live.borrow().len();
        if now != live {
            assert_eq!((live, now), (13, 14), "one row came in");
            return ops;
        }
    }
}

#[test]
fn row_call_entry_frame_costs_its_pin() {
    assert!(heap::is_installed(), "the counting allocator counts");
    let to_row = animated_entry_ops(|h| h.handle.animate_to_row(3));
    let to_place = animated_entry_ops(|h| h.handle.animate_to(270.0));
    assert_eq!((to_row, to_row - to_place), (ROW_CALL_ENTRY_OPS, GOAL_OPS));
}
