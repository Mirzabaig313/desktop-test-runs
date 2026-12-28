//! The size and scale of the window's drawing area.

#[cfg(windows)]
use framebind_host::AppConfig;
#[cfg(all(test, windows))]
use framebind_host::driver::{DEFAULT_HEIGHT_DP, DEFAULT_WIDTH_DP};
use framebind_host::host::viewport::{Viewport, viewport_from_window};

use crate::messages::window::scale_of_dpi;

/// The app's sizes for its window, in dp, without the frame.
#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct AskedSizes {
    pub(crate) start: (i32, i32),
    pub(crate) smallest: Option<(i32, i32)>,
}

#[cfg(windows)]
impl AskedSizes {
    /// Those of an app that asks for nothing.
    #[cfg(test)]
    pub(crate) const UNASKED: AskedSizes = AskedSizes {
        start: (DEFAULT_WIDTH_DP, DEFAULT_HEIGHT_DP),
        smallest: None,
    };

    pub(crate) fn of(config: &AppConfig) -> AskedSizes {
        AskedSizes {
            start: signed(config.window_size_dp()),
            smallest: config.min_window_size_dp().map(signed),
        }
    }
}

/// The config holds each side to a size that fits.
#[cfg(windows)]
fn signed((width, height): (u32, u32)) -> (i32, i32) {
    (width.cast_signed(), height.cast_signed())
}

/// Used when a window's DPI is out of range.
const UNSCALED: f32 = 1.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sizing {
    scale: f32,
    /// Not checked. `None` before the first size.
    client_px: Option<(i32, i32)>,
    told: Option<Viewport>,
}

impl Sizing {
    pub(crate) fn new(dpi: u32) -> Sizing {
        Sizing {
            scale: scale_of_dpi(dpi).unwrap_or(UNSCALED),
            client_px: None,
            told: None,
        }
    }

    pub(crate) fn resized(&mut self, width_px: i32, height_px: i32) {
        self.client_px = Some((width_px, height_px));
    }

    /// `scale` has to come from [`scale_of_dpi`].
    pub(crate) fn rescaled(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// What the client was told last.
    pub(crate) fn told(&self) -> Option<Viewport> {
        self.told
    }

    /// What to tell the client now. `None` when it knows the values already, before the first size,
    /// and for a size out of range.
    pub(crate) fn take_change(&mut self) -> Option<Viewport> {
        let (width_px, height_px) = self.client_px?;
        let viewport = viewport_from_window(width_px, height_px, self.scale)?;
        if self.told == Some(viewport) {
            return None;
        }
        self.told = Some(viewport);
        Some(viewport)
    }
}

/// A drawing area in pixels.
pub(crate) fn client_px((width_dp, height_dp): (i32, i32), dpi: u32) -> (i32, i32) {
    let scale = scale_of_dpi(dpi).unwrap_or(UNSCALED);
    let px = |dp: i32| (dp as f32 * scale).round() as i32;
    (px(width_dp), px(height_dp))
}

/// The window's size, held to the screen's free area when that is known.
pub(crate) fn fitted(window_px: (i32, i32), free_px: Option<(i32, i32)>) -> (i32, i32) {
    match free_px {
        Some((width, height)) if width > 0 && height > 0 => {
            (window_px.0.min(width), window_px.1.min(height))
        }
        _ => window_px,
    }
}
