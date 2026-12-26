//! Where the pictures of a scene lie, for the glass drawn after them: no backdrop holds a picture, so a
//! surface over one draws its fallback (`mod.rs`, "Pictures").

use super::meets;
use crate::clip::PixelRect;
use crate::damage::{Region, clipped_extent, rect_reach};
use crate::geometry::Size;
use crate::scene::{Clipped, Glass, NO_CLIP, Picture, glass_reach};

/// The pictures met so far in a walk of the scene in draw order.
pub(super) struct Pictures(Region);

impl Pictures {
    pub(super) const NONE: Self = Self(Region::EMPTY);

    /// A picture is drawn on `extent` ([`picture_extent`]).
    pub(super) fn add(&mut self, extent: PixelRect) {
        self.0.add(extent);
    }

    /// Whether one of them may show in a surface of `reach` ([`reach_on`]).
    pub(super) fn meet(&self, reach: PixelRect) -> bool {
        meets(&self.0, reach)
    }
}

/// The pixels `c` can draw on a surface of `surface`: its box inside its clip, whatever its corners, its
/// opacity and its slot.
pub(super) fn picture_extent(c: &Clipped<Picture>, surface: Size) -> PixelRect {
    clipped_extent(c.clip, rect_reach(c.item.bounds), surface)
}

/// Where anything drawn on a surface of `surface` can reach a pixel of `c`.
pub(super) fn reach_on(c: &Clipped<Glass>, surface: Size) -> PixelRect {
    clipped_extent(NO_CLIP, Some(glass_reach(c)), surface)
}
