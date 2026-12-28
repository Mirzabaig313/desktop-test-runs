//! The retention check: does a swapchain image keep its content from its present to its next
//! acquire? Partial redraw relies on it.
//!
//! The check runs once on each swapchain, after the app's first frame, as a few frames in a row
//! ([`run_check_draws`]). [`sequence`] decides what each frame does. It has two forms:
//!
//! - [`RetentionCheck::Bytes`] clears an image to a marker colour and presents other frames until
//!   that image comes back. Then it copies the image to a buffer and compares it. The swapchain
//!   needs `TRANSFER_SRC`. The app's scene is drawn again at the end.
//! - [`RetentionCheck::Look`] presents the marker, and then frames that load their image and draw
//!   nothing. A person looks at the screen. The swapchain is the app's own.
//!
//! A copy or barrier that cannot be set up ends the check without a result, and the frame is drawn
//! as usual. An error from a frame of the check is returned in place of the app frame's result. The
//! buffer holds what was on screen, so it is wiped as soon as it was read.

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

/// The check's render pass or its swapchain could not be made, so there is no check.
pub(in crate::vulkan) const WARN_RETENTION_UNAVAILABLE: &str = "RetentionUnavailable";

/// The marker and the frames after it, with room for one that is skipped.
const MAX_CHECK_DRAWS: u32 = MAX_RETENTION_FRAMES + 2;

/// How often a swapchain that is replaced during the check gives it a new budget.
const MAX_CHECK_REARMS: u32 = 2;

/// The image is in `PRESENT_SRC_KHR` when it is acquired again. A copy from `UNDEFINED` could lose
/// the content. The way back ends at the colour attachment output stage, so the frame's render pass
/// waits for the copy.
const BEFORE_COPY: (ImageUse, ImageUse) = (ImageUse::Presentable, ImageUse::TransferRead);
const AFTER_COPY: (ImageUse, ImageUse) = (ImageUse::TransferRead, ImageUse::Presentable);

const BEFORE_HOLD: (ImageUse, ImageUse) = BEFORE_LOAD_PASS;

/// The check counts only with the lab override.
pub(in crate::vulkan) fn allowed_retention_check(
    lab_override: bool,
    check: Option<RetentionCheck>,
) -> Option<RetentionCheck> {
    check.filter(|_| lab_override)
}

/// The look check needs the app's own swapchain, but a partial check adds `TRANSFER_SRC` to it.
fn look_without_partial_check(
    check: Option<RetentionCheck>,
    partial_check_live: bool,
) -> Option<RetentionCheck> {
    check.filter(|check| !(partial_check_live && *check == RetentionCheck::Look))
}

/// A copy that was recorded, with the buffer it writes.
struct PendingCopy {
    buffer: HostBuffer,
    /// The slot of the frame that holds the copy.
    frame: usize,
    /// A copy whose frame was not submitted was never written, and no fence covers it.
    submitted: bool,
}

/// The state of the check.
pub(in crate::vulkan) struct Retention {
    mode: RetentionCheck,
    sequence: Sequence,
    /// For the line: the number of images and the surface's `supportedUsageFlags`.
    images: u32,
    usage: u32,
    /// Whether the current frames belong to the check and not to the app.
    driving: bool,
    /// What the current frame does.
    kind: FrameKind,
    /// The marker's colour, straight sRGB.
    marker: [u8; 3],
    /// Null for the byte check.
    load_pass: vk::RenderPass,
    pending: Option<PendingCopy>,
    /// A buffer the GPU may still write after a failed wait. [`Retention::destroy`] wipes and frees
    /// it.
    stranded: Option<HostBuffer>,
    /// The line of the last check.
    due: Option<String>,
    /// Changes when the swapchain is replaced during a check.
    arms: u32,
}

impl Retention {
    /// # Safety
    /// `d` is valid, and `format` is the swapchain's.
    pub(in crate::vulkan) unsafe fn new(
        d: &ash::Device,
        format: vk::Format,
        mode: RetentionCheck,
    ) -> Result<Self, RenderError> {
        let mut retention = Self::bare_state(mode);
        if mode == RetentionCheck::Look {
            // SAFETY: valid device (caller).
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

    /// A check without GPU objects.
    #[cfg(test)]
    fn bare(mode: RetentionCheck) -> Self {
        Self::bare_state(mode)
    }

    pub(in crate::vulkan) fn wants_transfer_src(&self) -> bool {
        self.mode == RetentionCheck::Bytes
    }

    /// Starts a check on a new swapchain. It ends at once without a result when the byte check has
    /// no `TRANSFER_SRC`, or when an earlier buffer is still stranded, since there is room for one
    /// only.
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

    /// There is no swapchain to check.
    pub(in crate::vulkan) fn disarm(&mut self) {
        self.sequence = Sequence::refused(self.mode, Why::FrameFailed);
    }

    fn arm_count(&self) -> u32 {
        self.arms
    }

    /// The frame's commands could not be set up. It is drawn as usual, and the check ends without a
    /// result.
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

    /// Whether the frames from now on belong to the check.
    fn drive(&mut self, on: bool) {
        self.driving = on;
    }

    fn abandon(&mut self, why: Why) {
        self.sequence.abandon(why);
    }

    /// Returns what the frame in `image` does.
    pub(in crate::vulkan) fn begin_frame(&mut self, image: u32) -> FrameKind {
        self.kind = if self.driving {
            self.sequence.begin_frame(image)
        } else {
            FrameKind::Ordinary
        };
        self.kind
    }

    pub(in crate::vulkan) fn frame_kind(&self) -> FrameKind {
        self.kind
    }

    pub(in crate::vulkan) fn frame_presented(&mut self) {
        if self.driving {
            self.sequence.frame_presented();
        }
    }

    /// The marker's colour for an app that clears to `app_clear`, kept for the comparison.
    fn marker_for(&mut self, app_clear: Rgba) -> Rgba {
        let marker = marker_clear(app_clear);
        self.marker = [marker.0, marker.1, marker.2];
        marker
    }

    /// The colour of a frame that replaces the app's. `None` for a frame that draws the app's
    /// scene.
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

    /// The look check leaves the marker on the screen.
    fn restores_app_frame(&self) -> bool {
        self.mode == RetentionCheck::Bytes
    }

    /// A second copy would replace a buffer that was not wiped.
    fn can_start_copy(&self) -> bool {
        self.pending.is_none()
    }

    /// The fence of the submitted frame covers its copy now.
    pub(in crate::vulkan) fn frame_submitted(&mut self) {
        if let Some(pending) = self.pending.as_mut() {
            pending.submitted = true;
        }
    }

    /// Ends the check and makes its line. `copy` is the result of the copied image.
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

    /// The line of the last check, once.
    pub(in crate::vulkan) fn take_line(&mut self) -> Option<String> {
        self.due.take()
    }

    /// # Safety
    /// `d` is the device of the objects, and no submission that uses them is pending.
    pub(in crate::vulkan) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. Null handles are ignored.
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

    /// The render pass for a [`FrameKind::Hold`] frame, else `None`.
    pub(in crate::vulkan) fn hold_pass(&self) -> Option<vk::RenderPass> {
        (self.kind == FrameKind::Hold).then_some(self.load_pass)
    }
}

/// Compares the copied image and wipes the buffer.
///
/// # Safety
/// As [`HostBuffer::read`], and nothing writes the buffer afterwards.
unsafe fn judge_and_wipe(buffer: &mut HostBuffer, marker: [u8; 3]) -> Reading {
    // SAFETY: this function's contract.
    let reading = reading_of_bytes(unsafe { buffer.read() }, marker);
    // SAFETY: no submission writes the buffer any more (caller).
    unsafe { buffer.wipe_front(buffer.size) };
    reading
}

/// What [`run_check_draws`] needs of the backend.
trait CheckOps {
    /// Draws the kept scene. Returns whether it was presented.
    fn present_last(&mut self) -> Result<bool, RenderError>;
    fn is_running(&self) -> bool;
    /// Ends the check without a result.
    fn abandon(&mut self, why: Why);
    /// Whether the frames from now on belong to the check.
    fn drive(&mut self, on: bool);
    /// Changes when the swapchain is replaced.
    fn arm_count(&self) -> u32;
}

/// Draws the frames of the check. A frame that did not reach the screen is drawn again. A swapchain
/// that is replaced meanwhile starts a new check with a new budget, at most [`MAX_CHECK_REARMS`]
/// times. The first error ends the check.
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

/// Without a kept scene there is nothing to draw, and the swapchain's one check would be wasted.
fn check_is_due(frame_went_well: bool, running: bool, has_kept_scene: bool) -> bool {
    frame_went_well && running && has_kept_scene
}

impl VulkanBackend {
    /// Makes the check and starts it on the swapchain. The byte check needs `TRANSFER_SRC`, so it
    /// makes the swapchain again.
    ///
    /// # Safety
    /// `init` has run, and no command buffer is recording.
    pub(in crate::vulkan) unsafe fn start_retention(&mut self, check: Option<RetentionCheck>) {
        let live = self.lab.as_ref().is_some_and(|lab| lab.partial.is_some());
        let Some(check) = look_without_partial_check(check, live) else {
            if check.is_some() {
                self.warn(WARN_RETENTION_UNAVAILABLE);
            }
            return;
        };
        // SAFETY: `init` made the device (caller).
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
            // The next draw makes a swapchain and starts the check on it.
            self.warn(WARN_RETENTION_UNAVAILABLE);
        }
    }

    /// Starts the check on a new swapchain, or stops it when there is none.
    pub(in crate::vulkan) fn arm_retention(&mut self) {
        let Some(retention) = self.retention.as_mut() else {
            return;
        };
        match self.swapchain.as_ref() {
            Some(sc) => retention.arm(sc.image_count(), sc.supported_usage, sc.transfer_src),
            None => retention.disarm(),
        }
    }

    pub(in crate::vulkan) fn retention_wants_transfer_src(&self) -> bool {
        self.retention
            .as_ref()
            .is_some_and(Retention::wants_transfer_src)
    }

    /// What the frame in `image` does.
    pub(in crate::vulkan) fn retention_begin_frame(&mut self, image: u32) -> FrameKind {
        self.retention
            .as_mut()
            .map_or(FrameKind::Ordinary, |r| r.begin_frame(image))
    }

    /// What the current frame does.
    pub(in crate::vulkan) fn retention_frame_kind(&self) -> FrameKind {
        self.retention
            .as_ref()
            .map_or(FrameKind::Ordinary, Retention::frame_kind)
    }

    /// Runs the check after a frame that went well. An error of the check replaces `result`.
    pub(in crate::vulkan) fn run_retention_check<T>(
        &mut self,
        result: Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        let running = CheckOps::is_running(self);
        if !check_is_due(result.is_ok(), running, self.kept.last.is_some()) {
            return result;
        }
        let drawn = run_check_draws(self);
        // SAFETY: no command buffer is recording. The call waits for the frame's fence itself.
        let copy = unsafe { self.finish_retention_copy() };
        let restores = match self.retention.as_mut() {
            Some(retention) => {
                retention.settle(copy);
                retention.restores_app_frame()
            }
            None => false,
        };
        // The check's frames replaced the app's, so draw the app's scene once more.
        let restored = if restores && drawn.is_ok() {
            PurgeOps::present_last(self).map(|_| ())
        } else {
            Ok(())
        };
        drawn.and(restored).and(result)
    }

    /// The colour of a frame that replaces the app's. `None` for the app's own.
    pub(in crate::vulkan) fn retention_clear_for(
        &mut self,
        kind: FrameKind,
        app_clear: Rgba,
    ) -> Option<Rgba> {
        self.retention.as_mut()?.clear_for(kind, app_clear)
    }

    pub(in crate::vulkan) fn retention_submitted(&mut self) {
        if let Some(retention) = self.retention.as_mut() {
            retention.frame_submitted();
        }
    }

    pub(in crate::vulkan) fn retention_presented(&mut self) {
        if let Some(retention) = self.retention.as_mut() {
            retention.frame_presented();
        }
    }

    /// Reads the copy after its frame's fence and frees the buffer. `None` without a copy or when
    /// it could not be read.
    ///
    /// # Safety
    /// No command buffer is recording.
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
            // SAFETY: no submission used the buffer.
            unsafe { buffer.destroy(d) };
            return None;
        }
        let fence = self.frames[frame].in_flight;
        // SAFETY: the fence belongs to this device and outlives the wait.
        let failure = unsafe { wait_for_copy(d, fence) };
        if buffer_fate(failure.as_ref()) == BufferFate::Keep {
            retention.stranded = Some(buffer);
            return None;
        }
        let reading = match failure {
            // SAFETY: the submission has finished, and it ended with a barrier to the host.
            None => unsafe { read_copy(d, &mut buffer, marker) },
            Some(_) => None,
        };
        // SAFETY: the copy has finished, or the device is idle or lost.
        unsafe { buffer.destroy(d) };
        reading
    }
}

/// Waits for `fence`, and when that fails, until the device is idle. `None` when the fence
/// signalled.
///
/// # Safety
/// `fence` belongs to `d` and outlives the call, and only this thread uses the queue.
pub(super) unsafe fn wait_for_copy(d: &ash::Device, fence: vk::Fence) -> Option<LabFailure> {
    // SAFETY: this function's contract.
    if unsafe { d.wait_for_fences(&[fence], true, WAIT_TIMEOUT_NS) }.is_ok() {
        return None;
    }
    // SAFETY: this function's contract.
    Some(after_failed_wait(unsafe { d.device_wait_idle() }))
}

/// Records what the frame needs before its render pass. When that fails, the frame is drawn as
/// usual and the check ends.
///
/// # Safety
/// `cmd` is frame `fi`'s and is recording outside a render pass. The frame's fence was waited on,
/// and the image was acquired with the semaphore that its submit waits for at
/// `COLOR_ATTACHMENT_OUTPUT`. The image was presented before, so it is in `PRESENT_SRC_KHR`. For a
/// copy the swapchain has `TRANSFER_SRC`.
pub(in crate::vulkan) unsafe fn record_retention_commands(
    gpu: &Gpu,
    sc: &Swapchain,
    retention: &mut Retention,
    cmd: vk::CommandBuffer,
    fi: usize,
    image_index: u32,
) {
    // SAFETY: the swapchain is valid and outlives this frame's recording.
    let Ok(Some(image)) = (unsafe { sc.image(gpu, image_index) }) else {
        return retention.setup_failed(Why::ImageUnavailable);
    };
    match retention.frame_kind() {
        // SAFETY: this function's contract.
        FrameKind::CopyThenFiller => unsafe {
            record_copy_frame(gpu, sc.extent, retention, cmd, fi, image);
        },
        // SAFETY: this function's contract.
        FrameKind::Hold => unsafe { record_hold_barrier(&gpu.device, cmd, image) },
        FrameKind::Ordinary | FrameKind::Marker | FrameKind::Filler => {}
    }
}

/// # Safety
/// `cmd` is recording outside a render pass. `image` is in `PRESENT_SRC_KHR` and was acquired with
/// the semaphore that the frame's submit waits for at `COLOR_ATTACHMENT_OUTPUT`.
unsafe fn record_hold_barrier(d: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image) {
    // SAFETY: this function's contract. The barrier starts at the stage where the submit waits for
    // the acquire, so it runs after it.
    unsafe { record_image_barrier(d, cmd, image, BEFORE_HOLD.0, BEFORE_HOLD.1) };
}

/// Records the copy of `image` to a new buffer, which [`VulkanBackend::finish_retention_copy`]
/// reads.
///
/// # Safety
/// As [`record_retention_commands`] for a copy frame. The image has `extent`.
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
    // An earlier buffer that was not read yet must not be replaced without a wipe.
    if !retention.can_start_copy() || !fits_target(size) {
        return retention.setup_failed(Why::CopyFailed);
    }
    let Ok(buffer) = HostBuffer::new_for_readback(gpu, target_bytes(size, TEXEL_BYTES), usage)
    else {
        return retention.setup_failed(Why::CopyFailed);
    };
    // SAFETY: this function's contract. The buffer has `TRANSFER_DST` usage and the size of the
    // image.
    unsafe { record_copy(&gpu.device, cmd, image, buffer.buffer, extent) };
    retention.pending = Some(PendingCopy {
        buffer,
        frame: fi,
        submitted: false,
    });
}

/// Makes the copy visible to the host, compares it and wipes the buffer. `None` when it cannot be
/// read.
///
/// # Safety
/// As [`judge_and_wipe`], and `d` is the buffer's device.
unsafe fn read_copy(d: &ash::Device, buffer: &mut HostBuffer, marker: [u8; 3]) -> Option<Reading> {
    // SAFETY: the submission that wrote the buffer has finished (caller).
    let visible = unsafe { buffer.invalidate(d) };
    if visible.is_err() {
        // SAFETY: as above.
        unsafe { buffer.wipe_front(buffer.size) };
        return None;
    }
    // SAFETY: this function's contract, and the writes are visible now.
    Some(unsafe { judge_and_wipe(buffer, marker) })
}

/// # Safety
/// `cmd` is recording outside a render pass. `image` has `extent` and `TRANSFER_SRC` usage, is in
/// `PRESENT_SRC_KHR`, and was acquired with the semaphore that the frame's submit waits for at
/// `COLOR_ATTACHMENT_OUTPUT`. `buffer` has `TRANSFER_DST` usage and holds the image.
unsafe fn record_copy(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    buffer: vk::Buffer,
    extent: vk::Extent2D,
) {
    // SAFETY: this function's contract. The first barrier starts at the stage where the submit
    // waits for the acquire, so the copy runs after it.
    unsafe {
        record_image_barrier(d, cmd, image, BEFORE_COPY.0, BEFORE_COPY.1);
        record_copy_to_buffer(d, cmd, image, buffer, extent);
        record_buffers_to_host(d, cmd, [buffer]);
        record_image_barrier(d, cmd, image, AFTER_COPY.0, AFTER_COPY.1);
    }
}
