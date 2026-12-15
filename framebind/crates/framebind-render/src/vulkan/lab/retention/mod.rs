//! The lab's retention check: does a swapchain image keep its content from its present to its next
//! acquire on this device? Stage 3 (partial redraw) draws into an image that holds an earlier
//! frame, so it needs the answer first (design 4.5). The check is for the lab only: the app
//! allowed the lab override and the lab property set `retain=` (`BackendChoices`). With it off
//! there is no `Retention` and no object, the swapchain has the usage it always had, a frame
//! records the commands it did before, and the heap does not change. The cost that remains is a
//! few `Option` tests for each frame: `retention_begin_frame`, `retention_clear_for`,
//! `retention_submitted`, `retention_presented`, `retention_frame_kind` (twice, in `record`), the
//! kind and `hold_pass` lookups in `begin_frame_commands`, and the one in `run_retention_check`
//! after a draw or a redraw.
//!
//! One check runs on each swapchain, after the app's first frame on it, driven from the backend's
//! `draw` and `redraw` ([`VulkanBackend::run_retention_check`], only when a scene is kept): a few
//! frames in a row on the kept scene, the way a purge presents it ([`run_check_draws`]). The order
//! of the frames and what ends the check are in [`sequence`], pure and tested without a device.
//! A skipped frame is drawn again within [`MAX_CHECK_DRAWS`]. A swapchain made inside the loop (a
//! rotation) starts a new check, which gets a fresh budget, at most [`MAX_CHECK_REARMS`] times:
//! ending the loop and leaving the new check for a later draw would let the app's own frames,
//! which the check does not count, draw into the images the new marker is waiting for.
//!
//! - `retain=1` ([`RetentionCheck::Bytes`]): the swapchain is made with `TRANSFER_SRC` usage where
//!   the surface's `supportedUsageFlags` has it. The first frame is the marker, an empty scene
//!   cleared to one colour, in place of the app's frame. Filler frames follow, each an empty scene
//!   cleared to another colour that is never the marker's, until the marker's image index is
//!   acquired again. The frame that acquires it copies the image to a host buffer before it draws
//!   into it (the filler), in its own command buffer: the first barrier waits at the colour
//!   attachment output stage, where the frame's submit waits for the acquire semaphore, and moves
//!   the image from `PRESENT_SRC_KHR` to `TRANSFER_SRC_OPTIMAL`; the copy follows; the second
//!   barrier moves it back to `PRESENT_SRC_KHR` and orders the frame's clearing render pass after
//!   the copy's read. After the frame's fence the buffer is read, compared with the marker colour,
//!   wiped and freed, and one line is logged ([`sequence::retention_line`]). The buffer holds
//!   what was on screen, so it never outlives the check. The app's scene is drawn once more when
//!   the check ends.
//! - `retain=look` ([`RetentionCheck::Look`]): on the swapchain the app has, without the extra
//!   usage. The marker, then frames that load the image and draw nothing: a barrier moves the
//!   acquired image from `PRESENT_SRC_KHR` to `COLOR_ATTACHMENT_OPTIMAL` with the read access the
//!   load needs, then a pass that loads (`LOAD`) with a render area of one pixel. The pass is
//!   compatible with the framebuffers of the swapchain's own pass: it has the same dependency,
//!   and differs only in the load operation and the layouts. Nothing is captured: the person at
//!   the phone looks once. The images the marker never reached are cleared to the marker colour
//!   first, because an image never drawn has no content to load.
//!
//! A copy or a barrier that cannot be set up never fails the app's frame: the frame is drawn as an
//! ordinary one and the check ends with `kept=unknown`. Any error from a frame of the check is
//! returned from `draw` or `redraw` in place of the app frame's `Ok`, so the host sees it: a
//! poisoned frame loop, an acquire that is still out of date after a new swapchain
//! (`RenderError::OutOfDate`), or a swapchain that could not be made again. Numbers only, never a
//! pixel (design 10.4, rule 7).

mod sequence;
#[cfg(test)]
mod tests;

use ash::vk;

pub(in crate::vulkan) use self::sequence::FrameKind;
use self::sequence::{
    MAX_RETENTION_FRAMES, Outcome, Reading, Sequence, Why, filler_clear, marker_clear,
    reading_of_bytes, retention_line,
};
use super::readback::{BufferFate, buffer_fate, record_buffers_to_host, record_copy_to_buffer};
use super::{
    BEFORE_LOAD_PASS, ImageUse, LabFailure, TEXEL_BYTES, after_failed_wait, fits_target,
    record_image_barrier, target_bytes,
};
use crate::backend::RenderError;
use crate::color::Rgba;
use crate::purge::PurgeOps;
use crate::renderer_config::RetentionCheck;
use crate::vulkan::device::{Gpu, HostBuffer};
use crate::vulkan::pipelines::{AttachmentPlan, create_pass};
use crate::vulkan::swapchain::Swapchain;
use crate::vulkan::{VulkanBackend, WAIT_TIMEOUT_NS};

/// Reported once when the retention check was asked for and could not start: the look check's
/// render pass could not be made, or the swapchain could not be made with the usage the byte
/// check needs. The backend draws without the check.
pub(in crate::vulkan) const WARN_RETENTION_UNAVAILABLE: &str = "RetentionUnavailable";

/// The most frames [`run_check_draws`] draws for one check: the marker, its present, and
/// [`MAX_RETENTION_FRAMES`] after it, with room for one skipped frame. A check that is not over
/// by then ends unknown.
const MAX_CHECK_DRAWS: u32 = MAX_RETENTION_FRAMES + 2;

/// How many times a swapchain made inside [`run_check_draws`] (a rotation) starts the budget of
/// [`MAX_CHECK_DRAWS`] again. At the bound the loop ends and the check ends unknown. The most
/// draws one call makes is `(MAX_CHECK_REARMS + 1) * MAX_CHECK_DRAWS`.
const MAX_CHECK_REARMS: u32 = 2;

/// The two barriers around the copy, as the uses they move the image between. The image was
/// presented, so it holds `PRESENT_SRC_KHR` when it is acquired again: the copy never starts
/// from `UNDEFINED`, which would make the contents undefined. The way back names the colour
/// attachment output stage, so the frame's own render pass (which clears from `UNDEFINED`)
/// starts after the copy's read.
const BEFORE_COPY: (ImageUse, ImageUse) = (ImageUse::Presentable, ImageUse::TransferRead);
const AFTER_COPY: (ImageUse, ImageUse) = (ImageUse::TransferRead, ImageUse::Presentable);

/// The barrier before a held frame's pass, which loads: the one every loading pass starts with.
const BEFORE_HOLD: (ImageUse, ImageUse) = BEFORE_LOAD_PASS;

/// The retention check the lab runs: `check` when the config allows the lab override, else none.
pub(in crate::vulkan) fn allowed_retention_check(
    lab_override: bool,
    check: Option<RetentionCheck>,
) -> Option<RetentionCheck> {
    check.filter(|_| lab_override)
}

/// `check`, except that `retain=look` is dropped while a partial check is live: that check makes
/// the swapchain with `TRANSFER_SRC` usage, and the look check is for the production swapchain, so
/// a look reading taken on it would not count. The byte check does not mind the extra usage.
fn look_without_partial_check(
    check: Option<RetentionCheck>,
    partial_check_live: bool,
) -> Option<RetentionCheck> {
    check.filter(|check| !(partial_check_live && *check == RetentionCheck::Look))
}

/// The host buffer one copy goes to, and the frame whose fence ends the copy.
struct PendingCopy {
    buffer: HostBuffer,
    /// The frame in flight whose command buffer holds the copy.
    frame: usize,
    /// Whether that frame was submitted. A copy recorded in a frame that was never submitted
    /// (its record or submit failed) has no fence to wait for and was never written.
    submitted: bool,
}

/// What the backend keeps of the check: its order, the frame being recorded, and the buffer.
pub(in crate::vulkan) struct Retention {
    mode: RetentionCheck,
    sequence: Sequence,
    /// The swapchain's image count and the surface's `supportedUsageFlags`, for the line.
    images: u32,
    usage: u32,
    /// Whether the frames now being drawn belong to the check (see [`run_check_draws`]); the
    /// app's other frames, a redraw or a purge, are ordinary.
    driving: bool,
    /// The kind of the frame being recorded.
    kind: FrameKind,
    /// The colour of this check's marker, straight sRGB.
    marker: [u8; 3],
    /// The look check's render pass; null for the byte check.
    load_pass: vk::RenderPass,
    pending: Option<PendingCopy>,
    /// A copy buffer whose frame's wait failed with the device not idle: the GPU may still
    /// write it, so [`Retention::destroy`] wipes and frees it after the backend's idle wait.
    stranded: Option<HostBuffer>,
    /// The line of the last finished check, until it is taken.
    due: Option<String>,
    /// How many times a check was armed: [`run_check_draws`] sees a swapchain replaced inside its
    /// loop by this number changing.
    arms: u32,
}

impl Retention {
    /// The check `mode`, for a swapchain that has not been armed yet ([`Retention::arm`]). The
    /// look check makes its render pass here.
    ///
    /// # Safety
    /// `d` is valid and `format` is the swapchain's.
    pub(in crate::vulkan) unsafe fn new(
        d: &ash::Device,
        format: vk::Format,
        mode: RetentionCheck,
    ) -> Result<Self, RenderError> {
        let mut retention = Self::bare_state(mode);
        if mode == RetentionCheck::Look {
            // SAFETY: the device is valid (caller); the plan is the swapchain's attachment
            // that loads instead of clearing.
            retention.load_pass = unsafe { create_pass(d, AttachmentPlan::colour_loaded(format)) }?;
        }
        Ok(retention)
    }

    fn bare_state(mode: RetentionCheck) -> Self {
        Self {
            mode,
            sequence: Sequence::refused(mode, Why::FrameFailed),
            images: 0,
            usage: 0,
            driving: false,
            kind: FrameKind::Ordinary,
            marker: sequence::MARKER_RGB,
            load_pass: vk::RenderPass::null(),
            pending: None,
            stranded: None,
            due: None,
            arms: 0,
        }
    }

    /// A check with no GPU objects, for tests of what is pure in it.
    #[cfg(test)]
    fn bare(mode: RetentionCheck) -> Self {
        Self::bare_state(mode)
    }

    /// Whether the swapchain must be made with `TRANSFER_SRC` usage: the byte check copies an
    /// image. The look check keeps the swapchain as the app has it.
    pub(in crate::vulkan) fn wants_transfer_src(&self) -> bool {
        self.mode == RetentionCheck::Bytes
    }

    /// Starts a check on a new swapchain of `images` images whose surface supports `usage`;
    /// `transfer_src` says whether the images have `TRANSFER_SRC`. A check still running on the
    /// swapchain it replaces is dropped: its image indices mean nothing for the new one. A byte
    /// check without `TRANSFER_SRC` ends at once, unknown, with its line due. So does any check
    /// while an earlier copy buffer is still stranded: the GPU may write it, and a second
    /// stranded buffer would have nowhere to wait for the drop's wipe.
    pub(in crate::vulkan) fn arm(&mut self, images: u32, usage: u32, transfer_src: bool) {
        self.images = images;
        self.usage = usage;
        self.arms = self.arms.wrapping_add(1);
        if self.stranded.is_some() {
            self.sequence = Sequence::refused(self.mode, Why::BufferStranded);
            self.settle(None);
        } else if self.wants_transfer_src() && !transfer_src {
            self.sequence = Sequence::refused(self.mode, Why::NoTransferUsage);
            self.settle(None);
        } else {
            self.sequence = Sequence::new(self.mode);
        }
    }

    /// There is no swapchain: nothing to check.
    pub(in crate::vulkan) fn disarm(&mut self) {
        self.sequence = Sequence::refused(self.mode, Why::FrameFailed);
    }

    /// How many times a check was armed.
    fn arm_count(&self) -> u32 {
        self.arms
    }

    /// The commands the frame being recorded needs before its render pass could not be set up:
    /// the frame is drawn as an ordinary one, and the check ends unknown for `why`.
    fn setup_failed(&mut self, why: Why) {
        self.sequence.fail_setup(why);
        self.kind = FrameKind::Ordinary;
    }

    pub(in crate::vulkan) fn is_running(&self) -> bool {
        self.sequence.is_running()
    }

    #[cfg(test)]
    fn outcome(&self) -> Option<Outcome> {
        self.sequence.outcome()
    }

    /// Frames from now on belong to the check (or, with `false`, do not).
    fn drive(&mut self, on: bool) {
        self.driving = on;
    }

    fn abandon(&mut self, why: Why) {
        self.sequence.abandon(why);
    }

    /// `image` was acquired for the frame about to be recorded: its kind. A frame the check is
    /// not driving is ordinary.
    pub(in crate::vulkan) fn begin_frame(&mut self, image: u32) -> FrameKind {
        self.kind = if self.driving {
            self.sequence.begin_frame(image)
        } else {
            FrameKind::Ordinary
        };
        self.kind
    }

    /// The kind of the frame being recorded.
    pub(in crate::vulkan) fn frame_kind(&self) -> FrameKind {
        self.kind
    }

    /// The frame just submitted was presented.
    pub(in crate::vulkan) fn frame_presented(&mut self) {
        if self.driving {
            self.sequence.frame_presented();
        }
    }

    /// The marker's clear colour for an app that clears to `app_clear`, remembered for the
    /// comparison.
    fn marker_for(&mut self, app_clear: Rgba) -> Rgba {
        let marker = marker_clear(app_clear);
        self.marker = [marker.0, marker.1, marker.2];
        marker
    }

    /// The clear colour of a frame that replaces the app's scene with an empty one, by its kind:
    /// the marker's (remembered for the comparison), or the filler's, which is never the marker's
    /// ([`filler_clear`]). `None` for a frame that draws the app's scene.
    fn clear_for(&mut self, kind: FrameKind, app_clear: Rgba) -> Option<Rgba> {
        match kind {
            FrameKind::Marker => Some(self.marker_for(app_clear)),
            FrameKind::Filler | FrameKind::CopyThenFiller => {
                let [r, g, b] = self.marker;
                Some(filler_clear(Rgba(r, g, b, 255)))
            }
            FrameKind::Ordinary | FrameKind::Hold => None,
        }
    }

    /// Whether the byte check draws the app's scene once more when it ends: its frames replaced
    /// the app's, so the screen would stay on the filler colour. The look check leaves the marker
    /// on the screen to be looked at.
    fn restores_app_frame(&self) -> bool {
        self.mode == RetentionCheck::Bytes
    }

    /// Whether a copy may start: no earlier copy buffer waits to be read. A second buffer would
    /// overwrite the first without a wipe.
    fn can_start_copy(&self) -> bool {
        self.pending.is_none()
    }

    /// The frame being recorded was submitted; its copy, if any, now has a fence to wait for.
    pub(in crate::vulkan) fn frame_submitted(&mut self) {
        if let Some(pending) = self.pending.as_mut() {
            pending.submitted = true;
        }
    }

    /// Ends the check with its line: `copy` is how the copied image read, when one was made.
    fn settle(&mut self, copy: Option<Reading>) {
        let reading = match (self.sequence.outcome(), self.mode) {
            (Some(Outcome::Copied), _) => copy.unwrap_or(Reading::Unknown),
            (Some(Outcome::Looked { frames }), _) => Reading::Looked { frames },
            (Some(Outcome::Unknown(why)), RetentionCheck::Look) => Reading::LookUnknown(why),
            (None, RetentionCheck::Look) => Reading::LookUnknown(Why::FrameFailed),
            (Some(Outcome::Unknown(_)) | None, RetentionCheck::Bytes) => Reading::Unknown,
        };
        self.due = Some(retention_line(self.images, self.usage, reading));
    }

    /// The line of the last finished check, once.
    pub(in crate::vulkan) fn take_line(&mut self) -> Option<String> {
        self.due.take()
    }

    /// Destroys the check's objects: the look pass, and a stranded or pending copy buffer
    /// (wiped first).
    ///
    /// # Safety
    /// `d` is the device they were made on, and no submission that uses them is pending (the
    /// backend's idle wait returned).
    pub(in crate::vulkan) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: nothing is pending (caller); null handles are ignored.
        unsafe {
            for mut buffer in self
                .pending
                .take()
                .map(|pending| pending.buffer)
                .into_iter()
                .chain(self.stranded.take())
            {
                buffer.destroy(d);
            }
            d.destroy_render_pass(self.load_pass, None);
        }
        self.load_pass = vk::RenderPass::null();
    }

    /// The look check's render pass when the frame being recorded is a [`FrameKind::Hold`]
    /// frame, else `None`: the frame uses the swapchain's own pass.
    pub(in crate::vulkan) fn hold_pass(&self) -> Option<vk::RenderPass> {
        (self.kind == FrameKind::Hold).then_some(self.load_pass)
    }
}

/// How a copied image reads, then wipes the whole buffer: the buffer holds what was on screen, so
/// it is zeroed as soon as it has been read, before anything else can fail. The buffer is
/// destroyed after this, which wipes it again.
///
/// # Safety
/// As [`HostBuffer::read`]: the fence of the submission that wrote the buffer was waited on, the
/// writes were made available to the host and, for memory that is not coherent, invalidated;
/// and nothing writes the buffer afterwards (the wipe's duty).
unsafe fn judge_and_wipe(buffer: &mut HostBuffer, marker: [u8; 3]) -> Reading {
    // SAFETY: the caller's duties are `read`'s.
    let reading = reading_of_bytes(unsafe { buffer.read() }, marker);
    // SAFETY: no submission writes the buffer any more (this function's contract).
    unsafe { buffer.wipe_front(buffer.size) };
    reading
}

/// The backend's side of the check's frames, which [`run_check_draws`] drives.
trait CheckOps {
    /// Draws the kept scene as a full frame and presents it; whether it reached the
    /// presentation engine. The purge's primitive.
    fn present_last(&mut self) -> Result<bool, RenderError>;
    /// Whether the check still has frames to draw.
    fn is_running(&self) -> bool;
    /// Ends the check without an answer.
    fn abandon(&mut self, why: Why);
    /// Frames from now on belong to the check, or do not.
    fn drive(&mut self, on: bool);
    /// How many times a check was armed: it changes when a swapchain is made.
    fn arm_count(&self) -> u32;
}

/// Draws frames of the kept scene until the check is over, one present after another (an image
/// is never acquired without its present), at most [`MAX_CHECK_DRAWS`] times. A frame that did
/// not reach the screen (skipped, or its swapchain was out of date) is drawn again within that
/// bound. A swapchain made inside the loop starts a new check, and the new check gets the whole
/// bound again, at most [`MAX_CHECK_REARMS`] times. The first error ends the check and is
/// returned; a check not over when the bound is spent ends unknown.
fn run_check_draws(ops: &mut impl CheckOps) -> Result<(), RenderError> {
    ops.drive(true);
    let (mut budget, mut rearms, mut armed) = (MAX_CHECK_DRAWS, 0, ops.arm_count());
    let mut result = Ok(());
    while budget > 0 && ops.is_running() {
        budget -= 1;
        if let Err(e) = ops.present_last() {
            ops.abandon(Why::FrameFailed);
            result = Err(e);
            break;
        }
        if ops.arm_count() != armed {
            armed = ops.arm_count();
            if rearms < MAX_CHECK_REARMS {
                rearms += 1;
                budget = MAX_CHECK_DRAWS;
            }
        }
    }
    ops.abandon(Why::BoundReached);
    ops.drive(false);
    result
}

impl CheckOps for VulkanBackend {
    fn present_last(&mut self) -> Result<bool, RenderError> {
        PurgeOps::present_last(self)
    }

    fn is_running(&self) -> bool {
        self.retention.as_ref().is_some_and(Retention::is_running)
    }

    fn abandon(&mut self, why: Why) {
        if let Some(retention) = self.retention.as_mut() {
            retention.abandon(why);
        }
    }

    fn drive(&mut self, on: bool) {
        if let Some(retention) = self.retention.as_mut() {
            retention.drive(on);
        }
    }

    fn arm_count(&self) -> u32 {
        self.retention.as_ref().map_or(0, Retention::arm_count)
    }
}

/// Whether a check runs after a draw or a redraw: the frame went well, a check is running on the
/// swapchain, and a scene is kept to draw (after a purge that kept none, there is nothing to
/// present, and the check, which gets one try for each swapchain, would be spent for nothing).
fn check_is_due(frame_went_well: bool, running: bool, has_kept_scene: bool) -> bool {
    frame_went_well && running && has_kept_scene
}

impl VulkanBackend {
    /// Makes the check for `check` and starts it on the swapchain; counts one
    /// `RetentionUnavailable` warning when it cannot be made. The byte check needs a swapchain
    /// with `TRANSFER_SRC` usage, and `init` made one without: it is made again, so the check
    /// starts on a swapchain of its own.
    ///
    /// # Safety
    /// `init` has run, and no command buffer recorded before this call is still being recorded.
    pub(in crate::vulkan) unsafe fn start_retention(&mut self, check: Option<RetentionCheck>) {
        let live = self.lab.as_ref().is_some_and(|lab| lab.partial.is_some());
        let Some(check) = look_without_partial_check(check, live) else {
            if check.is_some() {
                self.warn(WARN_RETENTION_UNAVAILABLE);
            }
            return;
        };
        // SAFETY: `init` made the device and the swapchain's format (caller).
        let made = unsafe { Retention::new(&self.gpu.device, self.format.format, check) };
        let Ok(retention) = made else {
            self.warn(WARN_RETENTION_UNAVAILABLE);
            return;
        };
        let remake = retention.wants_transfer_src();
        self.retention = Some(retention);
        if !remake {
            self.arm_retention();
        } else if self.recreate_swapchain().is_err() {
            // The swapchain is gone, and the next draw makes one (with the usage the check
            // wants, and the check armed on it); the check just did not start.
            self.warn(WARN_RETENTION_UNAVAILABLE);
        }
    }

    /// Arms the check on the current swapchain, or disarms it without one. Called whenever a
    /// swapchain is made.
    pub(in crate::vulkan) fn arm_retention(&mut self) {
        let Some(retention) = self.retention.as_mut() else {
            return;
        };
        match self.swapchain.as_ref() {
            Some(sc) => retention.arm(sc.image_count(), sc.supported_usage, sc.transfer_src),
            None => retention.disarm(),
        }
    }

    /// Whether the swapchain being made should have `TRANSFER_SRC` usage.
    pub(in crate::vulkan) fn retention_wants_transfer_src(&self) -> bool {
        self.retention
            .as_ref()
            .is_some_and(Retention::wants_transfer_src)
    }

    /// The kind of frame the check makes of `image`, just acquired; ordinary without a check.
    pub(in crate::vulkan) fn retention_begin_frame(&mut self, image: u32) -> FrameKind {
        self.retention
            .as_mut()
            .map_or(FrameKind::Ordinary, |r| r.begin_frame(image))
    }

    /// The kind of the frame being recorded; ordinary without a check.
    pub(in crate::vulkan) fn retention_frame_kind(&self) -> FrameKind {
        self.retention
            .as_ref()
            .map_or(FrameKind::Ordinary, Retention::frame_kind)
    }

    /// Runs the check after a draw or a redraw that went well: when a check is running on the
    /// swapchain and a scene is kept, draws its frames now, reads the copy and keeps the line.
    /// An error from a frame of the check replaces `result`, so a poisoned frame loop reaches the
    /// host; otherwise `result` is the app's own frame's.
    pub(in crate::vulkan) fn run_retention_check<T>(
        &mut self,
        result: Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        let running = CheckOps::is_running(self);
        if !check_is_due(result.is_ok(), running, self.kept.last.is_some()) {
            return result;
        }
        let drawn = run_check_draws(self);
        // SAFETY: every frame of the check was submitted and presented, or ended with an error,
        // so no command buffer is being recorded; `finish_retention_copy` waits for the
        // frame's fence itself.
        let copy = unsafe { self.finish_retention_copy() };
        let restores = match self.retention.as_mut() {
            Some(retention) => {
                retention.settle(copy);
                retention.restores_app_frame()
            }
            None => false,
        };
        // The check's frames replaced the app's, so the byte check draws the app's scene once
        // more (the loop is no longer driving, so this frame is an ordinary one).
        let restored = if restores && drawn.is_ok() {
            PurgeOps::present_last(self).map(|_| ())
        } else {
            Ok(())
        };
        drawn.and(restored).and(result)
    }

    /// The clear colour of an empty scene that replaces the app's, when `kind` is a marker or a
    /// filler frame; `None` when the frame draws the app's scene.
    pub(in crate::vulkan) fn retention_clear_for(
        &mut self,
        kind: FrameKind,
        app_clear: Rgba,
    ) -> Option<Rgba> {
        self.retention.as_mut()?.clear_for(kind, app_clear)
    }

    /// The frame being recorded was submitted.
    pub(in crate::vulkan) fn retention_submitted(&mut self) {
        if let Some(retention) = self.retention.as_mut() {
            retention.frame_submitted();
        }
    }

    /// The frame just submitted was presented.
    pub(in crate::vulkan) fn retention_presented(&mut self) {
        if let Some(retention) = self.retention.as_mut() {
            retention.frame_presented();
        }
    }

    /// Reads the copy once its frame has finished: waits for the frame's fence, reads and compares
    /// the buffer, wipes it and frees it. `None` when there was no copy, it was never submitted,
    /// or the wait or the read failed.
    ///
    /// # Safety
    /// No command buffer is being recorded, and the backend is used from one thread.
    unsafe fn finish_retention_copy(&mut self) -> Option<Reading> {
        let retention = self.retention.as_mut()?;
        let PendingCopy {
            mut buffer,
            frame,
            submitted,
        } = retention.pending.take()?;
        let marker = retention.marker;
        let d = &self.gpu.device;
        if !submitted {
            // SAFETY: no submission ever used the buffer.
            unsafe { buffer.destroy(d) };
            return None;
        }
        let fence = self.frames[frame].in_flight;
        // SAFETY: `fence` is the in-flight fence of the frame that holds the copy, of this
        // device, and it is not destroyed while waited on.
        let failure = unsafe { wait_for_copy(d, fence) };
        if buffer_fate(failure.as_ref()) == BufferFate::Keep {
            retention.stranded = Some(buffer);
            return None;
        }
        let reading = match failure {
            // SAFETY: the wait returned `Ok`, so the frame's submission, which ended the copy
            // with a `TRANSFER_WRITE` to `HOST_READ` barrier, has finished (`read_copy`'s duty).
            None => unsafe { read_copy(d, &mut buffer, marker) },
            Some(_) => None,
        };
        // SAFETY: the fence was waited on (the copy finished), or the device is idle or lost
        // (`LabFailure::Clean`), so the GPU is done with the buffer: its wipe is sound and its
        // memory can go back.
        unsafe { buffer.destroy(d) };
        reading
    }
}

/// Waits for `fence`, at most `WAIT_TIMEOUT_NS`; `None` when it signalled. When the wait fails,
/// waits for the device to go idle instead and says whether the GPU may still use what the fence
/// covered ([`after_failed_wait`]). The partial check's frames wait the same way.
///
/// # Safety
/// `fence` belongs to `d` and is not destroyed during the call; only this thread uses the
/// device's queue.
pub(super) unsafe fn wait_for_copy(d: &ash::Device, fence: vk::Fence) -> Option<LabFailure> {
    // SAFETY: the fence belongs to `d` and is alive (caller).
    if unsafe { d.wait_for_fences(&[fence], true, WAIT_TIMEOUT_NS) }.is_ok() {
        return None;
    }
    // SAFETY: the device is valid, and this thread is the only one using its queue (caller).
    Some(after_failed_wait(unsafe { d.device_wait_idle() }))
}

/// Records what the frame being recorded needs before its render pass, by its kind: the copy of
/// the acquired image `image_index` for a copy frame, the barrier to the load pass's layout for a
/// held frame, nothing for the others. When it cannot be set up (the image handle, the buffer, a
/// size bound) nothing is recorded, the frame is drawn as an ordinary one, and the check ends
/// unknown ([`Retention::setup_failed`]).
///
/// # Safety
/// Frame `fi`'s fence was waited on and `image_index` was acquired with frame `fi`'s semaphore,
/// which the frame's submit waits for at the colour attachment output stage; the image was
/// presented before, so it holds `PRESENT_SRC_KHR` (for a copy frame the swapchain `sc` has
/// `TRANSFER_SRC` usage; a held frame follows a frame that drew into the image in this check);
/// `cmd` is frame `fi`'s command buffer, recording outside a render pass.
pub(in crate::vulkan) unsafe fn record_retention_commands(
    gpu: &Gpu,
    sc: &Swapchain,
    retention: &mut Retention,
    cmd: vk::CommandBuffer,
    fi: usize,
    image_index: u32,
) {
    // SAFETY: the swapchain is valid and is not destroyed while this frame records.
    let Ok(Some(image)) = (unsafe { sc.image(gpu, image_index) }) else {
        return retention.setup_failed(Why::ImageUnavailable);
    };
    match retention.frame_kind() {
        // SAFETY: the caller's duties, which `record_copy_frame` states.
        FrameKind::CopyThenFiller => unsafe {
            record_copy_frame(gpu, sc.extent, retention, cmd, fi, image);
        },
        // SAFETY: the caller's duties, which `record_hold_barrier` states.
        FrameKind::Hold => unsafe { record_hold_barrier(&gpu.device, cmd, image) },
        FrameKind::Ordinary | FrameKind::Marker | FrameKind::Filler => {}
    }
}

/// Records the barrier that moves the acquired `image` from `PRESENT_SRC_KHR` to the layout the
/// look pass begins in, with the read access its load needs ([`BEFORE_HOLD`]).
///
/// # Safety
/// `cmd` is recording outside a render pass; `image` holds `PRESENT_SRC_KHR` and was acquired with
/// the semaphore the frame's submit waits for at `COLOR_ATTACHMENT_OUTPUT`.
unsafe fn record_hold_barrier(d: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image) {
    // SAFETY: the caller's duties. The barrier's source stage is `COLOR_ATTACHMENT_OUTPUT` with
    // no source access, the stage the submit waits at for the acquire semaphore, so it runs after
    // the acquire. It moves the image from `PRESENT_SRC_KHR`, the layout it holds, to
    // `COLOR_ATTACHMENT_OPTIMAL`, the look pass's initial layout, so beginning the pass changes no
    // layout; the destination access is the load's read and the writes. The pass's own external
    // dependency (the production one) then chains from the same stage.
    unsafe { record_image_barrier(d, cmd, image, BEFORE_HOLD.0, BEFORE_HOLD.1) };
}

/// Records the copy of `image` to a new host buffer in `cmd`, and keeps the buffer in `retention`
/// for [`VulkanBackend::finish_retention_copy`].
///
/// # Safety
/// As [`record_retention_commands`] for a copy frame, with `image` the acquired image of the
/// swapchain whose extent is `extent`.
unsafe fn record_copy_frame(
    gpu: &Gpu,
    extent: vk::Extent2D,
    retention: &mut Retention,
    cmd: vk::CommandBuffer,
    fi: usize,
    image: vk::Image,
) {
    let size = (extent.width, extent.height);
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    // An earlier copy buffer still waits to be read: keep it for `finish_retention_copy`, and do
    // not overwrite (and so leak, unwiped) it with a second one.
    if !retention.can_start_copy() || !fits_target(size) {
        return retention.setup_failed(Why::CopyFailed);
    }
    let Ok(buffer) = HostBuffer::new_for_readback(gpu, target_bytes(size, TEXEL_BYTES), usage)
    else {
        return retention.setup_failed(Why::CopyFailed);
    };
    // SAFETY: the caller's duties: `cmd` records outside a render pass, the image holds
    // `PRESENT_SRC_KHR`, and `buffer` has `TRANSFER_DST` usage and the image's size in bytes.
    // The acquire semaphore of frame `fi` is waited on by this frame's submit at
    // `COLOR_ATTACHMENT_OUTPUT`, and the first barrier's source stage is that stage with no
    // source access, so the copy starts after the acquire. The second barrier moves the image
    // from `TRANSFER_SRC_OPTIMAL` back to `PRESENT_SRC_KHR` and names the colour attachment
    // output stage as its destination, where the frame's render pass begins (its clear starts
    // from `UNDEFINED`), so that pass waits for the copy's read. The buffer's `TRANSFER_WRITE`
    // is made available to the host before the fence signals.
    unsafe { record_copy(&gpu.device, cmd, image, buffer.buffer, extent) };
    retention.pending = Some(PendingCopy {
        buffer,
        frame: fi,
        submitted: false,
    });
}

/// Makes the copy's writes visible to the host, then [`judge_and_wipe`]s the buffer; `None` when
/// the invalidate fails (the buffer is wiped all the same).
///
/// # Safety
/// As [`judge_and_wipe`], and `d` is the buffer's device.
unsafe fn read_copy(d: &ash::Device, buffer: &mut HostBuffer, marker: [u8; 3]) -> Option<Reading> {
    // SAFETY: the caller's duty: the fence of the submission that wrote the buffer was waited on.
    let visible = unsafe { buffer.invalidate(d) };
    if visible.is_err() {
        // SAFETY: as above; the zeroes are written whether or not the invalidate worked.
        unsafe { buffer.wipe_front(buffer.size) };
        return None;
    }
    // SAFETY: the writes are visible (just invalidated, or the memory is coherent), and the
    // caller's duties are `judge_and_wipe`'s.
    Some(unsafe { judge_and_wipe(buffer, marker) })
}

/// Records the copy of `image` to `buffer`, between its two barriers and with the buffer's
/// barrier to the host.
///
/// # Safety
/// `cmd` is recording outside a render pass; `image` holds `PRESENT_SRC_KHR`, was acquired with
/// the semaphore the frame's submit waits for at `COLOR_ATTACHMENT_OUTPUT`, and has
/// `TRANSFER_SRC` usage with `extent` as its size; `buffer` has `TRANSFER_DST` usage and holds at
/// least `extent.width * extent.height * TEXEL_BYTES` bytes.
unsafe fn record_copy(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    buffer: vk::Buffer,
    extent: vk::Extent2D,
) {
    // SAFETY: the caller's duties; `BEFORE_COPY` goes from `PRESENT_SRC_KHR` (the layout the
    // image holds) to `TRANSFER_SRC_OPTIMAL`, which the copy reads in, and `AFTER_COPY` goes
    // back to `PRESENT_SRC_KHR`.
    unsafe {
        record_image_barrier(d, cmd, image, BEFORE_COPY.0, BEFORE_COPY.1);
        record_copy_to_buffer(d, cmd, image, buffer, extent);
        record_buffers_to_host(d, cmd, [buffer]);
        record_image_barrier(d, cmd, image, AFTER_COPY.0, AFTER_COPY.1);
    }
}
