//! The lab's `identity=opaque` check: stage 1's image of an app frame against stage 2's, on the
//! same frame. Stage 1 is the scene packed unsplit and drawn with the clamped set in the
//! colour-only pass. Stage 2 is the scene packed split, drawn with depth (pass A then pass B in
//! the lab's depth pass) and in runs (the colour-only pass), and each is compared with stage 1
//! byte for byte. One line for each comparison, naming its ordering (`identity::identity_line`):
//! counts only, never a pixel, a hash or a position (rule 7). The plan, the packing and the rules
//! that keep a verdict honest are plain values in [`modes`]; this module is the device half.
//!
//! **Its own lab user.** The check packs its own frames, so it runs on every app frame whatever
//! layout the backend gave the app's own frame (`draw_plan::lab_users_run`), a depth frame
//! included. It is available only with the opaque path started
//! ([`opaque_path_ready`](crate::draw_plan::opaque_path_ready)): without it one
//! `IdentityUnavailable` is counted when the lab is made. The depth comparison needs the lab's
//! depth pass and the backend's depth pipelines (`modes::depth_comparison`); in runs mode, or
//! with `depth=0`, the check compares stage 1 with runs only. A mode that cannot be packed as
//! meant (the overflow frame past `MAX_DEPTH_SEQUENCE` for depth, a packing that does not fit the
//! free bytes) gets no verdict and counts one `IdentityUnavailable` for the lab's life; it is
//! never printed as a pass.
//!
//! **Where the instance bytes live: the tail of the frame's own ring slice.** The three packings
//! go in the bytes of the app frame's slice that follow its own packing (`Ring::tail`), so no
//! new GPU object holds instance bytes. That is sound because:
//!
//! - the check runs inside `run_lab_passes`, after `write_instances` and before the frame's
//!   command buffer is recorded, and frame `fi`'s fence was waited on, so no submission reads the
//!   slice when the host writes it;
//! - the check's command buffer is submitted and its fence waited on
//!   ([`VulkanBackend::submit_and_wait`]) before the check returns, so the lab's GPU reads of the
//!   tail end before the frame's own submit and before the slice is written again (the next frame
//!   in this slot waits for its own fence, which the frame's submit signals after the lab's work);
//! - the frame's own draws read only the arrays it packed, never the tail;
//! - the ring is host-coherent, so the host writes need no flush, and the ring is wiped whole by
//!   the purge and by the backend's drop.
//!
//! The one case that breaks the second point is a lab wait that failed with the device not idle
//! ([`LabFailure::GpuMayStillUse`]): the lab ends and its submission may still read the tail, so
//! the check frame does not wipe it. The lab submitted on the frame's queue before the frame's own
//! submit, so the next successful wait on slot `fi`'s fence finishes the lab's work: the tail is
//! kept in [`OpaqueState`] and wiped right after that wait, before the slot's next
//! `write_instances` ([`VulkanBackend::wipe_stranded_tail`]). When that wait fails, the backend's
//! drop (an idle wait, then the wipe of the whole ring) is the fallback. The tail is wiped
//! at the end of every other check frame (`HostBuffer::wipe_range`), so a packing that may encode
//! text does not outlive the frame in the ring beyond what the app frame's own instances do.
//! Replay and the other checks read the frame's own arrays in the stranded case and have the
//! same residual. When the three packings do not fit the tail, the modes that do not fit get no
//! verdict and are counted.
//!
//! **What lives how long.** The runs of the two split packings live in the lab's [`RunStore`],
//! made with the lab, emptied and reused by each frame. The offscreen image, with a depth half
//! when the depth comparison runs, and the two or three readback buffers (stage 1, depth, runs)
//! are made for each check frame, wiped (the buffers) and freed by [`VulkanBackend::release_pair`]
//! on every path, or kept in the lab with the image when the GPU may still use them. A check
//! frame with the depth comparison holds the image and three buffers of the surface's size, four
//! times `MAX_REPLAY_TARGET_BYTES` at most.
//!
//! **What a check frame allocates.** With the check off nothing here runs on a frame beyond one
//! test of the lab. With it on: the GPU objects above; on the Rust heap, the runs' growth in the
//! first frames, the memory type lookup of each buffer (and of the image on the first lab frame),
//! and the log lines' text when they are taken. The packings and the comparison allocate nothing:
//! the packer writes straight into the ring and the comparison reads the mappings in place.
//!
//! Every Vulkan call here runs only on a device.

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
use crate::vulkan::VulkanBackend;
use crate::warnings::WarningLog;

/// What the lab keeps for the opaque check: the runs of its two split packings, whether a mode
/// without a verdict was counted, and the tail a stranded check frame left in the ring.
#[derive(Default)]
pub(super) struct OpaqueState {
    runs: RunStore,
    /// `IdentityUnavailable` was counted for a mode without a verdict.
    noted: bool,
    /// The ring slot and the bytes of its slice that a lab submission which may still be running
    /// can read: wiped after the next successful wait on that slot's fence.
    stranded_tail: Option<(usize, Range<u64>)>,
}

impl OpaqueState {
    /// Keeps `tail` of slot `slot`'s ring slice to be wiped once the slot's fence is waited on;
    /// an empty range holds nothing.
    fn strand_tail(&mut self, slot: usize, tail: Range<u64>) {
        self.stranded_tail = (tail.start < tail.end).then_some((slot, tail));
    }

    /// The stranded tail, when it is slot `slot`'s: the caller waited on that slot's fence, so
    /// the lab's work in the slot is done. A tail of another slot stays.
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

/// Counts `kind` for a mode without a verdict (a packing that does not fit, a mode that cannot be
/// packed as meant, a ring slice with no free bytes, or a slot number that does not convert): the
/// first one for the lab only, whatever the cause. Sets `noted`.
fn note_unavailable_once(noted: &mut bool, warnings: &mut WarningLog, kind: &'static str) {
    if !std::mem::replace(noted, true) {
        warnings.note(kind);
    }
}

impl VulkanBackend {
    /// Runs the opaque check for the app frame being recorded, when it is on. Counts one
    /// `IdentityFailed` warning and ends the lab when the check frame fails; the user's frame is
    /// not affected.
    ///
    /// # Safety
    /// As [`VulkanBackend::replay_frame`]: frame `fi`'s fence was waited on and its instances are
    /// written to its ring slice at `offsets`, the atlases are not being recreated, and no lab
    /// submission is pending. The frame is the app's own.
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
        // SAFETY: this function's contract; the lab was made on this device and its pass is the
        // lab pass for the swapchain's format.
        match unsafe { self.opaque_once(&mut lab, fi, &frame) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// One check frame: packs the modes into the ring's tail, draws and compares what was packed
    /// as meant, wipes the tail, and notes the verdicts.
    ///
    /// # Safety
    /// As [`VulkanBackend::opaque_check_frame`], with `lab` made on this device for the opaque
    /// check, and `frame.offsets` the app frame's packing in slot `fi`.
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
            // The app frame took the whole slice, or the slot is not a ring slot: no check frame
            // fits.
            note_unavailable_once(
                &mut state.noted,
                &mut self.warnings,
                WARN_IDENTITY_UNAVAILABLE,
            );
            return Ok(());
        };
        // SAFETY: this function's contract: frame `fi`'s fence was waited on and the free bytes
        // are in its slice (`Ring::tail`), past its own packing.
        let packings = unsafe { self.pack_check_modes(state, frame, free.clone(), depth) };
        // SAFETY: this function's contract; `packings` holds only modes packed as meant, in the
        // free bytes, and the depth modes only when `depth` (the backend draws with depth, the lab
        // has its depth pass).
        let result = unsafe { self.compare_modes(lab, &packings, frame) };
        let tail = free.start..packings.end;
        if matches!(&result, Err(failure) if failure.must_strand()) {
            // The lab's submission may still read the tail: it is wiped after the slot's next
            // fence wait (`wipe_stranded_tail`), or by the backend's drop.
            if let Some(state) = lab.opaque.as_mut() {
                state.strand_tail(fi, tail);
            }
        } else {
            // SAFETY: the lab's fence was waited on, or the submission was never made, or the
            // device is idle or lost (`LabFailure::Clean`), so nothing reads the tail.
            unsafe { self.ring_buffer.wipe_range(tail) };
        }
        result
    }

    /// Wipes the tail a stranded check frame left in slot `fi`'s ring slice; nothing when there
    /// is none or it is another slot's.
    ///
    /// # Safety
    /// Frame `fi`'s fence was just waited on with `Ok`. The stranded lab submitted on the frame's
    /// queue before the submit that signals that fence, so its work on the slot is finished.
    pub(in crate::vulkan) unsafe fn wipe_stranded_tail(&mut self, fi: usize) {
        let Some(tail) = self
            .stranded_lab
            .as_mut()
            .and_then(|lab| lab.opaque.as_mut())
            .and_then(|state| state.take_stranded_tail(fi))
        else {
            return;
        };
        // SAFETY: this function's contract; the tail lies in the ring, which keeps its size.
        unsafe { self.ring_buffer.wipe_range(tail) };
    }

    /// Packs the wanted modes into `free`, writing straight into the ring, and counts the modes
    /// that get no verdict (once for the lab).
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, and `free` lies in its slice past its own packing, so no
    /// submission reads what is written.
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
            // SAFETY: the packer writes only inside `request.free` (a `Ring` over it), which lies
            // in frame `fi`'s slice, and its fence was waited on (this function's contract), so no
            // submission reads those bytes; the lab's own submission of an earlier frame finished
            // (each lab frame waits for its own).
            unsafe { ring_buffer.write(offset, bytes) }
        };
        let mut warn = |kind: &'static str| note_unavailable_once(noted, warnings, kind);
        pack_modes(request, runs, write, &mut warn)
    }

    /// Draws and compares the packed modes, then frees the image and the buffers; nothing to do
    /// when there is no comparison to make.
    ///
    /// # Safety
    /// As [`VulkanBackend::opaque_once`], with `packings` packed in the ring's tail.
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
        // SAFETY: the lab was made on this device (caller).
        let (target, buffers) =
            unsafe { self.make_pair_of(lab, frame.extent, (with_depth, third)) }?;
        // SAFETY: this function's contract; `target` has a depth half exactly when a depth mode is
        // drawn, and each buffer holds the image's size.
        let outcome = unsafe { self.run_modes(lab, (&target, &buffers), packings, frame) };
        // SAFETY: the outcome is that of the one submission that used the pair.
        unsafe { self.release_pair(lab, (target, buffers), outcome.as_ref().err()) };
        let verdicts = outcome?;
        if let Some(state) = lab.identity.as_mut() {
            for verdict in verdicts.into_iter().flatten() {
                state.note(verdict);
            }
        }
        Ok(())
    }

    /// Records, submits and waits for the draws and their copies, then compares each mode's buffer
    /// with stage 1's.
    ///
    /// # Safety
    /// As [`VulkanBackend::compare_modes`], with the pair made for the lab's passes and the
    /// surface's extent.
    unsafe fn run_modes(
        &mut self,
        lab: &Lab,
        (target, buffers): (&Target, &ReadbackBuffers),
        packings: &Packings,
        frame: &ReplayFrame<'_>,
    ) -> Result<Verdicts, LabFailure> {
        // SAFETY: the lab's command buffer is not pending (each lab frame waits for its own), and
        // the rest is this function's contract.
        unsafe { self.record_modes(lab, (target, buffers), packings, frame) }
            .map_err(|_| LabFailure::Clean)?;
        // SAFETY: the buffer was just recorded and ended; this thread is the only one that uses
        // the queue (the backend is used from one thread at a time).
        unsafe { self.submit_and_wait(lab) }?;
        let d = &self.gpu.device;
        // SAFETY: the wait returned `Ok`, so the submission finished; it ended with the `HOST_READ`
        // barrier on each buffer; the device is this backend's.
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

    /// Records the lab's command buffer: each mode's draw and the copy of its image, the barrier
    /// that makes the copies visible to the host, and the clear of the image.
    ///
    /// # Safety
    /// The lab's command buffer is not pending, `target` has a depth half when a depth mode is
    /// drawn, each buffer holds at least the image's bytes and there is one for each mode, and the
    /// packings are in the ring (the tail) with the pipelines their modes name existing: the
    /// clamped set and the flat pipeline (`opaque_path_ready`) and, for depth, the depth pipelines
    /// (`depth_comparison`).
    unsafe fn record_modes(
        &mut self,
        lab: &Lab,
        (target, buffers): (&Target, &ReadbackBuffers),
        packings: &Packings,
        frame: &ReplayFrame<'_>,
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
        for (placed, buffer) in packings.to_draw().zip(buffers.all()) {
            // SAFETY: `cmd` is recording outside a render pass (begun above, or ended by the
            // previous iteration's pass), and the rest is the caller's.
            unsafe { self.record_mode(lab, target, frame, (placed, buffer.buffer)) }?;
        }
        let d = &self.gpu.device;
        let [a, b] = [buffers.first.buffer, buffers.second.buffer];
        // SAFETY: `cmd` is recording outside a render pass. Every copy ran, so each buffer was
        // written by `TRANSFER_WRITE`, and the image is in `TRANSFER_SRC_OPTIMAL`, as
        // `record_clear` needs it told.
        unsafe {
            match buffers.third.as_ref() {
                Some(third) => record_buffers_to_host(d, cmd, [a, b, third.buffer]),
                None => record_buffers_to_host(d, cmd, [a, b]),
            }
            record_clear(d, cmd, target.image, ImageUse::TransferRead);
            d.end_command_buffer(cmd)
        }
    }

    /// Records one mode: its pass over the whole surface, the draws of its packing, and the copy
    /// of the image to `buffer`.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_modes`], with `lab.cmd` recording outside a render pass and
    /// `buffer` a `TRANSFER_DST` buffer of at least the image's bytes.
    unsafe fn record_mode(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        (placed, buffer): (&Placed, vk::Buffer),
    ) -> Result<(), vk::Result> {
        let plan = placed.mode.plan();
        // Stage 1 and runs begin the colour-only pass even on a target that has a depth half.
        let colour = lab_pass_of((lab.render_pass, target.framebuffer), None);
        let depth = target.depth.as_ref().map(TargetDepth::lab_pass);
        let Some(pass) = pass_for(plan.pass(), colour, depth) else {
            // Not reachable: the target has a depth half exactly when a depth mode is drawn. A
            // clean failure ends the lab instead of a panic.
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
        // SAFETY: `cmd` is recording outside a render pass and the framebuffer is the target's
        // for the pass and the extent (caller).
        let viewport = unsafe { self.begin_lab_pass(cmd, pass, frame) };
        // SAFETY: `cmd` is recording inside the mode's pass, which its layout's pipelines are
        // compatible with (the lab's colour-only pass, or the lab's depth pass for depth); the
        // ring holds `packed.offsets` (host-written before the submit, in the tail, which no
        // other submission reads); `plan.layout` and `runs` describe that packing (`is_meant`);
        // the pipelines of the set and the flat pipeline exist (caller); and each atlas that holds
        // pixels was written by an earlier submission.
        unsafe { self.draw_batches(cmd, frame.scene, packed, viewport, atlases, plan.set) };
        // SAFETY: `cmd` is inside the pass begun above.
        unsafe { self.gpu.device.cmd_end_render_pass(cmd) };
        // SAFETY: the pass ended, `buffer` is the caller's.
        unsafe { self.record_copy_out(cmd, target, frame.extent, buffer) };
        Ok(())
    }
}
