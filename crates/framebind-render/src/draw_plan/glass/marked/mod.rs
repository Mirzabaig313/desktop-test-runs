//! Detects a glass surface that must now draw its fallback, so that the backend releases the
//! targets that may hold what it showed before.
//!
//! A scene does not identify its surfaces, so frames are compared by what they show. One case is
//! missed: in a single frame a marked surface goes and another marked one takes its place in the
//! list, with the other surfaces or its bounds unchanged. A secret picture is also missed when its
//! layer is past a limit before the picture is reached. The targets then stay until they are idle
//! or purged, but nothing reads them.

use super::GlassPlan;
use crate::geometry::Rect;
use crate::hash::fnv1a_64;
use crate::scene::Scene;

/// The glass surfaces of a frame, as hashes. A marked one must draw its fallback, because of
/// [`Glass::fallback_only`](crate::scene::Glass::fallback_only) or a secret picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MarkedSurfaces {
    /// The bounds of the surfaces that are not marked.
    glass: u64,
    /// The bounds of the marked surfaces.
    marked: u64,
    /// The number of surfaces and the index of each marked one. 0 when none is marked.
    places: u64,
}

impl MarkedSurfaces {
    /// `plan` must be the plan of `scene`.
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

    /// Whether a surface that was glass in `last` may be marked now. Moving only the marked
    /// surfaces, or only the others, does not count.
    pub(crate) fn turned_since(self, last: Self) -> bool {
        self.places != 0
            && (self.places != last.places
                || (self.marked != last.marked && self.glass != last.glass))
    }
}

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
