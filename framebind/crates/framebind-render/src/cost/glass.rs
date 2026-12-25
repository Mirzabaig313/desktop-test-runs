//! The glass class of the cost model: what the glass pass's model gives for a scene's glass
//! surfaces. None of it is in the drawn classes or the overdraw of [`FrameCost`], which hold each
//! surface that is drawn as its fallback quad as that quad.

use super::{FrameCost, View, area};
use crate::scene::{glass_plan, glass_reach, glass_visible};

/// What a frame's glass surfaces cost as the glass pass draws them: the backdrop redrawn at half
/// size under each surface's reach, the blur's passes over it, and the composite over the
/// surface. Areas are continuous, in square physical pixels, as the rest of the
/// [model](crate::cost) counts them; the half-size ones are in half-size pixels.
///
/// New fields may be added, so outside this crate a value is made with [`GlassCost::new`] and
/// its fields are set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct GlassCost {
    /// The surfaces that run the pass: every glass surface but those drawn as their fallback
    /// only. In the report of a backend that runs the pass, those it drew as glass: a surface past one
    /// of the pass's bounds is not among them.
    pub surfaces: usize,
    /// The instances drawn before each surface's layer that meet its reach: what its backdrop
    /// draws again, summed over the surfaces. An earlier glass surface counts, as the fallback
    /// it draws there; a picture does not, as no backend draws one.
    pub backdrop_instances: usize,
    /// The area of each surface's reach on the surface (its visible part grown by the blur's
    /// reach and the lens), at half size: a quarter of it, summed over the surfaces.
    pub backdrop_area_px: f64,
    /// The area every pass of each surface's blur writes, at its level's size (each level a
    /// quarter of the one above it), summed over the passes and the surfaces.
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

/// The area a blur of `levels` levels writes over a half-size backdrop of area `half`: its
/// passes down write levels 1 to `levels - 1` and its passes up levels `levels - 2` to 0, level
/// `n` a quarter of level `n - 1`. 0 for one level, a copy with no pass.
fn blur_area(half: f64, levels: u8) -> f64 {
    let level = |n: u8| half / 4f64.powi(i32::from(n));
    let down: f64 = (1..levels).map(level).sum();
    let up: f64 = (0..levels.saturating_sub(1)).map(level).sum();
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
        glass.blur_area_px += blur_area(half, glass_plan(&c.item).levels());
        glass.composite_area_px += area(glass_visible(c).intersect(view.screen));
    }
}
