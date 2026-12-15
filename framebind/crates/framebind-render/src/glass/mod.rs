//! The glass pass: what the shared code plans for it. Here, the level plan of its blur
//! ([`levels`]).
//!
//! Only the tests build it, through the reference's blur (`testing/reference/glass/mod.rs`,
//! which mounts this folder) and the Metal blur passes (`metal/glass.rs`): no scene holds glass
//! and no frame draws it.
#![cfg(test)]

mod levels;

// Only the Metal blur passes size their textures by it.
#[cfg(target_vendor = "apple")]
pub(crate) use self::levels::MAX_BLUR_LEVELS;
pub(crate) use self::levels::{LevelPlan, Pass, level_plan, level_size};

mod tests;
