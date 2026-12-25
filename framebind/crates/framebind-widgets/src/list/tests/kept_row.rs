//! A scroll back past the rows built above the viewport: the row that was at the top keeps its
//! place while the rows it brings in are laid out, then the row at the new top takes over.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{App, PointerPhase, SpringConfig};

use super::ROW;
use super::anchor::{
    CURVES, MAX_REST_FRAMES, Rig, page_back, rest_within_limit, rig, text_rows, text_tops, undrawn,
};
use super::measured::mixed;
use crate::settle::spring_toward;

/// What a page keeps of the old view: it moves the content by an 800 dp viewport less 48 dp.
const PAGE_DP: f32 = 752.0;

/// Six rows of 300 dp, then four of 40: the 4 rows built above row 5,000 are 160 dp tall, so a
/// step of 500 dp goes past them, into rows three times the estimate.
fn tall_past_the_buffer(i: usize) -> f32 {
    if i % 10 < 6 { 300.0 } else { 40.0 }
}

/// The row at the top, and where it starts on screen.
fn first(r: &mut Rig) -> (usize, f32) {
    let row = r.shown()[0];
    (row.0, row.1)
}

#[test]
fn page_back_keeps_the_row_that_showed() {
    let mut r = rig(10_000, ROW, mixed);
    r.change(|h| h.handle.jump_to_row(5_000));
    r.page_back();
    assert!(!r.next(), "its frame settles it");
    assert_eq!(r.top(5_000), PAGE_DP);
    // Rows 4,995 to 4,999 are 900 dp tall, and the estimate counted 500.
    assert_eq!(first(&mut r), (4_995, -148.0));
    for page in 2..=6 {
        let (row, top) = first(&mut r);
        r.page_back();
        assert!(!r.next(), "page {page} settles in its frame");
        assert_eq!(r.top(row), top + PAGE_DP, "page {page}: row {row}");
        assert!(first(&mut r).1 <= 0.0, "page {page}: filled");
    }
    assert_eq!(r.capped, 0);
}

/// Rows measured before whose heights changed since: they are laid out again as they are built.
#[test]
fn page_back_over_old_heights_keeps_the_row() {
    let factor = Rc::new(Cell::new(1.0));
    let f = factor.clone();
    let mut r = rig(10_000, ROW, move |i| f.get() * mixed(i));
    for row in (4_985..=5_005).step_by(4).chain([0]) {
        r.change(|h| h.handle.jump_to_row(row));
        r.rest();
    }
    factor.set(2.0);
    r.change(|h| h.handle.jump_to_row(5_000));
    r.rest();
    r.page_back();
    r.rest();
    assert_eq!(r.top(5_000), PAGE_DP);

    // Text, after a change of the font scale.
    let (mut app, handle, _) = text_rows();
    let mut ms = 0;
    for row in (470..=500).step_by(5).chain([0]) {
        app.update(|| handle.jump_to_row(row));
        ms = rest_within_limit(&mut app, ms, "measured");
    }
    app.set_font_scale(2.0);
    app.update(|| handle.jump_to_row(500));
    ms = rest_within_limit(&mut app, ms, "scaled");
    assert!(page_back(&mut app));
    ms = rest_within_limit(&mut app, ms, "paged");
    assert_eq!(text_tops(&mut app, ms).get(&500), Some(&PAGE_DP));
}

/// Rows 0 to 2 of 300 dp and the others of 50 dp, opened on row 7.
fn opened_on_row_seven() -> Rig {
    let height = |i| if i < 3 { 300.0 } else { 50.0 };
    let mut r = undrawn(100, ROW, Rc::new(height));
    let handle = r.h.handle;
    r.app.update(|| handle.jump_to_row(7));
    r.rest();
    assert_eq!(r.top(7), 0.0);
    r
}

/// A page back that reaches the start keeps the row too, so no row between the two views goes
/// unheard; one more page is at the start. A jump to 0 is there at once.
#[test]
fn page_back_to_the_start_keeps_the_row() {
    let mut r = opened_on_row_seven();
    r.page_back();
    r.rest();
    assert_eq!((r.top(7), r.offset()), (500.0, 600.0));
    r.page_back();
    r.rest();
    assert_eq!((first(&mut r), r.offset()), ((0, 0.0), 0.0));

    let mut r = opened_on_row_seven();
    r.change(|h| h.handle.jump_to(0.0));
    r.rest();
    assert_eq!((first(&mut r), r.offset()), ((0, 0.0), 0.0));
}

/// A fling up by more than the rows built above the viewport in a frame goes where it goes in a
/// list whose rows were all measured.
#[test]
fn fast_fling_up_keeps_the_rows_still() {
    for curve in CURVES {
        for (height, from) in [(25.0, 1_500), (300.0, 500)] {
            let lists = || rig(2_000, ROW, move |_| height);
            let (mut r, mut measured) = (lists(), lists());
            for row in (from - (9_000.0 / height) as usize..from).step_by(2) {
                measured.change(|h| h.handle.jump_to_row(row));
            }
            let mut host = [None, None];
            for (k, list) in [&mut r, &mut measured].into_iter().enumerate() {
                list.change(|h| h.handle.jump_to_row(from));
                list.rest();
                host[k] = list.flick(curve, 50.0, -130.0);
            }
            let mut fastest = 0.0_f32;
            for n in 1..600 {
                let at = format!("{curve:?}, {height} dp, frame {n}");
                let before = measured.offset();
                let more = (
                    r.fling_frame_at(8_000.0, host[0], n),
                    measured.fling_frame_at(8_000.0, host[1], n),
                );
                fastest = fastest.max(before - measured.offset());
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
            assert!(fastest > 100.0, "{curve:?}: {fastest} dp in a frame");
            assert_eq!(r.fling_stops(), 0, "{curve:?}");
            assert_eq!(r.capped, 0, "{curve:?}, {height} dp");
        }
    }
}

#[test]
fn fast_drag_up_keeps_finger_content() {
    let mut r = rig(10_000, ROW, tall_past_the_buffer);
    r.change(|h| h.handle.jump_to_row(5_000));
    for drag in 1..=5 {
        r.touch(PointerPhase::Down, 50.0);
        r.touch(PointerPhase::Move, 70.0);
        r.next();
        let (row, top) = first(&mut r);
        r.touch(PointerPhase::Move, 570.0);
        assert!(!r.next(), "drag {drag} settles in its frame");
        assert_eq!(r.top(row), top + 500.0, "drag {drag}: by the finger alone");
        r.frame(r.now + 200);
        r.touch(PointerPhase::Up, 570.0);
        r.rest();
    }
}

/// The rows above are far shorter than the estimate: the viewport fills, with the row in its
/// place in every frame of it.
#[test]
fn short_rows_above_fill_after_a_page() {
    let guessed_wrong = |i| {
        if (4_996..5_000).contains(&i) {
            ROW
        } else {
            20.0
        }
    };
    for height in [(|_| 1.0) as fn(usize) -> f32, guessed_wrong] {
        let mut r = rig(10_000, ROW, height);
        r.change(|h| h.handle.jump_to_row(5_000));
        r.rest();
        r.page_back();
        let mut frames = 1;
        while r.next() {
            frames += 1;
            assert_eq!(r.top(5_000), PAGE_DP, "frame {frames}");
        }
        assert!(frames <= MAX_REST_FRAMES, "{frames} frames");
        assert_eq!(r.top(5_000), PAGE_DP);
        let shown = r.shown();
        assert!(shown[0].1 <= 0.0, "filled: {:?}", shown[0]);
        for pair in shown.windows(2) {
            assert_eq!(pair[0].1 + pair[0].2, pair[1].1, "no space between rows");
        }
    }
}

/// A list paged back from row 5,000, at rest: rows 4,995 to 5,000 show. With `seen`, over rows
/// shown before, whose heights are the ones the list holds, so the page writes none.
fn paged_back(seen: bool) -> Rig {
    let mut r = rig(10_000, ROW, mixed);
    if seen {
        for row in [4_990, 4_995, 0] {
            r.change(|h| h.handle.jump_to_row(row));
        }
    }
    r.change(|h| h.handle.jump_to_row(5_000));
    r.page_back();
    r.rest();
    r
}

/// At rest the anchor is the row at the top again: what changes above the row the page kept moves
/// only what is below the change.
#[test]
fn kept_row_hands_over_at_rest() {
    let before = paged_back(false).shown();
    let k = before.iter().position(|row| row.0 == 4_997);
    let k = k.expect("row 4,997 shows");
    for seen in [false, true] {
        let mut r = paged_back(seen);
        assert_eq!(r.shown(), before, "seen before: {seen}");
        let offset = r.offset();
        r.grow(&[(4_997, mixed(4_997) + 40.0)]);
        let after = r.shown();
        assert_eq!(after[..k], before[..k], "above it nothing moves");
        let below = (4_998, before[k + 1].1 + 40.0, before[k + 1].2);
        assert_eq!(after[k + 1], below);
        assert_eq!(r.offset(), offset, "seen before: {seen}");
    }

    let mut r = paged_back(false);
    let offset = r.offset();
    r.change(|h| h.items.update(|v| v.retain(|&id| id != 4_997)));
    let after = r.shown();
    assert_eq!(after[..k], before[..k], "above it nothing moves");
    assert_eq!(
        (after[k].0, after[k].1),
        (4_998, before[k].1),
        "it closes up"
    );
    assert_eq!(r.offset(), offset);
}

/// Rows built for a place the list left before they were laid out do not keep the row at the top
/// from taking over.
#[test]
fn rows_gone_before_their_layout_are_not_awaited() {
    let mut r = rig(10_000, ROW, mixed);
    let handle = r.h.handle;
    for row in [2_000, 7_000, 5_000] {
        r.app.update(|| handle.jump_to_row(row));
    }
    r.rest();
    r.page_back();
    r.rest();
    let (before, offset) = (r.shown(), r.offset());
    r.grow(&[(4_997, mixed(4_997) + 40.0)]);
    assert_eq!(r.shown()[..2], before[..2], "above it nothing moves");
    assert_eq!(r.offset(), offset);
}

/// Rows of 1 dp above the one a page keeps: all that show are built for the page's first layout,
/// not a few for it and the rest for a second one.
#[test]
fn short_rows_above_are_built_at_once() {
    let mut r = rig(10_000, ROW, |_| 1.0);
    r.change(|h| h.handle.jump_to_row(5_000));
    r.rest();
    let live = |r: &Rig| r.probe.live.borrow().range(..5_000).count();
    r.page_back();
    let above = live(&r);
    assert!(above >= 752, "{above} rows above it before the layout");
    assert!(!r.next(), "its frame settles it");
    assert_eq!((r.top(5_000), r.capped), (PAGE_DP, 0));
}

/// Up to row 0 through rows not built: the rows that show move by the spring's own step in every
/// frame, and by nothing else. (They always move as one, since they lie end to end.) The target
/// is 0, so the offset is the distance left, whatever the rows take.
#[test]
fn animate_to_row_back_up_moves_no_row_alone() {
    let mut r = undrawn(1_000, ROW, Rc::new(tall_past_the_buffer));
    let handle = r.h.handle;
    r.app.update(|| handle.jump_to_row(20));
    r.rest();
    r.app.update(|| handle.animate_to_row(0));
    let spring = SpringConfig::new(1_500.0, 1.0);
    let (mut speed, mut past_the_buffer) = (0.0, 0);
    let mut last = r.shown();
    loop {
        let before = r.offset();
        let mut spring_at = before;
        spring_toward(spring, &mut spring_at, &mut speed, 0.0, (16.0, 16.0), 1.0);
        let more = r.next();
        let now = r.shown();
        for row in &now {
            if let Some(was) = last.iter().find(|l| l.0 == row.0) {
                let (by, step) = (row.1 - was.1, before - spring_at);
                assert!(
                    (by - step).abs() < 0.05,
                    "row {}: by {by}, not {step}",
                    row.0
                );
                past_the_buffer += u32::from(step > 160.0);
            }
        }
        last = now;
        if !more {
            break;
        }
    }
    assert!(past_the_buffer > 0, "it went past the rows built above");
    assert_eq!((r.top(0), r.offset()), (0.0, 0.0));
}

/// A font-scale change and a row above the page's kept row: both rules at once keep the text
/// still, so a service reads on from where it was.
#[test]
fn page_back_then_font_change_keeps_the_top_row() {
    let (mut app, handle, _) = text_rows();
    app.update(|| handle.jump_to_row(500));
    let mut ms = rest_within_limit(&mut app, 0, "jumped");
    assert!(page_back(&mut app));
    ms = rest_within_limit(&mut app, ms, "paged");
    let top = |app: &mut App, ms| {
        let tops = text_tops(app, ms);
        let first = tops.into_iter().min_by(|a, b| a.1.total_cmp(&b.1));
        first.expect("rows show")
    };
    let before = top(&mut app, ms);
    app.set_font_scale(1.5);
    ms = rest_within_limit(&mut app, ms, "scaled");
    assert_eq!(top(&mut app, ms), before);
}
