//! Where the backend's own code meets the lab: how the lab starts and ends, and what the recording
//! of an app frame asks of it. A build without the crate's `lab` feature has these calls in
//! `no_lab.rs`, where they do nothing.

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
    /// Starts what `choices` asks of the lab: replay and the readback check, the retention check,
    /// then the partial check, which needs the lab made. Nothing when it asks for none.
    ///
    /// # Safety
    /// As [`VulkanBackend::start_lab_features`], and partial redraw and the opaque path were
    /// started: the lab reads which of them are on and which depth mode was chosen.
    pub(in crate::vulkan) unsafe fn start_lab(&mut self, choices: &BackendChoices) {
        self.glass_again = choices.glass_again;
        // SAFETY: this function's contract, which is each call's; the lab is made before the
        // partial check starts.
        unsafe {
            self.start_lab_features(choices.replay_passes, choices.identity);
            self.start_retention(choices.retain);
            self.start_partial_check();
        }
    }

    /// Destroys the lab, the stranded lab and the retention check: part of the backend's drop.
    /// The stranded lab goes here too: its image and objects were kept because a lab submission
    /// might still run, and the drop's idle wait ends that.
    ///
    /// # Safety
    /// The drop's idle wait succeeded or the device is lost, so no lab submission and no frame that
    /// holds a copy is pending, and the command pool is not destroyed yet.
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
            // SAFETY: this function's contract: the look pass and a stranded copy buffer can go.
            unsafe { retention.destroy(d) };
        }
    }

    /// The replay median of the frame report.
    pub(in crate::vulkan) fn replay_median_ns(&self) -> Option<u64> {
        self.lab.as_ref().and_then(Lab::median_ns)
    }

    /// Whether a frame's glass surfaces are drawn as their fallbacks, for the lab: a check draws the
    /// frame before its own commands run ([`VulkanBackend::lab_draws_ahead`]), or the retention
    /// check is live, whose frames are not the app's.
    pub(in crate::vulkan) fn lab_holds_glass(&self) -> bool {
        self.lab_draws_ahead() || self.retention.is_some()
    }

    /// Before the glass of a frame is planned: with every backdrop drawn again in every frame, the ones kept
    /// are forgotten. Their images stay, and nothing reads one before the frame has drawn it: the frame and
    /// the replay after it go by the frame's own plan, in which a surface over a secret is its fallback.
    pub(in crate::vulkan) fn lab_before_glass(&mut self) {
        if self.glass_again {
            self.glass.forget_backdrops();
        }
    }

    /// Takes the GPU time of an earlier frame's glass pass, for the replay line.
    pub(in crate::vulkan) fn lab_note_glass(&mut self, gpu_ns: Option<u64>) {
        if let (Some(gpu_ns), Some(lab)) = (gpu_ns, self.lab.as_mut()) {
            lab.state.note_glass(gpu_ns);
        }
    }

    /// The look check's pass, for its held frame.
    pub(in crate::vulkan) fn retention_hold_pass(&self) -> Option<vk::RenderPass> {
        self.retention.as_ref().and_then(Retention::hold_pass)
    }

    /// Records what the retention check needs before the render pass of a frame of its own
    /// ([`record_retention_commands`]); nothing for the app's frame.
    ///
    /// # Safety
    /// `cmd` is frame `fi`'s and is recording outside a render pass, the frame's fence was waited
    /// on, and `image` was acquired with the semaphore the frame's submit waits for.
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
            // SAFETY: the caller's duties. The image was presented before, so it holds
            // `PRESENT_SRC_KHR`; a copy frame exists only when the byte check is armed on a
            // swapchain that has `TRANSFER_SRC`, and a held frame only after a frame of the check
            // drew into this image.
            unsafe { record_retention_commands(&self.gpu, sc, retention, cmd, fi, image) };
        }
    }

    /// Draws the lab's replay and readback passes for the frame being recorded. Only the app's
    /// own frames run them (its numbers never describe the retention check's marker, held or copy
    /// frames), and each user only for a layout it can draw ([`lab_users_run`]): replay draws a
    /// depth frame with the lab's depth pass, and the readback checks, which compare two
    /// colour-only pipeline sets, never do. The first frame a live readback check skips for its
    /// layout counts one `IdentityUnavailable` ([`skip_counts_warning`]). A frame skipped for a
    /// lab with no depth pass, which the lab's start order rules out, is counted defensively
    /// ([`replay_skip_counts_warning`] for replay). The opaque check packs its own frames, so it
    /// runs on every app frame, and packs them in the tail of slot `fi`'s ring slice.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on and `write_instances` wrote the frame's instances at
    /// `offsets`, the atlases are not being recreated and no command buffer of the frame is
    /// recording.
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
        // SAFETY: this function's contract; a lab frame waits for its own submission. Each call
        // runs only for a layout the lab can draw (`lab_users_run`), so a depth frame reaches
        // replay only when the lab has its depth pass, and never reaches the readback.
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

    /// Replays the frame just submitted when every glass backdrop is drawn again in every frame, and does
    /// nothing otherwise: `run_lab_passes` replayed it then. The passes are a submission of their own after
    /// the frame's, which drew the backdrops they sample; each glass pass ends with a dependency that later
    /// reads wait for (`glass/passes.rs`).
    ///
    /// # Safety
    /// The frame was submitted with its instances at `offsets`, and nothing was recorded for another frame
    /// since. `scene` and `clear` are the app's own frame's.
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
            // SAFETY: the ring slice holds the instances, and nothing writes it before the slot's next frame
            // (this function's contract); the atlases and the picture slots are as the frame's own commands
            // left them, ready to sample; a lab frame waits for its own submission.
            unsafe { self.replay_frame(scene, clear, offsets) };
        }
    }

    /// Counts the warnings of a frame the lab's passes skip, each once.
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
