//! The widths of rows and columns.

use std::rc::Rc;

use framebind_core::{LayoutFrame, View};

use super::{Slot, app_at, frame_of, probe};
use crate::{Flex, column, row};

fn empty() -> Vec<Box<dyn View>> {
    Vec::new()
}

/// The frame of `child` in a column as wide as a window of `window` dp.
fn in_column(window: u32, child: fn(Flex) -> Flex) -> LayoutFrame {
    let slot: Slot = Rc::default();
    let s = Rc::clone(&slot);
    let app = app_at(window, 1.0, move || {
        column((probe(child(column(empty())), &s),))
    });
    frame_of(&app, &slot)
}

#[test]
fn a_centered_box_fills_a_narrow_window_and_stands_in_the_middle_of_a_wide_one() {
    let page = |flex: Flex| flex.centered(640.0);
    let narrow = in_column(400, page);
    assert_eq!((narrow.x, narrow.w), (0.0, 400.0));
    let wide = in_column(1_000, page);
    assert_eq!((wide.x, wide.w), (180.0, 640.0));
    let padded = in_column(1_000, |flex| flex.padding(20.0).centered(640.0));
    assert_eq!(
        (padded.x, padded.w),
        (180.0, 640.0),
        "the padding is inside"
    );
}

#[test]
fn a_width_is_fixed_and_the_bounds_hold() {
    let fixed = in_column(400, |flex| flex.width(120.0));
    assert_eq!((fixed.x, fixed.w), (0.0, 120.0));
    let capped = in_column(400, |flex| flex.max_width(300.0));
    assert_eq!((capped.x, capped.w), (0.0, 300.0));
    let not_reached = in_column(400, |flex| flex.max_width(500.0));
    assert_eq!(not_reached.w, 400.0);
    let least = in_column(400, |flex| flex.min_width(200.0).max_width(100.0));
    assert_eq!(least.w, 200.0, "the least width wins");
}

#[test]
fn a_row_shares_its_width_by_the_bounds() {
    let (first, second): (Slot, Slot) = (Rc::default(), Rc::default());
    let (f, s) = (Rc::clone(&first), Rc::clone(&second));
    let app = app_at(400, 1.0, move || {
        row((
            probe(column(empty()).grow(1.0).max_width(100.0), &f),
            probe(column(empty()).grow(1.0), &s),
        ))
    });
    assert_eq!(frame_of(&app, &first).w, 100.0);
    assert_eq!(frame_of(&app, &second).w, 300.0);
}

#[test]
fn a_width_that_is_no_length_changes_nothing() {
    for dp in [f32::NAN, f32::INFINITY, -1.0] {
        let slot: Slot = Rc::default();
        let s = Rc::clone(&slot);
        let app = app_at(400, 1.0, move || {
            let odd = column(empty()).width(dp).min_width(dp).max_width(dp);
            column((probe(odd, &s),))
        });
        assert_eq!(frame_of(&app, &slot).w, 400.0, "{dp}");
    }
}
