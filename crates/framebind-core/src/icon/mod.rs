//! The icon element ([`BuildCx::icon`](crate::BuildCx::icon)) and the drawing it shares with
//! [`Painter::icon`](crate::Painter::icon).

use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::Scene;
use framebind_text::{IconData, TextPainter};

use crate::warnings::warn;

#[derive(Clone, Copy, Debug)]
pub(crate) struct IconContent {
    pub data: IconData,
    /// The side in dp, finite and not negative. The content box gets this size where the layout
    /// leaves it on auto.
    pub size: f32,
    pub color: Rgba,
}

/// Draws `icon` into `rect` (physical px), which is already scaled by `scale`. A refused icon
/// raises one warning. The text painter remembers it, so later frames raise none. Must run inside
/// the runtime.
pub(crate) fn draw(
    scene: &mut Scene,
    text: &mut TextPainter,
    icon: &IconData,
    rect: Rect,
    scale: f32,
    color: Rgba,
) {
    if color.3 == 0 {
        return;
    }
    if let Some(problem) = text.draw_icon_scaled(scene, icon, rect, scale, color) {
        warn(problem.kind(), 1);
    }
}

#[cfg(test)]
mod tests;
