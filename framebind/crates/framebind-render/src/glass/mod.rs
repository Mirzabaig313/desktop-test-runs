//! The glass pass: what the shared code plans for it. Here, the ladder of blurs a surface reads its
//! backdrop at ([`levels`]): the scene places a glass surface by its reads' reach
//! (`scene::Scene::push_glass`) and the cost model prices its passes.
//!
//! The rest is read in builds with the `glass` feature: the draw plan's glass plan
//! (`draw_plan/glass/mod.rs`) reads the passes and the deepest level, and the backends' passes
//! (`metal/glass/`, `vulkan/glass/`) and the reference's (`testing/reference/glass/`) the level sizes; the taps are in
//! the blur's shaders too, and the reference reads them here. [`session`] says whether a backend draws
//! glass at all: a GPU that is too weak, or a pass over its budget, ends it for the session.

#[cfg(any(test, feature = "glass", target_vendor = "apple"))]
use std::time::Instant;

mod levels;
#[cfg(any(test, feature = "glass"))]
#[cfg_attr(
    not(any(test, target_vendor = "apple")),
    expect(
        dead_code,
        reason = "the floor in Metal's GPU families is Metal's alone"
    )
)]
pub(crate) mod session;

// The glass plan steps through the passes; the reference and the backends size their textures by the levels.
#[cfg(any(test, feature = "glass"))]
pub(crate) use self::levels::{DEEPEST_LEVEL, Pass, least_place_side, level_region, level_size};
pub(crate) use self::levels::{deepest_level, ladder_place, read_reach_px, rung_level, rungs_read};

// Metal's frame report reads it in a build with no glass too.
#[cfg(any(test, feature = "glass", target_vendor = "apple"))]
/// The glass work of one drawn frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlassTime {
    /// When the frame was drawn, on the CPU.
    pub(crate) drawn: Instant,
    /// How long the work took the GPU.
    pub(crate) gpu_ns: u64,
}

#[cfg(test)]
mod tests;
