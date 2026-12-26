//! The picture primitive: pixels from a texture slot, with rounded corners and an opacity.

use super::{Clipped, Kind, Scene};
use crate::backend::TextureSlot;
use crate::geometry::Rect;

/// A picture: the texels of `uv` in the slot `texture`, drawn across `bounds` with rounded
/// corners and faded by `opacity`. Everything is in physical pixels, `uv` in the slot's texels.
pub struct Picture {
    /// Where it is drawn.
    pub bounds: Rect,
    /// The source rectangle in the slot's texels: the fit's crop.
    pub uv: Rect,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// 0 is transparent, 255 opaque.
    pub opacity: u8,
    /// The slot the pixels live in.
    pub texture: TextureSlot,
    /// How many times the slot's pixels have been uploaded: a new value tells partial redraw
    /// the picture changed though nothing else of it did.
    pub generation: u32,
    /// The slot's picture has no alpha: every texel is opaque.
    pub opaque: bool,
    /// The picture is a secret: a glass surface that would show it is drawn as its fallback, on every
    /// backend, also where [`Glass::fallback_only`](super::Glass::fallback_only) does not say so. It
    /// changes no pixel of the picture itself.
    pub secret: bool,
}

// The flags lie in one word with `opacity`: a scene holds one of these for each picture.
const _: () = assert!(size_of::<Picture>() == 60);

/// Whether every value is finite.
fn finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

impl Scene {
    /// Adds a picture under the current clip, after the quads of its layer: a card's
    /// background draws under its cover picture. It is dropped, drawing nothing, when a value of
    /// its bounds, `uv` or radii is not finite, when `uv` has a width or height of 0 or less,
    /// when its slot is at or past [`MAX_PICTURE_TEXTURES`](crate::backend::MAX_PICTURE_TEXTURES),
    /// or when it lies wholly outside the clip or has no area.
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
