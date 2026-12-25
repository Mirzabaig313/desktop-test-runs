//! A measured list under a top bar: its anchor is the first row at or below the bar's edge,
//! so a row under the bar that changes height moves none of the rows that show.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, Role, Semantics, Signal, View, signal,
};
use framebind_test::{Finder, TestApp};

use crate::{ContentInset, ScrollHandle, column, virtual_list};

/// The rows' height, in dp, which is also the list's estimate.
const ROW_DP: f32 = 100.0;
/// The top bar's height, in dp.
const TOP_DP: f32 = 300.0;

type Made = Rc<Cell<Option<(Signal<f32>, ScrollHandle)>>>;

/// A measured list of 60 rows [`ROW_DP`] tall, row 4 as tall as the signal says, under a top
/// bar of [`TOP_DP`].
fn under_top_bar() -> (TestApp, Signal<f32>, ScrollHandle) {
    let made: Made = Rc::default();
    let out = Rc::clone(&made);
    let app = TestApp::new(move || {
        let (tall, handle) = (signal(ROW_DP), ScrollHandle::new());
        out.set(Some((tall, handle)));
        let inset = signal(ContentInset::new(TOP_DP, 0.0));
        move |cx: &mut BuildCx| -> ElementId {
            let list = virtual_list(|| 60, ROW_DP, move |i| row(i, tall))
                .measured()
                .handle(handle)
                .content_inset(inset);
            column((list,)).grow(1.0).build(cx)
        }
    });
    let (tall, handle) = made.take().expect("built");
    (app, tall, handle)
}

/// A row named "Row i", [`ROW_DP`] tall; row 4 as tall as `tall`.
fn row(i: usize, tall: Signal<f32>) -> impl View + 'static {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(if i == 4 { tall.get() } else { ROW_DP }),
            shrink: 0.0,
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

fn top_of(app: &mut TestApp, i: usize) -> f32 {
    let found = app.nodes(&Finder::label(&format!("Row {i}")));
    found
        .first()
        .map(|n| n.bounds_dp.y0 as f32)
        .expect("the row is built")
}

#[test]
fn a_row_under_the_top_bar_moves_nothing() {
    let (mut app, tall, handle) = under_top_bar();
    // At 600 the bar's edge is the rows' 600: rows 3 to 5 lie under the bar, row 6 starts at
    // its edge.
    app.update(|| handle.jump_to(600.0));
    app.settle();
    let before: Vec<f32> = (6..12).map(|i| top_of(&mut app, i)).collect();
    assert!((before[0] - TOP_DP).abs() < 0.5, "row 6 at {}", before[0]);
    app.update(|| tall.set(ROW_DP + 80.0));
    app.settle();
    let after: Vec<f32> = (6..12).map(|i| top_of(&mut app, i)).collect();
    assert_eq!(after, before, "the rows between the bars stay");
}
