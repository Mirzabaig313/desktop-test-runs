//! The checked step from a window's configure to its size: the two sides and the scale the shell
//! reads from the OS, each side 0 when the OS leaves it to the app, become the viewport through
//! `framebind_host::host::viewport::viewport_from_window`, which refuses a negative side, a side
//! past `MAX_SURFACE_SIDE_PX` and a bad scale (guideline 38).

use super::UNSCALED;
use crate::host::viewport::{Viewport, viewport_from_window};

/// The width a window opens at when the OS leaves it to the app (desktop spec §12).
pub(crate) const DEFAULT_WIDTH_DP: i32 = 1024;

/// The height a window opens at when the OS leaves it to the app.
pub(crate) const DEFAULT_HEIGHT_DP: i32 = 720;

/// What one configure of the window asks for, as the driver takes it: Wayland's
/// `xdg_toplevel.configure`, or the size, scale and state a Windows window has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Configure {
    /// The width in surface pixels, 0 when the OS leaves it to the app.
    pub width: i32,
    /// The height, as the width.
    pub height: i32,
    /// Physical pixels per dp; a value `viewport_from_window` refuses keeps the window's size.
    pub scale: f32,
    /// The window is suspended: nothing repaints it, so it draws nothing and asks for no tick.
    pub suspended: bool,
}

impl Default for Configure {
    /// Both sides left to the app, [`UNSCALED`], shown.
    fn default() -> Configure {
        Configure {
            width: 0,
            height: 0,
            scale: UNSCALED,
            suspended: false,
        }
    }
}

/// What a configure did to the window's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Configured {
    /// The size the window has: nothing to change.
    Same,
    /// A new size, checked.
    Resized(Viewport),
    /// A side or the scale is out of range: the window keeps its size.
    Refused,
}

/// The window's last accepted size.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WindowSize {
    last: Option<Viewport>,
}

impl WindowSize {
    /// The last size accepted, `None` before any.
    pub(crate) fn last(&self) -> Option<Viewport> {
        self.last
    }

    /// The size for a configure of `width` by `height` surface pixels at `scale` physical
    /// pixels per dp. A side of 0 keeps that side of the last size, or takes the default's
    /// before any. No heap operation.
    pub(crate) fn configure(&mut self, width: i32, height: i32, scale: f32) -> Configured {
        let side = |given: i32, last: Option<u32>, default_dp: i32| {
            if given != 0 {
                return given;
            }
            last.and_then(|px| i32::try_from(px).ok())
                .unwrap_or_else(|| default_px(default_dp, scale))
        };
        let width = side(width, self.last.map(|v| v.width_px), DEFAULT_WIDTH_DP);
        let height = side(height, self.last.map(|v| v.height_px), DEFAULT_HEIGHT_DP);
        let Some(viewport) = viewport_from_window(width, height, scale) else {
            return Configured::Refused;
        };
        if self.last == Some(viewport) {
            return Configured::Same;
        }
        self.last = Some(viewport);
        Configured::Resized(viewport)
    }
}

/// `dp` at `scale`, in whole pixels; a scale that is not a number gives a size the viewport
/// step refuses.
fn default_px(dp: i32, scale: f32) -> i32 {
    // `as` saturates, and NaN becomes 0, which the viewport step refuses.
    (dp as f32 * scale).round() as i32
}

#[cfg(test)]
mod tests;
