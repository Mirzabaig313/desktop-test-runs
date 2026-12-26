//! Sticky rows: which header stays at the top, how the next one pushes it, what covers it, what
//! it hides from services and the keys, and what a frame costs. Rows are told apart by their fill.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use accesskit::{Action, Role as NodeRole};
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, Dimension, FocusHandle, Key, KeyEvent, LayoutStyle, Modifiers, PointerEvent,
    PointerPhase, Role, Semantics, Signal, View, Visual, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_test::heap;

use super::anchor::fill;
use super::measured::quads;
use super::{MS, painter};
use crate::tests::accessibility::{act, only, tree};
use crate::tests::warm_arena;
use crate::{
    ContentInset, Navigator, ScrollHandle, VirtualList, column, default_theme, dialog, navigator,
    refresh, show_snackbar, snackbar_host, text, virtual_list,
};

/// The tests' row height, in dp. Every tenth row is a header.
const ROW: f32 = 50.0;
const SECTION: usize = 10;

#[derive(Clone, Copy)]
struct Handles {
    items: Signal<Vec<usize>>,
    offset: Signal<f32>,
    handle: ScrollHandle,
    /// The rows a test made taller than [`ROW`], by item.
    taller: Signal<Vec<(usize, f32)>>,
    /// The first header's row; the others follow every [`SECTION`] rows.
    first: Signal<usize>,
    on: Signal<bool>,
    /// Bound by each build of item 0's row.
    focus: FocusHandle,
}

struct Rig {
    app: App,
    h: Handles,
    taps: Rc<RefCell<Vec<usize>>>,
    /// How often each item's row was built.
    builds: Rc<RefCell<HashMap<usize, usize>>>,
    now: i64,
}

/// An item from here on has a row with nothing to tap or focus.
const NO_TAP: usize = 5_000;

/// A row of item `id`, in its own fill, that logs its taps.
fn row(id: usize, h: Handles, taps: Rc<RefCell<Vec<usize>>>) -> impl View {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(h.taller.with(|taller| {
                let grown = taller.iter().find(|(grown, _)| *grown == id);
                grown.map_or(ROW, |&(_, dp)| dp)
            })),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || Visual::default().background(fill(id)));
        cx.bind_semantics(e, move || Semantics {
            role: Role::Button,
            label: Some(format!("Row {id}")),
            ..Semantics::default()
        });
        if id < NO_TAP {
            cx.on_tap(e, move || taps.borrow_mut().push(id));
        }
        if id == 0 {
            cx.bind_focus_handle(e, &h.focus);
        }
        e
    }
}

type Shape = fn(VirtualList, Handles) -> VirtualList;

/// The list with its headers sticky.
fn sticky(list: VirtualList, h: Handles) -> VirtualList {
    list.sticky_rows(move |i| i % SECTION == h.first.get())
}

/// [`sticky`], with rows as tall as their content.
fn measured(list: VirtualList, h: Handles) -> VirtualList {
    sticky(list, h).measured()
}

/// A 400 by 800 dp screen filled by 1,000 rows, shaped by `shape` and put on the screen by `on`.
fn rig_on<V: View + 'static>(
    shape: Shape,
    on: impl FnOnce(Handles, VirtualList) -> V + 'static,
) -> Rig {
    let slot: Rc<Cell<Option<Handles>>> = Rc::default();
    let (taps, builds) = (
        Rc::<RefCell<Vec<usize>>>::default(),
        Rc::<RefCell<HashMap<usize, usize>>>::default(),
    );
    let (s, t, b) = (slot.clone(), taps.clone(), builds.clone());
    let mut app = App::new(painter(), move || {
        warm_arena();
        let h = Handles {
            items: signal((0..1_000).collect()),
            offset: signal(0.0),
            handle: ScrollHandle::new(),
            taller: signal(Vec::new()),
            first: signal(0),
            on: signal(false),
            focus: FocusHandle::new(),
        };
        s.set(Some(h));
        let list = virtual_list(
            move || h.items.with(Vec::len),
            ROW,
            move |i| {
                let id = h.items.with(|v| v[i]);
                *b.borrow_mut().entry(id).or_default() += 1;
                row(id, h, t.clone())
            },
        );
        on(h, shape(list, h).offset(h.offset).handle(h.handle))
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    Rig {
        app,
        h: slot.get().expect("built"),
        taps,
        builds,
        now: 0,
    }
}

fn rig(shape: Shape) -> Rig {
    rig_on(shape, |_, list| list)
}

impl Rig {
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

    fn rest(&mut self) {
        for _ in 0..1_000 {
            if !self.next() {
                return;
            }
        }
        panic!("the list never rested");
    }

    fn to(&mut self, offset: f32) {
        self.change(|h| h.offset.set(offset));
    }

    /// The top and height of each painted box of item `id`, in paint order.
    fn boxes(&mut self, id: usize) -> Vec<(f32, f32)> {
        let color = to_linear_premul(fill(id));
        let found = quads(&mut self.app, self.now).into_iter();
        found.filter(|q| q.0 == color).map(|q| (q.1, q.2)).collect()
    }

    /// The item whose box paints last, with its top and height.
    fn over_all(&mut self) -> (usize, f32, f32) {
        let last = *quads(&mut self.app, self.now).last().expect("rows show");
        let id = (0..1_000).find(|&id| to_linear_premul(fill(id)) == last.0);
        (id.expect("a row's box"), last.1, last.2)
    }

    fn pointer(&mut self, phase: PointerPhase, y: f32) {
        self.now += 16;
        self.app
            .pointer(PointerEvent::touch(phase, 0, 200.0, y, self.now * MS));
    }

    fn tap(&mut self, y: f32) -> Vec<usize> {
        self.pointer(PointerPhase::Down, y);
        self.pointer(PointerPhase::Up, y);
        self.next();
        std::mem::take(&mut *self.taps.borrow_mut())
    }

    fn key(&mut self, key: Key) {
        assert!(self.app.key_event(KeyEvent::new(key, Modifiers::default())));
        self.next();
    }

    /// The name of the focused row and its top.
    fn focused(&mut self) -> (String, f32) {
        let u = tree(&mut self.app);
        let node = u.nodes.iter().find(|(id, _)| *id == u.focus);
        let node = &node.expect("a node").1;
        let top = node.bounds().expect("a box").y0 as f32;
        (node.label().unwrap_or_default().to_owned(), top)
    }
}

#[test]
fn header_above_viewport_is_pinned_at_top() {
    for shape in [sticky, measured] {
        let mut r = rig(shape);
        r.to(120.0);
        assert_eq!(r.over_all(), (0, 0.0, ROW), "over the rows");
        r.to(20.0);
        assert_eq!(r.boxes(0), [(-20.0, ROW), (0.0, ROW)], "its row under it");
        r.to(20_130.0);
        assert_eq!(r.over_all(), (400, 0.0, ROW));
        assert_eq!(r.boxes(400), [(0.0, ROW)], "its row is far above");
        r.to(f32::MAX);
        assert_eq!(r.over_all(), (980, 0.0, ROW), "at the end");
    }
}

#[test]
fn next_header_pushes_the_pinned_one_up() {
    for shape in [sticky, measured] {
        let mut r = rig(shape);
        // Row 10 starts at 500.
        for (offset, top) in [(449.0, 0.0), (450.0, 0.0), (470.0, -20.0), (499.0, -49.0)] {
            r.to(offset);
            assert_eq!(r.over_all(), (0, top, ROW), "at {offset}");
            assert_eq!(r.boxes(10), [(500.0 - offset, ROW)]);
        }
        r.to(500.0);
        assert_eq!(r.boxes(10), [(0.0, ROW)], "its own row is in place");
        assert!(r.boxes(0).is_empty());
        r.to(501.0);
        assert_eq!(r.over_all(), (10, 0.0, ROW));
    }
}

#[test]
fn no_copy_at_the_top_of_list() {
    let mut r = rig(sticky);
    assert_eq!(r.boxes(0), [(0.0, ROW)]);
    let elements = AppCounts::of(&r.app).live_elements;
    // Pulled below the start.
    r.pointer(PointerPhase::Down, 300.0);
    r.pointer(PointerPhase::Move, 330.0);
    r.pointer(PointerPhase::Move, 400.0);
    r.next();
    let [(top, _)] = r.boxes(0)[..] else {
        panic!("one box")
    };
    assert!(top > 5.0, "it goes down with the list: {top}");
    r.pointer(PointerPhase::Up, 400.0);
    r.rest();
    assert_eq!(AppCounts::of(&r.app).live_elements, elements);
    // Above the first header there is none to keep.
    r.change(|h| h.first.set(5));
    r.to(120.0);
    assert!(r.boxes(0).is_empty());
    assert_eq!(r.boxes(5).len(), 1);
    r.to(260.0);
    assert_eq!(r.over_all(), (5, 0.0, ROW));
    // A list of no headers, and one of no rows.
    r.change(|h| h.first.set(SECTION));
    assert_eq!(r.boxes(0).len() + r.boxes(5).len(), 1);
    r.change(|h| h.items.set(Vec::new()));
    assert!(quads(&mut r.app, r.now).is_empty());
}

/// The names of the rows in the tree, in reading order.
fn read(r: &mut Rig) -> Vec<String> {
    let u = tree(&mut r.app);
    let nodes: HashMap<_, _> = u.nodes.iter().map(|(id, n)| (*id, n)).collect();
    let (mut stack, mut names) = (vec![u.nodes[0].0], Vec::new());
    while let Some(id) = stack.pop() {
        let node = nodes[&id];
        names.extend(
            node.label()
                .filter(|l| l.starts_with("Row "))
                .map(str::to_owned),
        );
        stack.extend(node.children().iter().rev());
    }
    names
}

/// The header is in the tree once at every offset: as its own row while part of that shows, else
/// as the copy, before the rows.
#[test]
fn a_header_is_told_once_wherever_it_is() {
    for shape in [sticky, measured] {
        for bar in [0.0, 60.0] {
            let mut r = rig_on(shape, move |_, list| {
                list.content_inset(signal(ContentInset::new(bar, 0.0)))
            });
            for offset in [
                0.0, 20.0, 49.0, 50.0, 80.0, 111.0, 120.0, 340.0, 480.0, 499.0,
            ] {
                r.to(offset);
                let names = read(&mut r);
                let told = names.iter().filter(|name| *name == "Row 0").count();
                assert_eq!(told, 1, "at {offset} under {bar}");
                assert_eq!(names[0], "Row 0", "it is read first");
            }
            r.to(20_130.0);
            assert_eq!(read(&mut r)[0], "Row 400", "its row is not built");
            let u = tree(&mut r.app);
            let items = u
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == NodeRole::ListItem);
            let copies = items.filter(|(_, n)| n.position_in_set() == Some(400));
            assert_eq!(copies.count(), 1);
            assert_eq!(only(&u, NodeRole::List).1.size_of_set(), Some(1_000));
        }
    }
}

/// The keys reach a pinned header whose own row is far above, from above the list, and the rows
/// above the view stay in reach going back.
#[test]
fn keys_reach_the_pinned_header() {
    for shape in [sticky, measured] {
        let mut r = rig_on(shape, |_, list| {
            column((crate::button("Outside").on_tap(|| {}), list)).grow(1.0)
        });
        r.to(20_130.0);
        r.key(Key::Tab);
        assert_eq!(r.focused().0, "Outside");
        r.key(Key::Tab);
        r.rest();
        assert_eq!(r.focused().0, "Row 400", "the header, before the rows");
        let offset = r.h.offset;
        let at = |r: &mut Rig| r.app.update(|| offset.get_untracked());
        assert_eq!(at(&mut r), 20_130.0, "it shows: nothing scrolls");
        r.key(Key::Enter);
        assert_eq!(std::mem::take(&mut *r.taps.borrow_mut()), [400]);
        r.key(Key::Up);
        assert_eq!(r.focused().0, "Outside", "back out of the list");
        r.key(Key::Down);
        // On into the rows, and back up over them: each is reached, the copy is not in the way.
        let mut row = 0;
        for _ in 0..4 {
            r.key(Key::Down);
            r.rest();
            row = r.focused().0[4..].parse::<usize>().expect("a row");
        }
        assert!((403..408).contains(&row), "{row}");
        for want in (390..row).rev() {
            r.key(Key::Up);
            r.rest();
            assert_eq!(r.focused().0, format!("Row {want}"));
        }
    }
}

/// Few rows take the focus: going back from the first of them in view, the one above the view comes
/// before the pinned header.
#[test]
fn going_back_reaches_the_rows_above_first() {
    let mut r = rig(sticky);
    r.change(|h| h.items.set(Vec::new()));
    r.change(|h| {
        let takes = |i: usize| i.is_multiple_of(SECTION) || i % 5 == 3;
        let items = (0..1_000).map(|i| if takes(i) { i } else { i + NO_TAP });
        h.items.set(items.collect());
    });
    // Row 405 is under the header of 400, and 408 is the first in view that takes the focus.
    r.to(20_250.0);
    r.key(Key::Tab);
    assert_eq!(r.focused().0, "Row 408");
    r.key(Key::Up);
    r.rest();
    assert_eq!(r.focused().0, "Row 403");
}

#[test]
fn a_handle_in_a_header_works_after_its_copy() {
    let mut r = rig(sticky);
    // Row 0's copy is built, bound last, and goes again.
    r.to(20.0);
    r.to(0.0);
    r.change(|h| h.focus.focus());
    assert_eq!(r.focused().0, "Row 0");
    // While the copy speaks for the header, it takes the focus.
    r.to(300.0);
    r.change(|h| h.handle.jump_to(300.0));
    r.change(|h| h.focus.focus());
    assert_eq!(r.focused().0, "Row 0");
}

#[test]
fn pinned_copy_takes_the_headers_taps() {
    let mut r = rig(sticky);
    r.to(120.0);
    assert_eq!(r.tap(25.0), [0], "the header, not the row under it");
    assert_eq!(r.tap(60.0), [3], "the rows beside it keep theirs");
    r.to(475.0);
    assert_eq!(r.tap(10.0), [0], "pushed half out");
    assert_eq!(r.tap(30.0), [10]);
    // A drag that starts on it scrolls the list.
    r.pointer(PointerPhase::Down, 20.0);
    r.pointer(PointerPhase::Move, 60.0);
    r.pointer(PointerPhase::Move, 100.0);
    r.next();
    let offset = r.h.offset;
    assert!(r.app.update(|| offset.get_untracked()) < 440.0);
}

/// The fills painted after the pinned copy of row 0.
fn after_copy(r: &mut Rig) -> Vec<[f32; 4]> {
    let color = to_linear_premul(fill(0));
    let all: Vec<_> = quads(&mut r.app, r.now).into_iter().map(|q| q.0).collect();
    let at = all.iter().rposition(|&c| c == color).expect("the copy");
    all[at + 1..].to_vec()
}

#[test]
fn dialog_snackbar_and_pushed_page_cover_pinned_header() {
    let mut r = rig_on(sticky, |h, list| {
        let open = dialog(h.on, "Delete?", text("Gone for good.")).button("OK", || {});
        snackbar_host(column((list, open)).grow(1.0))
    });
    r.to(120.0);
    assert!(after_copy(&mut r).is_empty(), "nothing over it");
    r.app.update(|| {
        show_snackbar("Saved");
    });
    r.next();
    assert!(!after_copy(&mut r).is_empty(), "the snackbar is over it");
    r.change(|h| h.on.set(true));
    r.rest();
    let scrim = to_linear_premul(default_theme(false).colors.scrim);
    assert!(after_copy(&mut r).contains(&scrim), "and the scrim");

    let nav: Rc<Cell<Option<Navigator>>> = Rc::default();
    let keep = nav.clone();
    let mut r = rig_on(sticky, move |_, list| {
        let list = RefCell::new(Some(list));
        let (nav, view) = navigator(move |_| list.take().expect("built once"));
        keep.set(Some(nav));
        view
    });
    r.to(120.0);
    let nav = nav.get().expect("built");
    r.app.update(|| {
        nav.push(|| {
            |cx: &mut BuildCx| {
                let e = cx.element();
                cx.bind_visual(e, || Visual::default().background(fill(5_000)));
                e
            }
        });
    });
    let mut over = 0;
    while r.next() && !r.boxes(0).is_empty() {
        // The page's own background, as soon as part of it is in view.
        over += usize::from(!after_copy(&mut r).is_empty());
    }
    assert!(over > 0, "the page slides in over it");
    r.rest();
    assert!(r.boxes(0).is_empty(), "a covered page draws nothing");
}

#[test]
fn sticky_works_with_measured_rows() {
    let mut r = rig(measured);
    // The header is 30 dp tall, its section's rows 80: row 10 starts at 30 + 9 * 80.
    r.change(|h| {
        let rows = (1..SECTION).map(|id| (id, 80.0));
        h.taller.set(rows.chain([(0, 30.0)]).collect());
    });
    r.to(200.0);
    assert_eq!(r.over_all(), (0, 0.0, 30.0));
    r.to(740.0);
    assert_eq!(r.over_all(), (0, -20.0, 30.0), "pushed by its own height");
    // The pinned header grows where it is, and is pushed sooner.
    r.change(|h| {
        h.taller
            .update(|taller| taller.last_mut().expect("the header").1 = 60.0)
    });
    r.rest();
    let (id, top, height) = r.over_all();
    assert_eq!((id, height), (0, 60.0));
    let next = r.boxes(10)[0].0;
    assert!((top - (next - 60.0)).abs() < 0.01, "{top} over {next}");
    // Far down, over a header never laid out in its row.
    r.change(|h| h.handle.jump_to_row(505));
    r.rest();
    assert_eq!(r.boxes(505)[0].0, ROW, "the row called for is under it");
    assert_eq!(r.over_all(), (500, 0.0, ROW));
}

#[test]
fn header_list_follows_changed_items() {
    let keyed: Shape = |list, h| sticky(list, h).key(move |i| h.items.with(|v| v.get(i).copied()));
    let mut r = rig(keyed);
    r.to(620.0);
    assert_eq!(r.over_all().0, 10);
    // The headers are other rows now.
    r.change(|h| h.first.set(2));
    assert_eq!(r.over_all(), (12, 0.0, ROW));
    r.change(|h| h.first.set(0));
    assert_eq!(r.over_all(), (10, 0.0, ROW));
    // Another item in the header's row: the copy is that item's.
    r.change(|h| h.items.update(|v| v[10] = 777));
    assert_eq!(r.over_all(), (777, 0.0, ROW));
    r.change(|h| {
        h.items.update(|v| v.splice(0..0, 900..910).for_each(drop));
        h.offset.set(1_120.0);
    });
    assert_eq!(r.over_all(), (777, 0.0, ROW));
    r.change(|h| h.items.update(|v| v.truncate(21)));
    assert_eq!(r.over_all().0, 900, "the list is 21 rows long");
}

/// Items put in above a keyed measured list move the view with its rows, and the pinned copy with
/// its item: neither it nor the header's row is built again.
#[test]
fn copy_goes_with_its_item() {
    let keyed: Shape =
        |list, h| measured(list, h).key(move |i| h.items.with(|v| v.get(i).copied()));
    let mut r = rig(keyed);
    r.to(620.0);
    assert_eq!(r.over_all(), (10, 0.0, ROW));
    let before = r.builds.borrow()[&10];
    r.change(|h| {
        h.items
            .update(|v| v.splice(0..0, 2_000..2_010).for_each(drop))
    });
    assert_eq!(r.over_all(), (10, 0.0, ROW));
    assert_eq!(r.builds.borrow()[&10], before);
}

#[test]
fn pinned_header_sits_under_the_bar() {
    for shape in [sticky, measured] {
        let mut r = rig_on(shape, |_, list| {
            list.content_inset(signal(ContentInset::new(60.0, 40.0)))
        });
        assert_eq!(r.boxes(0), [(60.0, ROW)]);
        r.to(120.0);
        assert_eq!(r.over_all(), (0, 60.0, ROW));
        assert_eq!(r.boxes(2), [(40.0, ROW)], "the rows go on under the bar");
        r.to(480.0);
        assert_eq!(r.over_all(), (0, 30.0, ROW));
        r.to(500.0);
        assert_eq!(r.boxes(10), [(60.0, ROW)]);
    }
}

#[test]
fn refresh_indicator_passes_over_pinned_header() {
    let mut r = rig_on(sticky, |h, list| {
        list.refresh(refresh(|| {}).refreshing(move || h.on.get()))
    });
    r.to(120.0);
    assert!(after_copy(&mut r).is_empty());
    r.change(|h| h.on.set(true));
    for _ in 0..60 {
        r.next();
    }
    assert!(
        !after_copy(&mut r).is_empty(),
        "the circle is over the header"
    );
}

#[test]
fn focused_rows_stay_clear_of_the_header() {
    for shape in [sticky, measured] {
        let mut r = rig(shape);
        r.to(2_620.0);
        // Row 52 is half under the header of row 50.
        r.key(Key::Tab);
        r.rest();
        let (name, top) = r.focused();
        assert!(
            !name.is_empty() && name != "Row 50",
            "{name}: never the copy"
        );
        assert!(top >= ROW, "{name} at {top}");
        for _ in 0..30 {
            r.key(Key::Up);
            r.rest();
            let (name, top) = r.focused();
            let row: usize = name[4..].parse().expect("a row");
            // A header's own row at the top has nothing over it.
            assert!(top >= ROW || row.is_multiple_of(SECTION), "{name} at {top}");
        }
        let offset = r.h.offset;
        assert!(
            r.app.update(|| offset.get_untracked()) < 2_000.0,
            "it went up"
        );
    }
}

#[test]
fn a_page_keeps_clear_of_the_header() {
    let mut r = rig(sticky);
    r.to(100.0);
    let u = tree(&mut r.app);
    let list = only(&u, NodeRole::List).0;
    assert!(act(&mut r.app, list, Action::ScrollDown));
    r.next();
    let offset = r.h.offset;
    // The 750 dp under the header, less the 48 a page keeps.
    assert_eq!(r.app.update(|| offset.get_untracked()), 802.0);
}

#[test]
fn reduced_motion_pins_the_header_at_once() {
    let mut r = rig(sticky);
    r.app.set_reduce_motion(true);
    let more = r.change(|h| h.handle.animate_to_row(203));
    assert!(!more, "a jump, and at rest");
    assert_eq!(r.over_all(), (200, 0.0, ROW));
}

/// Where row `id` starts below the pinned header of `header`, which must be at `at`: 0 right
/// below it.
fn below(r: &mut Rig, header: usize, id: usize, at: f32) -> f32 {
    let (_, top, height) = match r.over_all() {
        over if over.0 == header => over,
        // Not a copy: the header's own row, in place.
        _ => (header, r.boxes(header)[0].0, r.boxes(header)[0].1),
    };
    assert_eq!(top, at, "the header of {id}");
    r.boxes(id)[0].0 - (top + height)
}

#[test]
fn row_calls_land_below_the_header() {
    for shape in [sticky, measured] {
        for animated in [false, true] {
            let mut r = rig(shape);
            let call = |r: &mut Rig, row| {
                r.change(|h| {
                    if animated {
                        h.handle.animate_to_row(row);
                    } else {
                        h.handle.jump_to_row(row);
                    }
                });
                r.rest();
            };
            for (row, header) in [(3, 0), (207, 200), (209, 200), (201, 200), (45, 40)] {
                call(&mut r, row);
                assert_eq!(below(&mut r, header, row, 0.0), 0.0, "row {row}");
            }
            call(&mut r, 300);
            assert_eq!(r.boxes(300), [(0.0, ROW)], "a header is at the top");
            call(&mut r, 0);
            assert_eq!(r.boxes(0), [(0.0, ROW)]);
            call(&mut r, 999);
            assert_eq!(r.boxes(999), [(750.0, ROW)], "as near as the end allows");
            // Above the first header nothing is pinned.
            r.change(|h| h.first.set(5));
            call(&mut r, 3);
            assert_eq!(r.boxes(3), [(0.0, ROW)]);
        }
    }
}

#[test]
fn row_calls_land_below_header_and_bars() {
    for shape in [sticky, measured] {
        let mut r = rig_on(shape, |_, list| {
            list.content_inset(signal(ContentInset::new(60.0, 40.0)))
        });
        for (row, header) in [(207, 200), (201, 200), (4, 0)] {
            r.change(|h| h.handle.jump_to_row(row));
            r.rest();
            assert_eq!(below(&mut r, header, row, 60.0), 0.0, "row {row}");
        }
        r.change(|h| h.handle.jump_to_row(300));
        assert_eq!(r.boxes(300), [(60.0, ROW)]);
    }
}

/// Headers and rows of other heights than the estimate, none of them laid out before the call.
#[test]
fn row_call_waits_for_the_headers_height() {
    for animated in [false, true] {
        let mut r = rig(measured);
        r.change(|h| {
            let tall = (400..620).map(|id| match id % SECTION {
                0 => (id, 120.0),
                n => (id, 30.0 + 10.0 * n as f32),
            });
            h.taller.set(tall.collect());
        });
        for row in [507, 501, 418, 599] {
            r.change(|h| {
                if animated {
                    h.handle.animate_to_row(row);
                } else {
                    h.handle.jump_to_row(row);
                }
            });
            if !animated {
                assert!(!r.next(), "row {row} rests after the frame of the call");
            }
            r.rest();
            let gap = below(&mut r, row / SECTION * SECTION, row, 0.0);
            assert!(gap.abs() < 0.01, "row {row}: {gap}");
        }
    }
}

#[test]
fn called_row_stays_below_the_header() {
    let mut r = rig(measured);
    r.change(|h| h.handle.jump_to_row(507));
    r.rest();
    let mut grown = Vec::new();
    // A row under the header (at first, and again once the call is long done), one above the view,
    // the header itself (twice), one below.
    for (id, dp) in [
        (506, 90.0),
        (504, 20.0),
        (500, 80.0),
        (500, 35.0),
        (508, 200.0),
        (506, 45.0),
    ] {
        grown.retain(|&(other, _)| other != id);
        grown.push((id, dp));
        let now = grown.clone();
        r.change(|h| h.taller.set(now));
        r.rest();
        let gap = below(&mut r, 500, 507, 0.0);
        assert!(gap.abs() < 0.01, "row {id} at {dp}: {gap}");
    }
}

/// The heap operations of a drag move of `step` dp and its frame.
fn move_ops(r: &mut Rig, step: f32) -> u64 {
    r.pointer(PointerPhase::Down, 600.0);
    let mut y = 600.0;
    for _ in 0..4 {
        y -= 10.0;
        r.pointer(PointerPhase::Move, y);
        r.next();
    }
    let ((), ops) = heap::count(|| {
        r.pointer(PointerPhase::Move, y - step);
        r.app.frame(r.now * MS);
    });
    ops
}

#[test]
fn scroll_within_a_section_costs_a_plain_frame() {
    assert!(heap::is_installed(), "the counting allocator counts");
    let mut plain = rig(|list, _| list);
    let mut pinned = rig(sticky);
    for r in [&mut plain, &mut pinned] {
        r.to(1_105.0);
    }
    let of_plain = move_ops(&mut plain, 3.0);
    assert_eq!(move_ops(&mut pinned, 3.0), of_plain);
    assert_eq!(pinned.over_all().0, 20);
    // The frame in which a row comes in lays the list out again, with the two boxes more.
    for r in [&mut plain, &mut pinned] {
        r.pointer(PointerPhase::Up, 557.0);
        r.rest();
        r.to(1_120.0);
    }
    let of_plain = move_ops(&mut plain, 3.0);
    assert_eq!(move_ops(&mut pinned, 3.0), of_plain + LAYOUT_OPS);
}

/// What the strip and the box around it add to a frame that lays the list out.
const LAYOUT_OPS: u64 = 16;

/// What a new section adds to a frame's heap operations: the copy of one header goes, and that
/// of the next is built and laid out.
const CROSSING_OPS: u64 = 115;

#[test]
fn crossing_a_section_costs_its_pinned_count() {
    // Row 30 starts at 1,500, and the drag's moves before the counted one take it to 1,499.
    let mut plain = rig(|list, _| list);
    let mut pinned = rig(sticky);
    for r in [&mut plain, &mut pinned] {
        r.to(1_469.0);
    }
    let of_plain = move_ops(&mut plain, 5.0);
    let crossed = move_ops(&mut pinned, 5.0);
    assert_eq!(pinned.over_all().0, 30, "the next section");
    assert_eq!(crossed - of_plain, CROSSING_OPS);
}

#[test]
fn sticky_list_at_rest_wants_no_frame() {
    for shape in [sticky, measured] {
        let mut r = rig(shape);
        for offset in [0.0, 120.0, 475.0, 20_130.0] {
            r.to(offset);
            r.now += 16;
            assert!(r.app.frame(r.now * MS).is_none(), "at {offset}");
            assert_eq!(r.app.next_deadline_ns(), None);
        }
    }
}
