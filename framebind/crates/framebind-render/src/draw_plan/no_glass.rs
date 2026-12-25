//! The glass plan of a build without the `glass` feature: a type with no value, so a frame's
//! [`GlassForm`](super::GlassForm) is always the fallback and the code that reads a plan compiles to
//! nothing. The methods are the ones of the real plan (`glass/mod.rs`) that the packer, the draw plan
//! and the cost model call.

use crate::instances::GlassInstance;
use crate::scene::Scene;

/// No glass plan.
pub(crate) enum GlassPlan {}

impl GlassPlan {
    pub(crate) fn placed_count(&self) -> u32 {
        match *self {}
    }

    pub(crate) fn placed(&self, _glass: usize) -> Option<(u32, u8)> {
        match *self {}
    }

    pub(crate) fn placed_instances(&self, _scene: &Scene) -> std::iter::Empty<GlassInstance> {
        match *self {}
    }

    pub(crate) fn reused_surfaces(&self) -> usize {
        match *self {}
    }
}
