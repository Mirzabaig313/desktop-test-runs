//! Icons in the element tree: the icon element ([`BuildCx::icon`](crate::BuildCx::icon)) and
//! [`Painter::icon`](crate::Painter::icon) both draw through [`draw`], which hands the icon to
//! the text painter (it rasterises the outline once per size into the glyph atlas and pushes a
//! tinted mask quad, as for a glyph) and turns a refused icon into one warning.

use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::Scene;
use framebind_text::{IconData, TextPainter};

use crate::warnings::warn;

/// An icon element's content: the icon, its size, and its colour as the binding last gave it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IconContent {
    pub data: IconData,
    /// The icon's side in dp, finite and not negative: the content box's width and height
    /// where the layout leaves them on auto (see `Tree::set_layout`).
    pub size: f32,
    pub color: Rgba,
}

/// Draws `icon` in `color` into `rect` (physical px; see
/// [`TextPainter::draw_icon_scaled`](framebind_text::TextPainter::draw_icon_scaled), with `scale`
/// the factor `rect` is drawn larger or smaller by; 1 for none). A colour with no alpha draws
/// nothing. A refused icon raises one warning of its problem's kind; the painter remembers it
/// per icon, so neither the next frames nor other sizes raise it again. Runs inside the paint
/// walk, in the runtime.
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
