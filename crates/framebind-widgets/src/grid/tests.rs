//! The grids driven through an `App`: where the cells are, which are built, what a new width
//! keeps, what services are told, and what a frame costs. A cell is found in the accessibility
//! tree by its position; the tree holds the cells that show.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use accesskit::{Action, Role};
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, Dimension, ElementId, Key, KeyEvent, LayoutStyle, Modifiers, PointerEvent,
    PointerPhase, Scope, ScrollInput, ScrollInputPhase, Semantics, Signal, View, create_scope,
    on_cleanup, signal,
};
use framebind_test::{TestApp, TestAppConfig, heap, painter};

use super::{GridColumns, MAX_GRID_COLUMNS, VirtualGrid, grid, virtual_grid};
use crate::tests::accessibility::{act, only, tree};
use crate::tests::warm_arena;
use crate::{ContentInset, ScrollBar, ScrollHandle, ScrollPhase, text, virtual_list};

const MS: i64 = 1_000_000;
/// The tests' cell height, in dp.
const CELL: f32 = 100.0;

/// What the root hands out to the test.
#[derive(Clone, Copy)]
struct Handles {
    items: Signal<Vec<u32>>,
    offset: Signal<f32>,
    handle: ScrollHandle,
    inset: Signal<ContentInset>,
}

/// What the cells report, by the item each was built for.
#[derive(Default)]
struct Probe {
    builds: RefCell<HashMap<u32, usize>>,
    /// Each live cell's own state.
    state: RefCell<HashMap<u32, Signal<u32>>>,
}

impl Probe {
    fn live(&self) -> Vec<u32> {
        let mut live: Vec<u32> = self.state.borrow().keys().copied().collect();
        live.sort_unstable();
        live
    }

    fn total_builds(&self) -> usize {
        self.builds.borrow().values().sum()
    }
}

/// An item from here on has a cell with nothing to focus.
const BLANK: u32 = 10_000;

/// A cell of item `id`, a button that fills its slot's width.
fn cell(id: u32, probe: Rc<Probe>) -> impl View {
    move |cx: &mut BuildCx| {
        *probe.builds.borrow_mut().entry(id).or_default() += 1;
        probe.state.borrow_mut().insert(id, signal(0));
        on_cleanup(move || {
            probe.state.borrow_mut().remove(&id);
        });
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            height: Dimension::Dp(40.0),
            ..LayoutStyle::default()
        });
        cx.bind_semantics(e, move || Semantics {
            role: framebind_core::Role::Button,
            label: Some(format!("Item {id}")),
            ..Semantics::default()
        });
        if id < BLANK {
            cx.on_tap(e, || {});
        }
        e
    }
}

/// A window filled by a lazy grid.
struct Rig {
    app: App,
    probe: Rc<Probe>,
    h: Handles,
    now: i64,
}

type Shape = fn(VirtualGrid, Handles) -> VirtualGrid;

/// The grid as [`virtual_grid`] gives it.
fn plain(g: VirtualGrid, _: Handles) -> VirtualGrid {
    g
}

/// A window `width` by 800 dp filled by a grid of `len` items, shaped by `shape`, its first
/// frame drawn.
fn rig(width: u32, len: u32, columns: GridColumns, shape: Shape) -> Rig {
    let probe: Rc<Probe> = Rc::default();
    let slot: Rc<Cell<Option<Handles>>> = Rc::default();
    let (p, s) = (probe.clone(), slot.clone());
    let mut app = App::new(painter(), move || {
        warm_arena();
        let h = Handles {
            items: signal((0..len).collect()),
            offset: signal(0.0),
            handle: ScrollHandle::new(),
            inset: signal(ContentInset::ZERO),
        };
        s.set(Some(h));
        let grid = virtual_grid(
            move || h.items.with(Vec::len),
            columns,
            CELL,
            move |i| cell(h.items.with(|v| v[i]), p.clone()),
        )
        .offset(h.offset)
        .handle(h.handle);
        shape(grid, h)
    });
    app.set_viewport(width, 800, 1.0);
    let first = app.frame(0).expect("the first frame");
    assert!(!first.effects_capped, "the first frame settles");
    Rig {
        app,
        probe,
        h: slot.get().expect("built"),
        now: 0,
    }
}

impl Rig {
    /// The next frame, 16 ms on, which must settle; whether another is wanted.
    fn next(&mut self) -> bool {
        self.now += 16;
        self.app.frame(self.now * MS).is_some_and(|f| {
            assert!(!f.effects_capped, "the layout settles in the frame");
            f.wants_next
        })
    }

    fn change(&mut self, f: impl FnOnce(Handles)) -> bool {
        let h = self.h;
        self.app.update(|| f(h));
        self.next()
    }

    /// Frames until none is wanted.
    fn rest(&mut self) {
        for _ in 0..1_000 {
            if !self.next() {
                return;
            }
        }
        panic!("the grid never rested");
    }

    /// The window takes another width, and the one frame it needs.
    fn resize(&mut self, width: u32) {
        self.app.set_viewport(width, 800, 1.0);
        assert!(!self.next(), "one frame settles a new width");
    }

    fn offset(&mut self) -> f32 {
        let s = self.h.offset;
        self.app.update(|| s.get_untracked())
    }

    /// The boxes of the cells that show, by position: `[x, y, w, h]` in dp, cut at the viewport's
    /// edges.
    fn cells(&mut self) -> Vec<(usize, [f32; 4])> {
        slots(&mut self.app)
    }

    /// The box of the cell at `position`, which must show.
    fn cell(&mut self, position: usize) -> [f32; 4] {
        let cells = self.cells();
        let found = cells.iter().find(|(i, _)| *i == position);
        found
            .unwrap_or_else(|| panic!("cell {position} in {cells:?}"))
            .1
    }

    /// The top in dp of the cell at `position`, [`CELL`] dp tall and in view: from its bottom,
    /// since the box in the tree is cut at the viewport's top.
    fn top(&mut self, position: usize) -> f32 {
        let [_, y, _, h] = self.cell(position);
        y + h - CELL
    }

    /// How many columns the first row that shows whole has.
    fn columns(&mut self) -> usize {
        let cells = self.cells();
        let top = cells[0].1[1];
        cells.iter().filter(|(_, b)| b[1] == top).count()
    }

    fn pointer(&mut self, phase: PointerPhase, y: f32) {
        self.now += 16;
        self.app
            .pointer(PointerEvent::touch(phase, 0, 100.0, y, self.now * MS));
    }

    fn state(&self, item: u32) -> Signal<u32> {
        self.probe.state.borrow()[&item]
    }
}

/// The boxes of the list items that show in `app`, by position, cut at the viewport's edges.
fn slots(app: &mut App) -> Vec<(usize, [f32; 4])> {
    tree(app)
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem)
        .map(|(_, n)| {
            let b = n.bounds().expect("a box");
            let bounds = [b.x0, b.y0, b.width(), b.height()].map(|v| v as f32);
            (n.position_in_set().expect("a position"), bounds)
        })
        .collect()
}

/// Whether two boxes agree to a hundredth of a dp.
fn same_box(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

#[test]
fn fixed_columns_place_cells_in_rows() {
    let mut r = rig(300, 100, GridColumns::Fixed(3), plain);
    for (i, b) in r.cells() {
        let want = [(i % 3) as f32 * 100.0, (i / 3) as f32 * CELL, 100.0, CELL];
        assert!(same_box(b, want), "cell {i} at {b:?}");
    }
    assert_eq!(r.cells().len(), 24, "eight rows of three show");
}

#[test]
fn adaptive_columns_follow_the_width() {
    let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, plain);
    assert_eq!(r.columns(), 3);
    assert!(same_box(r.cell(1), [100.0, 0.0, 100.0, CELL]), "they share");
    for (width, columns) in [(359, 3), (360, 4), (1_800, 20), (89, 1), (20, 1), (300, 3)] {
        r.resize(width);
        assert_eq!(r.columns(), columns, "{width} dp wide");
    }
    // Broken and tiny widths of a cell count as 16 dp, so a window never builds a flood.
    for min_dp in [0.0, -1.0, f32::NAN, 0.001] {
        let mut r = rig(320, 1_000, GridColumns::Adaptive { min_dp }, plain);
        assert_eq!(r.columns(), 20, "{min_dp}");
    }
}

#[test]
fn square_cells_match_their_width() {
    let square: Shape = |g, _| g.square();
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), square);
    assert!(same_box(r.cell(4), [100.0, 100.0, 100.0, 100.0]));
    r.resize(600);
    assert!(same_box(r.cell(4), [200.0, 200.0, 200.0, 200.0]));
    // Squeezed, a cell is not under 16 dp tall.
    r.resize(12);
    assert!(same_box(r.cell(4), [4.0, 16.0, 4.0, 16.0]));
    assert!(r.probe.live().len() <= 3 * (50 + 4 + 1));
}

#[test]
fn gap_separates_cells_and_rows() {
    let gaps: Shape = |g, _| g.gap(6.0);
    let mut r = rig(312, 30, GridColumns::Fixed(3), gaps);
    // The last row that shows is cut at the viewport's end.
    for (i, b) in r.cells().into_iter().take(7 * 3) {
        let (column, row) = ((i % 3) as f32, (i / 3) as f32);
        assert!(
            same_box(b, [column * 106.0, row * 106.0, 100.0, CELL]),
            "cell {i} at {b:?}"
        );
    }
    // Ten rows and nine gaps, and no gap after the last.
    r.change(|h| h.handle.jump_to(f32::MAX));
    assert_eq!(r.offset(), 10.0 * CELL + 9.0 * 6.0 - 800.0);
    // A broken gap is none.
    let broken: Shape = |g, _| g.gap(f32::NAN);
    let mut r = rig(300, 30, GridColumns::Fixed(3), broken);
    assert!(same_box(r.cell(4), [100.0, 100.0, 100.0, CELL]));
}

#[test]
fn columns_past_the_limit_clamp_to_twelve() {
    assert_eq!(MAX_GRID_COLUMNS, 12);
    for asked in [13, u16::MAX] {
        let mut r = rig(600, 100, GridColumns::Fixed(asked), plain);
        assert_eq!(r.columns(), 12);
        assert!(same_box(r.cell(12), [0.0, 100.0, 50.0, CELL]));
    }
    let mut r = rig(600, 100, GridColumns::Fixed(0), plain);
    assert_eq!(r.columns(), 1);
}

#[test]
fn grid_builds_whole_rows_near_viewport() {
    let mut r = rig(300, 10_000, GridColumns::Fixed(3), plain);
    // Eight rows show, and four more below.
    assert_eq!(r.probe.live(), (0..36).collect::<Vec<_>>());
    r.change(|h| h.offset.set(1_050.0));
    // Rows 10 to 18 show, and four more on each side.
    assert_eq!(r.probe.live(), (6 * 3..23 * 3).collect::<Vec<_>>());
    let elements = AppCounts::of(&r.app).live_elements;
    r.change(|h| h.offset.set(90_050.0));
    assert_eq!(AppCounts::of(&r.app).live_elements, elements, "bounded");
    // The last row is not full: its cells and no more.
    r.change(|h| h.offset.set(f32::MAX));
    assert_eq!(r.probe.live().last(), Some(&9_999));
    assert_eq!(r.offset(), 3_334.0 * CELL - 800.0);
    r.change(|h| h.items.set(Vec::new()));
    assert!(r.probe.live().is_empty(), "an empty grid");
    assert_eq!(r.offset(), 0.0);
}

/// The grid keyed by item.
fn keyed(g: VirtualGrid, h: Handles) -> VirtualGrid {
    g.key(move |i| h.items.with(|v| v.get(i).copied()))
}

#[test]
fn keyed_cells_move_without_rebuild() {
    let mut r = rig(300, 100, GridColumns::Fixed(3), keyed);
    let held = r.state(7);
    r.app.update(|| held.set(42));
    let builds = r.probe.total_builds();
    // Item 5 goes: item 7 moves from position 7 to 6, the start of its row.
    r.change(|h| h.items.update(|v| v.retain(|&id| id != 5)));
    assert_eq!(
        r.probe.total_builds(),
        builds + 1,
        "only the one that came in"
    );
    assert_eq!(r.app.update(|| held.get_untracked()), 42);
    let u = tree(&mut r.app);
    let find = |label: &str| {
        let found = u.nodes.iter().find(|(_, n)| n.label() == Some(label));
        found.and_then(|(_, n)| n.bounds()).expect("it shows")
    };
    let moved = find("Item 7");
    assert_eq!((moved.x0, moved.y0), (0.0, 200.0));
}

#[test]
fn width_change_replaces_cells_keeping_state() {
    let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, plain);
    r.change(|h| h.offset.set(4_050.0));
    assert_eq!(r.top(120), -50.0, "row 40 is half under the edge");
    let held = r.state(125);
    r.app.update(|| held.set(7));
    for width in [600, 1_000, 200, 95, 300] {
        r.resize(width);
        let top = r.top(120);
        assert!(
            (top + 50.0).abs() < 0.01,
            "{width}: at {top}, not where it was"
        );
        assert!(r.app.update(|| held.is_alive()), "{width}: kept its cell");
    }
    assert_eq!(r.app.update(|| held.get_untracked()), 7);
    assert_eq!(r.probe.builds.borrow()[&125], 1, "never built again");
    assert_eq!(r.offset(), 4_050.0, "back at the width it had");
}

#[test]
fn window_dragged_through_widths_never_drifts() {
    let square: Shape = |g, _| g.square().gap(2.0);
    let mut r = rig(400, 10_000, GridColumns::Adaptive { min_dp: 96.0 }, square);
    r.change(|h| h.handle.jump_to(20_000.0));
    let before = r.cells()[0];
    for width in (300..=1_200)
        .step_by(7)
        .chain((400..=1_200).rev().step_by(9))
    {
        r.resize(width);
        assert!(
            r.cells().iter().any(|(i, _)| *i == before.0),
            "{width}: cell {} left the view",
            before.0
        );
    }
    r.resize(400);
    assert_eq!(r.cells()[0], before);
}

#[test]
fn new_width_at_the_ends_stays_there() {
    let square: Shape = |g, _| g.square();
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), square);
    r.resize(600);
    assert_eq!(r.offset(), 0.0, "the start stays the start");
    r.resize(300);
    // At the end, narrower: the last rows still fill the view.
    r.change(|h| h.handle.jump_to(f32::MAX));
    let end = r.cells().last().copied().expect("cells");
    assert_eq!(end.0, 999);
    let first = r.cells()[0].0;
    r.resize(150);
    assert!(r.cells().iter().any(|(i, _)| *i == first), "still in view");
    r.resize(300);
    assert!((r.offset() - (334.0 * 100.0 - 800.0)).abs() < 0.01);
}

#[test]
fn drag_goes_on_through_a_new_width() {
    let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, plain);
    r.change(|h| h.offset.set(4_000.0));
    r.pointer(PointerPhase::Down, 600.0);
    r.pointer(PointerPhase::Move, 570.0);
    r.pointer(PointerPhase::Move, 550.0);
    r.next();
    let row = r.cells()[0].0;
    r.app.set_viewport(600, 800, 1.0);
    r.next();
    let before = r.top(row);
    r.pointer(PointerPhase::Move, 520.0);
    r.next();
    assert!((r.top(row) - (before - 30.0)).abs() < 0.01, "1:1");
    r.pointer(PointerPhase::Up, 520.0);
    r.rest();
}

#[test]
fn row_calls_name_a_cell() {
    let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, plain);
    r.change(|h| h.handle.jump_to_row(500));
    // Cell 500 is in row 166, which starts with cell 498.
    assert_eq!(r.offset(), 16_600.0);
    assert_eq!(r.cell(500)[1], 0.0);
    // The cell named is the one kept, not the row's first: at 7 columns they part.
    r.resize(630);
    assert_eq!(r.cell(500)[1], 0.0);
    assert_eq!(r.offset(), 7_100.0);
    // Animated, and resized on the way.
    r.change(|h| h.handle.animate_to_row(900));
    r.next();
    r.app.set_viewport(300, 800, 1.0);
    r.rest();
    assert_eq!(r.cell(900)[1], 0.0);
    // Past the end is the last cell; with no cells nothing.
    r.change(|h| h.handle.jump_to_row(usize::MAX));
    assert_eq!(r.probe.live().last(), Some(&999));
    r.change(|h| h.items.set(Vec::new()));
    r.change(|h| h.handle.jump_to_row(3));
    assert_eq!(r.offset(), 0.0);
}

#[test]
fn row_call_before_the_first_layout_lands() {
    // The window is 800 dp wide and the grid 300: the first guess has other columns.
    let handle: Rc<Cell<Option<ScrollHandle>>> = Rc::default();
    let keep = handle.clone();
    let mut app = App::new(painter(), move || {
        let h = ScrollHandle::new();
        keep.set(Some(h));
        move |cx: &mut BuildCx| -> ElementId {
            let root = cx.element();
            let pane = cx.element();
            cx.bind_layout(pane, || LayoutStyle {
                width: Dimension::Dp(300.0),
                grow: 1.0,
                ..LayoutStyle::default()
            });
            let columns = GridColumns::Adaptive { min_dp: 90.0 };
            let grid = virtual_grid(|| 1_000, columns, CELL, |i| text(format!("{i}")))
                .handle(h)
                .build(cx);
            cx.set_children(pane, &[grid]);
            cx.set_children(root, &[pane]);
            root
        }
    });
    app.set_viewport(800, 800, 1.0);
    let h = handle.get().expect("built");
    app.update(|| h.jump_to_row(300));
    app.frame(0).expect("the first frame");
    let shown = slots(&mut app);
    assert_eq!(shown[0], (300, [0.0, 0.0, 100.0, CELL]));
}

#[test]
fn new_width_keeps_cells_clear_of_bars() {
    let bars: Shape = |g, h| g.content_inset(h.inset);
    let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, bars);
    r.change(|h| h.inset.set(ContentInset::new(60.0, 40.0)));
    assert_eq!(r.cell(0)[1], 60.0, "clear of the top bar");
    r.change(|h| h.handle.jump_to_row(300));
    assert_eq!(r.cell(300)[1], 60.0);
    r.resize(500);
    assert_eq!(r.cell(300)[1], 60.0, "still just under the bar");
    r.change(|h| h.handle.jump_to(f32::MAX));
    let last = r.cell(999);
    assert!((last[1] + last[3] - 760.0).abs() < 0.01, "{last:?}");
    // A narrower grid is longer: its last cell can be reached again.
    r.resize(300);
    r.change(|h| h.handle.jump_to(f32::MAX));
    let last = r.cell(999);
    assert!((last[1] + last[3] - 760.0).abs() < 0.01, "{last:?}");
}

#[test]
fn new_width_at_the_end_counts_the_bars() {
    let bars: Shape = |g, h| g.content_inset(h.inset);
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), bars);
    r.change(|h| h.inset.set(ContentInset::new(300.0, 300.0)));
    r.change(|h| h.handle.jump_to_row(999));
    // 334 rows and the room for both bars, less the viewport.
    let end = 334.0 * CELL + 600.0 - 800.0;
    assert_eq!(r.offset(), end);
    r.resize(270);
    assert_eq!(r.offset(), end, "the rows are as tall as they were");
}

#[test]
fn grid_tells_size_and_positions() {
    let mut r = rig(300, 10_000, GridColumns::Fixed(3), plain);
    let u = tree(&mut r.app);
    let (list, node) = only(&u, Role::List);
    assert_eq!(node.size_of_set(), Some(10_000));
    assert_eq!(node.scroll_y_max(), Some(3_334.0 * 100.0 - 800.0));
    let positions: Vec<usize> = r.cells().into_iter().map(|(i, _)| i).collect();
    assert_eq!(positions, (0..24).collect::<Vec<_>>());
    // A page brings in the next rows, and keeps 48 dp of what showed.
    assert!(act(&mut r.app, list, Action::ScrollDown));
    r.next();
    assert_eq!(r.offset(), 752.0);
    assert_eq!(r.cells()[0].0, 21, "row 7 is the first that shows");
}

/// The name of the focused cell, if one shows.
fn focused_name(r: &mut Rig) -> Option<String> {
    let u = tree(&mut r.app);
    let node = u.nodes.iter().find(|(id, _)| *id == u.focus);
    node.and_then(|(_, n)| n.label().map(str::to_owned))
}

fn focused(r: &mut Rig) -> String {
    focused_name(r).expect("a focused cell")
}

/// Sends each key and checks the item it goes to.
fn walk(r: &mut Rig, steps: &[(Key, u32)]) {
    for &(key, item) in steps {
        assert!(r.app.key_event(KeyEvent::new(key, Modifiers::default())));
        r.rest();
        assert_eq!(focused(r), format!("Item {item}"), "after {key:?}");
    }
}

#[test]
fn arrows_go_by_row_and_column() {
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), plain);
    walk(
        &mut r,
        &[
            (Key::Tab, 0),
            (Key::Right, 1),
            (Key::Down, 4),
            (Key::Down, 7),
            (Key::Left, 6),
            // On from a row's end to the next row, and back.
            (Key::Left, 5),
            (Key::Right, 6),
            (Key::Up, 3),
            (Key::Tab, 4),
        ],
    );
    // Past the last row that shows: each step is one row, scrolled in.
    for row in 2..40 {
        walk(&mut r, &[(Key::Down, row * 3 + 1)]);
        // The button in the cell is 40 dp tall.
        let y = r.cell(row as usize * 3 + 1)[1];
        assert!((0.0..=760.0).contains(&y), "in view: {y}");
    }
    assert!(r.offset() > 3_000.0);
    // Right at a row whose next row is out of view.
    walk(&mut r, &[(Key::Right, 119), (Key::Right, 120)]);
    for row in (0..40).rev() {
        walk(&mut r, &[(Key::Up, row * 3)]);
    }
    assert_eq!(r.offset(), 0.0);
}

#[test]
fn down_above_a_short_row_goes_to_the_last_cell() {
    // Rows 0 to 2 are full, row 3 holds item 9 alone.
    let mut r = rig(300, 10, GridColumns::Fixed(3), plain);
    walk(
        &mut r,
        &[
            (Key::Tab, 0),
            (Key::Down, 3),
            (Key::Down, 6),
            (Key::Down, 9),
            (Key::Up, 6),
            (Key::Right, 7),
            (Key::Right, 8),
            (Key::Down, 9),
        ],
    );
}

/// A button named `name`.
fn outside(name: &'static str) -> impl View {
    crate::button(name).on_tap(|| {})
}

#[test]
fn arrows_leave_the_grid_at_its_edges() {
    let mut app = App::new(painter(), || {
        let cells = virtual_grid(
            || 8,
            GridColumns::Fixed(3),
            CELL,
            |i| cell(i as u32, Rc::default()),
        )
        .extent(400.0);
        crate::column((outside("Before"), cells, outside("After")))
    });
    app.set_viewport(300, 800, 1.0);
    app.frame(0).expect("the first frame");
    let mut ms = 0;
    let mut go = |app: &mut App, key, want: &str| {
        assert!(app.key_event(KeyEvent::new(key, Modifiers::default())));
        ms += 16;
        app.frame(ms * MS);
        let u = tree(app);
        let node = u
            .nodes
            .iter()
            .find(|(id, _)| *id == u.focus)
            .expect("a node");
        assert_eq!(node.1.label(), Some(want), "after {key:?}");
    };
    for (key, want) in [
        (Key::Tab, "Before"),
        (Key::Down, "Item 0"),
        (Key::Right, "Item 1"),
        (Key::Up, "Before"),
        (Key::Down, "Item 0"),
        (Key::Left, "Before"),
        (Key::Down, "Item 0"),
        (Key::Down, "Item 3"),
        (Key::Down, "Item 6"),
        // The last row holds items 6 and 7: Down there goes on past both.
        (Key::Down, "After"),
        (Key::Up, "Item 7"),
        (Key::Right, "After"),
    ] {
        go(&mut app, key, want);
    }
}

/// Gives the cell of `item`, which shows at offset `at`, the focus, then scrolls to 9,000 dp:
/// rows 90 to 97 show there, and rows 86 to 101 are built.
fn focus_then_scroll_away(r: &mut Rig, item: u32, at: f32) {
    r.change(|h| h.handle.jump_to(at));
    let u = tree(&mut r.app);
    let name = format!("Item {item}");
    let node = u.nodes.iter().find(|(_, n)| n.label() == Some(&*name));
    assert!(act(&mut r.app, node.expect("it shows").0, Action::Focus));
    r.rest();
    r.change(|h| h.handle.jump_to(9_000.0));
}

#[test]
fn arrow_to_a_cell_not_built_scrolls_there() {
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), plain);
    for (item, at, key, want) in [
        (258, 8_500.0, Key::Up, 255),
        (258, 8_500.0, Key::Left, 257),
        (305, 9_700.0, Key::Down, 308),
        (305, 9_700.0, Key::Right, 306),
    ] {
        focus_then_scroll_away(&mut r, item, at);
        assert!(r.probe.live().contains(&item), "{item} is built");
        assert!(!r.probe.live().contains(&want), "{want} is not");
        walk(&mut r, &[(key, want)]);
        assert_eq!(r.cell(want as usize)[3], CELL, "{want} in view");
    }
}

/// The app disposed of its offset signal, so the grid cannot scroll to the cell: the key leaves
/// the grid, and the focus is not pulled to the cell when a later scroll builds it.
#[test]
fn a_cell_that_cannot_come_in_is_given_up() {
    thread_local!(static OWNER: Cell<Option<Scope>> = const { Cell::new(None) });
    let shape: Shape = |g, _| {
        let owner = create_scope(None);
        OWNER.set(Some(owner));
        g.offset(owner.run(|| signal(0.0)))
    };
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), shape);
    focus_then_scroll_away(&mut r, 305, 9_700.0);
    let owner = OWNER.get().expect("built");
    r.app.update(|| owner.dispose());
    walk(&mut r, &[(Key::Down, 270)]);
    r.change(|h| h.handle.jump_to(9_300.0));
    assert!(r.probe.live().contains(&308), "built now");
    assert_ne!(focused_name(&mut r).as_deref(), Some("Item 308"));
}

/// A grid of `len` cells in three columns, those for which `blank` holds with nothing to focus.
fn with_blanks(len: u32, blank: impl Fn(u32) -> bool) -> Rig {
    let mut r = rig(300, 0, GridColumns::Fixed(3), plain);
    r.change(|h| {
        let items = (0..len).map(|i| if blank(i) { i + BLANK } else { i });
        h.items.set(items.collect());
    });
    r
}

/// The grid is alone in the window, so a key that leaves it goes round, as in a list.
#[test]
fn arrows_leave_past_a_blank_end() {
    // Cell 9 is alone in the last row.
    let mut r = with_blanks(10, |i| i == 9);
    walk(&mut r, &[(Key::Tab, 0), (Key::Down, 3), (Key::Down, 6)]);
    walk(&mut r, &[(Key::Down, 0), (Key::Right, 1), (Key::Right, 2)]);
    for item in 3..9 {
        walk(&mut r, &[(Key::Right, item)]);
    }
    walk(&mut r, &[(Key::Right, 0)]);
    // A blank first cell, and a blank first row.
    let mut r = with_blanks(10, |i| i == 0);
    walk(&mut r, &[(Key::Tab, 1), (Key::Left, 9), (Key::Up, 6)]);
    walk(&mut r, &[(Key::Up, 3), (Key::Up, 9)]);
    let mut r = with_blanks(10, |i| i < 3);
    walk(&mut r, &[(Key::Tab, 3), (Key::Up, 9)]);
}

#[test]
fn arrows_pass_more_blank_rows_than_are_built() {
    // Rows 1 to 60 are blank; 12 are built at first.
    let mut r = with_blanks(3_000, |i| (3..183).contains(&i));
    walk(&mut r, &[(Key::Tab, 0), (Key::Down, 183), (Key::Up, 0)]);
    walk(
        &mut r,
        &[(Key::Right, 1), (Key::Right, 2), (Key::Right, 183)],
    );
    let y = r.cell(183)[1];
    assert!((0.0..=760.0).contains(&y), "in view: {y}");
    walk(&mut r, &[(Key::Left, 2)]);
}

#[test]
fn a_search_over_blank_cells_is_bounded() {
    let mut r = with_blanks(9_000, |i| i >= 3);
    walk(&mut r, &[(Key::Tab, 0)]);
    let builds = r.probe.total_builds();
    walk(&mut r, &[(Key::Down, 0)]);
    let looked = r.probe.total_builds() - builds;
    assert!((200..1_000).contains(&looked), "{looked} cells built");
    assert_eq!(r.offset(), 0.0, "back where it was");
}

/// A bounce past the end when the window takes another width: the view never shows further past
/// the new end than the bounce was, and rests at the end.
#[test]
fn new_width_in_a_bounce_stays_at_the_end() {
    for width in [600, 1_000, 180] {
        let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, plain);
        r.change(|h| h.handle.jump_to(f32::MAX));
        r.pointer(PointerPhase::Down, 700.0);
        for y in [660.0, 500.0, 400.0] {
            r.pointer(PointerPhase::Move, y);
            r.next();
        }
        // Held still, so the release throws it no further out.
        for _ in 0..10 {
            r.pointer(PointerPhase::Move, 400.0);
            r.next();
        }
        r.pointer(PointerPhase::Up, 400.0);
        r.next();
        let gap = |r: &mut Rig| {
            let bottom = r
                .cells()
                .iter()
                .map(|(_, b)| b[1] + b[3])
                .fold(0.0, f32::max);
            800.0 - bottom
        };
        let before = gap(&mut r);
        assert!(before > 20.0, "past the end: {before}");
        r.app.set_viewport(width, 800, 1.0);
        let mut more = true;
        while more {
            more = r.next();
            let now = gap(&mut r);
            assert!(
                now <= before + 0.01,
                "{width}: {now} dp empty, {before} before"
            );
        }
        assert!(gap(&mut r).abs() < 0.01, "at rest");
        assert_eq!(
            r.cells().last().expect("cells").0,
            999,
            "{width}: at the end"
        );
    }
}

#[test]
fn arrows_follow_the_columns_after_a_resize() {
    let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, plain);
    walk(&mut r, &[(Key::Tab, 0), (Key::Down, 3), (Key::Right, 4)]);
    r.resize(460);
    assert_eq!(focused(&mut r), "Item 4", "the focus stays");
    walk(&mut r, &[(Key::Down, 9), (Key::Up, 4), (Key::Right, 5)]);
    r.resize(180);
    walk(&mut r, &[(Key::Down, 7), (Key::Up, 5), (Key::Up, 3)]);
}

#[test]
fn arrows_pass_over_cells_with_no_control() {
    // Items 3 to 5 are blank.
    let mut app = App::new(painter(), || {
        virtual_grid(
            || 9,
            GridColumns::Fixed(3),
            CELL,
            |i| {
                move |cx: &mut BuildCx| {
                    if (3..6).contains(&i) {
                        cx.element()
                    } else {
                        cell(i as u32, Rc::default()).build(cx)
                    }
                }
            },
        )
    });
    app.set_viewport(300, 800, 1.0);
    app.frame(0).expect("the first frame");
    for (n, (key, want)) in [
        (Key::Tab, "Item 0"),
        (Key::Right, "Item 1"),
        (Key::Down, "Item 7"),
        (Key::Up, "Item 1"),
        (Key::Right, "Item 2"),
        (Key::Right, "Item 6"),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(app.key_event(KeyEvent::new(key, Modifiers::default())));
        app.frame((n as i64 + 1) * 16 * MS);
        let u = tree(&mut app);
        let node = u
            .nodes
            .iter()
            .find(|(id, _)| *id == u.focus)
            .expect("a node");
        assert_eq!(node.1.label(), Some(want), "after {key:?}");
    }
}

#[test]
fn controls_in_a_cell_keep_their_arrows() {
    let value: Rc<Cell<f32>> = Rc::default();
    let v = value.clone();
    let mut app = App::new(painter(), move || {
        let level = signal(0.5_f32);
        virtual_grid(
            || 4,
            GridColumns::Fixed(2),
            CELL,
            move |_| {
                let v = v.clone();
                crate::slider("Level")
                    .value(move || level.get())
                    .on_change(move |now| {
                        v.set(now);
                        level.set(now);
                    })
            },
        )
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    for key in [Key::Tab, Key::Right] {
        assert!(app.key_event(KeyEvent::new(key, Modifiers::default())));
        app.frame(16 * MS);
    }
    assert!(value.get() > 0.5, "the slider took Right: {}", value.get());
}

#[test]
fn the_wheel_moves_the_grid() {
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), plain);
    walk(&mut r, &[(Key::Tab, 0), (Key::Down, 3)]);
    let step = ScrollInput::new(100.0, 400.0, 0.0, -40.0, r.now * MS, ScrollInputPhase::Step);
    assert!(r.app.scroll_input(step));
    r.next();
    assert_eq!(r.offset(), 40.0);
    assert_eq!(focused(&mut r), "Item 3");
}

/// A drag down at the top by `dp` dp, let go.
fn pull(r: &mut Rig, dp: f32) {
    r.pointer(PointerPhase::Down, 200.0);
    for step in 1..=10 {
        r.pointer(PointerPhase::Move, 200.0 + dp * step as f32 / 10.0);
        r.next();
    }
    r.pointer(PointerPhase::Up, 200.0 + dp);
    r.rest();
}

#[test]
fn pull_at_the_top_refreshes_once() {
    thread_local!(static ASKED: Cell<u32> = const { Cell::new(0) });
    let shape: Shape = |g, _| g.refresh(crate::refresh(|| ASKED.set(ASKED.get() + 1)));
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), shape);
    pull(&mut r, 100.0);
    assert_eq!(ASKED.get(), 0, "not far enough");
    pull(&mut r, 250.0);
    assert_eq!(ASKED.get(), 1);
    assert_eq!(r.offset(), 0.0, "the cells stayed");
    r.change(|h| h.offset.set(1_000.0));
    pull(&mut r, 250.0);
    assert_eq!(ASKED.get(), 1, "only at the top");
}

/// A grid with no refresh builds nothing for one, and one that has it scrolls at the same cost.
#[test]
fn a_grid_without_refresh_pays_nothing() {
    let with: Shape = |g, _| g.refresh(crate::refresh(|| {}));
    let mut costs = Vec::new();
    let mut counts = Vec::new();
    for shape in [plain as Shape, with] {
        let mut r = rig(300, 1_000, GridColumns::Fixed(3), shape);
        let of = AppCounts::of(&r.app);
        counts.push((of.live_elements, of.live_reactive_nodes));
        r.change(|h| h.offset.set(1_000.0));
        let probe = r.probe.clone();
        costs.push(drag_frame_ops(&mut r.app, || probe.total_builds()));
    }
    assert!(counts[0].0 < counts[1].0 && counts[0].1 < counts[1].1);
    assert_eq!(costs[0], costs[1], "{costs:?}");
}

#[test]
fn grid_tells_its_phases() {
    let heard: Rc<RefCell<Vec<ScrollPhase>>> = Rc::default();
    let told = heard.clone();
    let config = TestAppConfig {
        width_px: 300,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        virtual_grid(
            || 1_000,
            GridColumns::Fixed(3),
            CELL,
            |i| text(format!("{i}")),
        )
        .on_phase(move |p| told.borrow_mut().push(p))
    });
    app.drag((100.0, 700.0), (100.0, 300.0), 4);
    app.settle();
    let heard = heard.borrow();
    assert_eq!(heard.first(), Some(&ScrollPhase::Dragging));
    assert_eq!(heard.last(), Some(&ScrollPhase::Idle));
}

#[test]
fn scroll_bar_that_stays_narrows_the_columns() {
    let barred: Shape = |g, _| g.scroll_bar(ScrollBar::Always);
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), barred);
    let last = r.cell(2);
    assert!(last[2] < 100.0, "the bar takes room: {last:?}");
    assert!(same_box(last, [2.0 * last[2], 0.0, last[2], CELL]));
}

#[test]
fn cells_past_max_dp_are_cut_and_logged() {
    // Rows of 1,000,000 dp: the content holds 8 of them, 16 cells.
    let mut app = App::new(painter(), || {
        virtual_grid(
            || 19,
            GridColumns::Fixed(2),
            1_000_000.0,
            |i| text(format!("{i}")),
        )
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    let u = tree(&mut app);
    assert_eq!(only(&u, Role::List).1.size_of_set(), Some(16));
    let warnings = app.take_warnings();
    assert_eq!(warnings.len(), 1, "said once");
    assert_eq!((warnings[0].kind, warnings[0].count), ("GridCellsCut", 3));
}

/// The heap operations of a drag move of 3 dp and its frame that build nothing, in `app`.
fn drag_frame_ops(app: &mut App, builds: impl Fn() -> usize) -> u64 {
    let send = |app: &mut App, phase, y: f32, ms: i64| {
        app.pointer(PointerEvent::touch(phase, 0, 100.0, y, ms * MS));
        app.frame(ms * MS);
    };
    send(app, PointerPhase::Down, 600.0, 100);
    for k in 1..=4_i64 {
        send(
            app,
            PointerPhase::Move,
            600.0 - 20.0 * k as f32,
            100 + 16 * k,
        );
    }
    let before = builds();
    let ((), ops) = heap::count(|| send(app, PointerPhase::Move, 517.0, 180));
    assert_eq!(builds(), before, "the move builds nothing");
    ops
}

#[test]
fn grid_drag_frame_costs_a_lists() {
    assert!(heap::is_installed(), "the counting allocator counts");
    let mut grid = rig(300, 1_000, GridColumns::Fixed(3), plain);
    let probe: Rc<Probe> = Rc::default();
    let p = probe.clone();
    let mut list = App::new(painter(), move || {
        warm_arena();
        let offset = signal(0.0);
        virtual_list(|| 1_000, CELL, move |i| cell(i as u32, p.clone())).offset(offset)
    });
    list.set_viewport(300, 800, 1.0);
    list.frame(0).expect("the first frame");
    let of_list = drag_frame_ops(&mut list, || probe.total_builds());
    let built = grid.probe.clone();
    let of_grid = drag_frame_ops(&mut grid.app, || built.total_builds());
    assert_eq!(of_grid, of_list);
}

/// The heap operations of the drag frame in which a row of three cells comes in, below the 12
/// rows built: the move, three cells with their scopes and elements, and one layout.
const ROW_ENTRY_OPS: u64 = 168;

#[test]
fn grid_row_entry_costs_its_pinned_count() {
    let mut r = rig(300, 1_000, GridColumns::Fixed(3), plain);
    r.pointer(PointerPhase::Down, 790.0);
    let mut y = 790.0;
    for _ in 0..390 {
        y -= 2.0;
        let built = r.probe.total_builds();
        let ((), ops) = heap::count(|| {
            r.pointer(PointerPhase::Move, y);
            r.app.frame(r.now * MS);
        });
        let came = r.probe.total_builds() - built;
        if came > 0 {
            assert_eq!(came, 3, "one row came in");
            assert_eq!(ops, ROW_ENTRY_OPS);
            return;
        }
    }
    panic!("no row came in");
}

#[test]
fn grid_at_rest_wants_no_frame() {
    let mut r = rig(300, 1_000, GridColumns::Adaptive { min_dp: 90.0 }, plain);
    let at_rest = |r: &mut Rig| {
        r.now += 16;
        assert!(r.app.frame(r.now * MS).is_none(), "a frame is wanted");
        assert_eq!(r.app.next_deadline_ns(), None);
    };
    at_rest(&mut r);
    r.change(|h| h.offset.set(5_000.0));
    at_rest(&mut r);
    r.resize(700);
    at_rest(&mut r);
}

/// Child `i` of a fixed grid: a text in a box named "Child i", at least `min_dp` tall, that takes
/// `grow` of its column's free height. Each build adds 1 to `builds`.
fn child(i: usize, min_dp: f32, grow: f32, builds: Rc<Cell<usize>>) -> impl View {
    move |cx: &mut BuildCx| {
        builds.set(builds.get() + 1);
        let label = text("Tile").build(cx);
        let e = cx.element();
        cx.set_children(e, &[label]);
        cx.bind_layout(e, move || LayoutStyle {
            min_height: Dimension::Dp(min_dp),
            grow,
            ..LayoutStyle::default()
        });
        cx.bind_semantics(e, move || Semantics {
            role: framebind_core::Role::ListItem,
            label: Some(format!("Child {i}")),
            ..Semantics::default()
        });
        e
    }
}

/// A fixed grid of children at least `heights` dp tall over a text, in a column 400 dp wide, and
/// the count of the children's builds.
fn fixed(columns: u16, gap: f32, heights: &'static [f32]) -> (App, Rc<Cell<usize>>) {
    let builds: Rc<Cell<usize>> = Rc::default();
    let b = builds.clone();
    let mut app = App::new(painter(), move || {
        let children: Vec<_> = heights
            .iter()
            .enumerate()
            .map(|(i, &dp)| child(i, dp, 0.0, b.clone()))
            .collect();
        crate::column((grid(columns, children).gap(gap), text("Below")))
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    (app, builds)
}

/// Where each child is in the window, in order: `[x, y, w, h]` in dp.
fn child_boxes(app: &mut App) -> Vec<[f32; 4]> {
    tree(app)
        .nodes
        .iter()
        .filter(|(_, n)| n.label().is_some_and(|l| l.starts_with("Child ")))
        .map(|(_, n)| {
            let b = n.bounds().expect("a box");
            [b.x0, b.y0, b.width(), b.height()].map(|v| v as f32)
        })
        .collect()
}

#[test]
fn fixed_grid_lays_children_in_columns() {
    let (mut app, _) = fixed(3, 20.0, &[50.0; 6]);
    let boxes = child_boxes(&mut app);
    for (i, &b) in boxes.iter().enumerate() {
        let want = [(i % 3) as f32 * 140.0, (i / 3) as f32 * 70.0, 120.0, 50.0];
        assert!(same_box(b, want), "child {i} at {b:?}");
    }
    // Clamped as the lazy grid's.
    let (mut app, _) = fixed(40, 0.0, &[50.0; 13]);
    let last = child_boxes(&mut app)[12];
    assert!(same_box(last, [0.0, 50.0, 400.0 / 12.0, 50.0]), "{last:?}");
    let (mut app, _) = fixed(0, 0.0, &[50.0; 2]);
    assert!(same_box(child_boxes(&mut app)[1], [0.0, 50.0, 400.0, 50.0]));
}

#[test]
fn fixed_grid_rows_take_tallest_cell() {
    let (mut app, _) = fixed(2, 10.0, &[50.0, 90.0, 30.0, 60.0, 40.0]);
    let tops: Vec<f32> = child_boxes(&mut app).iter().map(|b| b[1]).collect();
    assert_eq!(tops, [0.0, 0.0, 100.0, 100.0, 170.0]);
}

#[test]
fn fixed_grid_last_row_keeps_column_width() {
    let (mut app, _) = fixed(3, 20.0, &[50.0; 4]);
    let last = child_boxes(&mut app)[3];
    assert!(same_box(last, [0.0, 70.0, 120.0, 50.0]), "{last:?}");
    // The empty columns say nothing to services.
    let u = tree(&mut app);
    let words = u.nodes.iter().filter(|(_, n)| n.value() == Some("Tile"));
    assert_eq!(words.count(), 4);
    assert!(u.nodes.iter().all(|(_, n)| n.role() != Role::List));
}

#[test]
fn fixed_grid_grown_child_fills_its_row() {
    let builds: Rc<Cell<usize>> = Rc::default();
    let mut app = App::new(painter(), move || {
        let (tall, grown) = (
            child(0, 80.0, 0.0, builds.clone()),
            child(1, 0.0, 1.0, builds),
        );
        // Its parent does not stretch its children: the grid is still as wide as it.
        crate::column((grid(2, (tall, grown)),)).align(framebind_core::Align::Start)
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    let grown = child_boxes(&mut app)[1];
    assert!(same_box(grown, [200.0, 0.0, 200.0, 80.0]), "{grown:?}");
}

#[test]
fn fixed_grid_follows_font_scale_without_rebuild() {
    let (mut app, builds) = fixed(2, 0.0, &[0.0; 4]);
    let before = child_boxes(&mut app);
    app.set_font_scale(2.0);
    app.frame(16 * MS).expect("a new size is drawn");
    assert_eq!(builds.get(), 4, "not built again");
    let after = child_boxes(&mut app);
    assert!(after[2][1] > 1.5 * before[2][1], "{before:?} {after:?}");
    assert_eq!(after[2][1], after[0][3], "the row below follows");
}

#[test]
fn fixed_grid_at_rest_wants_no_frame() {
    let (mut app, _) = fixed(3, 8.0, &[50.0; 6]);
    assert!(app.frame(16 * MS).is_none());
    assert_eq!(app.next_deadline_ns(), None);
}
