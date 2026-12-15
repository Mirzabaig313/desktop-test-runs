//! The lab's readback check: on each frame drawn, the frame's scene is drawn twice into the
//! lab's offscreen image, each result is copied to a host-visible buffer, and the two buffers
//! are compared on the render thread. Set A is today's interpolated pipelines. Set B is the
//! position-coordinates pipelines for `identity=coordinates`, and set A again for
//! `identity=self`, the harness's own check: if two draws with one set differ, the readback
//! itself adds a difference. The check logs numbers only: how many pixels differ, by how much at
//! most, over how many, and whether that passes (`identity::identity_line`). It never logs a
//! pixel, a hash or a position (design 10.4, rule 7).
//!
//! With the opaque path on, a runs frame draws its interiors flat in both sets, so the check
//! compares the sets on the strips and the other primitives; a strip's clip has integer edges, so
//! the clip-tested and clamped quad shaders give it the same pixels. A depth frame is skipped
//! whether or not the lab has a depth pass (`draw_plan::lab_users_run`): the two sets are colour-only
//! pipeline sets with no depth variants, so neither can draw a depth frame, and one
//! `IdentityUnavailable` is counted for it.
//!
//! The check is for the lab only: the app allowed the lab override and the lab property set
//! `identity=` (`BackendChoices`). With it off nothing here exists and a frame records the
//! commands it did before.
//!
//! What lives how long, and who destroys it:
//!
//! - The lab's render pass, command buffer and fence, shared with replay ([`super::Lab`]).
//! - [`super::Target`], the offscreen image, one for each check frame, as for replay.
//! - [`ReadbackBuffers`], two buffers of the image's size, one for each check frame (three for
//!   the opaque check with the depth comparison, which shares the type and its release,
//!   [`VulkanBackend::release_pair`]). They are
//!   made, filled, read and freed inside [`VulkanBackend::identity_frame`]; they hold the
//!   rendered frame, so they are wiped (`HostBuffer::destroy`, which zeroes the whole mapping
//!   with the crate's `wipe`) before they are freed, and the image is cleared to zero in the
//!   same command buffer after both copies. When the wait fails and the device cannot be waited
//!   idle, the GPU may still write them, so they are kept in the lab with the image
//!   (`LabFailure::GpuMayStillUse`, [`buffer_fate`]) and wiped and freed by the lab's destroy.
//!
//! What one check frame allocates: on the GPU, one image with its memory, view and framebuffer
//! (as a replay frame) and two buffers with their memory, 3 x 13,978,432 bytes at 1268 by 2756,
//! all freed before the draw returns; on the Rust heap, two `Vec`s for each check frame, the
//! memory type lookup of each buffer (`Gpu::memory_type` collects the device's types into a
//! `Vec`), plus the image's lookup on the first lab frame or when its requirements change (the
//! lab caches it, and the lookup can run twice when no `DEVICE_LOCAL` type fits), and the log
//! line's text when it is taken. The comparison reads the two mappings in place and copies
//! nothing.

#[cfg(test)]
mod tests;

use ash::vk;

use super::{
    ImageUse, Lab, LabFailure, ReplayFrame, TEXEL_BYTES, Target, WARN_IDENTITY_FAILED,
    record_clear, record_image_barrier, record_pass_barrier, target_bytes,
};
use crate::backend::RenderError;
use crate::color::Rgba;
use crate::identity::{
    ImageDifference, SizesDiffer, check_passes, identity_line, try_compare_rgba,
};
use crate::pack::ARRAYS;
use crate::pack::opaque::FrameOrdering;
use crate::pipelines::PipelineSet;
use crate::renderer_config::IdentityCheck;
use crate::scene::Scene;
use crate::vulkan::VulkanBackend;
use crate::vulkan::device::{Gpu, HostBuffer};

/// The check the lab runs: `check` when the config allows the lab override, else none.
pub(in crate::vulkan) fn allowed_identity_check(
    lab_override: bool,
    check: Option<IdentityCheck>,
) -> Option<IdentityCheck> {
    check.filter(|_| lab_override)
}

/// The two pipeline sets a check draws with, A then B. A is today's interpolated set by name,
/// not the backend's own set, which is the position set when stage 0b is on. The clamp check
/// compares the clamped set against the position set: stage 1 is judged against stage 0b.
pub(super) fn sets_for(check: IdentityCheck) -> (PipelineSet, PipelineSet) {
    match check {
        IdentityCheck::Coordinates => (PipelineSet::Interpolated, PipelineSet::Position),
        IdentityCheck::SelfCheck => (PipelineSet::Interpolated, PipelineSet::Interpolated),
        IdentityCheck::Clamp => (PipelineSet::Position, PipelineSet::Clamped),
        // Not read: this lab frame draws a pair only for the checks above. The partial check
        // records its own copies in the frame's command buffer (`partial_check`), and the
        // opaque check draws its own packings (`opaque_check`); their arms name the self
        // check's pair so that this function stays total.
        IdentityCheck::Partial | IdentityCheck::Opaque => {
            (PipelineSet::Interpolated, PipelineSet::Interpolated)
        }
    }
}

/// The outcome of one comparison of a check frame, numbers only. It has no `Debug`: the
/// difference's derived `Debug` prints a position.
#[derive(Clone, Copy)]
pub(super) struct Verdict {
    check: IdentityCheck,
    /// The ordering compared, for the opaque check's comparison of stage 1 with stage 2 in one
    /// ordering; `None` for the checks that compare one pair of images.
    ordering: Option<FrameOrdering>,
    difference: ImageDifference,
    pixels: u64,
    pass: bool,
}

impl Verdict {
    /// The log line of this verdict (numbers only); the text is the only allocation.
    pub(super) fn line(&self) -> String {
        identity_line(
            self.check,
            self.ordering,
            &self.difference,
            self.pixels,
            self.pass,
        )
    }

    /// Which slot of [`Verdicts`] holds it: the opaque check's comparison in runs has the second,
    /// every other verdict the first.
    fn slot(&self) -> usize {
        usize::from(self.ordering == Some(FrameOrdering::Runs))
    }
}

/// The verdicts one check frame leaves due: at most one for each comparison. Every check has
/// one comparison but the opaque check's depth frame, which compares stage 1 with depth and
/// with runs.
pub(super) type Verdicts = [Option<Verdict>; MAX_VERDICTS];

/// How many comparisons one check frame makes at most.
pub(super) const MAX_VERDICTS: usize = 2;

/// The log lines of `verdicts`, one for each verdict and a line break between them; `None` when
/// there is none.
pub(super) fn lines_of(verdicts: &Verdicts) -> Option<String> {
    let lines: Vec<String> = verdicts.iter().flatten().map(Verdict::line).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Compares the two images `a` and `b` (4 bytes a pixel, rows of `width` pixels, `pixels` pixels
/// in all) and judges the difference by `check`'s bound. An error when they differ in length.
pub(super) fn check_verdict(
    check: IdentityCheck,
    a: &[u8],
    b: &[u8],
    width: u32,
    pixels: u64,
) -> Result<Verdict, SizesDiffer> {
    ordered_verdict(check, None, a, b, width, pixels)
}

/// [`check_verdict`] for a comparison made in `ordering` (the opaque check's).
pub(super) fn ordered_verdict(
    check: IdentityCheck,
    ordering: Option<FrameOrdering>,
    a: &[u8],
    b: &[u8],
    width: u32,
    pixels: u64,
) -> Result<Verdict, SizesDiffer> {
    let difference = try_compare_rgba(a, b, width)?;
    let pass = check_passes(check, &difference, pixels);
    Ok(Verdict {
        check,
        ordering,
        difference,
        pixels,
        pass,
    })
}

/// What the lab keeps of the readback check: which check, and the verdicts not yet logged.
pub(super) struct IdentityState {
    check: IdentityCheck,
    due: Verdicts,
}

impl IdentityState {
    pub(super) fn new(check: IdentityCheck) -> Self {
        Self {
            check,
            due: [None; MAX_VERDICTS],
        }
    }

    /// Whether the check reads the lab's two draws back (`coordinates`, `self`, `clamp`): the
    /// partial check records its own copies in each frame, and the opaque check draws its own
    /// packings.
    pub(super) fn reads_back(&self) -> bool {
        !matches!(self.check, IdentityCheck::Partial | IdentityCheck::Opaque)
    }

    /// Notes a check frame's verdict, replacing one of its comparison nobody took (the render
    /// thread takes the lines once for each wake, and a redraw in the same wake draws another
    /// check frame). A failing verdict that nobody took is kept over a passing one of the same
    /// comparison, so a failure is never masked by the frame after it.
    pub(super) fn note(&mut self, verdict: Verdict) {
        let slot = &mut self.due[verdict.slot()];
        let masks_failure = verdict.pass && slot.is_some_and(|due| !due.pass);
        if !masks_failure {
            *slot = Some(verdict);
        }
    }

    /// The lines that are due, once; `None` when none is. The text is the only allocation.
    pub(super) fn take_line(&mut self) -> Option<String> {
        lines_of(&self.take_verdicts())
    }

    /// The verdicts that are due, once, for a lab that ends (`KeptLines`).
    pub(super) fn take_verdicts(&mut self) -> Verdicts {
        std::mem::take(&mut self.due)
    }
}

/// What happens to the readback buffers when a check frame ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BufferFate {
    /// Nothing of them is pending on the GPU: wipe the mappings and free them.
    WipeAndFree,
    /// The GPU may still write them: keep them in the lab, which wipes and frees them in its
    /// destroy, after the backend's idle wait.
    Keep,
}

/// The fate of the buffers after a frame that failed with `failure`, or succeeded (`None`). It
/// is the image's rule ([`LabFailure::must_strand`]): a refused comparison and a failure before
/// the submit are [`LabFailure::Clean`], and the buffers, which hold the rendered frame, are
/// wiped on every one of those paths.
pub(super) fn buffer_fate(failure: Option<&LabFailure>) -> BufferFate {
    match failure {
        Some(failure) if failure.must_strand() => BufferFate::Keep,
        _ => BufferFate::WipeAndFree,
    }
}

/// The host-visible buffers one check frame copies its images to, with `TRANSFER_DST` usage:
/// two, or three for the opaque check of a depth device (stage 1, depth, runs). Each is in
/// `HOST_VISIBLE | HOST_CACHED` memory where the device has it, because the host reads 14 MB from
/// each and uncached memory reads slowly, else in `HOST_VISIBLE | HOST_COHERENT` memory
/// (`HostBuffer::new_for_readback`). A cached type that is not coherent is invalidated after the
/// fence wait ([`ReadbackBuffers::read`]) and flushed after the wipe (`HostBuffer::destroy`).
pub(super) struct ReadbackBuffers {
    pub(super) first: HostBuffer,
    pub(super) second: HostBuffer,
    /// The opaque check's third image; `None` for every other check.
    pub(super) third: Option<HostBuffer>,
}

impl ReadbackBuffers {
    /// Makes two buffers of `bytes` bytes each, and a third with `third`; an error leaves
    /// nothing.
    pub(super) fn new(gpu: &Gpu, bytes: u64, third: bool) -> Result<Self, RenderError> {
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let mut made = Self {
            first: HostBuffer::new_for_readback(gpu, bytes, usage)?,
            second: HostBuffer::null(),
            third: None,
        };
        let rest = (|| {
            made.second = HostBuffer::new_for_readback(gpu, bytes, usage)?;
            if third {
                made.third = Some(HostBuffer::new_for_readback(gpu, bytes, usage)?);
            }
            Ok(())
        })();
        match rest {
            Ok(()) => Ok(made),
            Err(e) => {
                // SAFETY: the buffers were never used by the GPU; a null one is ignored.
                unsafe { made.destroy(&gpu.device) };
                Err(e)
            }
        }
    }

    /// The buffers in order: the first, the second and the third when there is one.
    pub(super) fn all(&self) -> impl Iterator<Item = &HostBuffer> {
        [&self.first, &self.second]
            .into_iter()
            .chain(self.third.as_ref())
    }

    /// Wipes the mappings and frees the buffers.
    ///
    /// # Safety
    /// `d` is the buffers' device, and no submission that writes them is pending: the fence of
    /// the submission that filled them was waited on, or none was made, or the device is idle or
    /// lost.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: nothing writes the buffers (caller); `HostBuffer::destroy` zeroes the whole
        // mapping with the crate's `wipe` before it frees the memory.
        unsafe {
            self.first.destroy(d);
            self.second.destroy(d);
            if let Some(third) = self.third.as_mut() {
                third.destroy(d);
            }
        }
    }

    /// The first two mappings, to compare in place, after making the device's writes visible to
    /// the host (an invalidate for a buffer whose memory is not coherent). An error when an
    /// invalidate fails.
    ///
    /// # Safety
    /// `d` is the buffers' device, the fence of the submission that filled both buffers was
    /// waited on, and that submission ended with a `TRANSFER_WRITE` to `HOST_READ` barrier on
    /// each ([`record_buffers_to_host`]).
    pub(super) unsafe fn read(&self, d: &ash::Device) -> Result<(&[u8], &[u8]), vk::Result> {
        // SAFETY: the caller's duties are `HostBuffer::invalidate`'s and `HostBuffer::read`'s:
        // the fence wait is done, the barrier made the writes available, and the invalidate
        // just made them visible where the memory is not coherent.
        unsafe {
            self.first.invalidate(d)?;
            self.second.invalidate(d)?;
            Ok((self.first.read(), self.second.read()))
        }
    }

    /// The third mapping, when there is one, as [`ReadbackBuffers::read`] gives the first two.
    ///
    /// # Safety
    /// As [`ReadbackBuffers::read`], for the third buffer.
    pub(super) unsafe fn read_third(&self, d: &ash::Device) -> Result<Option<&[u8]>, vk::Result> {
        let Some(third) = self.third.as_ref() else {
            return Ok(None);
        };
        // SAFETY: the caller's duties, as in `read`.
        unsafe {
            third.invalidate(d)?;
            Ok(Some(third.read()))
        }
    }
}

impl VulkanBackend {
    /// Runs the readback check for the frame being recorded, when it is on. Counts one
    /// `IdentityFailed` warning and ends the lab when the frame fails; the user's frame is not
    /// affected.
    ///
    /// # Safety
    /// As [`VulkanBackend::replay_frame`]: the frame's fence was waited on and its instances are
    /// written to its ring slice at `offsets`, the atlases are not being recreated, and no lab
    /// submission is pending.
    pub(in crate::vulkan) unsafe fn identity_frame(
        &mut self,
        scene: &Scene,
        clear: Rgba,
        offsets: [(u64, u32); ARRAYS],
    ) {
        let Some((check, reads_back)) = self
            .lab
            .as_ref()
            .and_then(|lab| lab.identity.as_ref())
            .map(|state| (state.check, state.reads_back()))
        else {
            return;
        };
        // The partial check records its own commands in the frame (`partial_check`), and the
        // opaque check draws its own packings (`opaque_check`).
        if !reads_back {
            return;
        }
        let Some(extent) = self.swapchain.as_ref().map(|sc| sc.extent) else {
            return;
        };
        let Some(mut lab) = self.lab.take() else {
            return;
        };
        let frame = ReplayFrame {
            scene,
            clear,
            offsets,
            extent,
        };
        // SAFETY: this function's contract; the lab was made on this device and its pass is the
        // lab pass for the swapchain's format.
        match unsafe { self.identity_once(&mut lab, &frame, check) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// Makes the offscreen image of a check frame and the two buffers its copies go to, for the
    /// lab's pass and `extent`; an error leaves nothing ([`LabFailure::Clean`]: nothing was
    /// submitted). The buffers are made only after the image passed `fits_target`, so each is at
    /// most `MAX_REPLAY_TARGET_BYTES` and a check frame holds at most three times that. The
    /// partial check makes its pair here too, with a depth half (`with_depth`) for a depth frame;
    /// the readback check's frames are never depth frames.
    ///
    /// # Safety
    /// `lab` was made on this device.
    pub(super) unsafe fn make_pair(
        &self,
        lab: &mut Lab,
        extent: vk::Extent2D,
        with_depth: bool,
    ) -> Result<(Target, ReadbackBuffers), LabFailure> {
        // SAFETY: the caller's duty.
        unsafe { self.make_pair_of(lab, extent, (with_depth, false)) }
    }

    /// [`VulkanBackend::make_pair`] with a depth half for `with_depth` and a third buffer for
    /// `third` (the opaque check's, which holds three images at most, so a check frame holds four
    /// times `MAX_REPLAY_TARGET_BYTES` at most).
    ///
    /// # Safety
    /// `lab` was made on this device.
    pub(super) unsafe fn make_pair_of(
        &self,
        lab: &mut Lab,
        extent: vk::Extent2D,
        (with_depth, third): (bool, bool),
    ) -> Result<(Target, ReadbackBuffers), LabFailure> {
        // SAFETY: the device is valid (caller), the passes are the lab's for the swapchain's
        // format.
        let mut target =
            unsafe { lab.new_target(&self.gpu, self.format.format, extent, with_depth) }
                .map_err(|_| LabFailure::Clean)?;
        let bytes = target_bytes((extent.width, extent.height), TEXEL_BYTES);
        let Ok(buffers) = ReadbackBuffers::new(&self.gpu, bytes, third) else {
            // SAFETY: the GPU never used the image: nothing was submitted.
            unsafe { target.destroy(&self.gpu.device) };
            return Err(LabFailure::Clean);
        };
        Ok((target, buffers))
    }

    /// One check frame: makes the image and the buffers, draws, copies, compares, notes the
    /// verdict, and wipes and frees what it made, or keeps it in the lab when the GPU may still
    /// use it.
    ///
    /// # Safety
    /// As [`VulkanBackend::identity_frame`], with `lab` made on this device and `check` the
    /// lab's check.
    unsafe fn identity_once(
        &mut self,
        lab: &mut Lab,
        frame: &ReplayFrame<'_>,
        check: IdentityCheck,
    ) -> Result<(), LabFailure> {
        // SAFETY: this function's contract: the lab was made on this device.
        let (target, buffers) = unsafe { self.make_pair(lab, frame.extent, false) }?;
        // SAFETY: this function's contract; `target` and `buffers` were made for the lab's
        // pass and the surface's extent, and each buffer holds the image's size.
        let outcome = unsafe { self.run_readback(lab, &target, &buffers, frame, check) };
        // SAFETY: the outcome is that of the one submission that used the pair.
        unsafe { self.release_pair(lab, (target, buffers), outcome.as_ref().err()) };
        let verdict = outcome?;
        if let Some(state) = lab.identity.as_mut() {
            state.note(verdict);
        }
        Ok(())
    }

    /// Ends a check frame's image and buffers: wiped and freed when nothing of them can still be
    /// in use, else kept in the lab with the image for its destroy ([`buffer_fate`]). The one
    /// place the readback checks and the opaque check decide it.
    ///
    /// # Safety
    /// `failure` is how the one submission that used the pair ended (`None` for a success), or
    /// no submission was made, and `lab` was made on this device.
    pub(super) unsafe fn release_pair(
        &self,
        lab: &mut Lab,
        (mut target, mut buffers): (Target, ReadbackBuffers),
        failure: Option<&LabFailure>,
    ) {
        match buffer_fate(failure) {
            BufferFate::Keep => {
                lab.strand(target);
                lab.strand_buffers(buffers);
            }
            BufferFate::WipeAndFree => {
                let d = &self.gpu.device;
                // SAFETY: the submission's fence was waited on (it finished, and the clear is its
                // last command), or the submission was never made, or the device is idle or lost
                // (`LabFailure::Clean`).
                unsafe {
                    buffers.destroy(d);
                    target.destroy(d);
                }
            }
        }
    }

    /// Records, submits and waits for the two draws and their copies, then compares the buffers.
    ///
    /// # Safety
    /// As [`VulkanBackend::identity_once`], with `target` and `buffers` made for the lab's pass
    /// and the surface's extent, and each buffer at least as large as the image.
    unsafe fn run_readback(
        &mut self,
        lab: &Lab,
        target: &Target,
        buffers: &ReadbackBuffers,
        frame: &ReplayFrame<'_>,
        check: IdentityCheck,
    ) -> Result<Verdict, LabFailure> {
        // SAFETY: the lab's command buffer is not pending (each lab frame waits for its own),
        // and the rest is this function's contract; the position set exists when `sets` names
        // it, and so does the clamped one (`identity_with_its_pipelines` checked both before the
        // lab was made).
        unsafe { self.record_readback(lab, target, buffers, frame, sets_for(check)) }
            .map_err(|_| LabFailure::Clean)?;
        // SAFETY: the buffer was just recorded and ended; this thread is the only one that uses
        // the queue (the backend is used from one thread at a time).
        unsafe { self.submit_and_wait(lab) }?;
        // SAFETY: the wait returned `Ok`, so the submission finished; it ended with the
        // `HOST_READ` barrier on each buffer; the device is this backend's.
        let (first, second) =
            unsafe { buffers.read(&self.gpu.device) }.map_err(|_| LabFailure::Clean)?;
        let (width, height) = (frame.extent.width, frame.extent.height);
        let pixels = u64::from(width) * u64::from(height);
        check_verdict(check, first, second, width, pixels).map_err(|_| LabFailure::Clean)
    }

    /// Records the lab's command buffer: pass A, its copy, pass B, its copy, the barrier that
    /// makes the copies visible to the host, and the clear of the image.
    ///
    /// # Safety
    /// The lab's command buffer is not pending, `frame.offsets` are in the frame's ring slice,
    /// `target` was made for the lab's pass and `frame.extent`, each buffer holds at least the
    /// image's bytes, and the pipelines of both `sets` exist.
    unsafe fn record_readback(
        &mut self,
        lab: &Lab,
        target: &Target,
        buffers: &ReadbackBuffers,
        frame: &ReplayFrame<'_>,
        sets: (PipelineSet, PipelineSet),
    ) -> Result<(), vk::Result> {
        let cmd = lab.cmd;
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the buffer is not pending (caller), and its pool allows a reset.
        unsafe {
            self.gpu
                .device
                .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
            self.gpu.device.begin_command_buffer(cmd, &begin)?;
        }
        for (set, buffer) in [(sets.0, &buffers.first), (sets.1, &buffers.second)] {
            // SAFETY: `cmd` is recording outside a render pass (begun above, or ended by the
            // previous iteration's pass), and the rest is the caller's.
            unsafe { self.record_pass_and_copy(lab, target, frame, set, buffer.buffer) };
        }
        let d = &self.gpu.device;
        // SAFETY: `cmd` is recording outside a render pass. Both copies ran, so each buffer was
        // written by `TRANSFER_WRITE`, and the image is in `TRANSFER_SRC_OPTIMAL`: the barrier
        // before each copy put it there and the copy leaves it, which `record_clear` needs when
        // it is told the last use was a transfer read.
        unsafe {
            record_buffers_to_host(d, cmd, [buffers.first.buffer, buffers.second.buffer]);
            record_clear(d, cmd, target.image, ImageUse::TransferRead);
            d.end_command_buffer(cmd)
        }
    }

    /// Records one draw of the scene with `set` into `target` and the copy of the result to
    /// `buffer`, between barriers.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_scene_pass`], and `buffer` is a `TRANSFER_DST` buffer of at
    /// least the image's bytes.
    unsafe fn record_pass_and_copy(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        set: PipelineSet,
        buffer: vk::Buffer,
    ) {
        // SAFETY: the caller's duties: `cmd` is recording outside a render pass, `target` was
        // made for the lab's pass and the extent, and the pipelines of `set` exist.
        unsafe { self.record_scene_pass(lab, target, frame, set) };
        // SAFETY: the pass ended (above); `buffer` is the caller's.
        unsafe { self.record_copy_out(lab.cmd, target, frame.extent, buffer) };
    }

    /// Records, after a pass that drew into `target`, the barrier that moves the image to the
    /// transfer read, the copy of it to `buffer`, and the barrier that ends the copy's read.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, the pass before it drew into `target` and left
    /// the image in `ImageUse::ColourWrite`'s layout, and `buffer` is a `TRANSFER_DST` buffer of
    /// at least the image's bytes.
    pub(super) unsafe fn record_copy_out(
        &self,
        cmd: vk::CommandBuffer,
        target: &Target,
        extent: vk::Extent2D,
        buffer: vk::Buffer,
    ) {
        let d = &self.gpu.device;
        // SAFETY: the pass ended, so `cmd` is outside a render pass, and it left the image in
        // `ImageUse::ColourWrite`'s layout (`TARGET_FINAL_LAYOUT`, no change at its end). The
        // image barrier orders the colour writes before the transfer read and moves the image
        // to `TRANSFER_SRC_OPTIMAL`. The copy reads it in that layout and writes `buffer`, which
        // has `TRANSFER_DST` usage and the image's size. The pass barrier ends the copy's read
        // before the next pass (which starts from `UNDEFINED`) or the clear writes the image (a
        // write after a read).
        unsafe {
            record_image_barrier(
                d,
                cmd,
                target.image,
                ImageUse::ColourWrite,
                ImageUse::TransferRead,
            );
            record_copy_to_buffer(d, cmd, target.image, buffer, extent);
            record_pass_barrier(d, cmd);
        }
    }
}

/// Records the copy of the whole of `image` to the start of `buffer`, rows packed.
///
/// # Safety
/// `cmd` is recording outside a render pass; `image` is in `TRANSFER_SRC_OPTIMAL` with
/// `TRANSFER_SRC` usage and `extent` as its size; `buffer` has `TRANSFER_DST` usage and holds at
/// least `extent.width * extent.height * TEXEL_BYTES` bytes.
pub(super) unsafe fn record_copy_to_buffer(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    buffer: vk::Buffer,
    extent: vk::Extent2D,
) {
    let region = vk::BufferImageCopy::default()
        .buffer_offset(0)
        // 0 means rows and image heights are packed by the image's own extent.
        .buffer_row_length(0)
        .buffer_image_height(0)
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_offset(vk::Offset3D::default())
        .image_extent(vk::Extent3D {
            width: extent.width,
            height: extent.height,
            depth: 1,
        });
    // SAFETY: guaranteed by the caller.
    unsafe {
        d.cmd_copy_image_to_buffer(
            cmd,
            image,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            buffer,
            &[region],
        );
    }
}

/// Records the barrier that makes the transfer writes to `buffers` available to the host: a
/// `TRANSFER_WRITE` to `HOST_READ` dependency from the transfer stage to the host stage. The
/// buffers may be cached and not coherent, so an invalidate follows the fence wait
/// ([`ReadbackBuffers::read`]). The readback check passes two buffers, the retention check one.
///
/// # Safety
/// `cmd` is recording outside a render pass, and each of `buffers` is a buffer of `d`.
pub(super) unsafe fn record_buffers_to_host<const N: usize>(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    buffers: [vk::Buffer; N],
) {
    let barriers = buffers.map(|buffer| {
        vk::BufferMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .buffer(buffer)
            .offset(0)
            .size(vk::WHOLE_SIZE)
    });
    // SAFETY: guaranteed by the caller.
    unsafe {
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::HOST,
            vk::DependencyFlags::empty(),
            &[],
            &barriers,
            &[],
        );
    }
}
