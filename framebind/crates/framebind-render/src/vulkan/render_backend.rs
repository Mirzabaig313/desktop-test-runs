//! `RenderBackend` for the Vulkan backend: each method forwards to the inherent method of
//! the same name.

use super::VulkanBackend;
use crate::backend::{FrameStats, RenderBackend, RenderError, Warning};
use crate::report::FrameReport;
use crate::scene::Scene;

impl RenderBackend for VulkanBackend {
    fn take_warnings(&mut self) -> Vec<Warning> {
        VulkanBackend::take_warnings(self)
    }

    fn flush_warnings(&mut self) -> Vec<Warning> {
        VulkanBackend::flush_warnings(self)
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        VulkanBackend::take_spare_scene(self)
    }

    fn stale(&self) -> bool {
        VulkanBackend::stale(self)
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        VulkanBackend::redraw(self)
    }

    fn presented_frames(&self) -> u64 {
        VulkanBackend::presented_frames(self)
    }

    fn frame_report(&self) -> Option<FrameReport> {
        VulkanBackend::frame_report(self)
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_replay_line(&mut self) -> Option<String> {
        VulkanBackend::take_replay_line(self)
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_identity_line(&mut self) -> Option<String> {
        VulkanBackend::take_identity_line(self)
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_retention_line(&mut self) -> Option<String> {
        VulkanBackend::take_retention_line(self)
    }
}
