//! A measured list under a top bar: its anchor is the first row at or below the bar's edge,
//! so a row under the bar that changes height moves none of the rows that show.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, PointerEvent, PointerPhase, Role, Semantics,
    Signal, View, signal,
};
use framebind_test::{Finder, TestApp};

use crate::{ContentInset, ScrollHandle, VirtualList, bars_inset, column, virtual_list};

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

/// Row 52's height, and the list's offset.
type TallAndOffset = (Signal<f32>, Signal<f32>);

/// A measured list of 60 rows [`ROW_DP`] tall, shaped by `bars`, scrolled to its end. Row 52,
/// built above the bar's edge there, is as tall as the signal given back.
fn at_the_end(
    bars: impl Fn(VirtualList) -> VirtualList + 'static,
) -> (TestApp, Signal<f32>, Signal<f32>) {
    let made: Rc<Cell<Option<TallAndOffset>>> = Rc::default();
    let out = Rc::clone(&made);
    let mut app = TestApp::new(move || {
        let (tall, offset) = (signal(ROW_DP), signal(0.0));
        out.set(Some((tall, offset)));
        // `row` gives the signal's height to its row 4: here that is the list's row 52.
        let named = move |i: usize| if i == 52 { 4 } else { 100 + i };
        let list = move || virtual_list(|| 60, ROW_DP, move |i| row(named(i), tall));
        let inset = signal(ContentInset::new(TOP_DP, 0.0));
        bars_inset(inset, move || {
            column((bars(list().measured().offset(offset)),)).grow(1.0)
        })
    });
    let (tall, offset) = made.take().expect("built");
    app.update(|| offset.set(1.0e6));
    app.settle();
    (app, tall, offset)
}

#[test]
fn row_above_the_end_keeps_the_last_in_place() {
    let own: fn(VirtualList) -> VirtualList =
        |list| list.content_inset(signal(ContentInset::new(TOP_DP, 0.0)));
    let under: fn(VirtualList) -> VirtualList = VirtualList::under_bars;
    for (name, bars) in [("content_inset", own), ("under_bars", under)] {
        let (mut app, tall, offset) = at_the_end(bars);
        let (at, last) = (offset, top_of(&mut app, 159));
        let before = app.update(|| at.get_untracked());
        app.update(|| tall.set(ROW_DP + 80.0));
        app.settle();
        let now = app.update(|| at.get_untracked());
        assert!(
            (now - before - 80.0).abs() < 0.01,
            "{name}: {before} to {now}"
        );
        assert_eq!(top_of(&mut app, 159), last, "{name}: the last row stays");
    }
}

/// A finger holds the list past its end when a row above grows: it stays as far out as it was.
#[test]
fn drag_past_the_end_under_a_bar_stays_out() {
    let (mut app, tall, offset) = at_the_end(VirtualList::under_bars);
    let last = top_of(&mut app, 159);
    let send = |app: &mut TestApp, phase, y_dp: f32| {
        app.advance_ms(16);
        let (scale, now) = (2.75, app.now_ns());
        let at = PointerEvent::touch(phase, 0, 200.0 * scale, y_dp * scale, now);
        app.app_mut().pointer(at);
        app.frame();
    };
    send(&mut app, PointerPhase::Down, 700.0);
    send(&mut app, PointerPhase::Move, 650.0);
    send(&mut app, PointerPhase::Move, 600.0);
    let out = top_of(&mut app, 159);
    assert!(out < last - 20.0, "past the end: {out} from {last}");
    let before = app.update(|| offset.get_untracked());
    app.update(|| tall.set(ROW_DP + 80.0));
    app.frame();
    assert!((top_of(&mut app, 159) - out).abs() < 0.01, "as far out");
    let now = app.update(|| offset.get_untracked());
    assert!((now - before - 80.0).abs() < 0.01, "{before} to {now}");
    send(&mut app, PointerPhase::Up, 600.0);
    app.settle();
    assert!(
        (top_of(&mut app, 159) - last).abs() < 0.5,
        "back at the end"
    );
}
