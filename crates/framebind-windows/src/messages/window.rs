//! Messages about the window's size, its DPI, the end of the input and the end of the session.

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

/// In the low word of `WM_ACTIVATE`'s `wparam`.
pub(crate) const WA_INACTIVE: u16 = 0;

/// `WM_SIZE`'s `wparam`. The other two values, `SIZE_MAXSHOW` and `SIZE_MAXHIDE`, are about another
/// window.
const SIZE_RESTORED: usize = 0;
const SIZE_MINIMIZED: usize = 1;
const SIZE_MAXIMIZED: usize = 2;

/// The DPI at a scale of 1.
const USER_DEFAULT_SCREEN_DPI: f32 = 96.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeChange {
    Minimized,
    /// The client area in physical pixels, each side 0 to 65,535. `viewport_from_window` checks it
    /// before the app gets it.
    Sized {
        width_px: i32,
        height_px: i32,
    },
}

/// `None` for another message and for a size message about another window.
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

/// The window with its frame, on the screen, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowRect {
    pub(crate) left_px: i32,
    pub(crate) top_px: i32,
    /// 1 to `MAX_SURFACE_SIDE_PX`, as is `height_px`.
    pub(crate) width_px: i32,
    pub(crate) height_px: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DpiChange {
    /// Physical pixels per dp.
    pub(crate) scale: f32,
    /// Where Windows suggests the window goes. `None` when that is out of range: the window then
    /// takes only the scale.
    pub(crate) window: Option<WindowRect>,
}

/// `suggested` is the left, top, right and bottom of the `RECT` that `lparam` points to. The shell
/// reads it, since the decoders follow no pointer. `None` for a DPI out of range, and when the two
/// DPIs differ, which Windows does not send.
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

/// `None` outside the range of a display's scale.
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

/// What happens to the user's session at a log-off or shutdown, or when the Restart Manager closes
/// the app to replace its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionEnd {
    /// Windows asks whether it may end. Any app can still refuse.
    Asked,
    /// It ends. Windows can end the process once every app has answered.
    Ends,
    /// An app refused, so it goes on.
    GoesOn,
}

pub(crate) fn session_end(msg: u32, wparam: usize) -> Option<SessionEnd> {
    match (msg, wparam) {
        (WM_QUERYENDSESSION, _) => Some(SessionEnd::Asked),
        (WM_ENDSESSION, 0) => Some(SessionEnd::GoesOn),
        (WM_ENDSESSION, _) => Some(SessionEnd::Ends),
        _ => None,
    }
}

/// Whether the message ends every press, with no release to follow: the window lost the focus or
/// was deactivated, or a modal loop of Windows begins (`WM_CANCELMODE`). Minimising and the session
/// lock end them through the move to the background.
pub(crate) fn input_lost(msg: u32, wparam: usize) -> bool {
    match msg {
        WM_KILLFOCUS | WM_CANCELMODE => true,
        WM_ACTIVATE => low_word(wparam) == WA_INACTIVE,
        _ => false,
    }
}
