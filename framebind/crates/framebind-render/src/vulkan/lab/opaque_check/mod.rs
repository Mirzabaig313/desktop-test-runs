//! Compares the opaque path with plain drawing on every app frame (`identity=opaque`). The frame is
//! packed and drawn again without a split, with depth and in runs, and the last two must equal the
//! first byte for byte ([`modes`]). A mode that cannot be packed gets no result, never a pass.
//!
//! The instances go into the free tail of the frame's own ring slice. No submission reads the slice
//! then, since the frame's fence was waited on, and the check waits for its own submission before
//! the frame is submitted. The tail is wiped at the end of the check. If the wait fails, the GPU
//! may still read the tail, so it is wiped after the slot's next fence wait
//! ([`VulkanBackend::wipe_stranded_tail`]) or by the backend's drop.

mod modes;
#[cfg(test)]
mod tests;

use std::ops::Range;

use ash::vk;

use self::modes::{
    MAX_MODES, Mode, ModesRequest, Packings, Placed, RunStore, depth_comparison, pack_modes,
    pass_for,
};
use super::depth::{TargetDepth, lab_pass_of};
use super::readback::{
    MAX_VERDICTS, ReadbackBuffers, Verdicts, ordered_verdict, record_buffers_to_host,
};
use super::{
    ImageUse, Lab, LabFailure, ReplayFrame, Target, WARN_IDENTITY_FAILED,
    WARN_IDENTITY_UNAVAILABLE, record_clear,
};
use crate::color::Rgba;
use crate::draw_plan::PackedFrame;
use crate::frame::AtlasUse;
use crate::geometry::Size;
use crate::pack::{ARRAYS, packed_end};
use crate::renderer_config::IdentityCheck;
use crate::scene::Scene;
use crate::vulkan::{VulkanBackend, restart_commands};
use crate::warnings::WarningLog;

/// The state of the opaque check.
#[derive(Default)]
pub(super) struct OpaqueState {
    runs: RunStore,
    /// Whether the warning for a mode without a result was counted.
    noted: bool,
    /// The slot and the ring bytes that a failed check frame may still read.
    stranded_tail: Option<(usize, Range<u64>)>,
}

impl OpaqueState {
    /// Keeps `tail` until the fence of `slot` was waited on.
    fn strand_tail(&mut self, slot: usize, tail: Range<u64>) {
        self.stranded_tail = (tail.start < tail.end).then_some((slot, tail));
    }

    /// The stranded tail, if it is in `slot`.
    fn take_stranded_tail(&mut self, slot: usize) -> Option<Range<u64>> {
        match self.stranded_tail.take() {
            Some((at, tail)) if at == slot => Some(tail),
            other => {
                self.stranded_tail = other;
                None
            }
        }
    }
}

/// Counts the warning once, whatever the reason.
fn note_unavailable_once(noted: &mut bool, warnings: &mut WarningLog, kind: &'static str) {
    if !std::mem::replace(noted, true) {
        warnings.note(kind);
    }
}

impl VulkanBackend {
    /// Runs the opaque check on the current frame, when it is on. A failure ends the lab.
    ///
    /// # Safety
    /// As [`VulkanBackend::replay_frame`], for the app's own frame in slot `fi`.
    pub(in crate::vulkan) unsafe fn opaque_check_frame(
        &mut self,
        fi: usize,
        scene: &Scene,
        clear: Rgba,
        offsets: [(u64, u32); ARRAYS],
    ) {
        if !self.lab.as_ref().is_some_and(|lab| lab.opaque.is_some()) {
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
        match unsafe { self.opaque_once(&mut lab, fi, &frame) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// # Safety
    /// As [`VulkanBackend::opaque_check_frame`], with `lab` made on this device and `frame.offsets`
    /// in slot `fi`.
    unsafe fn opaque_once(
        &mut self,
        lab: &mut Lab,
        fi: usize,
        frame: &ReplayFrame<'_>,
    ) -> Result<(), LabFailure> {
        let depth = depth_comparison(lab.depth.is_some(), self.uses_depth());
        let Some(state) = lab.opaque.as_mut() else {
            return Ok(());
        };
        let Some(free) = u32::try_from(fi)
            .ok()
            .and_then(|slot| self.ring.tail(slot, packed_end(&frame.offsets)))
        else {
            // The frame left no free bytes in its slice.
            note_unavailable_once(
                &mut state.noted,
                &mut self.warnings,
                WARN_IDENTITY_UNAVAILABLE,
            );
            return Ok(());
        };
        // SAFETY: frame `fi`'s fence was waited on (caller), and the free bytes come after the
        // frame's own instances.
        let packings = unsafe { self.pack_check_modes(state, frame, free.clone(), depth) };
        // SAFETY: this function's contract. `packings` lie in the free bytes, and depth is among
        // them only when the lab and the backend can draw with it.
        let result = unsafe { self.compare_modes(lab, &packings, frame) };
        let tail = free.start..packings.end;
        if matches!(&result, Err(failure) if failure.must_strand()) {
            // The GPU may still read the tail.
            if let Some(state) = lab.opaque.as_mut() {
                state.strand_tail(fi, tail);
            }
        } else {
            // SAFETY: the submission has finished or was never made, or the device is idle or lost.
            unsafe { self.ring_buffer.wipe_range(tail) };
        }
        result
    }

    /// Wipes what a failed check frame left in slot `fi`'s ring slice.
    ///
    /// # Safety
    /// Frame `fi`'s fence was just waited on. The check's submission came before the one that
    /// signals it, so it has finished too.
    pub(in crate::vulkan) unsafe fn wipe_stranded_tail(&mut self, fi: usize) {
        let Some(tail) = self
            .stranded_lab
            .as_mut()
            .and_then(|lab| lab.opaque.as_mut())
            .and_then(|state| state.take_stranded_tail(fi))
        else {
            return;
        };
        // SAFETY: this function's contract.
        unsafe { self.ring_buffer.wipe_range(tail) };
    }

    /// # Safety
    /// Frame `fi`'s fence was waited on, and `free` lies in its slice after its own instances.
    unsafe fn pack_check_modes(
        &mut self,
        state: &mut OpaqueState,
        frame: &ReplayFrame<'_>,
        free: Range<u64>,
        depth: bool,
    ) -> Packings {
        let request = ModesRequest {
            scene: frame.scene,
            surface: Size {
                w: frame.extent.width,
                h: frame.extent.height,
            },
            free,
            depth_comparison: depth,
        };
        let OpaqueState { runs, noted, .. } = state;
        let ring_buffer = &mut self.ring_buffer;
        let warnings = &mut self.warnings;
        let write = |offset: u64, bytes: &[u8]| {
            // SAFETY: the packer writes only inside `free`, which no submission reads (caller).
            unsafe { ring_buffer.write(offset, bytes) }
        };
        let mut warn = |kind: &'static str| note_unavailable_once(noted, warnings, kind);
        pack_modes(request, runs, write, &mut warn)
    }

    /// # Safety
    /// As [`VulkanBackend::opaque_once`], with `packings` in the ring's tail.
    unsafe fn compare_modes(
        &mut self,
        lab: &mut Lab,
        packings: &Packings,
        frame: &ReplayFrame<'_>,
    ) -> Result<(), LabFailure> {
        let drawn = packings.to_draw().count();
        if drawn == 0 {
            return Ok(());
        }
        let with_depth = packings.to_draw().any(|p| p.mode == Mode::Depth);
        let third = drawn == MAX_MODES;
        // SAFETY: this function's contract.
        let (target, buffers) =
            unsafe { self.make_pair_of(lab, frame.extent, (with_depth, third)) }?;
        // SAFETY: this function's contract. `target` has a depth image when a mode needs one, and
        // each buffer holds the image.
        let outcome = unsafe { self.run_modes(lab, (&target, &buffers), packings, frame) };
        // SAFETY: `outcome` is that of the only submission that used the pair.
        unsafe { self.release_pair(lab, (target, buffers), outcome.as_ref().err()) };
        let verdicts = outcome?;
        if let Some(state) = lab.identity.as_mut() {
            for verdict in verdicts.into_iter().flatten() {
                state.note(verdict);
            }
        }
        Ok(())
    }

    /// Draws and copies each mode, then compares it with the first.
    ///
    /// # Safety
    /// As [`VulkanBackend::compare_modes`], with the pair made for the lab's passes and this
    /// extent.
    unsafe fn run_modes(
        &mut self,
        lab: &Lab,
        (target, buffers): (&Target, &ReadbackBuffers),
        packings: &Packings,
        frame: &ReplayFrame<'_>,
    ) -> Result<Verdicts, LabFailure> {
        // SAFETY: this function's contract. Every lab frame waits for its submission, so the
        // command buffer is not pending.
        unsafe { self.record_modes(lab, (target, buffers), packings, frame) }
            .map_err(|_| LabFailure::Clean)?;
        // SAFETY: the buffer was just recorded, and only this thread uses the queue.
        unsafe { self.submit_and_wait(lab) }?;
        let d = &self.gpu.device;
        // SAFETY: the submission has finished, and it ended with a barrier to the host on each
        // buffer.
        let (first, second, third) = unsafe {
            let (first, second) = buffers.read(d).map_err(|_| LabFailure::Clean)?;
            let third = buffers.read_third(d).map_err(|_| LabFailure::Clean)?;
            (first, second, third)
        };
        let width = frame.extent.width;
        let pixels = u64::from(width) * u64::from(frame.extent.height);
        let mut verdicts: Verdicts = [None; MAX_VERDICTS];
        let others = [Some(second), third].into_iter().flatten();
        for ((placed, other), slot) in packings
            .to_draw()
            .skip(1)
            .zip(others)
            .zip(verdicts.iter_mut())
        {
            let ordering = placed.mode.ordering();
            let verdict =
                ordered_verdict(IdentityCheck::Opaque, ordering, first, other, width, pixels)
                    .map_err(|_| LabFailure::Clean)?;
            *slot = Some(verdict);
        }
        Ok(verdicts)
    }

    /// # Safety
    /// The lab's command buffer is not pending. `target` has a depth image when a mode needs one,
    /// there is a buffer for each mode, and each holds the image. The packings are in the ring, and
    /// the pipelines their modes need exist.
    unsafe fn record_modes(
        &mut self,
        lab: &Lab,
        (target, buffers): (&Target, &ReadbackBuffers),
        packings: &Packings,
        frame: &ReplayFrame<'_>,
    ) -> Result<(), vk::Result> {
        let cmd = lab.cmd;
        // SAFETY: the buffer is not pending (caller), and its pool allows a reset.
        unsafe { restart_commands(&self.gpu.device, cmd) }?;
        for (placed, buffer) in packings.to_draw().zip(buffers.all()) {
            // SAFETY: `cmd` is recording outside a render pass, and the rest is this function's
            // contract.
            unsafe { self.record_mode(lab, target, frame, (placed, buffer.buffer)) }?;
        }
        let d = &self.gpu.device;
        let [a, b] = [buffers.first.buffer, buffers.second.buffer];
        // SAFETY: `cmd` is recording outside a render pass. The last use of the image was its copy.
        unsafe {
            match buffers.third.as_ref() {
                Some(third) => record_buffers_to_host(d, cmd, [a, b, third.buffer]),
                None => record_buffers_to_host(d, cmd, [a, b]),
            }
            record_clear(d, cmd, target.image, ImageUse::TransferRead);
            d.end_command_buffer(cmd)
        }
    }

    /// Draws one mode and copies the image to `buffer`.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_modes`]. `lab.cmd` is recording outside a render pass, and
    /// `buffer` has `TRANSFER_DST` usage and holds the image.
    unsafe fn record_mode(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        (placed, buffer): (&Placed, vk::Buffer),
    ) -> Result<(), vk::Result> {
        let plan = placed.mode.plan();
        // The other modes use the colour-only pass even when the target has a depth image.
        let colour = lab_pass_of((lab.render_pass, target.framebuffer), None);
        let depth = target.depth.as_ref().map(TargetDepth::lab_pass);
        let Some(pass) = pass_for(plan.pass(), colour, depth) else {
            // Cannot happen, since the target gets a depth image when a mode needs one.
            return Err(vk::Result::ERROR_INITIALIZATION_FAILED);
        };
        let runs = lab
            .opaque
            .as_ref()
            .map_or(&[][..], |s| s.runs.of(placed.mode));
        let packed = PackedFrame {
            offsets: placed.packed.arrays,
            layout: plan.layout,
            runs,
        };
        let atlases = AtlasUse::holding_pixels(self);
        let cmd = lab.cmd;
        // SAFETY: this function's contract. The framebuffer belongs to the pass and has the frame's
        // extent.
        let viewport = unsafe { self.begin_lab_pass(cmd, pass, frame) };
        // SAFETY: `cmd` is recording inside the mode's pass. The ring holds `packed`, which
        // `plan.layout` and `runs` describe (`is_meant`), and the pipelines exist (caller). The
        // atlases that hold pixels were written by earlier submissions.
        unsafe { self.draw_batches(cmd, frame.scene, packed, viewport, atlases, plan.set) };
        // SAFETY: `cmd` is inside the pass begun above.
        unsafe { self.gpu.device.cmd_end_render_pass(cmd) };
        // SAFETY: the pass has ended, and `buffer` holds the image (caller).
        unsafe { self.record_copy_out(cmd, target, frame.extent, buffer) };
        Ok(())
    }
}
