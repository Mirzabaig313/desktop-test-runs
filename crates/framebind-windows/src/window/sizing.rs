//! The size and scale of the window's drawing area.

use framebind_host::host::viewport::{Viewport, viewport_from_window};

use crate::messages::window::scale_of_dpi;

/// The drawing area of a new window, without the frame.
const DEFAULT_WIDTH_DP: f32 = 1024.0;
const DEFAULT_HEIGHT_DP: f32 = 720.0;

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

/// The drawing area of a new window, in pixels.
pub(crate) fn default_client_px(dpi: u32) -> (i32, i32) {
    let scale = scale_of_dpi(dpi).unwrap_or(UNSCALED);
    let px = |dp: f32| (dp * scale).round() as i32;
    (px(DEFAULT_WIDTH_DP), px(DEFAULT_HEIGHT_DP))
}
