//! Partial redraw in a build without the crate's `lab` feature: there is none, so every frame is drawn
//! in full. The calls are the ones of `partial/backend.rs` that the backend makes.

use std::time::Instant;

use super::VulkanBackend;
use super::partial::PassCommands;
use crate::backend::TextureUpload;
use crate::color::Rgba;
use crate::damage::FrameFacts;
use crate::frame::PassPlan;
use crate::renderer_config::RendererConfig;

impl VulkanBackend {
    /// Nothing starts.
    ///
    /// # Safety
    /// None is needed; the real call has a contract.
    pub(super) unsafe fn start_partial(&mut self, _config: &RendererConfig) {}

    pub(super) fn start_partial_history(&mut self) {}

    pub(super) fn forget_partial(&mut self) {}

    /// Nothing to destroy.
    ///
    /// # Safety
    /// None is needed; the real call has a contract.
    pub(super) unsafe fn destroy_partial(&mut self) {}

    pub(super) fn partial_frame_starts(&mut self, _now: Instant) {}

    pub(super) fn partial_frame_drawn(&mut self, _image: u32) {}

    pub(super) fn partial_frame_failed(&mut self) {}

    pub(super) fn grow_partial(&mut self) {}

    pub(super) fn note_redrawn(&mut self, _commands: &PassCommands) {}

    /// No frame is hashed.
    pub(super) fn partial_facts(
        &mut self,
        _clear: Rgba,
        _uploads: &[TextureUpload],
    ) -> Option<FrameFacts> {
        None
    }

    /// Every frame takes the whole surface.
    pub(super) fn pass_plan(&self, _image: u32, _hashed: bool) -> PassPlan {
        PassPlan::Clear
    }
}
