//! The calls that [`VulkanBackend`] makes for the lab. `no_lab.rs` has them for a build without the
//! `lab` feature.

use ash::vk;

use super::{
    Lab, Retention, WARN_IDENTITY_UNAVAILABLE, WARN_REPLAY_UNAVAILABLE, record_retention_commands,
};
use crate::color::Rgba;
use crate::draw_plan::{
    GlassForm, SkippedFrame, lab_users_run, replay_skip_counts_warning, skip_counts_warning,
};
use crate::pack::ARRAYS;
use crate::scene::Scene;
use crate::vulkan::VulkanBackend;
use crate::vulkan::choices::BackendChoices;

impl VulkanBackend {
    /// # Safety
    /// As [`VulkanBackend::start_lab_features`], after partial redraw and the opaque path were
    /// started.
    pub(in crate::vulkan) unsafe fn start_lab(&mut self, choices: &BackendChoices) {
        self.glass_again = choices.glass_again;
        // SAFETY: this function's contract. The partial check needs the lab.
        unsafe {
            self.start_lab_features(choices.replay_passes, choices.identity);
            self.start_retention(choices.retain);
            self.start_partial_check();
        }
    }

    /// # Safety
    /// No submission of the lab is pending, and the command pool still exists.
    pub(in crate::vulkan) unsafe fn destroy_lab(&mut self) {
        let d = &self.gpu.device;
        for mut lab in [self.lab.take(), self.stranded_lab.take()]
            .into_iter()
            .flatten()
        {
            // SAFETY: this function's contract.
            unsafe { lab.destroy(d, self.command_pool) };
        }
        if let Some(mut retention) = self.retention.take() {
            // SAFETY: this function's contract.
            unsafe { retention.destroy(d) };
        }
    }

    pub(in crate::vulkan) fn replay_median_ns(&self) -> Option<u64> {
        self.lab.as_ref().and_then(Lab::median_ns)
    }

    /// Whether the frame's glass is drawn as its fallback. A check that draws before the frame's
    /// commands would sample backdrops that are not there yet, and the retention check's frames are
    /// not the app's.
    pub(in crate::vulkan) fn lab_holds_glass(&self) -> bool {
        self.lab_draws_ahead() || self.retention.is_some()
    }

    /// Forgets the backdrops when each frame has to draw all of them again.
    pub(in crate::vulkan) fn lab_before_glass(&mut self) {
        if self.glass_again {
            self.glass.forget_backdrops();
        }
    }

    /// Notes the GPU time of an earlier frame's glass for the replay line.
    pub(in crate::vulkan) fn lab_note_glass(&mut self, gpu_ns: Option<u64>) {
        if let (Some(gpu_ns), Some(lab)) = (gpu_ns, self.lab.as_mut()) {
            lab.state.note_glass(gpu_ns);
        }
    }

    pub(in crate::vulkan) fn retention_hold_pass(&self) -> Option<vk::RenderPass> {
        self.retention.as_ref().and_then(Retention::hold_pass)
    }

    /// Records what the retention check needs before the frame's render pass.
    ///
    /// # Safety
    /// `cmd` is frame `fi`'s and is recording outside a render pass. The frame's fence was waited
    /// on, and `image` was acquired with the semaphore that the frame's submit waits for.
    pub(in crate::vulkan) unsafe fn record_retention_frame(
        &mut self,
        cmd: vk::CommandBuffer,
        fi: usize,
        image: u32,
    ) {
        let retention = self
            .retention
            .as_mut()
            .filter(|r| r.frame_kind().records_before_pass());
        if let (Some(retention), Some(sc)) = (retention, self.swapchain.as_ref()) {
            // SAFETY: this function's contract. A copy or a hold happens only for an image that was
            // presented before, so it is in `PRESENT_SRC_KHR`, and a copy only on a swapchain with
            // `TRANSFER_SRC`.
            unsafe { record_retention_commands(&self.gpu, sc, retention, cmd, fi, image) };
        }
    }

    /// Runs the lab's passes on the app's own frame, each only for a layout it can draw
    /// ([`lab_users_run`]). A frame that is skipped for its layout counts one warning.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, and `write_instances` wrote its instances at `offsets`.
    /// The atlases are not being recreated, and no command buffer is recording.
    pub(in crate::vulkan) unsafe fn run_lab_passes(
        &mut self,
        fi: usize,
        scene: &Scene,
        clear: Rgba,
        offsets: [(u64, u32); ARRAYS],
    ) {
        let app_frame = self.retention_frame_kind().runs_lab_passes();
        let layout = self.frame_layout;
        let lab = self.lab_features();
        self.count_skipped_frame(SkippedFrame {
            app_frame,
            layout,
            lab,
            noted: self.depth_skip_noted,
            replay_noted: self.replay_skip_noted,
        });
        let users = lab_users_run(app_frame, layout, lab.depth);
        // SAFETY: this function's contract. Each lab frame waits for its own submission.
        unsafe {
            if users.replay && self.lab_replays() && !self.glass_again {
                debug_assert!(
                    matches!(self.glass.form(), GlassForm::Fallback),
                    "no backdrop is drawn yet"
                );
                self.replay_frame(scene, clear, offsets);
            }
            if users.readback {
                self.identity_frame(scene, clear, offsets);
            }
            if users.opaque {
                self.opaque_check_frame(fi, scene, clear, offsets);
            }
        }
    }

    /// Replays the frame after it was submitted, when every frame draws its backdrops again. The
    /// dependency of each glass pass makes the replay wait for the backdrops.
    ///
    /// # Safety
    /// The app's frame was submitted with its instances at `offsets`, and nothing was recorded for
    /// another frame since.
    pub(in crate::vulkan) unsafe fn replay_drawn_frame(
        &mut self,
        scene: &Scene,
        clear: Rgba,
        offsets: [(u64, u32); ARRAYS],
    ) {
        if !self.glass_again {
            return;
        }
        let users = lab_users_run(true, self.frame_layout, self.lab_features().depth);
        if users.replay {
            // SAFETY: this function's contract. The frame left the atlases and the picture slots
            // ready to sample.
            unsafe { self.replay_frame(scene, clear, offsets) };
        }
    }

    /// Each warning is counted once.
    fn count_skipped_frame(&mut self, skipped: SkippedFrame) {
        if skip_counts_warning(skipped) {
            self.depth_skip_noted = true;
            self.warn(WARN_IDENTITY_UNAVAILABLE);
        }
        if replay_skip_counts_warning(skipped) {
            self.replay_skip_noted = true;
            self.warn(WARN_REPLAY_UNAVAILABLE);
        }
    }
}
