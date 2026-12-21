//! The wheel messages (`WM_MOUSEWHEEL`, `WM_MOUSEHWHEEL`): one scroll step for each, in pixels
//! through the user's wheel setting.

use std::ops::RangeInclusive;

use framebind_core::{ScrollInput, ScrollInputPhase};
use framebind_host::host::viewport::{MAX_DISPLAY_SCALE, MIN_DISPLAY_SCALE};

use super::{ScreenPoint, high_word};

pub(crate) const WM_MOUSEWHEEL: u32 = 0x020A;
pub(crate) const WM_MOUSEHWHEEL: u32 = 0x020E;

/// The delta of one notch. A high-resolution wheel and a touchpad send parts of it.
const WHEEL_DELTA: f32 = 120.0;

/// The wheel setting that scrolls a page a notch.
pub(crate) const WHEEL_PAGESCROLL: u32 = u32::MAX;

/// How far one line of the wheel setting scrolls (desktop spec §7.3).
const LINE_DP: f32 = 16.0;

/// One decoded wheel message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WheelMessage {
    /// The wheel was tilted (or a horizontal one turned), not turned.
    horizontal: bool,
    /// How far, 120 a notch: positive away from the user, or to the right.
    delta: i16,
    /// Where the pointer is.
    at: ScreenPoint,
}

/// What turns a wheel's notches into pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WheelSettings {
    /// The lines a notch scrolls (`SPI_GETWHEELSCROLLLINES`), or for a horizontal wheel the
    /// characters (`SPI_GETWHEELSCROLLCHARS`); [`WHEEL_PAGESCROLL`] is a page.
    pub(crate) units: u32,
    /// The client area's side along the scroll, in pixels: the most a notch scrolls.
    pub(crate) page_px: f32,
    /// Physical pixels per dp.
    pub(crate) scale: f32,
}

/// Decodes one wheel message; `None` for any other.
pub(crate) fn wheel(msg: u32, wparam: usize, lparam: isize) -> Option<WheelMessage> {
    let horizontal = match msg {
        WM_MOUSEWHEEL => false,
        WM_MOUSEHWHEEL => true,
        _ => return None,
    };
    Some(WheelMessage {
        horizontal,
        delta: high_word(wparam).cast_signed(),
        at: ScreenPoint::from_lparam(lparam),
    })
}

impl WheelMessage {
    /// A wheel's turn of `delta` (120 a notch), where the pointer is `at`: what a pointer wheel
    /// message's own record says, or an old wheel message with the position Windows kept for it.
    pub(crate) const fn new(horizontal: bool, delta: i16, at: ScreenPoint) -> WheelMessage {
        WheelMessage {
            horizontal,
            delta,
            at,
        }
    }

    /// Whether the wheel was tilted, or a horizontal one turned.
    pub(crate) fn is_horizontal(self) -> bool {
        self.horizontal
    }

    /// How far, 120 a notch.
    pub(crate) fn delta(self) -> i16 {
        self.delta
    }

    /// The scroll step for the app, over a client area whose corner is at `origin` on the
    /// screen; `None` when it moves nothing or a setting is out of range.
    ///
    /// A `ScrollInput`'s deltas are the content's movement: turning the wheel away from the user
    /// moves the content down, and tilting it right moves the content left.
    pub(crate) fn scroll(
        self,
        settings: WheelSettings,
        origin: ScreenPoint,
        time_ns: i64,
    ) -> Option<ScrollInput> {
        const SCALES: RangeInclusive<f32> = MIN_DISPLAY_SCALE..=MAX_DISPLAY_SCALE;
        let WheelSettings {
            units,
            page_px,
            scale,
        } = settings;
        if !SCALES.contains(&scale) || !page_px.is_finite() || page_px <= 0.0 {
            return None;
        }
        let notch_px = if units == WHEEL_PAGESCROLL {
            page_px
        } else {
            (units as f32 * LINE_DP * scale).min(page_px)
        };
        let moved_px = f32::from(self.delta) / WHEEL_DELTA * notch_px;
        if moved_px == 0.0 {
            return None;
        }
        let (dx_px, dy_px) = if self.horizontal {
            (-moved_px, 0.0)
        } else {
            (0.0, moved_px)
        };
        let (x_px, y_px) = self.at.in_client(origin);
        Some(ScrollInput::new(
            x_px,
            y_px,
            dx_px,
            dy_px,
            time_ns,
            ScrollInputPhase::Step,
        ))
    }
}
