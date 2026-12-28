use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, Key, KeyEvent, LayoutStyle, Modifiers, Role, Semantics, Signal,
    View, signal,
};
use framebind_test::{Finder, TestApp};

use crate::{ContentInset, ScrollHandle, column, scroll_view, segment, segmented, virtual_list};

/// 2,400 px at 2.75 px per dp.
const VIEWPORT_DP: f32 = 2400.0 / 2.75;
const TOP_DP: f32 = 100.0;
const BOTTOM_DP: f32 = 120.0;
/// The core's reveal margin.
const MARGIN_DP: f32 = 16.0;
const ROW_DP: f32 = 50.0;
const ROWS: usize = 60;

/// Moves the focus back.
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ctrl: false,
    alt: false,
    meta: false,
};

struct Keys {
    app: TestApp,
    handle: ScrollHandle,
}

type Made = Rc<Cell<Option<(Signal<ContentInset>, ScrollHandle)>>>;

/// [`ROWS`] rows, of which those that `focusable` picks take the focus.
fn keys(inset: ContentInset, focusable: fn(usize) -> bool) -> Keys {
    let made: Made = Rc::default();
    let out = Rc::clone(&made);
    let app = TestApp::new(move || {
        let (s, handle) = (signal(inset), ScrollHandle::new());
        out.set(Some((s, handle)));
        move |cx: &mut BuildCx| -> ElementId {
            let list = virtual_list(|| ROWS, ROW_DP, move |i| row(i, focusable(i))).handle(handle);
            column((list.content_inset(s),)).grow(1.0).build(cx)
        }
    });
    let (_, handle) = made.take().expect("built");
    Keys { app, handle }
}

fn row(i: usize, focusable: bool) -> impl View + 'static {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        });
        cx.bind_semantics(e, move || Semantics {
            role: Role::Button,
            label: Some(format!("Row {i}")),
            ..Semantics::default()
        });
        if focusable {
            cx.on_tap(e, || {});
        }
        e
    }
}

impl Keys {
    /// The top and bottom of row `i` on the screen, in dp.
    fn row(&mut self, i: usize) -> Option<(f32, f32)> {
        let found = self.app.nodes(&Finder::label(&format!("Row {i}")));
        found
            .first()
            .map(|n| (n.bounds_dp.y0 as f32, n.bounds_dp.y1 as f32))
    }

    fn focused(&mut self) -> Option<String> {
        self.focused_of((0..ROWS).map(|i| format!("Row {i}")))
    }

    /// The one of `names` that labels the focused element.
    fn focused_of(&mut self, mut names: impl Iterator<Item = String>) -> Option<String> {
        let focus = self.app.tree().focus;
        names.find(|name| {
            let found = self.app.nodes(&Finder::label(name));
            found.first().is_some_and(|n| n.id == focus)
        })
    }

    fn press(&mut self, key: Key) {
        self.press_with(key, Modifiers::default());
    }

    fn press_with(&mut self, key: Key, modifiers: Modifiers) {
        self.app.app_mut().key_event(KeyEvent::new(key, modifiers));
        self.app.settle();
    }

    fn jump(&mut self, dp: f32) {
        let handle = self.handle;
        self.app.update(|| handle.jump_to(dp));
        self.app.settle();
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

fn bars() -> ContentInset {
    ContentInset::new(TOP_DP, BOTTOM_DP)
}

/// Row 26 is not built until Down pages the list.
#[test]
fn page_down_lands_next_row_above_the_bar() {
    let mut k = keys(bars(), |i| i == 0 || i == 26);
    k.press(Key::Tab);
    assert_eq!(k.focused().as_deref(), Some("Row 0"));
    assert!(k.row(26).is_none(), "row 26 waits past the page");
    k.press(Key::Down);
    assert_eq!(
        k.focused().as_deref(),
        Some("Row 26"),
        "the page brought it in"
    );
    let (_, bottom) = k.row(26).expect("built");
    let bar = VIEWPORT_DP - BOTTOM_DP;
    assert!(
        close(bottom, bar - MARGIN_DP),
        "row 26 ends at {bottom}, the bar starts at {bar}"
    );
}

#[test]
fn page_up_lands_the_row_under_top_bar() {
    let mut k = keys(bars(), |i| i == 33 || i == ROWS - 1);
    k.jump(1.0e6);
    k.press(Key::Tab);
    assert_eq!(k.focused().as_deref(), Some("Row 59"));
    assert!(k.row(33).is_none(), "row 33 waits past the page");
    k.press(Key::Up);
    assert_eq!(
        k.focused().as_deref(),
        Some("Row 33"),
        "the page brought it in"
    );
    let (top, _) = k.row(33).expect("built");
    assert!(close(top, TOP_DP + MARGIN_DP), "row 33 starts at {top}");
}

#[test]
fn tab_brings_a_row_above_the_bar() {
    let mut k = keys(bars(), |_| true);
    let bar = VIEWPORT_DP - BOTTOM_DP;
    for i in 0..14 {
        k.press(Key::Tab);
        assert_eq!(k.focused(), Some(format!("Row {i}")));
        let (_, bottom) = k.row(i).expect("built");
        assert!(
            bottom <= bar - MARGIN_DP + 0.5,
            "row {i} ends at {bottom}, under the bar"
        );
    }
}

#[test]
fn tab_starts_on_a_row_between_the_bars() {
    let mut k = keys(bars(), |_| true);
    // Rows 6 and 7 lie under the top bar, row 8 starts closer to it than the reveal's margin, and
    // row 9 starts at 150.
    k.jump(400.0);
    k.press(Key::Tab);
    assert_eq!(k.focused().as_deref(), Some("Row 9"));
    let (top, _) = k.row(9).expect("built");
    assert!(
        close(top, TOP_DP + ROW_DP),
        "nothing scrolled: row 9 at {top}"
    );
}

#[test]
fn shift_tab_starts_above_the_bar() {
    let mut k = keys(bars(), |_| true);
    k.press_with(Key::Tab, SHIFT);
    // The bar covers 752.7 to 872.7 dp. Row 12 ends closer to it than the reveal's margin.
    assert_eq!(k.focused().as_deref(), Some("Row 11"));
    let (top, _) = k.row(0).expect("row 0 built");
    assert!(close(top, TOP_DP), "nothing scrolled: row 0 at {top}");
}

fn gap(dp: f32) -> impl View + 'static {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}

/// [`Keys`] over the scroll view that `make` builds.
fn page<V: View + 'static>(
    make: impl Fn(Signal<ContentInset>, ScrollHandle) -> V + 'static,
) -> Keys {
    let made: Made = Rc::default();
    let out = Rc::clone(&made);
    let app = TestApp::new(move || {
        let (s, handle) = (signal(bars()), ScrollHandle::new());
        out.set(Some((s, handle)));
        column((make(s, handle),)).grow(1.0)
    });
    let (_, handle) = made.take().expect("built");
    Keys { app, handle }
}

/// The room above the first segmented row and between the two, in dp.
const LEAD_DP: f32 = 530.0;
const BETWEEN_DP: f32 = 100.0;

/// Two segmented rows, "A" with the middle segment chosen and "B" with the first or the last.
fn segmented_rows(b_chosen: usize) -> Keys {
    let choice = |name: &'static str, chosen: usize| {
        segmented((0..3).map(|i| segment(format!("{name} {i}"))))
            .selected(move || chosen)
            .on_change(|_| {})
    };
    page(move |inset, handle| {
        let rows = (
            gap(LEAD_DP),
            choice("A", 1),
            gap(BETWEEN_DP),
            choice("B", b_chosen),
            gap(1000.0),
        );
        scroll_view(rows).handle(handle).content_inset(inset)
    })
}

impl Keys {
    fn focused_segment(&mut self) -> Option<String> {
        let names = ["A", "B"].into_iter();
        self.focused_of(names.flat_map(|row| (0..3).map(move |i| format!("{row} {i}"))))
    }

    /// The top and bottom of the segment `name`, in dp.
    fn segment(&mut self, name: &str) -> (f32, f32) {
        let found = self.app.nodes(&Finder::label(name));
        let n = found.first().expect("built");
        (n.bounds_dp.y0 as f32, n.bounds_dp.y1 as f32)
    }
}

#[test]
fn tab_enters_a_clear_group_at_its_choice() {
    let mut k = segmented_rows(2);
    // Row A starts at 50 dp, under the top bar.
    k.jump(TOP_DP + LEAD_DP - 50.0);
    let (a, b) = (k.segment("A 1"), k.segment("B 2"));
    assert!(a.1 <= TOP_DP, "row A is under the bar: {a:?}");
    assert!(b.0 >= TOP_DP + MARGIN_DP, "row B is clear of it: {b:?}");
    k.press(Key::Tab);
    assert_eq!(k.focused_segment().as_deref(), Some("B 2"));
    assert_eq!(k.segment("B 2"), b, "nothing scrolled");
}

#[test]
fn shift_tab_enters_a_group_at_its_choice() {
    let mut k = segmented_rows(0);
    let bar = VIEWPORT_DP - BOTTOM_DP;
    let (a, b) = (k.segment("A 1"), k.segment("B 0"));
    assert!(b.0 >= bar, "row B is under the bar: {b:?}");
    assert!(a.1 <= bar - MARGIN_DP, "row A is clear of it: {a:?}");
    k.press_with(Key::Tab, SHIFT);
    assert_eq!(k.focused_segment().as_deref(), Some("A 1"));
    assert_eq!(k.segment("A 1"), a, "nothing scrolled");
}

fn ten_rows() -> impl View + 'static {
    |cx: &mut BuildCx| -> ElementId {
        let rows: Vec<ElementId> = (0..10)
            .map(|i| {
                let slot = cx.element();
                cx.bind_layout(slot, || LayoutStyle {
                    height: Dimension::Dp(ROW_DP),
                    shrink: 0.0,
                    ..LayoutStyle::default()
                });
                let inner = row(i, true).build(cx);
                cx.set_children(slot, &[inner]);
                slot
            })
            .collect();
        let e = cx.element();
        cx.set_children(e, &rows);
        e
    }
}

#[test]
fn tab_passes_nested_rows_under_the_bar() {
    let mut k = page(|inset, handle| {
        let inner = scroll_view((ten_rows(),)).extent(300.0);
        let content = (gap(LEAD_DP), inner, gap(1000.0));
        scroll_view(content).handle(handle).content_inset(inset)
    });
    // Row 0 lies under the bar, row 1 starts closer to it than the reveal's margin, and row 2
    // starts at 150.
    k.jump(TOP_DP + LEAD_DP - 50.0);
    let (top, _) = k.row(0).expect("built");
    assert!(close(top, 50.0), "row 0 at {top}");
    k.press(Key::Tab);
    assert_eq!(k.focused().as_deref(), Some("Row 2"));
    let (top, _) = k.row(2).expect("built");
    assert!(close(top, 150.0), "nothing scrolled: row 2 at {top}");
}
