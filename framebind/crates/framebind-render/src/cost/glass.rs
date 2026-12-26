//! The glass class of the cost model: what the glass pass's model gives for a scene's glass
//! surfaces. None of it is in the drawn classes or the overdraw of [`FrameCost`], which hold each
//! surface that is drawn as its fallback quad as that quad.

use super::{FrameCost, View, area};
use crate::glass::{deepest_level, rung_level};
use crate::scene::{glass_reach, glass_reads, glass_visible};

/// What a frame's glass surfaces cost as the glass pass draws them: the backdrop drawn again under each
/// surface's reach, at the surface's own size, and shrunk to half of it, the blur's passes over that, and
/// the composite over the surface. Areas are continuous, in square physical pixels, as the rest of the
/// [model](crate::cost) counts them; the half-size ones are in half-size pixels.
///
/// New fields may be added, so outside this crate a value is made with [`GlassCost::new`] and
/// its fields are set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct GlassCost {
    /// The surfaces that run the pass: every glass surface but those drawn as their fallback
    /// only. In the report of a backend that runs the pass, those it drew as glass: a surface past one
    /// of the pass's bounds, or over a picture, is not among them.
    pub surfaces: usize,
    /// The instances drawn before each surface's layer that meet its reach: what its backdrop
    /// draws again, summed over the surfaces. An earlier glass surface counts, as the fallback
    /// it draws there; a picture does not, as the glass plan leaves it out of every backdrop. An instance counts once for a surface,
    /// though one that lies across two strips of its page is drawn in both.
    pub backdrop_instances: usize,
    /// The area of each surface's reach on the surface (its visible part grown by the blur's
    /// reach and the lens), at half size: a quarter of it, summed over the surfaces. The pass that shrinks
    /// the backdrop writes it; the backdrop itself is drawn over four times as much.
    pub backdrop_area_px: f64,
    /// The area every pass of each surface's blur writes, at its level's size (each level a
    /// quarter of the one above it), summed over the passes and the surfaces: the passes down to
    /// the deepest level it needs, and one up to each blur it reads.
    pub blur_area_px: f64,
    /// The area each surface composites: its bounds inside its clip and the surface.
    pub composite_area_px: f64,
    /// The surfaces whose backdrop matched the last drawn frame's and were not blurred again, from a
    /// backend that runs the pass. Always 0 from [`Scene::cost`](crate::scene::Scene::cost), which
    /// sees one scene.
    pub reused: usize,
}

impl GlassCost {
    /// A cost of nothing: every count and area 0.
    pub const fn new() -> Self {
        Self {
            surfaces: 0,
            backdrop_instances: 0,
            backdrop_area_px: 0.0,
            blur_area_px: 0.0,
            composite_area_px: 0.0,
            reused: 0,
        }
    }
}

/// The area the blur of a surface that reads `rungs` writes over a half-size backdrop of area `half`:
/// its passes down write levels 1 to the deepest it needs and its passes up a rung each, level `n` a
/// quarter of level `n - 1`. 0 for a surface that reads its half-size backdrop as it is.
fn blur_area(half: f64, rungs: u8) -> f64 {
    let level = |n: u8| half / 4f64.powi(i32::from(n));
    let deepest = deepest_level(rungs);
    let down: f64 = (1..=deepest).map(level).sum();
    let read = (1..=deepest).filter(|rung| rungs & (1 << rung) != 0);
    let up: f64 = read.map(|rung| level(rung_level(rung))).sum();
    down + up
}

impl FrameCost {
    /// Adds glass surface `i` of the scene to [`FrameCost::glass`].
    pub(super) fn add_glass(&mut self, i: usize, view: View) {
        let scene = view.scene;
        let c = &scene.glass[i];
        if c.item.fallback_only {
            return;
        }
        let reach = glass_reach(c);
        let half = area(reach.intersect(view.screen)) / 4.0;
        let glass = &mut self.glass;
        glass.surfaces += 1;
        glass.backdrop_instances += scene.glass_backdrop_instances(i, reach);
        glass.backdrop_area_px += half;
        glass.blur_area_px += blur_area(half, glass_reads(&c.item).rungs());
        glass.composite_area_px += area(glass_visible(c).intersect(view.screen));
    }
}
