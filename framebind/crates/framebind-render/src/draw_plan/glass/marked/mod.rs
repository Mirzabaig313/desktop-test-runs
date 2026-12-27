//! Which glass surfaces of a frame may show what lies under them and which are marked to draw their
//! fallback only, and whether one of the first became one of the second.
//!
//! The paint walk marks a surface over a secret
//! ([`Glass::fallback_only`](crate::scene::Glass::fallback_only)), the glass plan one over a secret picture
//! ([`GlassPlan::is_over_secret`]), and a backend then lets go of every
//! target that may hold what the surface showed before. A scene names no surface, so two frames are
//! compared by what they do show: how many surfaces there are, which places of the scene's list are
//! marked, and the bounds. Another count or another marked place lets the targets go, whatever the
//! bounds: a sheet that closed and opened again over a secret, a bar that fades out over one under its
//! successor and two stacked surfaces that swap all have bounds the last frame had. While both stay, a
//! marked surface alone may move (a sheet over a secret that slides), and so may the others alone.
//!
//! One case cannot be told, as nothing in the scene differs from such a move: in a single frame a marked
//! surface goes and another takes its place in the list, marked too, while the other surfaces stay; or
//! it takes its bounds too, whatever the others do. The targets then stay as long as any others do: until
//! they are idle, or a purge. No surface shows them, since a marked one draws its fallback and a target
//! is read only under the key of the backdrop it was drawn for.
//!
//! Nor is a surface over a secret picture told when its layer is past its bounds
//! ([`GlassLayer::full`](super::GlassLayer)) before the plan meets the picture, and the walk did not mark it.
//! The layer is solid then and its key is gone, so nothing shows its old target, which stays until it is idle,
//! or a purge.

use super::GlassPlan;
use crate::geometry::Rect;
use crate::hash::fnv1a_64;
use crate::scene::Scene;

/// The glass surfaces of one frame's scene, as three hashes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MarkedSurfaces {
    /// Those that are not marked: their bounds, in the scene's order.
    glass: u64,
    /// Those that are: their bounds, in the scene's order.
    marked: u64,
    /// How many surfaces the scene has and each marked one's place in its list. 0 when none is marked.
    places: u64,
}

impl MarkedSurfaces {
    /// The surfaces of `scene`, which `plan` planned last. Allocates nothing.
    pub(crate) fn of(scene: &Scene, plan: &GlassPlan) -> Self {
        let mut surfaces = Self::default();
        for (place, surface) in scene.glass.iter().enumerate() {
            let Rect { x, y, w, h } = surface.item.bounds;
            let bounds = [x, y, w, h].map(f32::to_bits);
            if surface.item.fallback_only || plan.is_over_secret(place) {
                let count = scene.glass.len() as u32;
                surfaces.places = chained(surfaces.places, [count, place as u32], [0; 4]);
                surfaces.marked = chained(surfaces.marked, [0; 2], bounds);
            } else {
                surfaces.glass = chained(surfaces.glass, [0; 2], bounds);
            }
        }
        surfaces
    }

    /// Whether a surface that was glass up to the frame of `last` may be marked in this one: some surface
    /// is marked, and the count or the marked places are not the last frame's, or else neither the marked
    /// surfaces nor the others have the bounds they had.
    pub(crate) fn turned_since(self, last: Self) -> bool {
        self.places != 0
            && (self.places != last.places
                || (self.marked != last.marked && self.glass != last.glass))
    }
}

/// `hash` chained with a surface's numbers.
fn chained(hash: u64, numbers: [u32; 2], bounds: [u32; 4]) -> u64 {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&hash.to_le_bytes());
    for (at, word) in numbers.into_iter().chain(bounds).enumerate() {
        bytes[8 + 4 * at..12 + 4 * at].copy_from_slice(&word.to_le_bytes());
    }
    fnv1a_64(&bytes)
}

#[cfg(test)]
mod tests;
