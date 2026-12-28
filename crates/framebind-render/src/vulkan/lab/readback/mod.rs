//! The readback check: draws a frame twice into the lab's offscreen image, each time with other
//! pipelines, and compares the two pixel by pixel. With `identity=self` both draws use the same
//! pipelines, which tests the check itself.
//!
//! A depth frame is skipped, since the pipelines compared are those of the colour-only pass. The
//! log gets counts only, never a pixel or a position.
//!
//! The buffers hold what is on screen. They live for one check frame and are wiped before they are
//! freed. If the GPU may still write them, the lab keeps them until the backend's drop.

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
use crate::vulkan::device::{Gpu, HostBuffer};
use crate::vulkan::{VulkanBackend, restart_commands};

/// The check counts only with the lab override.
pub(in crate::vulkan) fn allowed_identity_check(
    lab_override: bool,
    check: Option<IdentityCheck>,
) -> Option<IdentityCheck> {
    check.filter(|_| lab_override)
}

/// The two pipeline sets to compare. The clamped set is compared with the position set, since it
/// computes its coordinates in the same way.
pub(super) fn sets_for(check: IdentityCheck) -> (PipelineSet, PipelineSet) {
    match check {
        IdentityCheck::Coordinates => (PipelineSet::Interpolated, PipelineSet::Position),
        IdentityCheck::SelfCheck => (PipelineSet::Interpolated, PipelineSet::Interpolated),
        IdentityCheck::Clamp => (PipelineSet::Position, PipelineSet::Clamped),
        // These two checks draw frames of their own and never get here.
        IdentityCheck::Partial | IdentityCheck::Opaque => {
            (PipelineSet::Interpolated, PipelineSet::Interpolated)
        }
    }
}

/// The result of a comparison. It has no `Debug`, since that of the difference prints a position.
#[derive(Clone, Copy)]
pub(super) struct Verdict {
    check: IdentityCheck,
    /// The ordering that the opaque check compared.
    ordering: Option<FrameOrdering>,
    difference: ImageDifference,
    pixels: u64,
    pass: bool,
}

impl Verdict {
    /// The log line, with numbers only.
    pub(super) fn line(&self) -> String {
        identity_line(
            self.check,
            self.ordering,
            &self.difference,
            self.pixels,
            self.pass,
        )
    }

    /// The opaque check can compare two orderings in a frame. The one in runs gets the second slot.
    fn slot(&self) -> usize {
        usize::from(self.ordering == Some(FrameOrdering::Runs))
    }
}

/// The results of a check frame that were not logged yet.
pub(super) type Verdicts = [Option<Verdict>; MAX_VERDICTS];

pub(super) const MAX_VERDICTS: usize = 2;

/// One line for each result, or `None` without any.
pub(super) fn lines_of(verdicts: &Verdicts) -> Option<String> {
    let lines: Vec<String> = verdicts.iter().flatten().map(Verdict::line).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Compares two images with 4 bytes per pixel and rows of `width` pixels. `check` sets how much
/// they may differ.
pub(super) fn check_verdict(
    check: IdentityCheck,
    a: &[u8],
    b: &[u8],
    width: u32,
    pixels: u64,
) -> Result<Verdict, SizesDiffer> {
    ordered_verdict(check, None, a, b, width, pixels)
}

/// [`check_verdict`] for the opaque check, which names the ordering.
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

/// The state of the readback check.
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

    /// Whether the check draws in [`VulkanBackend::identity_frame`]. The partial and the opaque
    /// check draw frames of their own.
    pub(super) fn reads_back(&self) -> bool {
        !matches!(self.check, IdentityCheck::Partial | IdentityCheck::Opaque)
    }

    /// Replaces the last result, unless that one failed and this one passed. A failure must not be
    /// hidden by the frame after it.
    pub(super) fn note(&mut self, verdict: Verdict) {
        let slot = &mut self.due[verdict.slot()];
        let masks_failure = verdict.pass && slot.is_some_and(|due| !due.pass);
        if !masks_failure {
            *slot = Some(verdict);
        }
    }

    /// The lines that are due, once.
    pub(super) fn take_line(&mut self) -> Option<String> {
        lines_of(&self.take_verdicts())
    }

    /// The results that are due, once, for a lab that ends.
    pub(super) fn take_verdicts(&mut self) -> Verdicts {
        std::mem::take(&mut self.due)
    }
}

/// What to do with the buffers after a check frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BufferFate {
    /// The GPU is done with them.
    WipeAndFree,
    /// The GPU may still write them, so the lab keeps them.
    Keep,
}

pub(super) fn buffer_fate(failure: Option<&LabFailure>) -> BufferFate {
    match failure {
        Some(failure) if failure.must_strand() => BufferFate::Keep,
        _ => BufferFate::WipeAndFree,
    }
}

/// The buffers a check copies its images to. They are cached where the device allows it, since the
/// host reads them whole.
pub(super) struct ReadbackBuffers {
    pub(super) first: HostBuffer,
    pub(super) second: HostBuffer,
    /// For the opaque check.
    pub(super) third: Option<HostBuffer>,
}

impl ReadbackBuffers {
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
                // SAFETY: the GPU never used the buffers. Null handles are ignored.
                unsafe { made.destroy(&gpu.device) };
                Err(e)
            }
        }
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &HostBuffer> {
        [&self.first, &self.second]
            .into_iter()
            .chain(self.third.as_ref())
    }

    /// Wipes the buffers and frees them.
    ///
    /// # Safety
    /// `d` is the buffers' device, and no submission that writes them is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract.
        unsafe {
            self.first.destroy(d);
            self.second.destroy(d);
            if let Some(third) = self.third.as_mut() {
                third.destroy(d);
            }
        }
    }

    /// The content of the first two buffers.
    ///
    /// # Safety
    /// `d` is the buffers' device. The submission that filled them has finished, and it ended with
    /// [`record_buffers_to_host`].
    pub(super) unsafe fn read(&self, d: &ash::Device) -> Result<(&[u8], &[u8]), vk::Result> {
        // SAFETY: this function's contract, and the writes were just made visible.
        unsafe {
            self.first.invalidate(d)?;
            self.second.invalidate(d)?;
            Ok((self.first.read(), self.second.read()))
        }
    }

    /// The content of the third buffer, if there is one.
    ///
    /// # Safety
    /// As [`ReadbackBuffers::read`].
    pub(super) unsafe fn read_third(&self, d: &ash::Device) -> Result<Option<&[u8]>, vk::Result> {
        let Some(third) = self.third.as_ref() else {
            return Ok(None);
        };
        // SAFETY: as in `read`.
        unsafe {
            third.invalidate(d)?;
            Ok(Some(third.read()))
        }
    }
}

impl VulkanBackend {
    /// Runs the readback check on the current frame, when it is on. A failure ends the lab.
    ///
    /// # Safety
    /// As [`VulkanBackend::replay_frame`].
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
        // SAFETY: this function's contract. The lab was made on this device.
        match unsafe { self.identity_once(&mut lab, &frame, check) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// Makes the offscreen image and two buffers of its size.
    ///
    /// # Safety
    /// `lab` was made on this device.
    pub(super) unsafe fn make_pair(
        &self,
        lab: &mut Lab,
        extent: vk::Extent2D,
        with_depth: bool,
    ) -> Result<(Target, ReadbackBuffers), LabFailure> {
        // SAFETY: this function's contract.
        unsafe { self.make_pair_of(lab, extent, (with_depth, false)) }
    }

    /// [`VulkanBackend::make_pair`] with a third buffer when `third` is set.
    ///
    /// # Safety
    /// `lab` was made on this device.
    pub(super) unsafe fn make_pair_of(
        &self,
        lab: &mut Lab,
        extent: vk::Extent2D,
        (with_depth, third): (bool, bool),
    ) -> Result<(Target, ReadbackBuffers), LabFailure> {
        // SAFETY: this function's contract. `format` is the swapchain's.
        let mut target =
            unsafe { lab.new_target(&self.gpu, self.format.format, extent, with_depth) }
                .map_err(|_| LabFailure::Clean)?;
        let bytes = target_bytes((extent.width, extent.height), TEXEL_BYTES);
        let Ok(buffers) = ReadbackBuffers::new(&self.gpu, bytes, third) else {
            // SAFETY: the GPU never used the image.
            unsafe { target.destroy(&self.gpu.device) };
            return Err(LabFailure::Clean);
        };
        Ok((target, buffers))
    }

    /// # Safety
    /// As [`VulkanBackend::identity_frame`], with `lab` made on this device.
    unsafe fn identity_once(
        &mut self,
        lab: &mut Lab,
        frame: &ReplayFrame<'_>,
        check: IdentityCheck,
    ) -> Result<(), LabFailure> {
        // SAFETY: this function's contract.
        let (target, buffers) = unsafe { self.make_pair(lab, frame.extent, false) }?;
        // SAFETY: this function's contract. `target` and `buffers` were made for this extent.
        let outcome = unsafe { self.run_readback(lab, &target, &buffers, frame, check) };
        // SAFETY: `outcome` is that of the only submission that used the pair.
        unsafe { self.release_pair(lab, (target, buffers), outcome.as_ref().err()) };
        let verdict = outcome?;
        if let Some(state) = lab.identity.as_mut() {
            state.note(verdict);
        }
        Ok(())
    }

    /// Wipes and frees the image and the buffers, or leaves them to the lab when the GPU may still
    /// use them.
    ///
    /// # Safety
    /// `lab` was made on this device, and `failure` is how the only submission that used the pair
    /// ended, `None` for a success.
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
                // SAFETY: the submission has finished or was never made, or the device is idle or
                // lost.
                unsafe {
                    buffers.destroy(d);
                    target.destroy(d);
                }
            }
        }
    }

    /// Draws and copies both images, then compares them.
    ///
    /// # Safety
    /// As [`VulkanBackend::identity_once`], with `target` and `buffers` made for the lab's pass and
    /// this extent.
    unsafe fn run_readback(
        &mut self,
        lab: &Lab,
        target: &Target,
        buffers: &ReadbackBuffers,
        frame: &ReplayFrame<'_>,
        check: IdentityCheck,
    ) -> Result<Verdict, LabFailure> {
        // SAFETY: this function's contract. Every lab frame waits for its submission, so the
        // command buffer is not pending. The pipelines of both sets exist
        // (`identity_with_its_pipelines`).
        unsafe { self.record_readback(lab, target, buffers, frame, sets_for(check)) }
            .map_err(|_| LabFailure::Clean)?;
        // SAFETY: the buffer was just recorded, and only this thread uses the queue.
        unsafe { self.submit_and_wait(lab) }?;
        // SAFETY: the submission has finished, and it ended with a barrier to the host on each
        // buffer.
        let (first, second) =
            unsafe { buffers.read(&self.gpu.device) }.map_err(|_| LabFailure::Clean)?;
        let (width, height) = (frame.extent.width, frame.extent.height);
        let pixels = u64::from(width) * u64::from(height);
        check_verdict(check, first, second, width, pixels).map_err(|_| LabFailure::Clean)
    }

    /// # Safety
    /// The lab's command buffer is not pending, and `frame.offsets` are in the ring slice. `target`
    /// was made for the lab's pass and `frame.extent`, and each buffer holds the image. The
    /// pipelines of both `sets` exist.
    unsafe fn record_readback(
        &mut self,
        lab: &Lab,
        target: &Target,
        buffers: &ReadbackBuffers,
        frame: &ReplayFrame<'_>,
        sets: (PipelineSet, PipelineSet),
    ) -> Result<(), vk::Result> {
        let cmd = lab.cmd;
        // SAFETY: the buffer is not pending (caller), and its pool allows a reset.
        unsafe { restart_commands(&self.gpu.device, cmd) }?;
        for (set, buffer) in [(sets.0, &buffers.first), (sets.1, &buffers.second)] {
            // SAFETY: `cmd` is recording outside a render pass, and the rest is this function's
            // contract.
            unsafe { self.record_pass_and_copy(lab, target, frame, set, buffer.buffer) };
        }
        let d = &self.gpu.device;
        // SAFETY: `cmd` is recording outside a render pass. The last use of the image was its copy.
        unsafe {
            record_buffers_to_host(d, cmd, [buffers.first.buffer, buffers.second.buffer]);
            record_clear(d, cmd, target.image, ImageUse::TransferRead);
            d.end_command_buffer(cmd)
        }
    }

    /// Draws the frame with the pipelines of `set` and copies the image to `buffer`.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_scene_pass`], and `buffer` has `TRANSFER_DST` usage and holds the
    /// image.
    unsafe fn record_pass_and_copy(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        set: PipelineSet,
        buffer: vk::Buffer,
    ) {
        // SAFETY: this function's contract.
        unsafe { self.record_scene_pass(lab, target, frame, set) };
        // SAFETY: the pass has ended, and `buffer` holds the image (caller).
        unsafe { self.record_copy_out(lab.cmd, target, frame.extent, buffer) };
    }

    /// Copies `target` to `buffer` after a pass that drew into it. A barrier makes the next pass
    /// wait for the copy.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass. The pass before left the image in the layout of
    /// `ImageUse::ColourWrite`. `buffer` has `TRANSFER_DST` usage and holds the image.
    pub(super) unsafe fn record_copy_out(
        &self,
        cmd: vk::CommandBuffer,
        target: &Target,
        extent: vk::Extent2D,
        buffer: vk::Buffer,
    ) {
        let d = &self.gpu.device;
        // SAFETY: this function's contract.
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

/// Copies the whole of `image` to `buffer`, tightly packed.
///
/// # Safety
/// `cmd` is recording outside a render pass. `image` has `extent` and is in `TRANSFER_SRC_OPTIMAL`.
/// `buffer` has `TRANSFER_DST` usage and holds the image.
pub(super) unsafe fn record_copy_to_buffer(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    buffer: vk::Buffer,
    extent: vk::Extent2D,
) {
    let region = vk::BufferImageCopy::default()
        .buffer_offset(0)
        // Tightly packed.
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
    // SAFETY: this function's contract.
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

/// Makes the copies into `buffers` available to the host. Memory that is not coherent must still be
/// invalidated ([`ReadbackBuffers::read`]).
///
/// # Safety
/// `cmd` is recording outside a render pass, and the buffers belong to `d`.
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
    // SAFETY: this function's contract.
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
