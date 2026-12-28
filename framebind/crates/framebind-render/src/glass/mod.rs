//! What the glass pass needs on every backend: the blur ladder, and whether glass is drawn at all
//! in this session.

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

#[cfg(any(test, feature = "glass"))]
pub(crate) use self::levels::{DEEPEST_LEVEL, Pass, least_place_side, level_region, level_size};
pub(crate) use self::levels::{deepest_level, ladder_place, read_reach_px, rung_level, rungs_read};

// Metal's frame report uses it in a build without glass too.
#[cfg(any(test, feature = "glass", target_vendor = "apple"))]
/// The glass work of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlassTime {
    /// When the CPU drew the frame.
    pub(crate) drawn: Instant,
    /// The GPU time of the work.
    pub(crate) gpu_ns: u64,
}

#[cfg(test)]
mod tests;
