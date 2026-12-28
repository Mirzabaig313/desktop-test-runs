//! Turns a window's configure into a checked viewport.

use super::UNSCALED;
use crate::host::viewport::{Viewport, viewport_from_window};

/// The width of a new window when the OS leaves it to the app.
pub const DEFAULT_WIDTH_DP: i32 = 1024;

/// The height of a new window when the OS leaves it to the app.
pub const DEFAULT_HEIGHT_DP: i32 = 720;

/// A window's size, scale and state: Wayland's `xdg_toplevel.configure`, or the values of a Windows
/// window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Configure {
    /// The width in surface pixels. 0 leaves it to the app.
    pub width: i32,
    /// The height in surface pixels. 0 leaves it to the app.
    pub height: i32,
    /// Physical pixels per dp. The window keeps its size if this is invalid.
    pub scale: f32,
    /// The window is suspended, so it draws nothing and asks for no tick.
    pub suspended: bool,
}

impl Default for Configure {
    /// Leaves both sides to the app, at [`UNSCALED`].
    fn default() -> Configure {
        Configure {
            width: 0,
            height: 0,
            scale: UNSCALED,
            suspended: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Configured {
    Same,
    Resized(Viewport),
    /// A side or the scale is out of range. The window keeps its size.
    Refused,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WindowSize {
    last: Option<Viewport>,
}

impl WindowSize {
    pub(crate) fn last(&self) -> Option<Viewport> {
        self.last
    }

    /// Applies a configure in surface pixels. A side of 0 keeps the last size, or takes the
    /// default. Does not allocate.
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

/// A scale that is not a number gives a size that `viewport_from_window` refuses.
fn default_px(dp: i32, scale: f32) -> i32 {
    // Saturates, and NaN becomes 0.
    (dp as f32 * scale).round() as i32
}

#[cfg(test)]
mod tests;
