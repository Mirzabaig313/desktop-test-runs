//! The glass pass: what the shared code plans for it. Here, the level plan of its blur
//! ([`levels`]): the scene places a glass surface by the plan's reach
//! (`scene::Scene::push_glass`) and the cost model prices its passes.
//!
//! No frame runs the glass pass. The reference's blur (`testing/reference/glass/mod.rs`) and the
//! Metal blur passes (`metal/glass.rs`, built by the tests and the `glass` feature) read the rest
//! of the plan: the taps, the passes and the level sizes. The draw plan's glass plan
//! (`draw_plan/glass/mod.rs`, built the same way) reads the passes and the deepest level.

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no frame runs the glass pass: the scene reads the reach, only the tests run the blur"
    )
)]
mod levels;

#[cfg(any(test, all(feature = "glass", target_vendor = "apple")))]
pub(crate) use self::levels::level_size;
pub(crate) use self::levels::{LevelPlan, level_plan, reach_px};
// The glass plan steps through the passes and aligns its places to the deepest level; the
// Metal blur passes size their textures by the levels.
#[cfg(any(test, feature = "glass"))]
pub(crate) use self::levels::{MAX_BLUR_LEVELS, Pass};

#[cfg(test)]
mod tests;
