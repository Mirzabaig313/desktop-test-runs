//! The text and geometry queries through the exports, on the gallery's Fields page.

use std::ptr::null_mut;

use framebind_core::ImeText;

use super::input::{commit, password_focused, send};
use super::platform_halves::host_with;
use super::*;
use crate::codes::{EDIT_SET_SELECTION, MAX_IME_QUERY_UNITS};
use crate::ime::{WireRect, wipes};

pub(super) const BULLET: char = '\u{2022}';

/// `None` for an answer of -1.
pub(super) fn text_of(host: i64, start: i64, end: i64, capacity: usize) -> Option<String> {
    let mut out = vec![0_u16; capacity];
    // SAFETY: `out` holds `capacity` writable units for the call.
    let written = unsafe { framebind_host_ime_text(host, start, end, out.as_mut_ptr(), capacity) };
    let written = usize::try_from(written).ok()?;
    Some(String::from_utf16(&out[..written]).expect("the export writes valid UTF-16"))
}

fn blank_rect() -> WireRect {
    WireRect {
        x: -1.0,
        y: -1.0,
        w: -1.0,
        h: -1.0,
    }
}

pub(super) fn fields(rect: &WireRect) -> [f32; 4] {
    [rect.x, rect.y, rect.w, rect.h]
}

/// `None` for an answer of false.
pub(super) fn rect_of(host: i64, start: i64, end: i64) -> Option<WireRect> {
    let mut out = blank_rect();
    // SAFETY: `out` is a live, aligned `WireRect` for the call.
    unsafe { framebind_host_ime_rect(host, start, end, &mut out) }.then_some(out)
}

fn window_size_of(host: i64, smallest: bool) -> Option<[f32; 4]> {
    let mut out = blank_rect();
    // SAFETY: `out` is a live, aligned `WireRect` for the call.
    let asked = unsafe { framebind_host_window_size(host, smallest, &mut out) };
    if !asked {
        assert_eq!(fields(&out), fields(&blank_rect()), "nothing is written");
    }
    asked.then_some([out.x, out.y, out.w, out.h])
}

#[test]
fn the_mac_window_gets_the_sizes_the_app_asked_for() {
    let config = || AppConfig::new(framebind_gallery::gallery);
    let size = |w, h| Some([0.0, 0.0, w, h]);
    for (config, start, smallest) in [
        (config(), None, None),
        (
            config().with_window_size(1200, 800),
            size(1200.0, 800.0),
            None,
        ),
        (
            config().with_min_window_size(1000, 300),
            size(1000.0, 720.0),
            size(1000.0, 300.0),
        ),
    ] {
        let host = host_with(config);
        assert_eq!(window_size_of(host, false), start);
        assert_eq!(window_size_of(host, true), smallest);
        // SAFETY: a null `out` is refused before it is written.
        assert!(!unsafe { framebind_host_window_size(host, false, null_mut()) });
        framebind_host_destroy(host);
    }
}

/// The Name field with "Sample", painted.
fn sample_typed() -> (i64, Clock) {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "Sample"));
    settle(host, &mut clock);
    (host, clock)
}

fn middle_of(host: i64, start: i64, end: i64) -> (f32, f32) {
    let rect = rect_of(host, start, end).expect("a painted field answers");
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

pub(super) fn queries_refuse_a_handle_that_names_no_host(host: i64) {
    assert_eq!(text_of(host, 0, 1, 4), None);
    assert!(rect_of(host, 0, 0).is_none());
    assert!(window_size_of(host, false).is_none());
    assert_eq!(framebind_host_ime_offset_at(host, 1.0, 1.0), -1);
}

#[test]
fn text_in_a_range_reads_back() {
    let (host, _clock) = sample_typed();
    assert_eq!(text_of(host, 0, 6, 6).as_deref(), Some("Sample"));
    assert_eq!(text_of(host, 1, 4, 3).as_deref(), Some("amp"));
    assert_eq!(
        text_of(host, 2, 100, 98).as_deref(),
        Some("mple"),
        "held to the text"
    );
    assert_eq!(text_of(host, 3, 3, 0).as_deref(), Some(""));
    framebind_host_destroy(host);
}

#[test]
fn a_reversed_range_is_refused() {
    let (host, _clock) = sample_typed();
    assert_eq!(text_of(host, 4, 2, 8), None);
    assert_eq!(text_of(host, i64::MAX, 0, 8), None);
    framebind_host_destroy(host);
}

#[test]
fn text_refuses_negative_offsets() {
    let (host, _clock) = sample_typed();
    assert_eq!(text_of(host, -1, 2, 8), None);
    assert_eq!(text_of(host, 0, -1, 8), None);
    assert_eq!(text_of(host, i64::MIN, i64::MIN, 8), None);
    framebind_host_destroy(host);
}

#[test]
fn a_short_buffer_is_refused() {
    let (host, _clock) = sample_typed();
    let mut out = [7_u16; 5];
    // SAFETY: `out` holds 5 writable units for the call.
    let written = unsafe { framebind_host_ime_text(host, 0, 6, out.as_mut_ptr(), out.len()) };
    assert_eq!(written, -1);
    assert_eq!(out, [7; 5], "nothing is written");
    framebind_host_destroy(host);
}

#[test]
fn the_answer_is_wiped_on_every_path() {
    let (host, _clock) = sample_typed();
    let before = wipes();
    assert!(text_of(host, 0, 6, 6).is_some());
    assert_eq!(wipes(), before + 1, "wiped after the write");
    assert!(text_of(host, 0, 6, 2).is_none());
    assert_eq!(wipes(), before + 2, "wiped when the buffer is short");
    framebind_host_destroy(host);
}

#[test]
fn a_long_range_is_clamped_to_the_cap() {
    let (host, mut clock) = name_focused();
    let long: String = "ab".repeat(MAX_IME_QUERY_UNITS / 2 + 8);
    assert!(commit(host, &long));
    settle(host, &mut clock);
    let all = text_of(host, 0, i64::MAX, MAX_IME_QUERY_UNITS).expect("the start of the range");
    assert_eq!(all.len(), MAX_IME_QUERY_UNITS, "exactly the cap");
    assert_eq!(all, long[..MAX_IME_QUERY_UNITS], "its start");
    let from_one = text_of(host, 1, i64::MAX, MAX_IME_QUERY_UNITS + 64).expect("an answer");
    assert_eq!(from_one, long[1..=MAX_IME_QUERY_UNITS]);
    framebind_host_destroy(host);
}

#[test]
fn a_null_out_with_capacity_is_refused() {
    let (host, _clock) = sample_typed();
    // SAFETY: a null `out` is refused before it is read.
    assert_eq!(
        unsafe { framebind_host_ime_text(host, 0, 6, null_mut(), 6) },
        -1
    );
    // Swift's empty array has no base address. SAFETY: as above.
    assert_eq!(
        unsafe { framebind_host_ime_text(host, 2, 2, null_mut(), 0) },
        0
    );
    // SAFETY: as above.
    assert_eq!(
        unsafe { framebind_host_ime_text(host, 0, 6, null_mut(), 0) },
        -1
    );
    framebind_host_destroy(host);
}

#[test]
fn a_misaligned_out_is_refused() {
    let (host, _clock) = sample_typed();
    let mut bytes = [0_u8; 64];
    let odd = bytes[1..].as_mut_ptr();
    // SAFETY: a misaligned `out` is refused before anything is written.
    let written = unsafe { framebind_host_ime_text(host, 0, 6, odd.cast(), 6) };
    assert_eq!(written, -1);
    // SAFETY: as above.
    assert!(!unsafe { framebind_host_ime_rect(host, 0, 0, odd.cast()) });
    assert_eq!(bytes, [0; 64], "nothing is written");
    framebind_host_destroy(host);
}

#[test]
fn the_caret_rect_follows_typing() {
    let (host, mut clock) = sample_typed();
    let before = rect_of(host, 6, 6).expect("the caret's box");
    assert!(before.h > 0.0, "the caret has a height");
    assert!(commit(host, "s"));
    settle(host, &mut clock);
    let after = rect_of(host, 7, 7).expect("the caret's box");
    assert!(after.x > before.x, "the caret moves right");
    assert!((after.y - before.y).abs() < 0.01, "on the same line");
    let range = rect_of(host, 0, 7).expect("the range's box");
    assert!(range.w > 0.0, "a range has a width");
    framebind_host_destroy(host);
}

#[test]
fn rect_refuses_negative_offsets() {
    let (host, _clock) = sample_typed();
    for (start, end) in [(-1, 2), (0, -1), (i64::MIN, i64::MIN)] {
        let mut out = blank_rect();
        // SAFETY: `out` is a live, aligned `WireRect` for the call.
        assert!(!unsafe { framebind_host_ime_rect(host, start, end, &mut out) });
        assert_eq!(fields(&out), fields(&blank_rect()), "nothing is written");
    }
    framebind_host_destroy(host);
}

#[test]
fn rect_refuses_a_reversed_range() {
    let (host, _clock) = sample_typed();
    let mut out = blank_rect();
    // SAFETY: `out` is a live, aligned `WireRect` for the call.
    assert!(!unsafe { framebind_host_ime_rect(host, 4, 2, &mut out) });
    assert_eq!(fields(&out), fields(&blank_rect()), "nothing is written");
    framebind_host_destroy(host);
}

#[test]
fn rect_refuses_a_null_out() {
    let (host, _clock) = sample_typed();
    // SAFETY: a null `out` is refused before it is written.
    assert!(!unsafe { framebind_host_ime_rect(host, 0, 0, null_mut()) });
    framebind_host_destroy(host);
}

#[test]
fn offset_at_the_caret_rect_is_the_caret() {
    let (host, mut clock) = sample_typed();
    for caret in [0, 3, 6] {
        assert!(send(host, EDIT_SET_SELECTION, "", caret, caret));
        settle(host, &mut clock);
        let (x, y) = middle_of(host, caret, caret);
        assert_eq!(framebind_host_ime_offset_at(host, x, y), caret);
    }
    framebind_host_destroy(host);
}

#[test]
fn offset_at_refuses_nan() {
    let (host, _clock) = sample_typed();
    let (x, y) = middle_of(host, 3, 3);
    for (x, y) in [
        (f32::NAN, y),
        (x, f32::NAN),
        (f32::INFINITY, y),
        (x, f32::NEG_INFINITY),
    ] {
        assert_eq!(framebind_host_ime_offset_at(host, x, y), -1);
    }
    framebind_host_destroy(host);
}

#[test]
fn queries_without_a_field_are_refused() {
    let (host, _clock) = fields_host();
    assert_eq!(text_of(host, 0, 0, 4), None);
    assert!(rect_of(host, 0, 0).is_none());
    assert_eq!(framebind_host_ime_offset_at(host, 10.0, 10.0), -1);
    framebind_host_destroy(host);
}

#[test]
fn a_secret_answers_bullets_and_no_geometry() {
    let (host, mut clock) = password_focused();
    assert!(commit(host, "hunter2"));
    settle(host, &mut clock);
    for reveal in [false, true] {
        if reveal {
            click(host, &mut clock, "Show password");
            settle(host, &mut clock);
        }
        let bullets: String = std::iter::repeat_n(BULLET, 7).collect();
        assert_eq!(text_of(host, 0, 7, 7), Some(bullets), "revealed: {reveal}");
        assert_eq!(text_of(host, 2, 4, 2).map(|t| t.chars().count()), Some(2));
        let caret = rect_of(host, 3, 3).expect("a secret answers its row");
        let range = rect_of(host, 0, 7).expect("a secret answers its row");
        assert_eq!(fields(&caret), fields(&range), "the same for any range");
        assert_eq!((caret.x, caret.w), (0.0, 0.0), "no x and no width");
        let (x, y) = (caret.x + 40.0, caret.y + caret.h / 2.0);
        assert_eq!(
            framebind_host_ime_offset_at(host, x, y),
            7,
            "the selection's end"
        );
    }
    framebind_host_destroy(host);
}

#[test]
fn queries_add_no_heap_over_the_core() {
    let (host, _clock) = sample_typed();
    let (x, y) = middle_of(host, 3, 3);
    let mut rect = blank_rect();
    let geometry = heap::ops_here(|| {
        // SAFETY: `rect` is a live, aligned `WireRect` for the call.
        assert!(unsafe { framebind_host_ime_rect(host, 0, 6, &mut rect) });
        assert_eq!(framebind_host_ime_offset_at(host, x, y), 3);
    });
    assert_eq!(geometry, 0, "the geometry allocates nothing");
    let mut out = [0_u16; 6];
    let through_export = heap::ops_here(|| {
        // SAFETY: `out` holds 6 writable units for the call.
        let written = unsafe { framebind_host_ime_text(host, 0, 6, out.as_mut_ptr(), 6) };
        assert_eq!(written, 6);
    });
    let through_core = {
        let mut held = host_of(host).expect("a live host");
        let core = held.core_mut();
        heap::ops_here(|| {
            let text = core.app().ime_text(ImeText::Range { start: 0, end: 6 });
            drop(text);
        })
    };
    assert!(through_core > 0, "the core makes the string");
    assert_eq!(through_export, through_core, "the export adds none");
    framebind_host_destroy(host);
}

#[test]
fn queries_want_no_frame() {
    let (host, mut clock) = sample_typed();
    assert!(!framebind_host_frame(host, clock.next()), "at rest");
    let deadline = framebind_host_next_deadline_ns(host);
    let (x, y) = middle_of(host, 3, 3);
    assert!(text_of(host, 0, 6, 6).is_some());
    assert!(rect_of(host, 0, 6).is_some());
    assert_eq!(framebind_host_ime_offset_at(host, x, y), 3);
    assert!(!frame_due(host), "no frame is owed");
    assert_eq!(
        framebind_host_next_deadline_ns(host),
        deadline,
        "the caret blink's"
    );
    assert!(!framebind_host_frame(host, clock.next()));
    framebind_host_destroy(host);
}

#[test]
fn a_start_inside_a_pair_takes_the_pair() {
    // The emoji is units 1 and 2. A start on its second half moves back to its first, so the answer
    // is one unit longer than the range.
    let (host, mut clock) = name_focused();
    assert!(commit(host, "a\u{1F600}b"));
    settle(host, &mut clock);
    assert_eq!(text_of(host, 2, 3, 2).as_deref(), Some("\u{1F600}"));
    assert_eq!(
        text_of(host, 2, 3, 1),
        None,
        "a buffer of the range's length is short"
    );
    let capped = MAX_IME_QUERY_UNITS + 1;
    assert_eq!(text_of(host, 2, 4, capped).as_deref(), Some("\u{1F600}b"));
    framebind_host_destroy(host);
}

#[test]
fn a_capped_range_inside_a_pair_still_answers() {
    // The cap plus the first half of a pair.
    let (host, mut clock) = name_focused();
    let long: String = std::iter::once("\u{1F600}")
        .chain(std::iter::repeat_n("a", MAX_IME_QUERY_UNITS + 8))
        .collect();
    assert!(commit(host, &long));
    settle(host, &mut clock);
    let answer = text_of(host, 1, i64::MAX, MAX_IME_QUERY_UNITS + 1).expect("an answer");
    assert_eq!(answer.encode_utf16().count(), MAX_IME_QUERY_UNITS + 1);
    assert!(answer.starts_with('\u{1F600}'));
    framebind_host_destroy(host);
}

#[test]
fn a_pair_is_read_whole_or_not_at_all() {
    // The shell reads two units to see whether a pair starts there.
    let (host, mut clock) = name_focused();
    assert!(commit(host, "a\u{1F600}b"));
    settle(host, &mut clock);
    assert_eq!(text_of(host, 1, 3, 3).as_deref(), Some("\u{1F600}"));
    assert_eq!(text_of(host, 0, 2, 3).as_deref(), Some("a"));
    assert_eq!(text_of(host, 3, 5, 3).as_deref(), Some("b"));
    framebind_host_destroy(host);
}
