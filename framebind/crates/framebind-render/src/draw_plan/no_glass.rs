//! The glass plan of a build without the `glass` feature: a type with no value, so a frame's
//! [`GlassForm`](super::GlassForm) is always the fallback and the code that reads a plan compiles to
//! nothing. The methods are the ones of the real plan (`glass/mod.rs`) that the packer, the damage
//! walk, the draw plan and the cost model call.

use std::ops::Range;

use crate::clip::PixelRect;
#[cfg(any(test, feature = "lab"))]
use crate::damage::Damage;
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

    pub(crate) fn backdrop_quads(&self) -> Range<u32> {
        match *self {}
    }

    pub(crate) fn placed_reach(&self, _slot: u32) -> PixelRect {
        match *self {}
    }

    #[cfg(any(test, feature = "lab"))]
    pub(crate) fn grow_damage(&self, _damage: Damage) -> Damage {
        match *self {}
    }

    pub(crate) fn reused_surfaces(&self) -> usize {
        match *self {}
    }
}
