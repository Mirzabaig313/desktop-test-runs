//! Replay mode, for the lab only: GPU time with the GPU kept busy. A lab frame draws the
//! frame's scene [`ReplayState::passes`] more times into an offscreen image, each pass cleared
//! first and timed with two timestamps, so the governor holds a high clock and the time tracks
//! the work. The frame the user sees is drawn after the passes, as before; with
//! `glass=again` they run after it, from the glass backdrops it drew
//! ([`VulkanBackend::replay_drawn_frame`]).
//! Replay is off unless the app allowed the lab override and the lab property set `replay=`
//! (`BackendChoices`). The lab is shared with the readback check ([`readback`]), which is off
//! unless the property set `identity=`; with both off nothing here exists: no pool, no fence, no
//! image, and a frame records the commands it did before.
//!
//! What lives how long, and who destroys it:
//!
//! - [`Lab`], one for the backend, made when replay or the readback check is asked for: the lab
//!   render pass, in depth mode the lab's colour-plus-depth pass ([`depth`]), one command buffer
//!   and one fence, and, when replay is asked for and the device can give GPU time, a query pool
//!   of [`MAX_REPLAY_QUERIES`] timestamps. They hold no pixels.
//!   The backend owns the lab and destroys it in its drop, after the idle wait. A lab that
//!   failed is destroyed at once when nothing of it can still run; otherwise the backend keeps
//!   it in `stranded_lab`, and its drop destroys it after its own idle wait and before the
//!   command pool (or leaves it with its other objects when that wait fails too).
//! - [`Target`], one for each lab frame: the offscreen image of the surface's size and the
//!   swapchain's format, its memory, view and framebuffer; for a depth frame also a D16 image from
//!   the lazily allocated memory type only, its view and a framebuffer of the lab's depth pass
//!   ([`depth::TargetDepth`]), which hold no pixel of the frame (the depth attachment is not
//!   stored); the image's memory comes from that type only. It is made and destroyed inside one
//!   draw ([`VulkanBackend::replay_frame`], [`VulkanBackend::identity_frame`]). The commands end
//!   with a clear of the image to zero, and the draw waits for the lab's fence before the image
//!   is freed, so freed memory holds no rendered frame, except after a lost device, where the
//!   wait failed, nothing ran to the clear, and the image is freed as it is. When the wait
//!   fails and the device cannot be waited idle ([`after_failed_wait`]), the image is not
//!   destroyed: it moves into the lab, which is stranded as above.
//!
//! The lab render pass is the swapchain's pass with another final layout
//! ([`AttachmentPlan`](super::pipelines::AttachmentPlan)), so every pipeline of the backend
//! draws into it; in depth mode the lab's depth pass is the swapchain's depth pass with the same
//! change, so the depth pipelines draw into it. A depth frame is drawn by replay and by the
//! partial check with the lab's depth pass; the readback checks compare two colour-only pipeline
//! sets, which have no depth variants, so they never draw a depth frame
//! ([`draw_plan::lab_users_run`](crate::draw_plan::lab_users_run)). The passes use the frame's
//! own instances in its ring slice (the opaque check, its own in the slice's tail) and the
//! atlases as the earlier frames left them: a glyph uploaded by this frame is not in them yet, and
//! an atlas that holds no pixels is not sampled. A failure of the lab never fails the user's
//! frame: it counts one warning (`ReplayFailed` for a replay frame, `IdentityFailed` for a check
//! frame) and ends the lab, so replay and the readback check are both off from then on.
//!
//! After the first lab frame, which looks the image's memory type up (that lookup allocates),
//! a replay frame allocates nothing on the Rust heap: the memory type is kept in the lab, and
//! the timestamps, the pass times and the window are fixed arrays. A check frame also looks up
//! the memory type of each of its two buffers (`readback`).
//!
//! The numbers are in [`replay`]; everything here that touches Vulkan runs only on a device.
//!
//! The readback check ([`readback`]) shares the lab's render pass, command buffer, fence and
//! [`Target`], and its failure rules: one [`Lab`] serves both features, and a failed lab frame
//! of either ends the lab, so both features are off from then on. A lab made for the check alone
//! has no query pool and no passes ([`lab_passes`]).
//!
//! The partial redraw check (`identity=partial`, [`partial_check`]) is the third user of the lab:
//! it shares the lab's pass, memory type, stranded image and buffers, and verdict, but it records
//! its commands in each frame's own command buffer instead of the lab's, and its offscreen image
//! is cleared by those commands. Its rotation images (the fallback for a surface without
//! `TRANSFER_SRC`) live with the swapchain and are cleared before they are freed.
//!
//! The opaque check (`identity=opaque`, [`opaque_check`]) is the fourth: it packs three frames of
//! its own in the free tail of the app frame's ring slice, draws them into one target (with a
//! depth half where it compares depth) in the lab's command buffer, and reads three buffers back,
//! which it frees, wipes and strands as the readback check does.

mod app_frame;
mod depth;
mod kept;
mod opaque_check;
mod partial_check;
mod readback;
mod replay;
mod retention;
#[cfg(test)]
mod tests;

use ash::vk;

use self::depth::{LabDepth, LabPass, TargetDepth, lab_pass_of, target_wants_depth};
pub(super) use self::kept::KeptLines;
use self::opaque_check::OpaqueState;
pub(super) use self::partial_check::CheckFrame;
use self::partial_check::{IdentityNeeds, PartialCheck, identity_available};
pub(super) use self::readback::allowed_identity_check;
use self::readback::{IdentityState, ReadbackBuffers};
pub(super) use self::replay::allowed_replay_passes;
use self::replay::{MAX_REPLAY_QUERIES, ReplayState, frame_median_ns};
pub(super) use self::retention::{Retention, allowed_retention_check, record_retention_commands};
use super::depth::{DepthMode, begin_depth_pass};
use super::device::Gpu;
use super::frame::full_viewport;
use super::pipelines::create_pass_ending_in;
use super::swapchain::color_range;
use super::timing::TimestampClock;
use super::{Teardown, VulkanBackend, WAIT_TIMEOUT_NS, teardown_after, vk_err};
use crate::backend::RenderError;
use crate::color::{Rgba, to_linear_premul};
use crate::draw_plan::{FrameLayout, LabFeatures, opaque_path_ready};
use crate::frame::AtlasUse;
use crate::pack::ARRAYS;
use crate::pipelines::PipelineSet;
use crate::renderer_config::{IdentityCheck, MAX_REPLAY_PASSES};
use crate::scene::Scene;

/// Reported when replay was asked for and could not start: the device gives no GPU time, or
/// the lab's objects could not be made. The backend draws without it.
pub(super) const WARN_REPLAY_UNAVAILABLE: &str = "ReplayUnavailable";
/// Reported once when a replay frame failed. The lab, and so replay and the readback check, is
/// off from then on; the user's frame was drawn.
pub(super) const WARN_REPLAY_FAILED: &str = "ReplayFailed";
/// Reported when the readback check was asked for and could not start: the position pipelines
/// (for `coordinates` and `clamp`), the clamped pipelines (for `clamp`) or the lab's objects
/// could not be made, also for the check alone. With replay also asked for on a device that
/// gives no GPU time, the lab is made for the check alone and only `ReplayUnavailable` is
/// counted. The backend draws without the check. Also counted once for the first depth frame
/// drawn while a readback check is live, which never draws one, and once for the lab's life when
/// the opaque check cannot compare a mode on a frame (it does not fit the ring's free bytes, or
/// depth cannot order the frame): that mode gets no verdict.
pub(super) const WARN_IDENTITY_UNAVAILABLE: &str = "IdentityUnavailable";
/// Reported once when a readback check frame failed. The lab, and so the check and replay, is
/// off from then on; the user's frame was drawn.
pub(super) const WARN_IDENTITY_FAILED: &str = "IdentityFailed";

/// The layout the lab render pass leaves the offscreen image in: the layout it draws in, so the
/// end of the pass changes no layout. What comes next (a copy, the clear) starts with an explicit
/// barrier ([`record_image_barrier`]). The swapchain's pass differs in this layout only, which
/// render pass compatibility allows.
const TARGET_FINAL_LAYOUT: vk::ImageLayout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
/// Bytes of a texel of the swapchain's format: both formats the backend chooses
/// (`R8G8B8A8_SRGB`, `B8G8R8A8_SRGB`) have four.
const TEXEL_BYTES: u32 = 4;
/// The largest offscreen image the lab makes, in bytes of texels (4096 by 4096 at four bytes).
/// A surface that needs more gets no replay and one `ReplayFailed` warning, or no check frame
/// and one `IdentityFailed` warning. The readback check's two buffers are each as large as the
/// image and are made only after the image fits, so a check frame holds at most three times
/// this many bytes; the opaque check's depth comparison has a third buffer, so four times.
const MAX_REPLAY_TARGET_BYTES: u64 = 64 << 20;

/// The bytes of an image of `extent` (width, height) at `texel_bytes` a texel, before the
/// driver rounds the allocation up; saturating.
fn target_bytes(extent: (u32, u32), texel_bytes: u32) -> u64 {
    u64::from(extent.0)
        .saturating_mul(u64::from(extent.1))
        .saturating_mul(u64::from(texel_bytes))
}

/// Whether an offscreen image of `extent` is within [`MAX_REPLAY_TARGET_BYTES`].
fn fits_target(extent: (u32, u32)) -> bool {
    target_bytes(extent, TEXEL_BYTES) <= MAX_REPLAY_TARGET_BYTES
}

/// `passes` when it is in `1..=MAX_REPLAY_PASSES`, else an error. The lab's arrays and its
/// query pool are sized for that range, so [`Lab::new`] refuses any other count.
fn checked_passes(passes: u8) -> Result<u8, RenderError> {
    if (1..=MAX_REPLAY_PASSES).contains(&passes) {
        Ok(passes)
    } else {
        Err(RenderError::Unsupported("replay passes"))
    }
}

/// The passes a lab makes: 0 when only the readback check wants it (`identity_asked`, and
/// replay not asked for), else [`checked_passes`]'s answer.
fn lab_passes(passes: u8, identity_asked: bool) -> Result<u8, RenderError> {
    if passes == 0 && identity_asked {
        return Ok(0);
    }
    checked_passes(passes)
}

/// Whether a lab that could not be made for `passes` replay passes and the check is tried again
/// for the check alone: replay was asked for, and so was the check, which needs no GPU time.
fn retries_check_alone(passes: u8, identity_asked: bool) -> bool {
    passes > 0 && identity_asked
}

/// The memory type a later lab frame may reuse: `cached`, when the new image's requirements
/// (`type_bits`, one bit for each allowed type) still allow it. `None` asks for a lookup,
/// which allocates; only the first lab frame, or a frame whose requirements changed, makes it.
fn reusable_memory_type(cached: Option<u32>, type_bits: u32) -> Option<u32> {
    let index = cached?;
    let bit = 1_u32.checked_shl(index)?;
    (type_bits & bit != 0).then_some(index)
}

/// How a lab frame failed, which decides whether its objects can be destroyed.
enum LabFailure {
    /// Nothing of the lab is pending on the GPU: the failure came before the submit, or after
    /// the wait finished, or the device is idle or lost.
    Clean,
    /// The wait for the lab's fence failed and the device could not be waited idle: a
    /// submission may still use the image, so nothing is destroyed at once.
    GpuMayStillUse,
}

impl LabFailure {
    /// Whether the lab and its image must be kept (in the backend's `stranded_lab`) for its
    /// drop to destroy, because the GPU may still use them; false when they can go now.
    fn must_strand(&self) -> bool {
        matches!(self, LabFailure::GpuMayStillUse)
    }
}

/// The failure for a wait on the lab's fence that failed, given how the wait for an idle
/// device ended: the objects can go after an idle or lost device, as the backend's drop
/// decides ([`teardown_after`]).
fn after_failed_wait(idle: Result<(), vk::Result>) -> LabFailure {
    match teardown_after(idle) {
        Teardown::Destroy => LabFailure::Clean,
        Teardown::Leak => LabFailure::GpuMayStillUse,
    }
}

/// The lab's objects that outlive one frame, and what it has measured.
pub(super) struct Lab {
    /// Replay's numbers; 0 passes when only the readback check wants the lab.
    state: ReplayState,
    /// `Some` whenever `state` has passes.
    clock: Option<TimestampClock>,
    /// The readback check, when asked for.
    identity: Option<IdentityState>,
    /// The partial redraw check ([`partial_check`]), when the readback check asked for is
    /// `IdentityCheck::Partial`; it records its own commands in each frame and shares this lab's
    /// pass, memory type, stranded objects and verdict.
    partial: Option<PartialCheck>,
    /// The opaque check ([`opaque_check`]), when the readback check asked for is
    /// `IdentityCheck::Opaque`; it packs and draws its own frames and shares this lab's pass,
    /// command buffer, fence, memory type, stranded objects and verdicts.
    opaque: Option<OpaqueState>,
    render_pass: vk::RenderPass,
    /// The colour-plus-depth pass and where its images' memory comes from, made only in depth
    /// mode ([`depth`]); `None` in runs mode, where every lab draw uses `render_pass`.
    depth: Option<LabDepth>,
    /// Null when `state` has no passes.
    pool: vk::QueryPool,
    /// Allocated from the backend's command pool, which frees it with the pool.
    cmd: vk::CommandBuffer,
    /// Unsignalled until the first lab submit; every later frame resets it before submitting.
    fence: vk::Fence,
    /// The memory type the first image got, reused by later images while their requirements
    /// allow it (see [`reusable_memory_type`]).
    memory_type: Option<u32>,
    /// The image of a lab frame whose wait failed with the device not idle: the GPU may still
    /// use it, so it waits here for [`Lab::destroy`].
    stranded_target: Option<Target>,
    /// The readback buffers of a check frame whose wait failed with the device not idle, kept
    /// with `stranded_target` for the same reason.
    stranded_buffers: Option<ReadbackBuffers>,
}

impl Lab {
    /// Makes the lab for `passes` replay passes a frame and for the readback check `identity`;
    /// an error when neither is asked for, when `passes` is outside `1..=MAX_REPLAY_PASSES` and
    /// not 0, when replay is asked for and the device cannot give GPU time, or when an object
    /// cannot be made, and then nothing is left. Every later use of the pass count (the query
    /// count, the arrays) relies on this check; with 0 passes nothing replays
    /// ([`Lab::replays`]).
    ///
    /// The lab has a colour-plus-depth pass too when `depth_mode` is depth ([`depth`]). With `glass_again` its
    /// replay lines hold the glass pass's times.
    ///
    /// # Safety
    /// `gpu` is valid; `command_pool` is a pool of its device made with
    /// `RESET_COMMAND_BUFFER` and not destroyed while the lab lives; `format` is the
    /// swapchain's.
    unsafe fn new(
        gpu: &Gpu,
        command_pool: vk::CommandPool,
        format: vk::Format,
        (passes, identity): (u8, Option<IdentityCheck>),
        (depth_mode, glass_again): (DepthMode, bool),
    ) -> Result<Self, RenderError> {
        let passes = lab_passes(passes, identity.is_some())?;
        let clock =
            TimestampClock::for_device(true, gpu.timestamp_valid_bits, gpu.timestamp_period_ns);
        if passes > 0 && clock.is_none() {
            return Err(RenderError::Unsupported("gpu timestamps"));
        }
        let mut lab = Self {
            state: ReplayState::new(passes).with_glass_times(glass_again),
            clock,
            identity: identity.map(IdentityState::new),
            partial: (identity == Some(IdentityCheck::Partial)).then(PartialCheck::new),
            opaque: (identity == Some(IdentityCheck::Opaque)).then(OpaqueState::default),
            render_pass: vk::RenderPass::null(),
            depth: None,
            pool: vk::QueryPool::null(),
            cmd: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            memory_type: None,
            stranded_target: None,
            stranded_buffers: None,
        };
        // SAFETY: the device and the pool are valid (caller); on an error every object made so
        // far is destroyed (null handles are ignored) and never used, and none was submitted.
        match unsafe { lab.fill(gpu, (command_pool, format), depth_mode) } {
            Ok(()) => Ok(lab),
            Err(e) => {
                // SAFETY: nothing was submitted with these objects.
                unsafe { lab.destroy(&gpu.device, command_pool) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// As [`Lab::new`].
    unsafe fn fill(
        &mut self,
        gpu: &Gpu,
        (command_pool, format): (vk::CommandPool, vk::Format),
        depth_mode: DepthMode,
    ) -> Result<(), RenderError> {
        let d = &gpu.device;
        let pool_info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(MAX_REPLAY_QUERIES as u32);
        let replays = self.replays();
        let alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY (whole body): the device and the command pool are valid (caller) and the create
        // infos outlive their calls; a timestamp pool needs no device feature. Each handle is
        // stored as soon as it is made, so the caller's cleanup finds it.
        unsafe {
            self.render_pass = create_pass_ending_in(d, format, TARGET_FINAL_LAYOUT)?;
            self.depth = LabDepth::new(d, format, depth_mode, gpu.memory_flags())?;
            if let Some(check) = self.partial.as_mut() {
                check.make_pass(d, format)?;
            }
            if replays {
                self.pool = d.create_query_pool(&pool_info, None).map_err(vk_err)?;
            }
            self.fence = d
                .create_fence(&vk::FenceCreateInfo::default(), None)
                .map_err(vk_err)?;
            let cmds = d.allocate_command_buffers(&alloc).map_err(vk_err)?;
            self.cmd = *cmds
                .first()
                .ok_or(RenderError::Unsupported("replay command buffer"))?;
        }
        Ok(())
    }

    /// Whether the lab draws replay passes: the lab was made for them.
    fn replays(&self) -> bool {
        self.state.passes() > 0
    }

    /// Makes a target of `extent` and `format` for the lab's pass; with `with_depth` it has a
    /// depth half, which the lab must have a depth pass for (an error otherwise, with nothing
    /// made). It reuses the lab's cached memory type.
    ///
    /// # Safety
    /// `gpu` is the lab's device and `format` the swapchain's.
    unsafe fn new_target(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        extent: vk::Extent2D,
        with_depth: bool,
    ) -> Result<Target, RenderError> {
        let depth = if with_depth {
            Some(
                self.depth
                    .as_ref()
                    .ok_or(RenderError::Unsupported("lab depth pass"))?,
            )
        } else {
            None
        };
        // SAFETY: the device is the lab's (caller); the passes are the lab's, made for `format`.
        unsafe {
            Target::new(
                gpu,
                (self.render_pass, depth),
                format,
                extent,
                &mut self.memory_type,
            )
        }
    }

    /// The median of the window of frames, once it is full.
    pub(super) fn median_ns(&self) -> Option<u64> {
        self.state.median_ns()
    }

    /// The replay log line that is due, once.
    pub(super) fn take_line(&mut self) -> Option<String> {
        self.state.take_line()
    }

    /// The readback check's log line that is due, once.
    pub(super) fn take_identity_line(&mut self) -> Option<String> {
        self.identity.as_mut().and_then(IdentityState::take_line)
    }

    /// Moves the lines this lab has due (its replay line and its readback verdict) into `kept`,
    /// for a lab that is about to end. The lab keeps nothing of them.
    fn drain_due_lines(&mut self, kept: &mut KeptLines) {
        kept.keep_from(&mut self.state, self.identity.as_mut());
    }

    /// A lab with null handles and no GPU objects, for tests of what is pure in it.
    #[cfg(test)]
    fn bare(passes: u8, identity: Option<IdentityCheck>) -> Self {
        Self {
            state: ReplayState::new(passes),
            clock: None,
            identity: identity.map(IdentityState::new),
            partial: (identity == Some(IdentityCheck::Partial)).then(PartialCheck::new),
            opaque: (identity == Some(IdentityCheck::Opaque)).then(OpaqueState::default),
            render_pass: vk::RenderPass::null(),
            depth: None,
            pool: vk::QueryPool::null(),
            cmd: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            memory_type: None,
            stranded_target: None,
            stranded_buffers: None,
        }
    }

    /// Keeps the image of a lab frame the GPU may still use, for [`Lab::destroy`].
    fn strand(&mut self, target: Target) {
        self.stranded_target = Some(target);
    }

    /// Keeps the readback buffers of a check frame the GPU may still write, for
    /// [`Lab::destroy`], which wipes them.
    fn strand_buffers(&mut self, buffers: ReadbackBuffers) {
        self.stranded_buffers = Some(buffers);
    }

    /// Destroys the lab's objects, and the stranded image and readback buffers if there are
    /// any (the buffers are wiped first).
    ///
    /// # Safety
    /// `d` is the lab's device and `command_pool` the pool its command buffer came from, and no
    /// submission that uses the lab, its stranded image or its stranded buffers is pending. The
    /// partial check's rotation images were cleared to zero first
    /// ([`VulkanBackend::clear_rotation_of`]), unless the device is lost.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device, command_pool: vk::CommandPool) {
        // SAFETY: nothing of the lab, its image or its buffers is pending (caller); the image
        // and the buffers first, then the rest in reverse creation order; null handles are
        // ignored.
        unsafe {
            if let Some(mut target) = self.stranded_target.take() {
                target.destroy(d);
            }
            if let Some(mut buffers) = self.stranded_buffers.take() {
                buffers.destroy(d);
            }
            if let Some(mut check) = self.partial.take() {
                // The rotation images were cleared by the caller (`clear_rotation_of`), and
                // nothing of the check is pending (this function's contract).
                check.destroy(d);
            }
            if self.cmd != vk::CommandBuffer::null() {
                d.free_command_buffers(command_pool, &[self.cmd]);
                self.cmd = vk::CommandBuffer::null();
            }
            d.destroy_fence(self.fence, None);
            d.destroy_query_pool(self.pool, None);
            if let Some(mut depth) = self.depth.take() {
                // Every framebuffer made for the depth pass was destroyed above, with the
                // stranded image and the partial check's rotation images.
                depth.destroy(d);
            }
            d.destroy_render_pass(self.render_pass, None);
        }
    }
}

/// The offscreen image one lab frame draws into, with its memory, view and framebuffer. Owned
/// by the draw that made it, which destroys it before it returns, or moves it into the lab
/// when the GPU may still use it.
struct Target {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
    /// The depth image and the depth framebuffer, for a target that draws depth frames.
    depth: Option<TargetDepth>,
}

impl Target {
    /// Makes an image of `extent` and `format` that `render_pass` draws into; an error when it
    /// is over [`MAX_REPLAY_TARGET_BYTES`] or an object cannot be made, and then nothing is left.
    /// `memory_type` is the lab's cached memory type: reused when the image's requirements allow
    /// it, and set by the lookup otherwise. With `depth` the target also has a depth image and
    /// a framebuffer of the lab's depth pass, to draw depth frames.
    ///
    /// # Safety
    /// `gpu` is valid, `render_pass` is the lab's pass for `format`, and `depth` is the lab's
    /// depth for `format`.
    unsafe fn new(
        gpu: &Gpu,
        (render_pass, depth): (vk::RenderPass, Option<&LabDepth>),
        format: vk::Format,
        extent: vk::Extent2D,
        memory_type: &mut Option<u32>,
    ) -> Result<Self, RenderError> {
        if !fits_target((extent.width, extent.height)) {
            return Err(RenderError::Unsupported("replay image size"));
        }
        let mut target = Self {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            framebuffer: vk::Framebuffer::null(),
            depth: None,
        };
        // SAFETY: the device and the pass are valid (caller); on an error every object made so
        // far is destroyed (null handles are ignored) and never used.
        match unsafe { target.fill(gpu, (render_pass, depth), format, extent, memory_type) } {
            Ok(()) => Ok(target),
            Err(e) => {
                // SAFETY: the GPU never used these objects.
                unsafe { target.destroy(&gpu.device) };
                Err(e)
            }
        }
    }

    /// The pass a lab draw into this target begins, given the lab's colour-only pass: the depth
    /// pass when the target has a depth half, else `colour_pass`.
    fn lab_pass(&self, colour_pass: vk::RenderPass) -> LabPass {
        lab_pass_of(
            (colour_pass, self.framebuffer),
            self.depth.as_ref().map(TargetDepth::lab_pass),
        )
    }

    /// # Safety
    /// As [`Target::new`].
    unsafe fn fill(
        &mut self,
        gpu: &Gpu,
        (render_pass, depth): (vk::RenderPass, Option<&LabDepth>),
        format: vk::Format,
        extent: vk::Extent2D,
        memory_type: &mut Option<u32>,
    ) -> Result<(), RenderError> {
        let d = &gpu.device;
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: extent.width,
                height: extent.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(
                vk::ImageUsageFlags::COLOR_ATTACHMENT
                    | vk::ImageUsageFlags::TRANSFER_SRC
                    | vk::ImageUsageFlags::TRANSFER_DST,
            )
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY (whole body): the device and the pass are valid (caller) and the create infos
        // outlive their calls. Each handle is stored as soon as it is made, so the caller's
        // cleanup finds it. The memory type comes from the image's own requirements.
        unsafe {
            self.image = d.create_image(&info, None).map_err(vk_err)?;
            let req = d.get_image_memory_requirements(self.image);
            let type_index = match reusable_memory_type(*memory_type, req.memory_type_bits) {
                Some(index) => index,
                // `Gpu::memory_type` collects the device's types into a `Vec`: this runs on the
                // first lab frame only, and again only if the requirements stop allowing the
                // cached type.
                None => {
                    let found = gpu
                        .memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
                        .or_else(|| {
                            gpu.memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::empty())
                        })
                        .ok_or(RenderError::Unsupported("replay image memory"))?;
                    *memory_type = Some(found);
                    found
                }
            };
            let alloc = vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(type_index);
            self.memory = d.allocate_memory(&alloc, None).map_err(vk_err)?;
            d.bind_image_memory(self.image, self.memory, 0)
                .map_err(vk_err)?;
            let view = vk::ImageViewCreateInfo::default()
                .image(self.image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(color_range());
            self.view = d.create_image_view(&view, None).map_err(vk_err)?;
            let attachments = [self.view];
            let framebuffer = vk::FramebufferCreateInfo::default()
                .render_pass(render_pass)
                .attachments(&attachments)
                .width(extent.width)
                .height(extent.height)
                .layers(1);
            self.framebuffer = d.create_framebuffer(&framebuffer, None).map_err(vk_err)?;
        }
        if let Some(depth) = depth {
            // SAFETY: the device is `depth`'s (caller: the lab's); the colour view was just made,
            // of `extent` and `format`, which the lab's depth pass was made for, and the
            // target's own cleanup destroys the half before the view.
            self.depth = Some(unsafe { TargetDepth::new(d, depth, (self.view, extent)) }?);
        }
        Ok(())
    }

    /// Destroys the image and what hangs on it, and frees its memory.
    ///
    /// # Safety
    /// No submission that uses the image is pending; for the lab's frames that means the fence
    /// of the submission that cleared the image was waited on.
    unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: nothing uses the image (caller); reverse creation order, the depth half first
        // (its framebuffer names the colour view); null handles are ignored.
        unsafe {
            if let Some(mut half) = self.depth.take() {
                half.destroy(d);
            }
            d.destroy_framebuffer(self.framebuffer, None);
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
    }
}

/// What a lab frame draws: the frame's scene, its clear colour, where its instances sit in
/// the ring, and the surface's extent.
struct ReplayFrame<'a> {
    scene: &'a Scene,
    clear: Rgba,
    offsets: [(u64, u32); ARRAYS],
    extent: vk::Extent2D,
}

impl VulkanBackend {
    /// Makes the lab for `passes` replay passes a frame and the readback check `identity`, and
    /// counts one `Unavailable` warning for each feature asked for that cannot start.
    /// `BackendChoices` gives 0 to 64 passes (0 is replay off), and [`Lab::new`] refuses any
    /// other count itself. Nothing is made when neither is asked for.
    ///
    /// For `IdentityCheck::Coordinates` the position pipelines are made first; if that fails,
    /// the check is off and counts `IdentityUnavailable`, and replay, if asked for, still starts.
    /// `IdentityCheck::Clamp` needs the position and the clamped pipelines and counts the same
    /// warning when either is missing. `IdentityCheck::Partial` needs partial redraw to be on
    /// (started before the lab), and counts the same warning without it. `IdentityCheck::Opaque`
    /// needs the opaque path started (`opaque_path_ready`) and counts the same warning without it.
    /// When both are asked for and the lab cannot be made (the device gives no GPU time, which
    /// replay needs and the check does not), a lab for the check alone is made
    /// ([`retries_check_alone`]) and replay counts `ReplayUnavailable`.
    ///
    /// # Safety
    /// `init` has run: the device, the command pool, the pipelines and the swapchain's format
    /// exist, and no command buffer recorded before this call is still being recorded
    /// (`create_position_set` only adds pipelines).
    pub(super) unsafe fn start_lab_features(
        &mut self,
        passes: u8,
        identity: Option<IdentityCheck>,
    ) {
        // SAFETY: this function's contract.
        let identity = unsafe { self.identity_with_its_pipelines(identity) };
        if passes == 0 && identity.is_none() {
            return;
        }
        // SAFETY: this function's contract.
        let mut made = unsafe { self.make_lab(passes, identity) };
        let retry = made.is_err() && retries_check_alone(passes, identity.is_some());
        if retry {
            // SAFETY: as above.
            made = unsafe { self.make_lab(0, identity) };
            self.warn(WARN_REPLAY_UNAVAILABLE);
        }
        match made {
            Ok(lab) => self.lab = Some(lab),
            Err(_) => {
                if passes > 0 && !retry {
                    self.warn(WARN_REPLAY_UNAVAILABLE);
                }
                if identity.is_some() {
                    self.warn(WARN_IDENTITY_UNAVAILABLE);
                }
            }
        }
    }

    /// One try at making the lab.
    ///
    /// # Safety
    /// As [`VulkanBackend::start_lab_features`].
    unsafe fn make_lab(
        &self,
        passes: u8,
        identity: Option<IdentityCheck>,
    ) -> Result<Lab, RenderError> {
        // SAFETY: `init` made the pool with `RESET_COMMAND_BUFFER`, and it lives as long as the
        // backend, which destroys the lab before the pool.
        unsafe {
            Lab::new(
                &self.gpu,
                self.command_pool,
                self.format.format,
                (passes, identity),
                (self.depth_mode, self.glass_again),
            )
        }
    }

    /// `identity` when the pipelines the check draws with exist: the coordinates and clamp
    /// checks need the position set, which is made here (a set that exists already is kept),
    /// and the clamp check also needs the clamped set, which `start_clamped_clip` made before
    /// the lab. When one is missing, counts `IdentityUnavailable` and gives `None`.
    ///
    /// # Safety
    /// As [`VulkanBackend::start_lab_features`].
    unsafe fn identity_with_its_pipelines(
        &mut self,
        identity: Option<IdentityCheck>,
    ) -> Option<IdentityCheck> {
        let check = identity?;
        if matches!(check, IdentityCheck::Partial | IdentityCheck::Opaque) {
            // `Partial` needs the stage, not a pipeline set: without it a passing line would
            // not mean that partial redraw drew the frame. `Opaque` needs the path started, so a
            // passing line always compares stage 2's own packings.
            let started = IdentityNeeds {
                partial_redraw: self.partial.is_some(),
                opaque_path: opaque_path_ready(
                    self.sequence_numbers,
                    self.pipelines.has_opaque_runs(),
                    self.pipeline_set,
                ),
            };
            if identity_available(check, started) {
                return Some(check);
            }
            self.warn(WARN_IDENTITY_UNAVAILABLE);
            return None;
        }
        if check == IdentityCheck::SelfCheck {
            return Some(check);
        }
        // SAFETY: the pipelines and the device exist (caller); the call only adds pipelines, so
        // nothing recorded earlier changes, and it is idempotent.
        let position = unsafe { self.pipelines.create_position_set(&self.gpu.device) }.is_ok();
        let clamped = check != IdentityCheck::Clamp || self.pipelines.has_clamped_set();
        if position && clamped {
            return Some(check);
        }
        self.warn(WARN_IDENTITY_UNAVAILABLE);
        None
    }

    /// Whether the lab draws replay passes.
    pub(super) fn lab_replays(&self) -> bool {
        self.lab.as_ref().is_some_and(Lab::replays)
    }

    /// What the lab holds, for the warnings of a frame its passes skip; all false without a lab.
    pub(super) fn lab_features(&self) -> LabFeatures {
        let Some(lab) = self.lab.as_ref() else {
            return LabFeatures::default();
        };
        LabFeatures {
            readback: lab.identity.as_ref().is_some_and(IdentityState::reads_back),
            partial: lab.partial.is_some(),
            replay: lab.replays(),
            depth: lab.depth.is_some(),
        }
    }

    /// Whether the lab draws the app's frame, or packings of its own, before the frame's commands run:
    /// replay, the readback check and the opaque check, but not the partial check, which draws after them,
    /// nor replay when every glass backdrop is drawn again ([`VulkanBackend::replay_drawn_frame`]).
    pub(super) fn lab_draws_ahead(&self) -> bool {
        self.lab.as_ref().is_some_and(|lab| {
            let reads_back = lab.identity.as_ref().is_some_and(IdentityState::reads_back);
            (lab.replays() && !self.glass_again) || reads_back || lab.opaque.is_some()
        })
    }

    /// Draws the lab passes for the frame being recorded, when replay is on. Counts one
    /// `ReplayFailed` warning and ends the lab when they fail; the frame is not affected.
    ///
    /// # Safety
    /// The frame's fence was waited on and its instances are written to its ring slice at
    /// `offsets`, so no submission writes what the lab reads; the atlases are not being
    /// recreated; and no lab submission is pending (each lab frame waits for its own).
    pub(super) unsafe fn replay_frame(
        &mut self,
        scene: &Scene,
        clear: Rgba,
        offsets: [(u64, u32); ARRAYS],
    ) {
        if !self.lab_replays() {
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
        // SAFETY: this function's contract; the lab was made on this device, and its pass is the
        // lab pass for the swapchain's format.
        match unsafe { self.replay_once(&mut lab, &frame) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_REPLAY_FAILED),
        }
    }

    /// Ends the lab after a failed lab frame: one warning, `kind`. The lab is destroyed at once,
    /// unless the GPU may still use it: then it is kept in `stranded_lab` for the backend's drop
    /// to destroy. `self.lab` stays `None`, so replay and the readback check are both off. The
    /// lines the lab had due (a replay line, a verdict, a failing one among them) move to the
    /// backend's `kept_lines` first, so the failure does not take them with it.
    fn stop_lab(&mut self, mut lab: Lab, failure: &LabFailure, kind: &'static str) {
        self.warn(kind);
        lab.drain_due_lines(&mut self.kept_lines);
        if failure.must_strand() || !self.rotation_cleared_after_idle(&mut lab) {
            self.stranded_lab = Some(lab);
            return;
        }
        // SAFETY: `Clean` means nothing of the lab is pending: no submission was made, its
        // wait finished, or the device is idle or lost.
        unsafe { lab.destroy(&self.gpu.device, self.command_pool) };
    }

    /// Whether the lab's partial check holds no screen content that is still on the GPU, so that
    /// the lab can be destroyed now: true at once when it has no rotation image holding a frame;
    /// otherwise waits for the device to go idle and clears each image, and says whether both
    /// worked (an idle wait that failed other than by a lost device leaves the GPU possibly using
    /// the images, as [`teardown_after`] reads it).
    fn rotation_cleared_after_idle(&mut self, lab: &mut Lab) -> bool {
        if !lab.holds_rotation_pixels() {
            return true;
        }
        // SAFETY: the device is valid and this thread is the only one using its queue.
        let idle = unsafe { self.gpu.device.device_wait_idle() };
        if teardown_after(idle) == Teardown::Leak {
            return false;
        }
        // SAFETY: the idle wait returned `Ok` or `ERROR_DEVICE_LOST`, so no submission is
        // pending.
        let cleared = unsafe { self.clear_rotation_of(lab) };
        matches!(cleared, Ok(()) | Err(vk::Result::ERROR_DEVICE_LOST))
    }

    /// One lab frame: makes the image, draws and times the passes, notes the median, and
    /// destroys the image, or moves it into the lab when the GPU may still use it.
    ///
    /// # Safety
    /// As [`VulkanBackend::replay_frame`], with `lab` made on this device.
    unsafe fn replay_once(
        &mut self,
        lab: &mut Lab,
        frame: &ReplayFrame<'_>,
    ) -> Result<(), LabFailure> {
        // SAFETY: this function's contract: the lab was made on this device.
        let mut target = unsafe { self.make_target(lab, frame, self.frame_layout) }?;
        // SAFETY: this function's contract; `target` was made for the lab's pass and the
        // swapchain's extent.
        let outcome = unsafe { self.run_passes(lab, &target, frame) };
        if matches!(&outcome, Err(failure) if failure.must_strand()) {
            lab.strand(target);
        } else {
            // SAFETY: the passes' submission finished (its fence was waited on, and the clear
            // is its last command), or was never made, or the device is lost.
            unsafe { target.destroy(&self.gpu.device) };
        }
        if let Ok(Some(median_ns)) = outcome {
            let surface_px = u64::from(frame.extent.width) * u64::from(frame.extent.height);
            lab.state.note(median_ns, surface_px);
        }
        outcome.map(|_| ())
    }

    /// Makes the offscreen image of a lab frame for the lab's pass and the surface's extent, with
    /// a depth image when `layout` is a depth layout ([`target_wants_depth`]). A failure is
    /// [`LabFailure::Clean`]: nothing was submitted, and nothing is left.
    ///
    /// # Safety
    /// `lab` was made on this device.
    unsafe fn make_target(
        &self,
        lab: &mut Lab,
        frame: &ReplayFrame<'_>,
        layout: FrameLayout,
    ) -> Result<Target, LabFailure> {
        let with_depth = target_wants_depth(layout, lab.depth.is_some());
        // SAFETY: the device is valid (caller) and the passes are the lab's, for the swapchain's
        // format.
        unsafe { lab.new_target(&self.gpu, self.format.format, frame.extent, with_depth) }
            .map_err(|_| LabFailure::Clean)
    }

    /// Records, submits and waits for the passes into `target`, then reads their timestamps:
    /// the median pass time, or `None` when the result is not ready.
    ///
    /// # Safety
    /// As [`VulkanBackend::replay_once`], with `target` made for the lab's pass and the
    /// swapchain's extent.
    unsafe fn run_passes(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
    ) -> Result<Option<u64>, LabFailure> {
        // SAFETY: the lab's command buffer is not pending (each lab frame waits for its own
        // submission), and the rest is this function's contract.
        unsafe { self.record_passes(lab, target, frame) }.map_err(|_| LabFailure::Clean)?;
        // SAFETY: the buffer was just recorded and ended; this thread is the only one that
        // uses the queue (the backend is used from one thread at a time).
        unsafe { self.submit_and_wait(lab) }?;
        let d = &self.gpu.device;
        // A replaying lab has a clock (`Lab::new`); `None` gives no median, never 0.
        let median = lab.clock.and_then(|clock| {
            frame_median_ns(clock, lab.state.passes(), |stamps| {
                // SAFETY: the lab's fence was waited on, so its submission, which reset and
                // wrote these queries, has finished; `stamps` holds two 64-bit results for each
                // pass and the pool holds `MAX_REPLAY_QUERIES`, at least that many.
                unsafe {
                    d.get_query_pool_results(lab.pool, 0, stamps, vk::QueryResultFlags::TYPE_64)
                }
            })
        });
        Ok(median)
    }

    /// Submits the lab's command buffer and waits for its fence, at most `WAIT_TIMEOUT_NS`.
    /// When the wait fails, waits for the device to go idle instead ([`after_failed_wait`]).
    ///
    /// # Safety
    /// The lab's command buffer is recorded and ended, and not pending; only this thread uses
    /// the queue.
    unsafe fn submit_and_wait(&self, lab: &Lab) -> Result<(), LabFailure> {
        let d = &self.gpu.device;
        let cmds = [lab.cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        // SAFETY: the fence and the buffer belong to this device; the fence is not in use (the
        // earlier lab frame waited for it, or none ran), so it may be reset; `submit` and its
        // array outlive the call.
        unsafe {
            d.reset_fences(&[lab.fence])
                .map_err(|_| LabFailure::Clean)?;
            d.queue_submit(self.gpu.queue, &[submit], lab.fence)
                .map_err(|_| LabFailure::Clean)?;
        }
        // SAFETY: the fence belongs to this device and is not destroyed while waited on.
        let waited = unsafe { d.wait_for_fences(&[lab.fence], true, WAIT_TIMEOUT_NS) };
        if waited.is_err() {
            // SAFETY: the device is valid, and this thread is the only one using its queue.
            return Err(after_failed_wait(unsafe { d.device_wait_idle() }));
        }
        Ok(())
    }

    /// Records the lab's command buffer: a reset of the queries, each pass between its two
    /// timestamps, and the clear of the image.
    ///
    /// # Safety
    /// The lab's command buffer is not pending, `frame.offsets` are in the frame's ring slice,
    /// `target` was made for the lab's pass and `frame.extent`, and the lab replays
    /// ([`Lab::replays`]): its query pool exists and its pass count is in
    /// `1..=MAX_REPLAY_PASSES`.
    unsafe fn record_passes(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
    ) -> Result<(), vk::Result> {
        let cmd = lab.cmd;
        let queries = 2 * u32::from(lab.state.passes());
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        {
            let d = &self.gpu.device;
            // SAFETY: the buffer is not pending (caller), and its pool allows a reset. The reset
            // of the queries is recorded before any timestamp is written, outside a render pass.
            // `queries` is `2 * passes` with `passes` in `1..=MAX_REPLAY_PASSES` (the caller's
            // duty: `Lab::new` refuses a count outside `0..=MAX_REPLAY_PASSES`, `lab_passes`,
            // and the lab replays only with at least one), so it is at most
            // `MAX_REPLAY_QUERIES`, the pool's size.
            unsafe {
                d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
                d.begin_command_buffer(cmd, &begin)?;
                d.cmd_reset_query_pool(cmd, lab.pool, 0, queries);
            }
        }
        for pass in 0..u32::from(lab.state.passes()) {
            // SAFETY: `cmd` is recording outside a render pass; the rest is the caller's. The
            // queries `2 * pass` and `2 * pass + 1` are below `2 * passes`, which the reset
            // above covered and which is within the pool (the same duty as above).
            unsafe { self.record_pass(lab, target, frame, 2 * pass) };
        }
        let d = &self.gpu.device;
        // SAFETY: `cmd` is recording outside a render pass. At least one pass ran (`passes` is
        // at least 1, the caller's duty), and the lab pass ends every pass with the image in
        // `TARGET_FINAL_LAYOUT`, `ImageUse::ColourWrite`'s layout, so the barrier in
        // `record_clear` moves it from the layout it is in.
        unsafe {
            record_clear(d, cmd, target.image, ImageUse::ColourWrite);
            d.end_command_buffer(cmd)
        }
    }

    /// Records one pass between the timestamps `first` and `first + 1`, and a barrier after it
    /// so the next pass, which clears the image again, starts only when this one is done.
    ///
    /// # Safety
    /// `lab.cmd` is recording outside a render pass, the query `first` and its successor were
    /// reset in it and are within the pool (`first + 1 < MAX_REPLAY_QUERIES`; `record_passes`
    /// passes `2 * pass` for `pass < passes`, with `passes` in `1..=MAX_REPLAY_PASSES`), and the
    /// rest is [`VulkanBackend::record_passes`]'s.
    unsafe fn record_pass(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        first: u32,
    ) {
        let cmd = lab.cmd;
        // SAFETY: `cmd` is recording outside a render pass and the query `first` was reset and
        // is within the pool (caller); the pass begins right after its start timestamp.
        unsafe {
            self.gpu.device.cmd_write_timestamp(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                lab.pool,
                first,
            );
        }
        // SAFETY: `cmd` is recording outside a render pass, and `target` and `frame` are the
        // caller's; the backend's own set has its pipelines (`pipeline_set` is `Position` only
        // after `create_position_set` succeeded, and `Clamped` only after
        // `Pipelines::create_clamped_set` succeeded, in `make_clamped_pipelines`).
        unsafe { self.record_scene_pass(lab, target, frame, self.pipeline_set) };
        // SAFETY: the pass just ended, so `cmd` is outside a render pass; the end timestamp is
        // written after it, and the barrier follows it.
        unsafe {
            self.gpu.device.cmd_write_timestamp(
                cmd,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                lab.pool,
                first + 1,
            );
            record_pass_barrier(&self.gpu.device, cmd);
        }
    }

    /// Records one pass of the frame's scene into `target`: the lab's render pass with its own
    /// clear (the depth pass when the target has a depth half, which a depth frame needs), then
    /// every batch drawn with the pipelines of `set`. The image ends in `TARGET_FINAL_LAYOUT`
    /// (the pass's final layout), with no layout change at the end of the pass.
    ///
    /// # Safety
    /// `lab.cmd` is recording outside a render pass; `target` was made for the lab's pass and
    /// `frame.extent`, and for the frame's layout (with a depth half exactly when the frame is a
    /// depth frame, [`target_wants_depth`]); `frame.offsets` are in the frame's ring slice; and
    /// the pipelines of `set` exist (`PipelineSet::Position` only after
    /// `Pipelines::create_position_set` succeeded, and `PipelineSet::Clamped` only after
    /// `Pipelines::create_clamped_set` succeeded (`make_clamped_pipelines`)).
    unsafe fn record_scene_pass(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        set: PipelineSet,
    ) {
        let atlases = AtlasUse::holding_pixels(self);
        // SAFETY: the caller's duties are this function's: `lab.cmd` records outside a render
        // pass, the pass and framebuffer are the target's (`Target::lab_pass`) for the lab's
        // pass and the extent, the ring slice holds the offsets, the pipelines of `set` exist,
        // and the atlases that hold pixels were written by submissions made before.
        unsafe {
            self.record_scene_into(
                lab.cmd,
                target.lab_pass(lab.render_pass),
                frame,
                set,
                atlases,
            );
        }
    }

    /// Records one pass of the frame's scene into `pass`: its render pass (one of the lab's,
    /// which clears), then every batch drawn with the pipelines of `set`, sampling the atlases
    /// `atlases` allows. The viewport and the scissor are the whole `frame.extent`. The image
    /// ends in the pass's final layout.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass; `pass.framebuffer` is a framebuffer for
    /// `pass.render_pass` and `frame.extent`, the pass clears and ends in `TARGET_FINAL_LAYOUT`,
    /// and it is the lab's depth pass exactly when the frame is a depth frame (`frame_layout`);
    /// `frame.offsets` are in the frame's ring slice; the pipelines of `set` exist as for
    /// [`VulkanBackend::record_scene_pass`]; and each atlas `atlases` allows is in
    /// `SHADER_READ_ONLY_OPTIMAL` when `cmd` reaches the draws (written by an earlier submission,
    /// or by uploads recorded earlier in `cmd`).
    unsafe fn record_scene_into(
        &mut self,
        cmd: vk::CommandBuffer,
        pass: LabPass,
        frame: &ReplayFrame<'_>,
        set: PipelineSet,
        atlases: AtlasUse,
    ) {
        // SAFETY: `cmd` is recording outside a render pass and the framebuffer matches the pass
        // and the extent (caller).
        let viewport = unsafe { self.begin_lab_pass(cmd, pass, frame) };
        // SAFETY: `cmd` is recording inside the lab pass, which every pipeline of the frame's
        // layout is compatible with (the depth pass differs from the production depth pass in
        // the colour attachment's final layout only), the ring slice holds `frame.offsets`, and
        // the pipelines of `set` exist (caller), and, for a split frame, so does the flat
        // pipeline: `split_surface` packs a frame split only with `has_opaque_runs`, and a depth
        // frame is begun in the depth pass only with the depth groups made (`records_depth`).
        // The atlases that hold pixels are in `SHADER_READ_ONLY_OPTIMAL` when this runs: every
        // submission that wrote them was made before, on the one queue.
        unsafe { self.draw_own_batches(cmd, frame.scene, frame.offsets, viewport, atlases, set) };
        // SAFETY: `cmd` is inside the lab pass begun above.
        unsafe { self.gpu.device.cmd_end_render_pass(cmd) };
    }

    /// Begins `pass` over the whole of `frame.extent` and sets the viewport and the scissor to it;
    /// gives the viewport. The depth pass clears depth as well as colour.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_scene_into`] for the begin.
    unsafe fn begin_lab_pass(
        &self,
        cmd: vk::CommandBuffer,
        pass: LabPass,
        frame: &ReplayFrame<'_>,
    ) -> vk::Viewport {
        let d = &self.gpu.device;
        if pass.with_depth {
            // SAFETY: the caller's duties: `cmd` is outside a render pass, and the pass is the
            // lab's depth pass over a framebuffer of `frame.extent` that starts both attachments
            // from `UNDEFINED`.
            return unsafe {
                begin_depth_pass(
                    d,
                    cmd,
                    (pass.render_pass, pass.framebuffer),
                    (frame.extent, frame.clear),
                )
            };
        }
        let area = vk::Rect2D {
            offset: vk::Offset2D::default(),
            extent: frame.extent,
        };
        let clear = [vk::ClearValue {
            color: vk::ClearColorValue {
                float32: to_linear_premul(frame.clear),
            },
        }];
        let begin = vk::RenderPassBeginInfo::default()
            .render_pass(pass.render_pass)
            .framebuffer(pass.framebuffer)
            .render_area(area)
            .clear_values(&clear);
        let viewport = full_viewport(frame.extent);
        // SAFETY: `cmd` is recording outside a render pass and the framebuffer matches the pass
        // and the extent (caller).
        unsafe {
            d.cmd_begin_render_pass(cmd, &begin, vk::SubpassContents::INLINE);
            d.cmd_set_viewport(cmd, 0, &[viewport]);
            d.cmd_set_scissor(cmd, 0, &[area]);
        }
        viewport
    }
}

/// Records a barrier that orders every earlier write of `cmd` before every later read and write,
/// whatever its stage: between two replay passes, and after a copy, so that the next pass, which
/// starts from `UNDEFINED` and clears the image, begins only when the work before it has ended
/// (a write after a write, and a write after the copy's read).
///
/// # Safety
/// `cmd` is recording outside a render pass.
unsafe fn record_pass_barrier(d: &ash::Device, cmd: vk::CommandBuffer) {
    let barrier = [vk::MemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
        .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)];
    // SAFETY: `cmd` is recording outside a render pass (caller), as a barrier needs.
    unsafe {
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::DependencyFlags::empty(),
            &barrier,
            &[],
            &[],
        );
    }
}

/// One way an image is used between two barriers: the layout it is in, and the pipeline stage and
/// memory access that use it. The lab's offscreen image goes through these, and so does an
/// acquired swapchain image (the retention check's copy and hold, partial redraw's load).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum ImageUse {
    /// The lab render pass wrote it as its colour attachment; the pass ends in this layout
    /// (`TARGET_FINAL_LAYOUT`), so its end-of-pass transition changes nothing and the barrier
    /// after it is the only ordering that matters.
    ColourWrite,
    /// A `cmd_copy_image_to_buffer` reads it.
    TransferRead,
    /// A `cmd_clear_color_image` writes it.
    TransferWrite,
    /// A swapchain image between its present and the render pass of its next frame: it holds
    /// `PRESENT_SRC_KHR`, and the next use waits at the colour attachment output stage, where
    /// the frame's submit waits for the acquire semaphore. No access: the presentation engine
    /// and the semaphore make the image's content available, and the clear after it is only
    /// ordered after the use before it.
    Presentable,
    /// The look check's pass loads the image as its colour attachment (`LOAD`), which reads it:
    /// the layout the pass begins in, and the read and write access its load and writes need.
    ColourReadWrite,
    /// What an image holds is about to be overwritten whole (the clear before a free): it moves
    /// from `UNDEFINED`, which keeps nothing, and nothing orders before the clear.
    Discarded,
}

/// The barrier before a pass that loads (`AttachmentPlan::colour_loaded`): from the acquired
/// image's `PRESENT_SRC_KHR` to the layout that pass begins in, with the read and write access
/// its load and its writes need. The source stage is the one the submit waits at for the acquire
/// semaphore, with no access. The look check's held frame and partial redraw record it.
pub(in crate::vulkan) const BEFORE_LOAD_PASS: (ImageUse, ImageUse) =
    (ImageUse::Presentable, ImageUse::ColourReadWrite);

impl ImageUse {
    pub(in crate::vulkan) fn layout(self) -> vk::ImageLayout {
        match self {
            ImageUse::ColourWrite | ImageUse::ColourReadWrite => TARGET_FINAL_LAYOUT,
            ImageUse::TransferRead => vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            ImageUse::TransferWrite => vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            ImageUse::Presentable => vk::ImageLayout::PRESENT_SRC_KHR,
            ImageUse::Discarded => vk::ImageLayout::UNDEFINED,
        }
    }

    pub(in crate::vulkan) fn stage(self) -> vk::PipelineStageFlags {
        match self {
            ImageUse::ColourWrite | ImageUse::ColourReadWrite | ImageUse::Presentable => {
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
            }
            ImageUse::TransferRead | ImageUse::TransferWrite => vk::PipelineStageFlags::TRANSFER,
            ImageUse::Discarded => vk::PipelineStageFlags::TOP_OF_PIPE,
        }
    }

    pub(in crate::vulkan) fn access(self) -> vk::AccessFlags {
        match self {
            ImageUse::ColourWrite => vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            ImageUse::TransferRead => vk::AccessFlags::TRANSFER_READ,
            ImageUse::TransferWrite => vk::AccessFlags::TRANSFER_WRITE,
            ImageUse::Presentable | ImageUse::Discarded => vk::AccessFlags::empty(),
            ImageUse::ColourReadWrite => {
                vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE
            }
        }
    }
}

/// Records the barrier that moves the whole image from the use `from` to the use `to`: it orders
/// the first use's stage and writes before the second's, and changes the layout.
///
/// The lab pass ends in `ImageUse::ColourWrite`'s layout, so no layout change happens at the end
/// of a pass. A final-layout change would be ordered only by the render pass's implicit external
/// dependency, which exists only when there is such a change; its second scope is
/// `BOTTOM_OF_PIPE` with no access, so it orders nothing after the pass. This barrier names the
/// stages and accesses of the use before and the use after.
///
/// # Safety
/// `cmd` is recording outside a render pass, `image` is the lab's image (a rotation image of the
/// partial check is one), the swapchain's image the retention check or the partial check copies
/// (it has `TRANSFER_SRC` usage), or an acquired swapchain image moved to or from a colour
/// attachment layout (partial redraw; every swapchain image has `COLOR_ATTACHMENT` usage,
/// `choose_image_usage`), and it is in `from`'s layout when `cmd` reaches this point (a render
/// pass ending in it, the last barrier, or the acquire of a presented image for
/// `ImageUse::Presentable`); for `ImageUse::Discarded` any layout, since nothing is kept.
pub(in crate::vulkan) unsafe fn record_image_barrier(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    from: ImageUse,
    to: ImageUse,
) {
    let barrier = [vk::ImageMemoryBarrier::default()
        .old_layout(from.layout())
        .new_layout(to.layout())
        .src_access_mask(from.access())
        .dst_access_mask(to.access())
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(color_range())];
    // SAFETY: guaranteed by the caller; the lab's image was created with the colour attachment,
    // `TRANSFER_SRC` and `TRANSFER_DST` usages every layout here needs, and the swapchain image
    // of the retention check has `TRANSFER_SRC` usage (`Swapchain::new`), the only transfer
    // layout that check uses. A swapchain image moved to or from `COLOR_ATTACHMENT_OPTIMAL` or
    // `PRESENT_SRC_KHR` (partial redraw, the look check) has `COLOR_ATTACHMENT` usage, which
    // `choose_image_usage` gives every swapchain.
    unsafe {
        d.cmd_pipeline_barrier(
            cmd,
            from.stage(),
            to.stage(),
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &barrier,
        );
    }
}

/// Records the clear of `image` to zero, after its last use `last`: a barrier to
/// `TRANSFER_DST_OPTIMAL`, then the clear.
///
/// # Safety
/// As [`record_image_barrier`] with `from` set to `last`.
unsafe fn record_clear(d: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image, last: ImageUse) {
    let zero = vk::ClearColorValue { float32: [0.0; 4] };
    // SAFETY: guaranteed by the caller; the barrier orders the last use before the clear.
    unsafe {
        record_image_barrier(d, cmd, image, last, ImageUse::TransferWrite);
        d.cmd_clear_color_image(
            cmd,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &zero,
            &[color_range()],
        );
    }
}
