//! The glass pass: what the shared code plans for it. Here, the level plan of its blur
//! ([`levels`]): the scene places a glass surface by the plan's reach
//! (`scene::Scene::push_glass`) and the cost model prices its passes.
//!
//! The rest is read in builds with the `glass` feature: the draw plan's glass plan
//! (`draw_plan/glass/mod.rs`) reads the passes and the deepest level, and the Metal backend's pass
//! (`metal/glass/`) and the reference's (`testing/reference/glass/`) the level sizes; the taps are in
//! the blur's shaders too, and the reference reads them here.

/// How far inward a glass surface's lens moves the sample at the very edge, as a multiple of the
/// lens's width: `bend(d) = LENS_BEND * lens * (1 - d / lens)^2`, `d` px in from the edge.
/// `glass.wgsl` holds the same number.
///
/// Measured on macOS 27.3's own glass (Liquid Glass at its clearest end, dark, 2x; 2026-12-17), by
/// matching each row near the top and the bottom rim with the row further in that it repeats
/// (correlation 0.98 to 1.00):
///
/// | Row, px from the edge | 1.5 | 2.5 | 3.5 | 4.5 | 5.5 | 6.5 | 7.5 | 8.5 |
/// | --- | --- | --- | --- | --- | --- | --- | --- | --- |
/// | Repeats the row at | 23.5 | 20.5 | 18.5 | 16.5 | 15.5 | 13.5 | 12.5 | 11.5 |
///
/// `d + bend(d)` with a lens of 13.5 px (6.75 dp) and a bend of 27 px at the edge follows it, so
/// the rim shows a mirrored copy of what lies up to two lenses in.
pub(crate) const LENS_BEND: f32 = 2.0;

#[cfg_attr(
    not(any(test, feature = "glass")),
    expect(
        dead_code,
        reason = "without the pass only the scene's reach is read, not the sizes of the blur's levels"
    )
)]
mod levels;

pub(crate) use self::levels::{LevelPlan, level_plan, reach_px};
#[cfg(any(test, feature = "glass"))]
pub(crate) use self::levels::{level_region, level_size};
// The glass plan steps through the passes and aligns its places to the deepest level; the
// Metal blur passes size their textures by the levels.
#[cfg(any(test, feature = "glass"))]
pub(crate) use self::levels::{MAX_BLUR_LEVELS, Pass};

#[cfg(test)]
mod tests;
