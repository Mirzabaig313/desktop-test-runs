//! The glass pass: what the shared code plans for it. Here, the ladder of blurs a surface reads its
//! backdrop at ([`levels`]): the scene places a glass surface by its reads' reach
//! (`scene::Scene::push_glass`) and the cost model prices its passes.
//!
//! The rest is read in builds with the `glass` feature: the draw plan's glass plan
//! (`draw_plan/glass/mod.rs`) reads the passes and the deepest level, and the Metal backend's pass
//! (`metal/glass/`) and the reference's (`testing/reference/glass/`) the level sizes; the taps are in
//! the blur's shaders too, and the reference reads them here.

mod levels;

// The glass plan steps through the passes; the reference and Metal size their textures by the levels.
#[cfg(any(test, feature = "glass"))]
pub(crate) use self::levels::{DEEPEST_LEVEL, Pass, least_place_side, level_region, level_size};
pub(crate) use self::levels::{deepest_level, ladder_place, read_reach_px, rung_level, rungs_read};

#[cfg(test)]
mod tests;
