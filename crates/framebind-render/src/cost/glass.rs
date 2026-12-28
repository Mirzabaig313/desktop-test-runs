//! The glass part of the cost model.

use super::{FrameCost, View, area};
use crate::glass::{deepest_level, rung_level};
use crate::scene::{glass_reach, glass_reads, glass_visible};

/// What the glass pass costs: drawing the backdrop again under each surface, shrinking and blurring
/// it, and drawing the surface. Areas are in square pixels of the texture that is written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct GlassCost {
    /// The surfaces that run the pass: all but those drawn as their fallback only. In a backend's
    /// report, those it drew as glass.
    pub surfaces: usize,
    /// The instances drawn again for the backdrops, counted once per surface. Pictures count even
    /// when they have no texture.
    pub backdrop_instances: usize,
    /// The area of the half-size backdrops: a quarter of what each surface can sample. The backdrop
    /// itself is drawn at full size.
    pub backdrop_area_px: f64,
    /// The area that all blur passes write.
    pub blur_area_px: f64,
    /// The area of the surfaces themselves, inside their clip.
    pub composite_area_px: f64,
    /// The surfaces that kept the blur of the last frame. Always 0 from
    /// [`Scene::cost`](crate::scene::Scene::cost), which sees a single frame.
    pub reused: usize,
}

impl GlassCost {
    /// A cost with every count and area 0.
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

/// The area the blur writes for a surface that reads `rungs`, over a half-size backdrop of area
/// `half`. Each level has a quarter of the area of the one above.
fn blur_area(half: f64, rungs: u8) -> f64 {
    let level = |n: u8| half / 4f64.powi(i32::from(n));
    let deepest = deepest_level(rungs);
    let down: f64 = (1..=deepest).map(level).sum();
    let read = (1..=deepest).filter(|rung| rungs & (1 << rung) != 0);
    let up: f64 = read.map(|rung| level(rung_level(rung))).sum();
    down + up
}

impl FrameCost {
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
