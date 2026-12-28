use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, ElementId, LayoutStyle, Role, ScrollStep, Semantics, Signal, View, signal,
};
use framebind_test::{Finder, TestApp, heap};

use super::super::bar::Thumb;
use super::Scroll;
use super::phase::flick;
use crate::{
    ContentInset, ScrollBar, ScrollHandle, bars_inset, column, default_theme, virtual_list,
};

/// 2,400 px at 2.75 px per dp.
const VIEWPORT_DP: f32 = 2400.0 / 2.75;
const ROW_DP: f32 = 50.0;
const ROWS: usize = 40;

struct Under {
    app: TestApp,
    inset: Signal<ContentInset>,
    handle: ScrollHandle,
}

type Made = Rc<Cell<Option<(Signal<ContentInset>, ScrollHandle)>>>;

/// Rows named "Row i". With `inherited` the inset comes from a `bars_inset` around the list.
fn under(inset: ContentInset, inherited: bool) -> Under {
    let made: Made = Rc::default();
    let out = Rc::clone(&made);
    let app = TestApp::new(move || {
        let (s, handle) = (signal(inset), ScrollHandle::new());
        out.set(Some((s, handle)));
        move |cx: &mut BuildCx| -> ElementId {
            let list = virtual_list(|| ROWS, ROW_DP, named_row).handle(handle);
            if inherited {
                bars_inset(s, move || column((list.under_bars(),)).grow(1.0)).build(cx)
            } else {
                column((list.content_inset(s),)).grow(1.0).build(cx)
            }
        }
    });
    let (inset, handle) = made.take().expect("built");
    Under { app, inset, handle }
}

fn named_row(i: usize) -> impl View + 'static {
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
        e
    }
}

impl Under {
    /// The top and bottom of row `i` on the screen, in dp.
    fn row(&mut self, i: usize) -> Option<(f32, f32)> {
        let found = self.app.nodes(&Finder::label(&format!("Row {i}")));
        found
            .first()
            .map(|n| (n.bounds_dp.y0 as f32, n.bounds_dp.y1 as f32))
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

#[test]
fn the_first_row_rests_under_a_top_bar() {
    let mut u = under(ContentInset::new(100.0, 80.0), false);
    let (top, _) = u.row(0).expect("row 0 built");
    assert!(close(top, 100.0), "row 0 at {top}");
}

#[test]
fn the_last_row_rests_above_the_bar() {
    let mut u = under(ContentInset::new(100.0, 80.0), false);
    u.jump(1.0e6);
    let (_, bottom) = u.row(ROWS - 1).expect("the last row built");
    assert!(
        close(bottom, VIEWPORT_DP - 80.0),
        "the last row ends at {bottom}"
    );
}

#[test]
fn rows_scroll_under_the_bars() {
    let mut u = under(ContentInset::new(300.0, 80.0), false);
    u.jump(600.0);
    // Row 5 ends at 0, and row 6 shows under the top bar.
    let (top, _) = u.row(6).expect("a row under the top bar is built");
    assert!(close(top, 0.0), "row 6 at {top}");
    let last = ((600.0 - 300.0 + VIEWPORT_DP) / ROW_DP) as usize;
    assert!(
        u.row(last).is_some(),
        "the row under the bottom bar is built"
    );
}

#[test]
fn a_bars_inset_reaches_the_list() {
    let mut u = under(ContentInset::new(100.0, 80.0), true);
    let (top, _) = u.row(0).expect("row 0 built");
    assert!(close(top, 100.0), "row 0 at {top}");
}

#[test]
fn the_inset_follows_its_signal() {
    let mut u = under(ContentInset::new(100.0, 80.0), false);
    let inset = u.inset;
    // The keyboard came up and the bars went.
    u.app.update(|| inset.set(ContentInset::ZERO));
    u.app.settle();
    let (top, _) = u.row(0).expect("row 0 built");
    assert!(close(top, 0.0), "row 0 at {top}");
    u.jump(1.0e6);
    let (_, bottom) = u.row(ROWS - 1).expect("the last row built");
    assert!(close(bottom, VIEWPORT_DP), "the last row ends at {bottom}");
}

#[test]
fn bad_insets_are_zero() {
    let bad = ContentInset::new(f32::NAN, -4.0);
    assert_eq!((bad.start(), bad.end()), (0.0, 0.0));
    assert_eq!(ContentInset::new(f32::INFINITY, 3.0).start(), 0.0);
}

#[test]
fn the_scroll_bar_ends_at_the_bars() {
    let style = default_theme(false).controls.scroll_bar;
    let (viewport, content) = (800.0, 4_000.0);
    let at = |offset| Thumb::place(offset, (viewport, content), (100.0, 80.0), &style);
    let first = at(0.0).expect("a thumb");
    assert!(
        close(first.start, 100.0 + style.inset),
        "starts at {}",
        first.start
    );
    // 620 of 4,000 dp show clear of the bars.
    let track = viewport - 180.0 - 2.0 * style.inset;
    let share = track * 620.0 / content;
    assert!(
        close(first.length, share.max(style.min_thumb)),
        "the thumb is {} long",
        first.length
    );
    let last = at(content - viewport).expect("a thumb");
    let end = last.start + last.length;
    assert!(close(end, viewport - 80.0 - style.inset), "ends at {end}");
}

#[test]
fn insets_that_fill_the_viewport_are_ignored() {
    let style = default_theme(false).controls.scroll_bar;
    let thumb = Thumb::place(0.0, (100.0, 4_000.0), (60.0, 60.0), &style).expect("a thumb");
    assert!(
        close(thumb.start, style.inset),
        "the whole viewport: {}",
        thumb.start
    );
}

#[test]
fn a_reveal_rests_above_the_bar() {
    let mut s = Scroll::new(0.0);
    s.set_sizes(800.0, 5_000.0);
    s.set_insets(0.0, 80.0);
    assert!(s.reveal(700.0, 760.0), "under the bar: it moves");
    assert!(
        close(s.offset, 40.0),
        "the field's bottom at 720: {}",
        s.offset
    );
    assert!(!s.reveal(600.0, 700.0), "between the bars: it stays");
}

#[test]
fn a_reveal_rests_under_a_top_bar() {
    let mut s = Scroll::new(1_000.0);
    s.set_sizes(800.0, 5_000.0);
    s.set_insets(100.0, 0.0);
    assert!(s.reveal(40.0, 90.0), "under the top bar: it moves");
    assert!(
        close(s.offset, 940.0),
        "the field's top at 100: {}",
        s.offset
    );
}

#[test]
fn a_page_is_the_box_between_the_bars() {
    let mut s = Scroll::new(0.0);
    s.set_sizes(800.0, 5_000.0);
    s.set_insets(100.0, 100.0);
    assert!(s.page(ScrollStep::Forward));
    // 600 dp between the bars, less the 48 dp that a page keeps.
    assert!(close(s.offset, 552.0), "paged to {}", s.offset);
}

/// The heap operations of a fling frame of a list of fixed rows.
const LIST_FLING_FRAME_OPS: u64 = 2;

/// With a bar that stays when `bar`, on rows a viewport tall.
fn fling_frame_ops(bar: bool, inset: Option<ContentInset>) -> u64 {
    let mut app = TestApp::new(move || {
        let inset = inset.map(signal);
        move |cx: &mut BuildCx| -> ElementId {
            let shown = if bar {
                ScrollBar::Always
            } else {
                ScrollBar::Never
            };
            let mut list = virtual_list(|| 2_000, VIEWPORT_DP, named_row).scroll_bar(shown);
            if let Some(inset) = inset {
                list = list.content_inset(inset);
            }
            column((list,)).grow(1.0).build(cx)
        }
    });
    flick(&mut app, 600.0, 20.0);
    app.frames(4);
    let (drawn, ops) = heap::count(|| app.frame());
    assert!(drawn, "mid-fling");
    ops
}

/// The list has a bar that stays, so both readers of the inset run in each frame. No row comes in
/// during the frame that is measured.
#[test]
fn a_fling_under_the_bars_costs_no_more() {
    let plain = fling_frame_ops(false, None);
    assert_eq!(plain, LIST_FLING_FRAME_OPS, "a fling frame with no bars");
    let under = fling_frame_ops(true, Some(ContentInset::new(100.0, 80.0)));
    assert_eq!(
        under, plain,
        "a fling frame under the bars, with a scroll bar"
    );
}
