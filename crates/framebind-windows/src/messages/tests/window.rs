//! Size and DPI messages.

use framebind_host::host::viewport::viewport_from_window;

use super::super::window::*;
use super::words;

/// The `lparam` of a client size.
fn sides(width: u16, height: u16) -> isize {
    words(width, height).cast_signed()
}

#[test]
fn a_size_message_decodes_both_sides() {
    let sized = Some(SizeChange::Sized {
        width_px: 1_280,
        height_px: 720,
    });
    // SIZE_RESTORED and SIZE_MAXIMIZED.
    for kind in [0, 2] {
        assert_eq!(size(WM_SIZE, kind, sides(1_280, 720)), sized);
    }
}

#[test]
fn a_minimised_window_has_no_size() {
    assert_eq!(size(WM_SIZE, 1, sides(0, 0)), Some(SizeChange::Minimized));
}

#[test]
fn an_unknown_size_kind_is_refused() {
    // SIZE_MAXSHOW and SIZE_MAXHIDE are about another window.
    for kind in [3, 4, 5, 0x1_0000, usize::MAX] {
        assert_eq!(size(WM_SIZE, kind, sides(800, 600)), None);
    }
    assert_eq!(size(WM_SIZE + 1, 0, sides(800, 600)), None);
}

#[test]
fn a_side_past_the_bound_is_refused_later() {
    // The sides are unsigned, so the largest is 65,535 and never negative; the viewport step
    // refuses it.
    let Some(SizeChange::Sized {
        width_px,
        height_px,
    }) = size(WM_SIZE, 0, sides(u16::MAX, 600))
    else {
        panic!("a size");
    };
    assert_eq!((width_px, height_px), (65_535, 600));
    assert_eq!(viewport_from_window(width_px, height_px, 1.0), None);
}

#[test]
fn a_dpi_change_decodes_the_suggested_rect() {
    assert_eq!(
        dpi_change(WM_DPICHANGED, words(144, 144), [-1_920, 10, -720, 910]),
        Some(DpiChange {
            scale: 1.5,
            window: Some(WindowRect {
                left_px: -1_920,
                top_px: 10,
                width_px: 1_200,
                height_px: 900,
            }),
        })
    );
}

#[test]
fn a_dpi_out_of_range_is_refused() {
    for dpi in [0, 23, 1_537, u16::MAX] {
        assert_eq!(
            dpi_change(WM_DPICHANGED, words(dpi, dpi), [0, 0, 800, 600]),
            None
        );
    }
    let scale = |dpi| dpi_change(WM_DPICHANGED, words(dpi, dpi), [0; 4]).map(|c| c.scale);
    assert_eq!((scale(24), scale(1_536)), (Some(0.25), Some(16.0)));
}

#[test]
fn two_different_dpis_are_refused() {
    assert_eq!(
        dpi_change(WM_DPICHANGED, words(96, 144), [0, 0, 800, 600]),
        None
    );
}

#[test]
fn a_bad_rect_keeps_the_new_scale() {
    let rects = [
        [0, 0, 0, 600],
        [0, 0, 800, 0],
        [800, 0, 0, 600],
        [0, 0, 16_385, 600],
        [i32::MIN, 0, i32::MAX, 600],
    ];
    for rect in rects {
        assert_eq!(
            dpi_change(WM_DPICHANGED, words(192, 192), rect),
            Some(DpiChange {
                scale: 2.0,
                window: None
            })
        );
    }
}

#[test]
fn another_message_is_no_dpi_change() {
    for msg in [0, WM_DPICHANGED + 2, u32::MAX] {
        assert_eq!(dpi_change(msg, words(96, 96), [0, 0, 800, 600]), None);
    }
}

#[test]
fn losing_the_focus_or_activation_ends_the_input() {
    assert!(input_lost(WM_KILLFOCUS, 0));
    assert!(input_lost(WM_CANCELMODE, 0));
    // WA_INACTIVE, with the minimised flag in the high word or not.
    assert!(input_lost(WM_ACTIVATE, 0));
    assert!(input_lost(WM_ACTIVATE, words(0, 1)));
}

#[test]
fn an_activation_keeps_the_input() {
    // WA_ACTIVE and WA_CLICKACTIVE.
    assert!(!input_lost(WM_ACTIVATE, 1));
    assert!(!input_lost(WM_ACTIVATE, 2));
    assert!(!input_lost(WM_SIZE, 0));
    assert!(!input_lost(WM_DPICHANGED, 0));
}

#[test]
fn the_sessions_end_is_in_the_second_message() {
    for wparam in [0, 1] {
        let asked = session_end(WM_QUERYENDSESSION, wparam);
        assert_eq!(asked, Some(SessionEnd::Asked), "wparam {wparam}");
    }
    assert_eq!(session_end(WM_ENDSESSION, 0), Some(SessionEnd::GoesOn));
    // Any value but 0 is Windows' TRUE.
    for wparam in [1, 2, usize::MAX] {
        assert_eq!(session_end(WM_ENDSESSION, wparam), Some(SessionEnd::Ends));
    }
    assert_eq!(session_end(WM_SIZE, 1), None);
}
