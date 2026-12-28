//! The picture primitive.

use super::{Clipped, Kind, Scene};
use crate::backend::TextureSlot;
use crate::geometry::Rect;

/// The texels `uv` of a picture slot, drawn across `bounds` with rounded corners. Everything is in
/// physical pixels but `uv`.
pub struct Picture {
    /// Where it is drawn.
    pub bounds: Rect,
    /// The source rectangle in the slot's texels.
    pub uv: Rect,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// 0 is transparent, 255 opaque.
    pub opacity: u8,
    /// The slot that holds the pixels.
    pub texture: TextureSlot,
    /// How often the slot was filled. A new value tells partial redraw that the pixels changed.
    pub generation: u32,
    /// Whether every texel has full alpha.
    pub opaque: bool,
    /// Whether glass over the picture must draw its fallback, so the picture never shows through
    /// it.
    pub secret: bool,
}

// A scene holds one of these per picture.
const _: () = assert!(size_of::<Picture>() == 60);

fn finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

impl Scene {
    /// Adds a picture under the current clip, drawn after the quads of its layer.
    ///
    /// Drops one with a non-finite value in its shape, an empty `uv`, a slot at or past
    /// [`MAX_PICTURE_TEXTURES`](crate::backend::MAX_PICTURE_TEXTURES), or nothing inside the clip.
    pub fn push_picture(&mut self, p: Picture) {
        let shape = [
            p.bounds.x, p.bounds.y, p.bounds.w, p.bounds.h, p.uv.x, p.uv.y, p.uv.w, p.uv.h,
        ];
        if !finite(&shape) || !finite(&p.radii) || p.uv.w <= 0.0 || p.uv.h <= 0.0 {
            return;
        }
        if !p.texture.exists() {
            return;
        }
        if let Some(clip) = self.place(Kind::Picture, p.bounds) {
            self.pictures.push(Clipped {
                item: p,
                clip,
                darken: self.darken,
            });
        }
    }
}
