//! The scroll view driven through an `App`: drags, flings, edges and jumps, with time only
//! from the pointer events and frames.

use framebind_core::testing;
use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, Dimension, Direction, ElementId, LayoutStyle, PointerEvent, PointerPhase, Rgba,
    Signal, TextPainter, TextStyle, View, Visual, signal,
};
use framebind_text::Font;

use super::{Motion, Scroll, fling_extent, spline};
use crate::scroll_view;
use framebind_core::SpringConfig;
use framebind_core::{FlingSample, ScrollStep};

const FONT: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;
const ROW: f32 = 100.0;
const ROW_FILL: Rgba = Rgba(200, 200, 200, 255);

type Log = Rc<RefCell<Vec<String>>>;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// A row `ROW` long along the scroll axis, with a label; a tap logs `tap {i}`.
fn list_row(i: usize, log: &Log, horizontal: bool) -> impl View + 'static {
    let log = log.clone();
    move |cx: &mut BuildCx| {
        let r = cx.element();
        cx.bind_layout(r, move || LayoutStyle {
            width: if horizontal {
                Dimension::Dp(ROW)
            } else {
                Dimension::Auto
            },
            // Across the axis it stretches.
            height: if horizontal {
                Dimension::Auto
            } else {
                Dimension::Dp(ROW)
            },
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(r, || Visual::default().background(ROW_FILL));
        cx.on_tap(r, move || log.borrow_mut().push(format!("tap {i}")));
        let label = cx.text(
            move || format!("row {i}"),
            || {
                (
                    TextStyle::new(16.0).with_line_height(1.25),
                    Rgba(0, 0, 0, 255),
                )
            },
        );
        cx.set_children(r, &[label]);
        r
    }
}

struct Fixture {
    app: App,
    log: Log,
    offset: Signal<f32>,
    /// Where the viewport starts on screen (dp): 100 with a header above it.
    top: f32,
    /// The time of the last event or frame sent, in ms.
    now: i64,
}

#[derive(Clone, Copy)]
struct Setup {
    rows: usize,
    /// A tappable 100 dp header above the scroll view (logged as `tap header`).
    header: bool,
    horizontal: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            rows: 20,
            header: false,
            horizontal: false,
        }
    }
}

/// A 400 × 800 dp screen: an optional header, then a scroll view filling the rest, over
/// `rows` rows of 100 dp. The first frame, at 0, is drawn.
fn fixture(setup: Setup) -> Fixture {
    let log: Log = Rc::default();
    let slot: Rc<RefCell<Option<Signal<f32>>>> = Rc::default();
    let (l, s) = (log.clone(), slot.clone());
    let mut app = App::new(painter(), move || {
        let offset = signal(0.0_f32);
        *s.borrow_mut() = Some(offset);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let mut kids = Vec::new();
            if setup.horizontal {
                cx.bind_layout(root, || LayoutStyle {
                    direction: Direction::Row,
                    ..LayoutStyle::default()
                });
            }
            if setup.header {
                // Above the scroll view, or left of a horizontal one.
                let h = cx.element();
                cx.bind_layout(h, move || LayoutStyle {
                    width: if setup.horizontal {
                        Dimension::Dp(100.0)
                    } else {
                        Dimension::Auto
                    },
                    height: if setup.horizontal {
                        Dimension::Auto
                    } else {
                        Dimension::Dp(100.0)
                    },
                    shrink: 0.0,
                    ..LayoutStyle::default()
                });
                cx.bind_visual(h, || Visual::default().background(Rgba(10, 10, 10, 255)));
                let hl = l.clone();
                cx.on_tap(h, move || hl.borrow_mut().push("tap header".to_owned()));
                kids.push(h);
            }
            let rows: Vec<_> = (0..setup.rows)
                .map(|i| list_row(i, &l, setup.horizontal))
                .collect();
            let mut view = scroll_view(rows).offset(offset);
            if setup.horizontal {
                view = view.horizontal();
            }
            kids.push(view.build(cx));
            cx.set_children(root, &kids);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let offset = slot.borrow_mut().take().expect("built");
    Fixture {
        app,
        log,
        offset,
        top: if setup.header { 100.0 } else { 0.0 },
        now: 0,
    }
}

impl Fixture {
    fn at(&mut self, phase: PointerPhase, x: f32, y: f32, ms: i64) {
        self.now = ms;
        self.app
            .pointer(PointerEvent::touch(phase, 0, x, y, ms * MS));
    }

    fn down(&mut self, y: f32, ms: i64) {
        self.at(PointerPhase::Down, 200.0, y, ms);
    }

    fn mv(&mut self, y: f32, ms: i64) {
        self.at(PointerPhase::Move, 200.0, y, ms);
    }

    fn up(&mut self, y: f32, ms: i64) {
        self.at(PointerPhase::Up, 200.0, y, ms);
    }

    /// Draws the frame at `ms`; whether another one is wanted.
    fn frame(&mut self, ms: i64) -> bool {
        self.now = ms;
        self.app.frame(ms * MS).is_some_and(|f| f.wants_next)
    }

    fn offset(&mut self) -> f32 {
        let s = self.offset;
        self.app.update(|| s.get_untracked())
    }

    fn set_offset(&mut self, v: f32) {
        let s = self.offset;
        self.app.update(|| s.set(v));
    }

    /// Frames every 16 ms from `ms` while they are wanted (at most 500), with the offset after
    /// each. Returns the offsets and the time of the last frame.
    fn run(&mut self, mut ms: i64) -> (Vec<f32>, i64) {
        let mut offsets = Vec::new();
        for _ in 0..500 {
            ms += 16;
            let more = self.frame(ms);
            offsets.push(self.offset());
            if !more {
                return (offsets, ms);
            }
        }
        panic!(
            "the scroll view never settled: {:?}",
            &offsets[offsets.len() - 5..]
        );
    }

    /// A flick upwards (content moves up, the offset grows) from `y`: five moves of `step` dp
    /// 10 ms apart, released at the last one (`step` × 100 dp/s). Ends at `ms + 50`.
    fn flick(&mut self, y: f32, step: f32, ms: i64) {
        self.down(y, ms);
        for i in 1..=5 {
            self.mv(y - step * i as f32, ms + 10 * i as i64);
        }
        self.up(y - step * 5.0, ms + 50);
    }

    /// The screen y (dp) of each painted row's top, repainted now, in order.
    fn row_tops(&mut self) -> Vec<f32> {
        self.app.repaint_all();
        let frame = self.app.frame(self.now * MS).expect("invalidated");
        let fill = framebind_render::color::to_linear_premul(ROW_FILL);
        testing::instances(&frame.scene)
            .quads
            .iter()
            .filter(|q| q.fill == fill)
            .map(|q| q.bounds[1])
            .collect()
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn drag_scrolls_by_finger_distance() {
    let mut f = fixture(Setup::default());
    f.down(600.0, 0);
    // Past the 8 dp slop: the pan claims here, and the slop does not make the content jump.
    f.mv(590.0, 10);
    assert_eq!(f.offset(), 0.0, "the claim itself does not scroll");
    f.mv(500.0, 20);
    assert_eq!(f.offset(), 90.0, "the finger moved 90 dp since the claim");
    // The content follows: row 1 (laid out at 100) is drawn at 10.
    f.app.frame(20 * MS);
    // The finger rests (a move to where it already was): it wants no frame. Only a move since
    // the last frame asks for one (framebind-core T7); a resting finger used to keep frames coming.
    f.mv(500.0, 30);
    assert!(!f.frame(30));
    f.mv(450.0, 40);
    assert_eq!(f.offset(), 140.0);
    // Back down past where it started: the offset follows the finger both ways.
    f.mv(560.0, 50);
    assert_eq!(f.offset(), 30.0);
    // A release after holding still flings nothing.
    f.up(560.0, 200);
    let (offsets, _) = f.run(200);
    assert!(offsets.iter().all(|&o| o == 30.0), "{offsets:?}");
    assert!(f.take().is_empty(), "a drag never taps");
    assert_eq!(f.row_tops()[..2], [-30.0, 70.0]);
}

#[test]
fn horizontal_drag_scrolls_along_x() {
    let mut f = fixture(Setup {
        horizontal: true,
        ..Setup::default()
    });
    f.at(PointerPhase::Down, 300.0, 400.0, 0);
    f.at(PointerPhase::Move, 290.0, 400.0, 10);
    f.at(PointerPhase::Move, 200.0, 400.0, 20);
    assert_eq!(f.offset(), 90.0);
    // A vertical drag does not move it.
    f.at(PointerPhase::Up, 200.0, 400.0, 200);
    f.down(400.0, 300);
    f.mv(300.0, 310);
    f.up(300.0, 500);
    assert_eq!(f.offset(), 90.0);
}

#[test]
fn fling_decays_and_stops() {
    let mut f = fixture(Setup {
        rows: 200,
        ..Setup::default()
    });
    // 20 dp per 10 ms: 2000 dp/s. The drag itself moves 80 (the first move is the claim).
    f.flick(600.0, 20.0, 0);
    let released = f.offset();
    assert_eq!(released, 80.0);
    let (offsets, end) = f.run(50);
    let steps: Vec<f32> = std::iter::once(released)
        .chain(offsets.iter().copied())
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| w[1] - w[0])
        .collect();
    assert!(
        steps[0] > 0.0,
        "it keeps going after the release: {steps:?}"
    );
    // Decelerating: no step is longer than the one before (up to the table's float noise).
    assert!(steps.windows(2).all(|w| w[1] <= w[0] + 1e-3), "{steps:?}");
    // As far and as long as Android's spline says (checked against the formula below).
    let (distance, duration) = android_fling_dp(2_000.0, 2.75);
    let travelled = offsets.last().copied().expect("frames") - released;
    assert!(
        close(travelled, distance, 0.05),
        "travelled {travelled} of {distance}"
    );
    // The last frame is the first one at or after the duration (frames every 16 ms).
    let last = (end - 50) as f32;
    assert!(
        last >= duration && last < duration + 16.0,
        "ended {last} ms of {duration}"
    );
    assert!(f.app.frame((end + 16) * MS).is_none());
    // The fastest flick is capped at 8000 dp/s.
    f.flick(700.0, 100.0, 4_000);
    let after_drag = f.offset();
    let (offsets, _) = f.run(4_050);
    let travelled = offsets.last().copied().expect("frames") - after_drag;
    let (distance, _) = android_fling_dp(8_000.0, 2.75);
    assert!(
        close(travelled, distance, 0.5),
        "travelled {travelled} of {distance}"
    );
}

#[test]
fn overscroll_resists_and_springs_back() {
    let mut f = fixture(Setup::default());
    // Pulling down at the top: the content follows with resistance.
    f.down(100.0, 0);
    f.mv(110.0, 10);
    f.mv(510.0, 20);
    let pulled = f.offset();
    assert!(pulled < 0.0, "overscrolled: {pulled}");
    assert!(-pulled < 400.0 * 0.6, "resisted: {pulled}");
    // However far it is pulled, at most 25% of the 800 dp viewport.
    f.mv(5_000.0, 30);
    let far = f.offset();
    assert!(far < pulled && far > -200.0, "capped: {far}");
    // Pushed back, it follows exactly (no drift).
    f.mv(510.0, 40);
    assert!(
        close(f.offset(), pulled, 1e-3),
        "{} vs {pulled}",
        f.offset()
    );
    // Released held still: it springs back to 0 without passing it, and stops there.
    f.up(510.0, 200);
    let (offsets, _) = f.run(200);
    assert!(offsets.windows(2).all(|w| w[1] >= w[0]), "{offsets:?}");
    assert!(
        offsets.iter().all(|&o| o <= 0.0),
        "never past the edge: {offsets:?}"
    );
    assert_eq!(offsets.last().copied(), Some(0.0));

    // A fling that reaches the bottom edge (max 2000 - 800 = 1200) bounces past it and
    // comes back: released at 1120 with 3000 dp/s, it would travel 200.
    f.set_offset(1_000.0);
    f.flick(700.0, 30.0, 1_000);
    assert_eq!(f.offset(), 1_120.0);
    let (offsets, _) = f.run(1_050);
    let peak = offsets.iter().copied().fold(f32::MIN, f32::max);
    assert!(peak > 1_200.0, "it overscrolls: {peak}");
    assert!(
        peak < 1_200.0 + 200.0,
        "by less than 25% of the viewport: {peak}"
    );
    assert_eq!(offsets.last().copied(), Some(1_200.0), "and springs back");

    // The hardest case: dragged past the edge and released at full speed outwards.
    f.set_offset(1_000.0);
    f.flick(700.0, 100.0, 3_000);
    let (offsets, _) = f.run(3_050);
    let peak = offsets.iter().copied().fold(f32::MIN, f32::max);
    assert!(peak > 1_200.0 && peak <= 1_200.0 + 200.0, "bounded: {peak}");
    assert_eq!(offsets.last().copied(), Some(1_200.0));
}

#[test]
fn touch_stops_fling_without_tap() {
    let mut f = fixture(Setup::default());
    f.flick(600.0, 30.0, 0);
    f.frame(66);
    f.frame(82);
    let at_touch = f.offset();
    assert!(at_touch > 120.0, "flinging: {at_touch}");
    // A touch without movement: it stops the fling at once, and it does not tap.
    f.down(300.0, 90);
    let stopped = f.offset();
    let (offsets, _) = f.run(90);
    assert!(offsets.iter().all(|&o| o == stopped), "{offsets:?}");
    f.up(300.0, 150);
    assert!(f.take().is_empty(), "the stopping touch never taps");
    let (offsets, _) = f.run(150);
    assert!(offsets.iter().all(|&o| o == stopped), "{offsets:?}");
    // At rest, the next tap taps the row under it.
    f.down(300.0, 1_000);
    f.up(300.0, 1_020);
    let row = ((300.0 + stopped) / ROW) as usize;
    assert_eq!(f.take(), [format!("tap {row}")]);
}

#[test]
fn offset_clamped_on_content_shrink() {
    let mut f = fixture(Setup::default());
    // A jump from outside: clamped to the end (2000 - 800).
    f.set_offset(5_000.0);
    f.frame(16);
    assert_eq!(f.offset(), 1_200.0);
    let tops = f.row_tops();
    assert_eq!(tops.len(), 8, "only the visible rows paint: {tops:?}");
    assert_eq!(
        tops.last().copied(),
        Some(700.0),
        "the last row ends at the bottom"
    );
    // NaN is refused: the offset stays.
    f.set_offset(f32::NAN);
    f.frame(32);
    assert_eq!(f.offset(), 1_200.0);
    f.set_offset(300.0);
    f.frame(48);
    assert_eq!(f.offset(), 300.0);

    content_that_shrinks_under_the_offset_clamps_it();
}

/// [`offset_clamped_on_content_shrink`]: content that shrinks under the offset clamps it to
/// the new end.
fn content_that_shrinks_under_the_offset_clamps_it() {
    let height = Rc::new(RefCell::new(None::<Signal<f32>>));
    let h = height.clone();
    let slot: Rc<RefCell<Option<Signal<f32>>>> = Rc::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        let tall = signal(2_000.0_f32);
        let offset = signal(1_200.0_f32);
        *h.borrow_mut() = Some(tall);
        *s.borrow_mut() = Some(offset);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let block = move |cx: &mut BuildCx| -> ElementId {
                let e = cx.element();
                cx.bind_layout(e, move || LayoutStyle {
                    height: Dimension::Dp(tall.get()),
                    shrink: 0.0,
                    ..LayoutStyle::default()
                });
                e
            };
            let v = scroll_view((block,)).offset(offset).build(cx);
            cx.set_children(root, &[v]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let (tall, offset) = (
        height.borrow().expect("built"),
        slot.borrow().expect("built"),
    );
    assert_eq!(
        app.update(|| offset.get_untracked()),
        1_200.0,
        "set before the first layout"
    );
    app.update(|| tall.set(1_000.0));
    app.frame(16 * MS);
    assert_eq!(app.update(|| offset.get_untracked()), 200.0);
    app.update(|| tall.set(500.0));
    app.frame(32 * MS);
    assert_eq!(
        app.update(|| offset.get_untracked()),
        0.0,
        "shorter than the viewport"
    );
    assert!(app.frame(48 * MS).is_none(), "and idle");
}

#[test]
fn clipped_content_not_hit_outside_viewport() {
    let mut f = fixture(Setup {
        header: true,
        ..Setup::default()
    });
    assert_eq!(f.top, 100.0);
    f.set_offset(150.0);
    f.frame(16);
    // Row 1 is drawn at 100 + 100 - 150 = 50..150: its top half lies over the header,
    // outside the viewport, and is clipped away.
    f.down(75.0, 100);
    f.up(75.0, 120);
    assert_eq!(f.take(), ["tap header"]);
    f.down(125.0, 200);
    f.up(125.0, 220);
    assert_eq!(f.take(), ["tap 1"]);
}

#[test]
fn scrolling_does_not_relayout() {
    let mut f = fixture(Setup::default());
    let (measured, passes) = (
        AppCounts::of(&f.app).measure_calls,
        AppCounts::of(&f.app).layout_passes,
    );
    assert!(measured > 0, "the labels were measured");
    f.down(600.0, 0);
    f.mv(590.0, 10);
    f.mv(400.0, 20);
    f.frame(20);
    f.flick(600.0, 30.0, 100);
    f.run(150);
    f.set_offset(10.0);
    f.frame(2_000);
    assert_eq!(f.offset(), 10.0, "it scrolled");
    assert_eq!(
        AppCounts::of(&f.app).measure_calls,
        measured,
        "no text was measured again"
    );
    assert_eq!(AppCounts::of(&f.app).layout_passes, passes, "no layout ran");
}

#[test]
fn idle_after_settle_wants_no_frames() {
    let mut f = fixture(Setup::default());
    // Fling into the top edge: released at 180 going 3000 dp/s up the page (it would travel
    // 200), so it bounces, settles, and then asks for nothing.
    f.set_offset(300.0);
    f.frame(16);
    f.down(100.0, 100);
    for i in 1..=5 {
        f.mv(100.0 + 30.0 * i as f32, 100 + 10 * i);
    }
    f.up(250.0, 150);
    assert_eq!(f.offset(), 180.0);
    let (offsets, end) = f.run(150);
    assert!(offsets.iter().any(|&o| o < 0.0), "bounced: {offsets:?}");
    assert_eq!(offsets.last().copied(), Some(0.0));
    assert!(f.app.frame((end + 16) * MS).is_none());
    assert!(f.app.frame((end + 1_000) * MS).is_none());
    assert_eq!(f.app.next_deadline_ns(), None);
}

#[test]
fn jump_during_a_drag_ends_it() {
    let mut f = fixture(Setup::default());
    f.down(600.0, 0);
    f.mv(580.0, 10);
    f.mv(560.0, 20);
    f.set_offset(500.0);
    // The finger goes on moving fast and lifts: no drag, no fling from the jump.
    f.mv(540.0, 30);
    f.mv(520.0, 40);
    f.up(520.0, 40);
    let (offsets, _) = f.run(40);
    assert!(offsets.iter().all(|&o| o == 500.0), "{offsets:?}");
}

#[test]
fn bad_start_offset_is_written_back() {
    for start in [f32::NAN, -50.0] {
        let slot: Rc<RefCell<Option<Signal<f32>>>> = Rc::default();
        let s = slot.clone();
        let mut app = App::new(painter(), move || {
            let offset = signal(start);
            *s.borrow_mut() = Some(offset);
            move |cx: &mut BuildCx| {
                scroll_view(vec![|cx: &mut BuildCx| cx.element()])
                    .offset(offset)
                    .build(cx)
            }
        });
        app.set_viewport(400, 800, 1.0);
        app.frame(0).expect("frame");
        let offset = slot.borrow().expect("built");
        assert_eq!(app.update(|| offset.get_untracked()), 0.0, "start {start}");
    }
}

// ---- the Android spline, computed independently ----

/// `SplineOverScroller`'s fling distance and duration for `v` dp/s, computed in px at
/// `density` as Android does, then given back in dp and ms.
fn android_fling_dp(v: f32, density: f64) -> (f32, f32) {
    let rate = (0.78_f64).ln() / (0.9_f64).ln();
    let ppi = 160.0 * density;
    let physical_coeff = 9.80665 * 39.37 * ppi * 0.84;
    let v_px = f64::from(v) * density;
    let l = (0.35 * v_px / (0.015 * physical_coeff)).ln();
    let duration = 1_000.0 * (l / (rate - 1.0)).exp();
    let distance_px = 0.015 * physical_coeff * (rate / (rate - 1.0) * l).exp();
    ((distance_px / density) as f32, duration as f32)
}

/// `SPLINE_POSITION`, written out again from `SplineOverScroller`'s static initialiser.
fn android_spline_position() -> Vec<f32> {
    let (p1, p2) = (0.5_f32 * 0.35, 1.0_f32 - 1.0 * (1.0 - 0.35));
    let mut position = vec![0.0_f32; 101];
    let mut x_min = 0.0_f32;
    for (i, out) in position.iter_mut().enumerate().take(100) {
        let alpha = i as f32 / 100.0;
        let mut x_max = 1.0_f32;
        let mut x;
        let mut coef;
        loop {
            x = x_min + (x_max - x_min) / 2.0;
            coef = 3.0 * x * (1.0 - x);
            let tx = coef * ((1.0 - x) * p1 + x * p2) + x * x * x;
            if (tx - alpha).abs() < 1e-5 {
                break;
            }
            if tx > alpha {
                x_max = x;
            } else {
                x_min = x;
            }
        }
        *out = coef * ((1.0 - x) * 0.5 + x) + x * x * x;
    }
    position[100] = 1.0;
    position
}

/// The Pixel 8's density: physical pixels per dp.
pub(super) const DENSITY: f32 = 2.625;
/// A 60 Hz frame, in ms.
pub(super) const FRAME_MS: f32 = 16.0;

/// Frames of [`FRAME_MS`], the first with `first` as the host's report, until the content rests:
/// the offset after each.
pub(super) fn frames_until_rest(s: &mut Scroll, first: Option<FlingSample>) -> Vec<f32> {
    let mut offsets = Vec::new();
    let mut report = first;
    for _ in 0..1_000 {
        let more = s.advance(FRAME_MS, report.take(), &mut |_| false);
        offsets.push(s.offset);
        if !more {
            return offsets;
        }
    }
    panic!("the content never came to rest");
}

/// A scroll with a 800 dp viewport over `content` dp, at `offset`.
fn scroll_at(offset: f32, content: f32) -> Scroll {
    let mut s = Scroll::new(offset);
    s.set_sizes(800.0, content);
    s
}

#[test]
fn fling_extent_matches_android_at_density_2_75() {
    for v in [1_000.0, 4_000.0, 8_000.0] {
        let (distance, duration) = fling_extent(v);
        let (want_distance, want_duration) = android_fling_dp(v, 2.75);
        assert!(
            close(distance, want_distance, want_distance * 1e-5),
            "{v}: {distance} vs {want_distance}"
        );
        assert!(
            close(duration, want_duration, 1e-2),
            "{v}: {duration} vs {want_duration}"
        );
        // And the same in the other direction.
        assert_eq!(fling_extent(-v), (distance, duration));
    }
}

#[test]
fn fling_position_follows_the_spline() {
    let table = android_spline_position();
    let (distance, duration) = fling_extent(4_000.0);
    let mut s = scroll_at(100.0, 100_000.0);
    assert!(s.fling(4_000.0));
    assert!(s.step(0.0));
    // Android's first sample is not quite 0 (the bisection stops within 1e-5 of t = 0).
    let start = 100.0 + distance * table[0];
    assert!(
        close(s.offset, start, 1e-3) && s.offset - 100.0 < 0.1,
        "t = 0: {}",
        s.offset
    );
    assert!(s.step(duration / 2.0));
    let half = 100.0 + distance * table[50];
    assert!(close(s.offset, half, 1e-2), "half: {} vs {half}", s.offset);
    assert!(!s.step(duration / 2.0), "it ends at the duration");
    assert!(
        close(s.offset, 100.0 + distance, 1e-2),
        "full: {}",
        s.offset
    );
    assert_eq!(s.motion, Motion::Idle);
    // The interpolation itself, sample by sample.
    for (i, &p) in table.iter().enumerate() {
        assert!(close(spline(i as f32 / 100.0).0, p, 1e-6), "sample {i}");
    }
    assert_eq!(spline(1.0), (1.0, 0.0));
}

#[test]
fn edge_crossing_hands_over_the_velocity() {
    let table = android_spline_position();
    // 900 of 1000 (1800 dp of content in 800): the edge is 100 dp away.
    let mut s = scroll_at(900.0, 1_800.0);
    let (distance, duration) = fling_extent(4_000.0);
    assert!(s.fling(4_000.0));
    // Independently: the share of the distance at the edge, the time the table reaches it,
    // and the slope of that segment.
    let share = 100.0 / distance;
    let k = (0..100)
        .find(|&k| table[k + 1] > share)
        .expect("inside the table");
    let width = table[k + 1] - table[k];
    let t_cross = (k as f32 + (share - table[k]) / width) / 100.0 * duration;
    let v_cross = width * 100.0 * distance / duration * 1_000.0;
    // A step that ends 5 ms after the crossing.
    assert!(s.step(t_cross + 5.0));
    let Motion::Settling { edge, side, v } = s.motion else {
        panic!("bouncing: {:?}", s.motion);
    };
    assert_eq!((edge, side), (1_000.0, 1.0));
    let (d, want_v) = SpringConfig::SNAPPY.step(0.0, v_cross, 5.0);
    assert!(
        close(s.offset, 1_000.0 + d, 1e-2),
        "{} vs {}",
        s.offset,
        1_000.0 + d
    );
    assert!(close(v, want_v, want_v.abs() * 1e-3), "{v} vs {want_v}");
    assert!(d > 0.0, "the overshoot is kept");
}

#[test]
fn nan_pan_update_is_ignored() {
    let mut s = scroll_at(100.0, 2_000.0);
    s.drag_start(10.0);
    s.drag_to(-40.0);
    assert_eq!(s.offset, 150.0);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        s.drag_to(bad);
        assert_eq!(s.offset, 150.0, "{bad}");
    }
    s.drag_to(-50.0);
    assert_eq!(s.offset, 160.0);
}

#[test]
fn drag_while_bouncing_grabs_where_it_is() {
    let mut f = fixture(Setup::default());
    // Pull 400 dp down at the top and let go: it springs back from about -105.
    f.down(100.0, 0);
    f.mv(110.0, 10);
    f.mv(510.0, 20);
    f.up(510.0, 200);
    f.frame(216);
    f.frame(232);
    let caught = f.offset();
    assert!(caught < -20.0, "still bouncing: {caught}");
    // Grabbed: the claim does not move it, and it follows the finger 1:1 back to the edge.
    f.down(400.0, 240);
    let at_down = f.offset();
    assert_eq!(at_down, caught, "the touch itself does not move it");
    f.mv(390.0, 250);
    let grabbed = f.offset();
    assert_eq!(grabbed, caught, "the claim does not move it");
    f.mv(380.0, 260);
    assert!(
        close(f.offset(), grabbed + 10.0, 1e-3),
        "1:1 inwards: {} vs {}",
        f.offset(),
        grabbed + 10.0
    );
    f.mv(370.0, 270);
    assert!(close(f.offset(), grabbed + 20.0, 1e-3));
    // Further out than where it was caught, it is resisted again.
    f.mv(470.0, 280);
    let out = f.offset();
    assert!(
        out > grabbed - 80.0 && out < grabbed,
        "resisted past the catch: {out}"
    );
    assert!(out > -200.0);
    // Back over the edge, it scrolls normally; released still, it stays.
    f.mv(200.0, 290);
    let inside = f.offset();
    assert!(inside > 0.0);
    f.up(200.0, 500);
    let (offsets, _) = f.run(500);
    assert!(offsets.iter().all(|&o| o == inside), "{offsets:?}");
}

/// A still touch during a bounce holds the content where it shows and taps nothing; the lift
/// lets go, and the bounce finishes.
#[test]
fn down_during_bounce_holds_then_bounce_finishes() {
    let mut f = fixture(Setup::default());
    f.down(100.0, 0);
    f.mv(110.0, 10);
    f.mv(510.0, 20);
    f.up(510.0, 200);
    f.frame(216);
    let caught = f.offset();
    assert!(caught < 0.0);
    // A still touch on row 2 while it bounces.
    f.down(250.0, 220);
    let (held, end) = f.run(220);
    assert!(held.iter().all(|&o| o == caught), "held: {held:?}");
    f.up(250.0, end + 10);
    let (offsets, end) = f.run(end + 10);
    assert!(f.take().is_empty(), "no tap while bouncing");
    assert_eq!(
        offsets.last().copied(),
        Some(0.0),
        "the bounce finished: {offsets:?}"
    );
    assert!(
        f.app.frame((end + 32) * MS).is_none(),
        "nothing stays past the edge"
    );
    assert_eq!(f.offset(), 0.0);
    // At rest, a tap taps.
    f.down(250.0, end + 100);
    f.up(250.0, end + 120);
    assert_eq!(f.take(), ["tap 2"]);
}

#[test]
fn external_offset_mid_fling_jumps_and_stops() {
    let mut f = fixture(Setup {
        rows: 200,
        ..Setup::default()
    });
    f.flick(600.0, 30.0, 0);
    f.frame(66);
    f.frame(82);
    f.set_offset(5_000.0);
    assert_eq!(f.offset(), 5_000.0);
    let (offsets, _) = f.run(82);
    assert_eq!(offsets, [5_000.0], "jumped, stopped, and no more frames");
}

#[test]
fn equal_offset_jump_stops_fling() {
    let mut f = fixture(Setup {
        rows: 200,
        ..Setup::default()
    });
    f.flick(600.0, 30.0, 0);
    f.frame(66);
    f.frame(82);
    let here = f.offset();
    f.set_offset(here);
    let (offsets, _) = f.run(82);
    assert!(offsets.iter().all(|&o| o == here), "{offsets:?}");
}

/// The block's height and the offset.
type Signals = (Signal<f32>, Signal<f32>);

/// A scroll view over one block whose height is a signal, with its offset signal.
fn block_app(height: f32) -> (App, Signal<f32>, Signal<f32>) {
    let slot: Rc<RefCell<Option<Signals>>> = Rc::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        let tall = signal(height);
        let offset = signal(0.0_f32);
        *s.borrow_mut() = Some((tall, offset));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let block = move |cx: &mut BuildCx| -> ElementId {
                let e = cx.element();
                cx.bind_layout(e, move || LayoutStyle {
                    height: Dimension::Dp(tall.get()),
                    shrink: 0.0,
                    ..LayoutStyle::default()
                });
                e
            };
            let v = scroll_view((block,)).offset(offset).build(cx);
            cx.set_children(root, &[v]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let (tall, offset) = slot.borrow().expect("built");
    (app, tall, offset)
}

fn flick_app(app: &mut App, from: f32, step: f32, ms: i64) {
    let ev = |phase, y: f32, t: i64| PointerEvent::touch(phase, 0, 200.0, y, t * MS);
    app.pointer(ev(PointerPhase::Down, from, ms));
    for i in 1..=5 {
        app.pointer(ev(
            PointerPhase::Move,
            from - step * i as f32,
            ms + 10 * i as i64,
        ));
    }
    app.pointer(ev(PointerPhase::Up, from - step * 5.0, ms + 50));
}

fn run_app(app: &mut App, offset: Signal<f32>, mut ms: i64) -> Vec<f32> {
    let mut out = Vec::new();
    for _ in 0..500 {
        ms += 16;
        let more = app.frame(ms * MS).is_some_and(|f| f.wants_next);
        out.push(app.update(|| offset.get_untracked()));
        if !more {
            return out;
        }
    }
    panic!("never settled");
}

#[test]
fn content_shrinking_mid_fling_and_mid_bounce() {
    // Mid-fling, under the offset: clamped to the new end, and it stops.
    let (mut app, tall, offset) = block_app(10_000.0);
    flick_app(&mut app, 600.0, 30.0, 0);
    app.frame(66 * MS);
    app.frame(82 * MS);
    let at = app.update(|| offset.get_untracked());
    assert!(at > 150.0, "flinging: {at}");
    app.update(|| tall.set(900.0));
    let offsets = run_app(&mut app, offset, 82);
    assert!(offsets.iter().all(|&o| o == 100.0), "{offsets:?}");

    // Mid-fling, above the offset: the fling goes on and bounces off the new end.
    let (mut app, tall, offset) = block_app(10_000.0);
    flick_app(&mut app, 600.0, 30.0, 0);
    app.frame(66 * MS);
    app.update(|| tall.set(1_400.0));
    let offsets = run_app(&mut app, offset, 66);
    assert!(
        offsets.iter().any(|&o| o > 600.0),
        "bounced off 600: {offsets:?}"
    );
    assert_eq!(offsets.last().copied(), Some(600.0));

    // Mid-bounce at the end: it settles at the new end.
    let (mut app, tall, offset) = block_app(2_000.0);
    app.update(|| offset.set(1_150.0));
    app.frame(16 * MS);
    flick_app(&mut app, 600.0, 30.0, 100);
    app.frame(166 * MS);
    app.frame(182 * MS);
    assert!(app.update(|| offset.get_untracked()) > 1_200.0, "bouncing");
    app.update(|| tall.set(1_500.0));
    let offsets = run_app(&mut app, offset, 182);
    assert_eq!(offsets.last().copied(), Some(700.0), "{offsets:?}");
    assert!(app.frame(10_000 * MS).is_none());
}

#[test]
fn horizontal_fling_clip_and_hits() {
    let mut f = fixture(Setup {
        rows: 200,
        header: true,
        horizontal: true,
    });
    // Flick left: 30 dp per 10 ms.
    f.at(PointerPhase::Down, 350.0, 400.0, 0);
    for i in 1..=5 {
        f.at(PointerPhase::Move, 350.0 - 30.0 * i as f32, 400.0, 10 * i);
    }
    f.at(PointerPhase::Up, 200.0, 400.0, 50);
    let released = f.offset();
    assert_eq!(released, 120.0);
    let (offsets, _) = f.run(50);
    let (distance, _) = android_fling_dp(3_000.0, 2.75);
    let travelled = offsets.last().copied().expect("frames") - released;
    assert!(close(travelled, distance, 0.1), "{travelled} vs {distance}");
    assert!(f.take().is_empty());
    // At offset 150 row 1 is drawn at x = 100 + 100 - 150 = 50..150: left of 100 it lies
    // over the header and is clipped away.
    f.set_offset(150.0);
    f.frame(5_000);
    f.at(PointerPhase::Down, 75.0, 400.0, 5_100);
    f.at(PointerPhase::Up, 75.0, 400.0, 5_120);
    assert_eq!(f.take(), ["tap header"]);
    f.at(PointerPhase::Down, 125.0, 400.0, 5_200);
    f.at(PointerPhase::Up, 125.0, 400.0, 5_220);
    assert_eq!(f.take(), ["tap 1"]);
}

/// A tile 100 × 80 dp.
fn tile() -> impl View + 'static {
    |cx: &mut BuildCx| {
        let t = cx.element();
        cx.bind_layout(t, || LayoutStyle {
            width: Dimension::Dp(100.0),
            height: Dimension::Dp(80.0),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        t
    }
}

/// The strip and its offset, out of the root closure.
type StripSlot = Rc<RefCell<Option<(ElementId, Signal<f32>)>>>;

#[test]
fn fit_strip_in_vertical_scroll_takes_content_height() {
    let ids: StripSlot = Rc::default();
    let out = ids.clone();
    let mut app = App::new(painter(), move || {
        let strip_offset = signal(0.0_f32);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let strip = scroll_view((0..10).map(|_| tile()).collect::<Vec<_>>())
                .horizontal()
                .fit()
                .offset(strip_offset)
                .build(cx);
            // The vertical scroll's content has no definite height: the strip sizes itself.
            let page = scroll_view((Built(strip),)).build(cx);
            cx.set_children(root, &[page]);
            *out.borrow_mut() = Some((strip, strip_offset));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let (strip, s) = ids.borrow_mut().take().expect("built");
    // Its own height is its content's (the tiles'), its width the page's.
    assert_eq!(
        app.layout_of(strip).map(|f| (f.w, f.h)),
        Some((400.0, 80.0))
    );
    // Its content is the ten tiles' full width: the range ends at 1000 − 400.
    app.update(|| s.set(1e9));
    app.frame(16 * MS).expect("frame");
    assert_eq!(app.update(|| s.get_untracked()), 600.0);
}

#[test]
fn extent_sets_length_along_parent() {
    let ids: Rc<RefCell<Option<ElementId>>> = Rc::default();
    let out = ids.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let strip = scroll_view((0..10).map(|_| tile()).collect::<Vec<_>>())
                .horizontal()
                .extent(120.0)
                .build(cx);
            let page = scroll_view((Built(strip),)).build(cx);
            cx.set_children(root, &[page]);
            *out.borrow_mut() = Some(strip);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let strip = ids.borrow_mut().take().expect("built");
    assert_eq!(
        app.layout_of(strip).map(|f| (f.w, f.h)),
        Some((400.0, 120.0))
    );
}

/// An element already built, as a view.
struct Built(ElementId);

impl View for Built {
    fn build(self, _cx: &mut BuildCx) -> ElementId {
        self.0
    }
}

#[test]
fn page_edges() {
    // Before a layout there is nothing to page.
    let mut s = Scroll::new(0.0);
    assert!(!s.page(ScrollStep::Forward));
    assert_eq!(s.offset, 0.0);

    // A short viewport keeps at most half of itself: 60 dp pages 30, not 12.
    let mut s = Scroll::new(0.0);
    s.set_sizes(60.0, 1_000.0);
    assert!(s.page(ScrollStep::Forward));
    assert_eq!(s.offset, 30.0);

    // Caught past the end in a bounce, a page back starts from the end and stops the bounce;
    // a page forward does nothing.
    let mut s = scroll_at(0.0, 2_000.0);
    s.offset = 1_250.0;
    s.motion = Motion::Settling {
        edge: 1_200.0,
        side: 1.0,
        v: 0.0,
    };
    assert!(!s.page(ScrollStep::Forward));
    assert!(matches!(s.motion, Motion::Settling { .. }));
    assert!(s.page(ScrollStep::Back));
    assert_eq!(s.offset, 448.0);
    assert_eq!(s.motion, Motion::Idle);
}

#[test]
fn content_shrinking_mid_drag_keeps_the_content_in_view() {
    // Dragged to 5 000 of a 10 000 dp content, then it shrinks to 1 000 dp (max 200) under
    // the finger.
    let mut s = scroll_at(4_800.0, 10_000.0);
    s.drag_start(0.0);
    s.drag_to(-200.0);
    assert_eq!(s.offset, 5_000.0);
    assert!(!s.set_sizes(800.0, 1_000.0), "the drag goes on");
    assert!(matches!(s.motion, Motion::Dragging { .. }));
    // The content shows at the new end at once, not 4 800 dp past it.
    assert_eq!(s.offset, 200.0);
    // It follows the finger from there: 1:1 inwards, resisted past the end.
    s.drag_to(-150.0);
    assert!(close(s.offset, 150.0, 1e-3), "{}", s.offset);
    s.drag_to(-300.0);
    let past = s.offset;
    assert!(past > 200.0 && past < 300.0, "rubber band: {past}");
    // Released, it springs back to the end.
    assert!(s.release(0.0));
    for _ in 0..200 {
        s.step(16.0);
    }
    assert_eq!(s.offset, 200.0);

    // Overscrolled past the end when the content shrinks: the overscroll is kept, and
    // follows the finger 1:1 back.
    let mut s = scroll_at(1_200.0, 2_000.0);
    s.drag_start(0.0);
    s.drag_to(-400.0);
    let over = s.offset - 1_200.0;
    assert!(over > 0.0 && over < 200.0, "{over}");
    s.set_sizes(800.0, 1_500.0);
    assert!(close(s.offset, 700.0 + over, 1e-3), "{}", s.offset);
    s.drag_to(-400.0 + over);
    assert!(close(s.offset, 700.0, 1e-3), "{}", s.offset);

    // Content growing under a finger pulling past the end: no jump, and it scrolls on.
    let mut s = scroll_at(1_200.0, 2_000.0);
    s.drag_start(0.0);
    s.drag_to(-400.0);
    let shown = s.offset;
    s.set_sizes(800.0, 5_000.0);
    assert_eq!(s.offset, shown, "it stays where it shows");
    s.drag_to(-410.0);
    assert!(close(s.offset, shown + 10.0, 1e-3), "{}", s.offset);
}

#[test]
fn disposed_offset_signal_is_harmless() {
    type Made = Rc<RefCell<Option<(framebind_core::Scope, Signal<f32>)>>>;
    let made: Made = Rc::default();
    let log: Log = Rc::default();
    let (m, l) = (made.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            // The offset lives in a scope the app disposes before the view.
            let owner = framebind_core::create_scope(None);
            let offset = owner.run(|| signal(0.0_f32));
            *m.borrow_mut() = Some((owner, offset));
            let rows: Vec<_> = (0..20).map(|i| list_row(i, &l, false)).collect();
            scroll_view(rows).offset(offset).build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let (owner, offset) = made.borrow().expect("built");
    app.update(move || owner.dispose());
    assert!(!app.update(move || offset.is_alive()));

    // Drags, flings, bounces and pages go on without it.
    flick_app(&mut app, 600.0, 30.0, 100);
    let mut ms = 150;
    for _ in 0..300 {
        ms += 16;
        app.repaint_all();
        app.frame(ms * MS);
    }
    // Flung to the end (1 200 dp): the row under y 100 is row 13, painted and hit there.
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        200.0,
        150.0,
        (ms + 100) * MS,
    ));
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        200.0,
        150.0,
        (ms + 140) * MS,
    ));
    assert_eq!(*log.borrow(), ["tap 13"]);
    app.repaint_all();
    let frame = app.frame((ms + 200) * MS).expect("invalidated");
    let fill = framebind_render::color::to_linear_premul(ROW_FILL);
    let tops: Vec<f32> = testing::instances(&frame.scene)
        .quads
        .iter()
        .filter(|q| q.fill == fill)
        .map(|q| q.bounds[1])
        .collect();
    assert_eq!(tops, (0..8).map(|i| i as f32 * ROW).collect::<Vec<_>>());
}

// ---- reveal during a drag ----

type Focus = Signal<Option<ElementId>>;

/// A screen whose scroll view holds 100 dp of space, a field holding "hello", then 2 000 dp
/// more: its app, offset, buffer and the app's focus, the field focused, at 0.
fn field_page() -> (App, Signal<f32>, Signal<framebind_core::EditBuffer>, Focus) {
    let (app, offset, _, buffer, focus) = field_page_with_gap();
    (app, offset, buffer, focus)
}

/// [`field_page`], with the space above the field (100 dp) as a signal, returned second.
fn field_page_with_gap() -> (
    App,
    Signal<f32>,
    Signal<f32>,
    Signal<framebind_core::EditBuffer>,
    Focus,
) {
    type Made = Rc<
        RefCell<
            Option<(
                Signal<f32>,
                Signal<f32>,
                Signal<framebind_core::EditBuffer>,
                Focus,
            )>,
        >,
    >;
    let made: Made = Rc::default();
    let m = made.clone();
    let gap = |dp: Signal<f32>| {
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, move || LayoutStyle {
                height: Dimension::Dp(dp.get()),
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            e
        }
    };
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let offset = signal(0.0_f32);
            let above = signal(100.0_f32);
            let buffer = signal(framebind_core::EditBuffer::new("hello"));
            *m.borrow_mut() = Some((offset, above, buffer, cx.env().focus));
            let below = signal(2_000.0_f32);
            scroll_view((gap(above), crate::text_field(buffer), gap(below)))
                .offset(offset)
                .build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let (offset, above, buffer, focus) = made.borrow().expect("built");
    // Focus the field (100..148 dp).
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        app.pointer(PointerEvent::touch(phase, 0, 200.0, 124.0, 100 * MS));
    }
    for i in 1..=3 {
        app.frame((100 + 16 * i) * MS);
    }
    assert_eq!(app.update(move || offset.get_untracked()), 0.0);
    (app, offset, above, buffer, focus)
}

/// Drags the page of [`field_page`] up 600 dp from y 700, slowly, and holds the finger still
/// there: the field is far above the viewport. Starts at `t` ms; returns the time, in ms.
fn drag_field_away(app: &mut App, mut t: i64) -> i64 {
    let ev = |phase, y: f32, t: i64| PointerEvent::touch(phase, 0, 200.0, y, t * MS);
    app.pointer(ev(PointerPhase::Down, 700.0, t));
    for i in 1..=30 {
        t += 16;
        app.pointer(ev(PointerPhase::Move, 700.0 - 20.0 * i as f32, t));
        app.frame(t * MS);
    }
    // Still for 200 ms: the release has no velocity.
    for _ in 0..12 {
        t += 16;
        app.pointer(ev(PointerPhase::Move, 100.0, t));
        app.frame(t * MS);
    }
    t
}

fn commit(app: &mut App, text: &str) {
    assert!(app.ime_edit(framebind_core::ImeEdit::Commit {
        text: text.to_owned(),
        cursor: 1,
    }));
}

/// The offset that shows the field's caret (its line centred in the 44 dp box, 16 dp of
/// room above it) at the top of the viewport.
fn caret_revealed_offset() -> f32 {
    let line = 24.0;
    100.0 + (44.0 - line) / 2.0 - 16.0
}

#[test]
fn reveal_waits_while_the_finger_drags() {
    let (mut app, offset, buffer, _) = field_page();
    let mut t = drag_field_away(&mut app, 1_000);
    let dragged = app.update(move || offset.get_untracked());
    // 600 dp less the touch slop the pan claimed after.
    assert!(dragged > 500.0, "{dragged}");
    // Typing while the finger holds the page: the caret is not snapped back under it.
    commit(&mut app, "!");
    for _ in 0..3 {
        t += 16;
        app.frame(t * MS);
    }
    assert_eq!(
        app.update(move || buffer.with(|b| b.text().to_owned())),
        "hello!"
    );
    assert_eq!(app.update(move || offset.get_untracked()), dragged);
    // The drag still follows the finger.
    t += 16;
    app.pointer(PointerEvent::touch(
        PointerPhase::Move,
        0,
        200.0,
        150.0,
        t * MS,
    ));
    assert!(close(
        app.update(move || offset.get_untracked()),
        dragged - 50.0,
        1e-3
    ));
}

#[test]
fn refused_reveal_runs_when_the_drag_ends() {
    let (mut app, offset, _, _) = field_page();
    let mut t = drag_field_away(&mut app, 1_000);
    commit(&mut app, "!");
    for _ in 0..3 {
        t += 16;
        app.frame(t * MS);
    }
    assert!(app.update(move || offset.get_untracked()) > 500.0);
    // The finger lifts: the caret the commit moved is shown now.
    t += 16;
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        200.0,
        100.0,
        t * MS,
    ));
    for _ in 0..30 {
        t += 16;
        app.frame(t * MS);
    }
    let o = app.update(move || offset.get_untracked());
    assert!(close(o, caret_revealed_offset(), 0.05), "{o}");
    assert!(app.frame((t + 16) * MS).is_none(), "and it rests");

    // A drag with no refused reveal leaves the caret where the user put it.
    let mut t = drag_field_away(&mut app, t + 1_000);
    t += 16;
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        200.0,
        100.0,
        t * MS,
    ));
    for _ in 0..30 {
        t += 16;
        app.frame(t * MS);
    }
    let o2 = app.update(move || offset.get_untracked());
    assert!(o2 > o + 500.0, "not revealed again: {o2}");
}

#[test]
fn app_jump_during_the_drag_beats_a_refused_reveal() {
    let (mut app, offset, _, _) = field_page();
    let mut t = drag_field_away(&mut app, 1_000);
    commit(&mut app, "!");
    // The finger creeps, so frames are painted: the field is culled, so the app asks for its
    // reveal twice (its box, then its caret after the next paint), both while dragging.
    for i in 1..=3 {
        t += 16;
        app.pointer(PointerEvent::touch(
            PointerPhase::Move,
            0,
            200.0,
            100.0 - i as f32,
            t * MS,
        ));
        app.frame(t * MS);
    }
    // The app jumps while the finger is still down: that ends the drag, and the jump is the
    // last word, not the caret refused before it.
    app.update(move || offset.set(300.0));
    t += 16;
    app.frame(t * MS);
    assert_eq!(app.update(move || offset.get_untracked()), 300.0);
    t += 16;
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        200.0,
        100.0,
        t * MS,
    ));
    for _ in 0..30 {
        t += 16;
        app.frame(t * MS);
    }
    assert_eq!(app.update(move || offset.get_untracked()), 300.0);
}

#[test]
fn refused_reveal_is_dropped_when_the_focus_moves() {
    let (mut app, offset, _, focus) = field_page();
    assert!(app.update(move || focus.get_untracked()).is_some());
    let mut t = drag_field_away(&mut app, 1_000);
    commit(&mut app, "!");
    for _ in 0..3 {
        t += 16;
        app.frame(t * MS);
    }
    let dragged = app.update(move || offset.get_untracked());
    // The focus leaves the field before the finger lifts: its caret is not shown.
    app.update(move || focus.set(None));
    t += 16;
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        200.0,
        100.0,
        t * MS,
    ));
    for _ in 0..30 {
        t += 16;
        app.frame(t * MS);
    }
    assert_eq!(app.update(move || offset.get_untracked()), dragged);
}

#[test]
fn refused_reveal_shows_the_caret_where_the_drag_left_the_field() {
    let (mut app, offset, above, _, _) = field_page_with_gap();
    let mut t = drag_field_away(&mut app, 1_000);
    commit(&mut app, "!");
    for _ in 0..3 {
        t += 16;
        app.frame(t * MS);
    }
    // While the finger still holds the page, the field moves 200 dp down the content (the
    // content above it grew), with no change to its text.
    app.update(move || above.set(300.0));
    for _ in 0..3 {
        t += 16;
        app.frame(t * MS);
    }
    assert!(app.update(move || offset.get_untracked()) > 500.0);
    t += 16;
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        200.0,
        100.0,
        t * MS,
    ));
    for _ in 0..30 {
        t += 16;
        app.frame(t * MS);
    }
    // The caret where the field is now, not where it was when the reveal was refused.
    let o = app.update(move || offset.get_untracked());
    assert!(close(o, caret_revealed_offset() + 200.0, 0.05), "{o}");
}

#[test]
fn app_jump_beats_a_culled_fields_retry_while_the_finger_rests() {
    let (mut app, offset, _, _) = field_page();
    let mut t = drag_field_away(&mut app, 1_000);
    // The finger rests: the host draws only the frames the app wants.
    commit(&mut app, "!");
    for _ in 0..10 {
        t += 16;
        if !app.frame(t * MS).is_some_and(|f| f.wants_next) {
            break;
        }
    }
    // The field is culled, so its reveal is asked twice (its box, then its caret after a
    // paint); neither may wait for the app's jump to paint, and then undo it.
    app.update(move || offset.set(300.0));
    for _ in 0..5 {
        t += 16;
        app.frame(t * MS);
    }
    assert_eq!(app.update(move || offset.get_untracked()), 300.0);
}

mod bar;
mod decay;
mod handle;
mod inset;
mod inset_keys;
mod phase;
mod pull;
mod scaled;
mod settle;
mod shift;
mod wheel;

// A measured list's tests run flings on the fake host too (`list/tests/anchor.rs`).
pub(crate) use super::view::tests::fake_report;
pub(crate) use phase::the_host_fling;
