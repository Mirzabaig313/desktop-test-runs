//! The size and scale of the window's drawing area, from the numbers of its messages to the one
//! event its client gets.

use framebind_host::host::viewport::{Viewport, viewport_from_window};

use crate::messages::window::scale_of_dpi;

/// The size a window opens at (desktop spec §12), in dp: the drawing area, without the frame.
const DEFAULT_WIDTH_DP: f32 = 1024.0;
const DEFAULT_HEIGHT_DP: f32 = 720.0;

/// The scale of a window whose DPI is out of range.
const UNSCALED: f32 = 1.0;

/// What the window's size and scale are, and what its client was told.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sizing {
    scale: f32,
    /// The sides in pixels, not checked; `None` before the first.
    client_px: Option<(i32, i32)>,
    told: Option<Viewport>,
}

impl Sizing {
    /// A window on a display of `dpi`, with no size so far.
    pub(crate) fn new(dpi: u32) -> Sizing {
        Sizing {
            scale: scale_of_dpi(dpi).unwrap_or(UNSCALED),
            client_px: None,
            told: None,
        }
    }

    /// The drawing area has this size now.
    pub(crate) fn resized(&mut self, width_px: i32, height_px: i32) {
        self.client_px = Some((width_px, height_px));
    }

    /// The window has this scale now, one [`scale_of_dpi`] let through.
    pub(crate) fn rescaled(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// The size and scale the client was told last.
    pub(crate) fn told(&self) -> Option<Viewport> {
        self.told
    }

    /// The size and scale to tell the client, once: `None` when it knows them, before the first
    /// size, and for a size out of range, which the client never learns of.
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

/// The drawing area a window opens at, in pixels, on a display of `dpi`.
pub(crate) fn default_client_px(dpi: u32) -> (i32, i32) {
    let scale = scale_of_dpi(dpi).unwrap_or(UNSCALED);
    let px = |dp: f32| (dp * scale).round() as i32;
    (px(DEFAULT_WIDTH_DP), px(DEFAULT_HEIGHT_DP))
}
