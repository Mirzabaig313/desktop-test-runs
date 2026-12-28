use framebind_core::testing;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, Dimension, ElementId, LayoutStyle, PointerEvent, PointerPhase, Rgba, Signal,
    TextPainter, TextStyle, View, Visual, on_cleanup, signal,
};
use framebind_text::Font;

use super::visible_range;
use crate::{scroll_view, virtual_list};

mod anchor;
mod heights;
mod inset;
mod kept_row;
mod measured;
mod sticky;

const FONT: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;
const ROW: f32 = 100.0;
const ROW_FILL: Rgba = Rgba(200, 200, 200, 255);
/// The 800 dp viewport shows 8 rows, or parts of 9.
const MAX_VISIBLE: usize = 9;
/// 4 above and 4 below.
const BUFFER: usize = 8;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

#[derive(Default)]
struct Probe {
    /// How many times each index was built.
    builds: RefCell<HashMap<usize, usize>>,
    /// The indices of the live rows.
    live: RefCell<BTreeSet<usize>>,
    /// A signal in each live row's scope. A tap adds 1.
    state: RefCell<HashMap<usize, Signal<u32>>>,
    log: RefCell<Vec<String>>,
}

/// Fills its slot. A tap logs `tap {i}`.
fn list_row(i: usize, probe: &Rc<Probe>) -> impl View + 'static + use<> {
    let probe = probe.clone();
    move |cx: &mut BuildCx| {
        *probe.builds.borrow_mut().entry(i).or_default() += 1;
        probe.live.borrow_mut().insert(i);
        let state = signal(0_u32);
        probe.state.borrow_mut().insert(i, state);
        let p = probe.clone();
        on_cleanup(move || {
            p.live.borrow_mut().remove(&i);
            p.state.borrow_mut().remove(&i);
        });
        let r = cx.element();
        cx.bind_layout(r, || LayoutStyle {
            height: Dimension::Dp(ROW),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(r, || Visual::default().background(ROW_FILL));
        let p = probe.clone();
        cx.on_tap(r, move || {
            p.log.borrow_mut().push(format!("tap {i}"));
            state.update(|n| *n += 1);
        });
        let label = cx.text(
            move || format!("row {i}: {}", state.get()),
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

/// The list's length and offset.
type Signals = (Signal<usize>, Signal<f32>);

struct Fixture {
    app: App,
    probe: Rc<Probe>,
    len: Signal<usize>,
    offset: Signal<f32>,
    now: i64,
}

/// `len` rows of 100 dp in a 400 x 800 dp screen, with the first frame drawn.
fn fixture(len: usize) -> Fixture {
    let probe: Rc<Probe> = Rc::default();
    let slots: Rc<RefCell<Option<Signals>>> = Rc::default();
    let (p, s) = (probe.clone(), slots.clone());
    let mut app = App::new(painter(), move || {
        let len = signal(len);
        let offset = signal(0.0_f32);
        *s.borrow_mut() = Some((len, offset));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let list = virtual_list(move || len.get(), ROW, move |i| list_row(i, &p))
                .offset(offset)
                .build(cx);
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let (len, offset) = slots.borrow_mut().take().expect("built");
    Fixture {
        app,
        probe,
        len,
        offset,
        now: 0,
    }
}

impl Fixture {
    fn at(&mut self, phase: PointerPhase, x: f32, y: f32, ms: i64) {
        self.now = ms;
        self.app
            .pointer(PointerEvent::touch(phase, 0, x, y, ms * MS));
    }

    /// Returns whether another frame is wanted.
    fn frame(&mut self, ms: i64) -> bool {
        self.now = ms;
        self.app.frame(ms * MS).is_some_and(|f| f.wants_next)
    }

    /// Draws frames while they are wanted, with `each` after every one. Returns the time of the
    /// last.
    fn run(&mut self, mut ms: i64, mut each: impl FnMut(&mut Fixture)) -> i64 {
        for _ in 0..1_000 {
            ms += 16;
            let more = self.frame(ms);
            each(self);
            if !more {
                return ms;
            }
        }
        panic!("the list never settled");
    }

    fn offset(&mut self) -> f32 {
        let s = self.offset;
        self.app.update(|| s.get_untracked())
    }

    fn jump(&mut self, v: f32) {
        let s = self.offset;
        self.app.update(|| s.set(v));
        let ms = self.now + 16;
        self.frame(ms);
    }

    fn set_len(&mut self, n: usize) {
        let s = self.len;
        self.app.update(|| s.set(n));
        let ms = self.now + 16;
        self.frame(ms);
    }

    fn live(&self) -> Vec<usize> {
        self.probe.live.borrow().iter().copied().collect()
    }

    fn builds(&self, i: usize) -> usize {
        self.probe.builds.borrow().get(&i).copied().unwrap_or(0)
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.probe.log.borrow_mut())
    }

    /// The screen top of each painted row, in dp.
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

    /// Five upward moves of `step` dp, 10 ms apart.
    fn flick(&mut self, step: f32, ms: i64) {
        self.at(PointerPhase::Down, 200.0, 700.0, ms);
        for i in 1..=5 {
            self.at(
                PointerPhase::Move,
                200.0,
                700.0 - step * i as f32,
                ms + 10 * i as i64,
            );
        }
        self.at(PointerPhase::Up, 200.0, 700.0 - step * 5.0, ms + 50);
    }
}

/// The visible rows and 4 on each side.
fn expected(offset: f32, len: usize) -> Vec<usize> {
    let first = ((offset.max(0.0) / ROW).floor() as usize).saturating_sub(4);
    let end = (((offset + 800.0) / ROW).ceil() as usize + 4).min(len);
    (first.min(end)..end).collect()
}

#[test]
fn visible_range_edges() {
    assert_eq!(visible_range(0.0, 800.0, 100.0, 100), (0, 12));
    assert_eq!(visible_range(1_234.0, 800.0, 100.0, 100), (8, 25));
    // Overscrolled past the start.
    assert_eq!(visible_range(-150.0, 800.0, 100.0, 100), (0, 11));
    // Past the end, as after the list shrank.
    assert_eq!(visible_range(9_000.0, 800.0, 100.0, 50), (50, 50));
    assert_eq!(visible_range(0.0, 800.0, 100.0, 0), (0, 0));
    // Not laid out yet.
    assert_eq!(visible_range(0.0, 0.0, 100.0, 100), (0, 4));
    // On a row boundary. Row 20 starts at the bottom edge and does not show.
    assert_eq!(visible_range(800.0, 800.0, 80.0, 1_000), (6, 24));
    assert_eq!(visible_range(799.5, 800.0, 80.0, 1_000), (5, 24));
    assert_eq!(visible_range(800.5, 800.0, 80.0, 1_000), (6, 25));
    assert_eq!(visible_range(f32::NAN, f32::NAN, 100.0, 100), (0, 4));
    assert_eq!(visible_range(f32::INFINITY, 800.0, 100.0, 100), (0, 12));
    let (first, end) = visible_range(f32::MAX, 800.0, 100.0, usize::MAX);
    assert!(end - first <= 8, "{first}..{end}");
}

#[test]
fn bad_row_height_is_one_dp() {
    for rh in [0.0, -5.0, f32::NAN, f32::INFINITY] {
        let built: Rc<RefCell<BTreeSet<usize>>> = Rc::default();
        let b = built.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let list = virtual_list(
                    || 1_000_000,
                    rh,
                    move |i| {
                        b.borrow_mut().insert(i);
                        |cx: &mut BuildCx| cx.element()
                    },
                )
                .build(cx);
                cx.set_children(root, &[list]);
                root
            }
        });
        app.set_viewport(400, 800, 1.0);
        app.frame(0).expect("frame");
        // 800 rows of 1 dp fill the viewport, and 4 more are built.
        assert_eq!(built.borrow().len(), 804, "row height {rh}");
    }
}

#[test]
fn rows_built_at_correct_positions() {
    let mut f = fixture(100);
    assert_eq!(
        f.live(),
        expected(0.0, 100),
        "the first rows, 4 below the fold"
    );
    f.jump(1_234.0);
    assert_eq!(f.offset(), 1_234.0);
    assert_eq!(f.live(), expected(1_234.0, 100));
    assert_eq!(f.live(), (8..25).collect::<Vec<_>>());
    // Rows 12 to 20 show.
    let tops = f.row_tops();
    let want: Vec<f32> = (12..=20).map(|i| i as f32 * ROW - 1_234.0).collect();
    assert_eq!(tops, want);
    // y 400 is 1,634 in the list.
    f.at(PointerPhase::Down, 200.0, 400.0, 1_000);
    f.at(PointerPhase::Up, 200.0, 400.0, 1_020);
    assert_eq!(f.take(), ["tap 16"]);
    f.jump(1e9);
    assert_eq!(f.offset(), 9_200.0);
    assert_eq!(f.live(), (88..100).collect::<Vec<_>>());
    let tops = f.row_tops();
    assert_eq!(
        tops.last().copied(),
        Some(700.0),
        "the last row ends at the bottom"
    );
}

#[test]
fn ten_thousand_rows_keep_element_count_bounded() {
    let mut f = fixture(10_000);
    let (elements, nodes, reactive) = (
        AppCounts::of(&f.app).live_elements,
        AppCounts::of(&f.app).layout_nodes,
        AppCounts::of(&f.app).live_reactive_nodes,
    );
    let rows_at_top = f.live().len();
    assert_eq!(rows_at_top, 12);
    f.jump(1_000.0);
    assert_eq!(f.live().len(), 16);
    let per_row = (AppCounts::of(&f.app).live_elements - elements) / (16 - rows_at_top);
    assert!(
        per_row >= 2,
        "a slot and the row's own element at least: {per_row}"
    );
    let base = elements - rows_at_top * per_row;
    let bound = base + (MAX_VISIBLE + BUFFER) * per_row;

    let check = |f: &mut Fixture, at: &str| {
        let live = f.live();
        assert!(
            live.len() <= MAX_VISIBLE + BUFFER,
            "{} rows alive at {at}",
            live.len()
        );
        assert!(
            AppCounts::of(&f.app).live_elements <= bound,
            "{} elements alive at {at} (bound {bound})",
            AppCounts::of(&f.app).live_elements
        );
        assert_eq!(
            AppCounts::of(&f.app).layout_nodes - AppCounts::of(&f.app).live_elements,
            nodes - elements
        );
    };
    // Steps shorter than the buffer, so every row is built on the way.
    let mut o = 0.0;
    while o < 1_000_000.0 {
        o += 350.0;
        f.jump(o);
        check(&mut f, &format!("offset {o}"));
    }
    assert_eq!(f.offset(), 999_200.0, "at the end");
    assert_eq!(f.live(), (9_988..10_000).collect::<Vec<_>>());
    let missed: Vec<usize> = (0..10_000).filter(|&i| f.builds(i) == 0).collect();
    assert!(missed.is_empty(), "never built: {missed:?}");

    f.jump(0.0);
    let mut ms = f.now + 100;
    for _ in 0..3 {
        f.flick(100.0, ms);
        ms = f.run(ms + 50, |f| check(f, "a fling"));
        ms += 100;
    }
    assert!(f.offset() > 5_000.0, "it flung far: {}", f.offset());

    f.jump(0.0);
    assert_eq!(f.live(), expected(0.0, 10_000));
    assert_eq!(AppCounts::of(&f.app).live_elements, elements);
    assert_eq!(AppCounts::of(&f.app).layout_nodes, nodes);
    assert_eq!(AppCounts::of(&f.app).live_reactive_nodes, reactive);
}

#[test]
fn row_scope_state_survives_small_scroll() {
    let mut f = fixture(100);
    for t in [100, 200] {
        f.at(PointerPhase::Down, 200.0, 250.0, t);
        f.at(PointerPhase::Up, 200.0, 250.0, t + 20);
    }
    assert_eq!(f.take(), ["tap 2", "tap 2"]);
    let state = f.probe.state.borrow()[&2];
    assert_eq!(f.app.update(|| state.get_untracked()), 2);
    let built: Vec<usize> = (0..12).map(|i| f.builds(i)).collect();
    f.jump(50.0);
    f.jump(399.0);
    assert_eq!(f.live(), (0..16).collect::<Vec<_>>());
    assert_eq!((0..12).map(|i| f.builds(i)).collect::<Vec<_>>(), built);
    assert!(f.app.update(|| state.is_alive()));
    assert_eq!(f.app.update(|| state.get_untracked()), 2);
    f.at(PointerPhase::Down, 200.0, 600.0, 1_000);
    f.at(PointerPhase::Move, 200.0, 590.0, 1_010);
    f.at(PointerPhase::Move, 200.0, 500.0, 1_020);
    f.at(PointerPhase::Up, 200.0, 500.0, 1_300);
    f.run(1_300, |_| {});
    assert_eq!(f.offset(), 489.0);
    assert_eq!(f.builds(2), 1);
    assert_eq!(f.app.update(|| state.get_untracked()), 2);
    // Row 2 was disposed with its state.
    f.jump(5_000.0);
    assert!(!f.live().contains(&2));
    assert!(!f.app.update(|| state.is_alive()), "its scope was disposed");
    f.jump(0.0);
    assert_eq!(f.builds(2), 2);
    let fresh = f.probe.state.borrow()[&2];
    assert_eq!(f.app.update(|| fresh.get_untracked()), 0);
}

#[test]
fn shrinking_list_clamps_offset() {
    let mut f = fixture(10_000);
    f.jump(999_200.0);
    assert_eq!(f.offset(), 999_200.0);
    // 50 rows are 5,000 dp, so the offset is clamped to 4,200.
    f.set_len(50);
    assert_eq!(f.offset(), 4_200.0);
    assert_eq!(f.live(), (38..50).collect::<Vec<_>>());
    let tops = f.row_tops();
    let want: Vec<f32> = (42..50).map(|i| i as f32 * ROW - 4_200.0).collect();
    assert_eq!(tops, want);
    f.set_len(5);
    assert_eq!(f.offset(), 0.0);
    assert_eq!(f.live(), (0..5).collect::<Vec<_>>());
    assert_eq!(f.row_tops(), [0.0, 100.0, 200.0, 300.0, 400.0]);
    f.set_len(0);
    assert_eq!(f.offset(), 0.0);
    assert!(f.live().is_empty());
    assert!(f.row_tops().is_empty());
    f.set_len(100);
    assert_eq!(f.live(), expected(0.0, 100));

    f.set_len(10_000);
    let ms = f.now + 100;
    f.flick(60.0, ms);
    f.frame(ms + 66);
    f.frame(ms + 82);
    assert!(f.offset() > 300.0, "flinging: {}", f.offset());
    f.set_len(10);
    assert_eq!(f.offset(), 200.0, "1000 − 800");
    assert_eq!(f.live(), (0..10).collect::<Vec<_>>());
    let end = f.run(f.now, |_| {});
    assert_eq!(f.offset(), 200.0);
    assert!(f.app.frame((end + 16) * MS).is_none(), "idle");
}

#[test]
fn empty_list() {
    let mut f = fixture(0);
    assert!(f.live().is_empty());
    assert!(f.row_tops().is_empty());
    f.jump(500.0);
    assert_eq!(f.offset(), 0.0, "nothing to scroll");
    f.at(PointerPhase::Down, 200.0, 600.0, 1_000);
    f.at(PointerPhase::Move, 200.0, 590.0, 1_010);
    f.at(PointerPhase::Move, 200.0, 400.0, 1_020);
    assert!(f.offset() > 0.0);
    f.at(PointerPhase::Up, 200.0, 400.0, 1_300);
    let end = f.run(1_300, |_| {});
    assert_eq!(f.offset(), 0.0);
    assert!(f.live().is_empty());
    assert!(f.app.frame((end + 16) * MS).is_none(), "idle");
    f.set_len(3);
    assert_eq!(f.live(), [0, 1, 2]);
    assert_eq!(f.row_tops(), [0.0, 100.0, 200.0]);
}

/// A measurement, not a check: prints the time of each `pointer` and `frame` pair on a 1080 x 2400
/// px screen. Run it with `cargo test --release -p framebind-widgets scroll_frame_cost --
/// --nocapture`.
#[test]
fn scroll_frame_cost() {
    use std::time::Duration;

    let (mut app, offset) = phone_list_app();
    let mut times: Vec<Duration> = Vec::new();
    let mut ms: i64 = 0;
    for _ in 0..8 {
        drag_then_fling(&mut app, &mut ms, &mut times);
    }
    let travelled = app.update(|| offset.get_untracked());
    print_frame_costs(&mut times, travelled);
    assert!(travelled > 10_000.0, "it scrolled: {travelled}");
}

fn note_row(i: usize) -> impl View {
    move |cx: &mut BuildCx| {
        let r = cx.element();
        cx.bind_layout(r, || LayoutStyle {
            height: Dimension::Dp(72.0),
            padding: framebind_core::Edges::all(12.0),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(r, || Visual::default().background(ROW_FILL));
        cx.on_tap(r, || {});
        let style = |px: f32| {
            move || {
                (
                    TextStyle::new(px).with_line_height(1.25),
                    Rgba(0, 0, 0, 255),
                )
            }
        };
        let title = cx.text(move || format!("Note {i}"), style(16.0));
        let sub = cx.text(
            move || format!("Edited {} minutes ago · secure", i % 60),
            style(13.0),
        );
        cx.set_children(r, &[title, sub]);
        r
    }
}

fn phone_list_app() -> (App, Signal<f32>) {
    let offset_slot: Rc<RefCell<Option<Signal<f32>>>> = Rc::default();
    let s = offset_slot.clone();
    let mut app = App::new(painter(), move || {
        let offset = signal(0.0_f32);
        *s.borrow_mut() = Some(offset);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let list = virtual_list(|| 10_000, 72.0, note_row)
                .offset(offset)
                .build(cx);
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport(1_080, 2_400, 2.75);
    app.frame(0).expect("first frame");
    let offset = offset_slot.borrow_mut().take().expect("built");
    (app, offset)
}

/// Adds the time of each `pointer` and `frame` pair to `times`.
fn drag_then_fling(app: &mut App, ms: &mut i64, times: &mut Vec<std::time::Duration>) {
    use std::time::Instant;
    let px = |dp: f32| dp * 2.75;
    *ms += 100;
    let mut y = 850.0;
    let start = Instant::now();
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        px(200.0),
        px(y),
        *ms * MS,
    ));
    app.frame(*ms * MS);
    times.push(start.elapsed());
    for _ in 0..20 {
        *ms += 16;
        y -= 25.0;
        let start = Instant::now();
        app.pointer(PointerEvent::touch(
            PointerPhase::Move,
            0,
            px(200.0),
            px(y),
            *ms * MS,
        ));
        app.frame(*ms * MS);
        times.push(start.elapsed());
    }
    // 6,000 dp/s.
    for _ in 0..4 {
        *ms += 10;
        y -= 60.0;
        app.pointer(PointerEvent::touch(
            PointerPhase::Move,
            0,
            px(200.0),
            px(y),
            *ms * MS,
        ));
    }
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        px(200.0),
        px(y),
        *ms * MS,
    ));
    for _ in 0..400 {
        *ms += 16;
        let start = Instant::now();
        let more = app.frame(*ms * MS).is_some_and(|f| f.wants_next);
        times.push(start.elapsed());
        if !more {
            break;
        }
    }
}

fn print_frame_costs(times: &mut [std::time::Duration], travelled: f32) {
    times.sort();
    let us = |d: std::time::Duration| d.as_secs_f64() * 1e6;
    let mean = times.iter().map(|&d| us(d)).sum::<f64>() / times.len() as f64;
    let pick = |q: f64| us(times[((times.len() - 1) as f64 * q) as usize]);
    println!(
        "scroll_frame_cost ({}): {} frames over {travelled:.0} dp; per frame mean {mean:.0} µs, \
         p50 {:.0} µs, p95 {:.0} µs, max {:.0} µs",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        times.len(),
        pick(0.5),
        pick(0.95),
        pick(1.0),
    );
}

/// The red channel tells which item a painted row shows.
fn item_fill(id: u32) -> Rgba {
    Rgba(id as u8, 40, 40, 255)
}

/// Rows with a state signal, keyed by id when `keyed`. The states are keyed by the item each row
/// was built for.
type States = Rc<RefCell<HashMap<u32, Signal<u32>>>>;

fn items_app(keyed: bool) -> (App, Signal<Vec<u32>>, States) {
    let states: States = Rc::default();
    let slot: Rc<RefCell<Option<Signal<Vec<u32>>>>> = Rc::default();
    let (st, s) = (states.clone(), slot.clone());
    let mut app = App::new(painter(), move || {
        let items = signal((100..120).collect::<Vec<u32>>());
        *s.borrow_mut() = Some(items);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let mut list = virtual_list(
                move || items.with(Vec::len),
                ROW,
                move |i| {
                    // Read once, at the build.
                    let id = items.with(|v| v[i]);
                    let st = st.clone();
                    move |cx: &mut BuildCx| {
                        let state = signal(0_u32);
                        st.borrow_mut().insert(id, state);
                        let st = st.clone();
                        on_cleanup(move || {
                            st.borrow_mut().remove(&id);
                        });
                        let r = cx.element();
                        cx.bind_layout(r, || LayoutStyle {
                            height: Dimension::Dp(ROW),
                            shrink: 0.0,
                            ..LayoutStyle::default()
                        });
                        cx.bind_visual(r, move || Visual::default().background(item_fill(id)));
                        r
                    }
                },
            );
            if keyed {
                list = list.key(move |i| items.with(|v| v.get(i).copied()));
            }
            let list = list.build(cx);
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let items = slot.borrow_mut().take().expect("built");
    (app, items, states)
}

/// As the item's id and the screen top.
fn painted_items(app: &mut App, ms: i64) -> Vec<(u32, f32)> {
    app.repaint_all();
    let frame = app.frame(ms * MS).expect("invalidated");
    let fills: Vec<([f32; 4], u32)> = (100..120)
        .map(|id| (framebind_render::color::to_linear_premul(item_fill(id)), id))
        .collect();
    testing::instances(&frame.scene)
        .quads
        .iter()
        .filter_map(|q| {
            fills
                .iter()
                .find(|(fill, _)| *fill == q.fill)
                .map(|&(_, id)| (id, q.bounds[1]))
        })
        .collect()
}

#[test]
fn keyed_rows_follow_their_items() {
    let (mut app, items, states) = items_app(true);
    let held = states.borrow()[&105];
    app.update(|| held.set(42));
    app.update(|| items.update(|v| v.retain(|&id| id != 103)));
    app.frame(16 * MS);
    assert!(app.update(|| held.is_alive()), "item 105's row was kept");
    assert_eq!(app.update(|| held.get_untracked()), 42);
    let now = states.borrow()[&105];
    app.update(|| now.set(7));
    assert_eq!(app.update(|| held.get_untracked()), 7, "the same signal");
    app.update(|| now.set(42));
    assert!(
        !states.borrow().contains_key(&103),
        "item 103's row is gone"
    );
    let order = app.update(|| items.get_untracked());
    let painted = painted_items(&mut app, 32);
    let want: Vec<(u32, f32)> = (0..8).map(|i| (order[i], i as f32 * ROW)).collect();
    assert_eq!(painted, want);
    assert_eq!(painted[4], (105, 400.0), "item 105 is at index 4 now");
    let mut live: Vec<u32> = states.borrow().keys().copied().collect();
    live.sort_unstable();
    assert_eq!(live, order[..12]);
    app.update(|| items.update(|v| v.insert(0, 119)));
    app.frame(48 * MS);
    assert_eq!(app.update(|| held.get_untracked()), 42);
    let painted = painted_items(&mut app, 64);
    assert_eq!(painted[0], (119, 0.0));
    assert_eq!(painted[5], (105, 500.0));
}

#[test]
fn index_keys_stay_with_indices() {
    // Without a key a row belongs to its index and keeps the item it was built for.
    let (mut app, items, states) = items_app(false);
    let at_three = states.borrow()[&103];
    app.update(|| items.update(|v| v.retain(|&id| id != 103)));
    app.frame(16 * MS);
    assert!(app.update(|| at_three.is_alive()));
    let painted = painted_items(&mut app, 32);
    assert_eq!(painted[3], (103, 300.0));
}

/// A 64 dp header that can shrink, over a list of `len` rows.
fn header_over_list(
    len: usize,
    built: Rc<RefCell<BTreeSet<usize>>>,
) -> (App, ElementId, ElementId) {
    let ids: Rc<RefCell<Option<(ElementId, ElementId)>>> = Rc::default();
    let out = ids.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let header = cx.element();
            cx.bind_layout(header, || LayoutStyle {
                height: Dimension::Dp(64.0),
                ..LayoutStyle::default()
            });
            let list = virtual_list(
                move || len,
                ROW,
                move |i| {
                    built.borrow_mut().insert(i);
                    |cx: &mut BuildCx| cx.element()
                },
            )
            .build(cx);
            cx.set_children(root, &[header, list]);
            *out.borrow_mut() = Some((header, list));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let (header, list) = ids.borrow_mut().take().expect("built");
    (app, header, list)
}

#[test]
fn header_above_long_list_keeps_its_height() {
    let built: Rc<RefCell<BTreeSet<usize>>> = Rc::default();
    let (app, header, list) = header_over_list(10_000, built.clone());
    // The list asks for no height, so it takes nothing from the header.
    assert_eq!(app.layout_of(header).map(|f| f.h), Some(64.0));
    assert_eq!(app.layout_of(list).map(|f| (f.y, f.h)), Some((64.0, 736.0)));
    // Rows 0 to 8 show in 736 dp, and 4 more are built.
    assert_eq!(built.borrow().len(), 12);
}

#[test]
fn list_in_fit_content_parent_builds_few_rows() {
    let built: Rc<RefCell<BTreeSet<usize>>> = Rc::default();
    let b = built.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            // A vertical scroll's content has no definite height.
            let outer = scroll_view((virtual_list(
                || 2_000,
                ROW,
                move |i| {
                    b.borrow_mut().insert(i);
                    |cx: &mut BuildCx| cx.element()
                },
            ),))
            .build(cx);
            cx.set_children(root, &[outer]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let n = built.borrow().len();
    assert!(
        n <= 12,
        "a list without a definite height builds a few rows, not {n}"
    );
}

#[test]
fn list_extent_sets_its_height() {
    let built: Rc<RefCell<BTreeSet<usize>>> = Rc::default();
    let b = built.clone();
    let ids: Rc<RefCell<Option<ElementId>>> = Rc::default();
    let out = ids.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let list = virtual_list(
                || 2_000,
                ROW,
                move |i| {
                    b.borrow_mut().insert(i);
                    |cx: &mut BuildCx| cx.element()
                },
            )
            .extent(300.0)
            .build(cx);
            let outer = scroll_view((Built(list),)).build(cx);
            cx.set_children(root, &[outer]);
            *out.borrow_mut() = Some(list);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let list = ids.borrow_mut().take().expect("built");
    assert_eq!(app.layout_of(list).map(|f| f.h), Some(300.0));
    // Rows 0 to 3 show in 300 dp, and 4 more are built.
    assert_eq!(built.borrow().len(), 7);
}

/// An element that is built already.
struct Built(ElementId);

impl View for Built {
    fn build(self, _cx: &mut BuildCx) -> ElementId {
        self.0
    }
}

#[test]
fn shrinking_list_mid_drag_keeps_rows_in_view() {
    let mut f = fixture(10_000);
    f.jump(5_000.0);
    let ms = f.now + 100;
    f.at(PointerPhase::Down, 200.0, 700.0, ms);
    for i in 1..=10 {
        f.at(
            PointerPhase::Move,
            200.0,
            700.0 - 30.0 * i as f32,
            ms + 16 * i,
        );
    }
    let dragged = f.offset();
    assert!(dragged > 5_200.0, "{dragged}");
    // 10 rows leave a range of 200 dp under the finger.
    f.set_len(10);
    assert_eq!(f.offset(), 200.0);
    assert_eq!(f.live(), (0..10).collect::<Vec<_>>());
    let want: Vec<f32> = (2..10).map(|i| i as f32 * ROW - 200.0).collect();
    assert_eq!(f.row_tops(), want);
    let t = f.now + 16;
    f.at(PointerPhase::Move, 200.0, 450.0, t);
    assert!((f.offset() - 150.0).abs() < 1e-3, "{}", f.offset());
    assert!(!f.row_tops().is_empty());
    f.at(PointerPhase::Up, 200.0, 450.0, t + 300);
    f.run(t + 300, |_| {});
    assert!((0.0..=200.0).contains(&f.offset()), "{}", f.offset());
}

#[test]
fn disposed_offset_signal_is_harmless() {
    type Made = Rc<RefCell<Option<(framebind_core::Scope, Signal<f32>)>>>;
    let probe: Rc<Probe> = Rc::default();
    let made: Made = Rc::default();
    let (p, m) = (probe.clone(), made.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let owner = framebind_core::create_scope(None);
            let offset = owner.run(|| signal(0.0_f32));
            *m.borrow_mut() = Some((owner, offset));
            virtual_list(|| 1_000, ROW, move |i| list_row(i, &p))
                .offset(offset)
                .build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let (owner, offset) = made.borrow().expect("built");
    app.update(move || owner.dispose());
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        200.0,
        700.0,
        100 * MS,
    ));
    for i in 1..=10 {
        let y = 700.0 - 60.0 * i as f32;
        app.pointer(PointerEvent::touch(
            PointerPhase::Move,
            0,
            200.0,
            y,
            (100 + 16 * i) * MS,
        ));
    }
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        200.0,
        100.0,
        500 * MS,
    ));
    let mut ms = 500;
    for _ in 0..200 {
        ms += 16;
        app.repaint_all();
        app.frame(ms * MS);
    }
    assert!(
        probe.live.borrow().first().is_some_and(|&i| i > 0),
        "{:?}",
        probe.live.borrow()
    );
    assert!(!app.update(move || offset.is_alive()));
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "rows past MAX_DP")]
fn rows_cut_at_max_dp_assert() {
    // 8 of these rows fit.
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            virtual_list(|| 9, 1_000_000.0, |_| |cx: &mut BuildCx| cx.element()).build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0);
}

#[test]
fn rows_within_max_dp_do_not_assert() {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            virtual_list(|| 8, 1_000_000.0, |_| |cx: &mut BuildCx| cx.element()).build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
}

#[test]
fn rows_cut_at_max_dp_are_logged_by_count() {
    // 8 of these rows fit.
    let len = Rc::new(std::cell::Cell::new(None::<Signal<usize>>));
    let l = len.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let n = signal(8_usize);
            l.set(Some(n));
            virtual_list(
                move || n.get(),
                1_000_000.0,
                |_| |cx: &mut BuildCx| cx.element(),
            )
            .build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    assert_eq!(app.take_warnings(), []);
    let n = len.get().expect("built");
    // Debug builds also assert, after the warning.
    let grew = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.update(|| n.set(11))));
    assert_eq!(grew.is_err(), cfg!(debug_assertions));
    assert_eq!(
        app.take_warnings(),
        [framebind_core::Warning::new("ListRowsCut", 3)],
        "the rows cut, never their content"
    );
}
