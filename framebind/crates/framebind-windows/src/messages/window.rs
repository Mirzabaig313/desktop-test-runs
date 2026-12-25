//! The size and DPI messages (`WM_SIZE`, `WM_DPICHANGED`), and those that end the input
//! (`WM_KILLFOCUS`, `WM_ACTIVATE`, `WM_CANCELMODE`) or are about the session's end
//! (`WM_QUERYENDSESSION`, `WM_ENDSESSION`).

use std::ops::RangeInclusive;

use framebind_host::host::viewport::{MAX_DISPLAY_SCALE, MAX_SURFACE_SIDE_PX, MIN_DISPLAY_SCALE};

use super::{high_word, low_word};

pub(crate) const WM_SIZE: u32 = 0x0005;
pub(crate) const WM_DPICHANGED: u32 = 0x02E0;
pub(crate) const WM_ACTIVATE: u32 = 0x0006;
pub(crate) const WM_KILLFOCUS: u32 = 0x0008;
pub(crate) const WM_CANCELMODE: u32 = 0x001F;
pub(crate) const WM_QUERYENDSESSION: u32 = 0x0011;
pub(crate) const WM_ENDSESSION: u32 = 0x0016;

/// `WM_ACTIVATE`'s `wparam` low word for a window that is deactivated.
const WA_INACTIVE: u16 = 0;

/// `WM_SIZE`'s `wparam`. `SIZE_MAXSHOW` (3) and `SIZE_MAXHIDE` (4) are about another window.
const SIZE_RESTORED: usize = 0;
const SIZE_MINIMIZED: usize = 1;
const SIZE_MAXIMIZED: usize = 2;

/// The DPI of a scale of 1.
const USER_DEFAULT_SCREEN_DPI: f32 = 96.0;

/// What a size message says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeChange {
    /// The window is minimised; its size is kept.
    Minimized,
    /// The client area's size in physical pixels, each side 0 to 65,535. It passes
    /// `viewport_from_window` before it reaches the app, which refuses a side of 0 and one past
    /// the surface's bound.
    Sized { width_px: i32, height_px: i32 },
}

/// Decodes one size message; `None` for any other, and for a kind that is not about this
/// window.
pub(crate) fn size(msg: u32, wparam: usize, lparam: isize) -> Option<SizeChange> {
    if msg != WM_SIZE {
        return None;
    }
    match wparam {
        SIZE_MINIMIZED => Some(SizeChange::Minimized),
        SIZE_RESTORED | SIZE_MAXIMIZED => {
            let sides = lparam.cast_unsigned();
            Some(SizeChange::Sized {
                width_px: i32::from(low_word(sides)),
                height_px: i32::from(high_word(sides)),
            })
        }
        _ => None,
    }
}

/// A window's place on the screen, its frame included, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowRect {
    pub(crate) left_px: i32,
    pub(crate) top_px: i32,
    /// 1 to `MAX_SURFACE_SIDE_PX`, as `height_px`.
    pub(crate) width_px: i32,
    pub(crate) height_px: i32,
}

/// What a DPI message says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DpiChange {
    /// The new scale, physical pixels per dp.
    pub(crate) scale: f32,
    /// Where Windows suggests the window goes, or `None` when the suggestion is out of range:
    /// the window then stays where it is and still takes the scale.
    pub(crate) window: Option<WindowRect>,
}

/// Decodes one DPI message; `None` for any other, for a DPI out of range, and for two DPIs that
/// differ, which Windows does not send.
///
/// The message's `lparam` is the address of a `RECT`, so the shell reads it and passes its
/// `suggested` left, top, right and bottom: this crate's decoders follow no pointer.
pub(crate) fn dpi_change(msg: u32, wparam: usize, suggested: [i32; 4]) -> Option<DpiChange> {
    let (dpi_x, dpi_y) = (low_word(wparam), high_word(wparam));
    if msg != WM_DPICHANGED || dpi_x != dpi_y {
        return None;
    }
    Some(DpiChange {
        scale: scale_of_dpi(u32::from(dpi_x))?,
        window: window_rect(suggested),
    })
}

/// The scale of a DPI (`GetDpiForWindow`'s, or a DPI message's), or `None` outside the range of
/// a display's scale.
pub(crate) fn scale_of_dpi(dpi: u32) -> Option<f32> {
    const SCALES: RangeInclusive<f32> = MIN_DISPLAY_SCALE..=MAX_DISPLAY_SCALE;
    let scale = dpi as f32 / USER_DEFAULT_SCREEN_DPI;
    SCALES.contains(&scale).then_some(scale)
}

fn window_rect([left, top, right, bottom]: [i32; 4]) -> Option<WindowRect> {
    let side = |from: i32, to: i32| {
        let side = to.checked_sub(from)?;
        let in_range = u32::try_from(side).is_ok_and(|px| (1..=MAX_SURFACE_SIDE_PX).contains(&px));
        in_range.then_some(side)
    };
    Some(WindowRect {
        left_px: left,
        top_px: top,
        width_px: side(left, right)?,
        height_px: side(top, bottom)?,
    })
}

/// What the user's session does: a log-off, a shutdown or a restart, and the Restart Manager that
/// closes the apps whose files it replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionEnd {
    /// Windows asks whether it may end. Any app can still refuse.
    Asked,
    /// It ends: Windows can end the process as soon as every app has answered the message.
    Ends,
    /// It goes on: an app refused.
    GoesOn,
}

/// What `WM_QUERYENDSESSION` and `WM_ENDSESSION` say. Whether the session ends is the `wparam` of
/// the second one, any value but 0; the reason, in the `lparam`, changes nothing here.
pub(crate) fn session_end(msg: u32, wparam: usize) -> Option<SessionEnd> {
    match (msg, wparam) {
        (WM_QUERYENDSESSION, _) => Some(SessionEnd::Asked),
        (WM_ENDSESSION, 0) => Some(SessionEnd::GoesOn),
        (WM_ENDSESSION, _) => Some(SessionEnd::Ends),
        _ => None,
    }
}

/// Whether a message ends what is open of the input, with no lift and no release to come: the
/// window lost the keyboard focus (`WM_KILLFOCUS`) or was deactivated (`WM_ACTIVATE` with
/// `WA_INACTIVE`), or a modal loop of Windows' own begins (`WM_CANCELMODE`: the window menu, a
/// move or a resize of the window). Minimising and the session lock end it through the move to
/// the background.
pub(crate) fn input_lost(msg: u32, wparam: usize) -> bool {
    match msg {
        WM_KILLFOCUS | WM_CANCELMODE => true,
        WM_ACTIVATE => low_word(wparam) == WA_INACTIVE,
        _ => false,
    }
}
