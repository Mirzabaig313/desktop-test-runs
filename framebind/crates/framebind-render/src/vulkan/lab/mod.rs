//! The lab: measurements and checks of the renderer on a device. Each needs the `lab` feature and
//! `RendererConfig::with_lab_override`.
//!
//! - Replay ([`replay`]) draws a frame's scene several more times into an offscreen image and times
//!   each pass. The GPU stays busy and its clock high, so the time tracks the work.
//! - The readback check ([`readback`]) compares two pipeline sets pixel by pixel.
//! - The partial check ([`partial_check`]) compares partial redraw with a full frame. It records
//!   into the frame's own command buffer.
//! - The opaque check ([`opaque_check`]) compares the opaque path with plain drawing.
//! - The retention check ([`retention`]) tests whether swapchain images keep their content.
//!
//! All but the last share one [`Lab`]. A failure never fails the app's frame. It counts one warning
//! and ends the lab, and with it every check that shares it.
//!
//! An offscreen image lives for one lab frame. It is cleared to zero before it is freed, unless the
//! device is lost. If the GPU may still use it, it is kept as a stranded object for the backend's
//! drop.
//!
//! The passes run before the frame's own commands, so they sample the atlases without this frame's
//! uploads. With `glass=again` replay runs after the frame, since it needs the frame's backdrops.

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
use super::atlas_texture::clear_image;
use super::depth::{DepthMode, begin_depth_pass};
use super::device::Gpu;
use super::frame::full_viewport;
use super::pipelines::create_pass_ending_in;
use super::swapchain::color_range;
use super::timing::TimestampClock;
use super::{Teardown, VulkanBackend, WAIT_TIMEOUT_NS, restart_commands, teardown_after, vk_err};
use crate::backend::RenderError;
use crate::color::{Rgba, to_linear_premul};
use crate::draw_plan::{FrameLayout, LabFeatures, opaque_path_ready};
use crate::frame::AtlasUse;
use crate::pack::ARRAYS;
use crate::pipelines::PipelineSet;
use crate::renderer_config::{IdentityCheck, MAX_REPLAY_PASSES};
use crate::scene::Scene;

/// The device gives no GPU time, or the lab could not be made, so nothing is replayed.
pub(super) const WARN_REPLAY_UNAVAILABLE: &str = "ReplayUnavailable";
/// A replay frame failed, which ends the lab.
pub(super) const WARN_REPLAY_FAILED: &str = "ReplayFailed";
/// The readback check could not start, or it cannot draw a frame: a depth frame in the readback
/// check, or one that is too large in the opaque check.
pub(super) const WARN_IDENTITY_UNAVAILABLE: &str = "IdentityUnavailable";
/// A check frame failed, which ends the lab.
pub(super) const WARN_IDENTITY_FAILED: &str = "IdentityFailed";

/// The layout the pass draws in, so its end changes no layout. The next use starts with a barrier
/// of its own ([`record_image_barrier`]).
const TARGET_FINAL_LAYOUT: vk::ImageLayout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
/// Both formats the backend chooses have four bytes per texel.
const TEXEL_BYTES: u32 = 4;
/// The limit of an offscreen image. A readback buffer is as large as the image, and a check has up
/// to three of them.
const MAX_REPLAY_TARGET_BYTES: u64 = 64 << 20;

/// The size before the driver rounds it up.
fn target_bytes(extent: (u32, u32), texel_bytes: u32) -> u64 {
    u64::from(extent.0)
        .saturating_mul(u64::from(extent.1))
        .saturating_mul(u64::from(texel_bytes))
}

fn fits_target(extent: (u32, u32)) -> bool {
    target_bytes(extent, TEXEL_BYTES) <= MAX_REPLAY_TARGET_BYTES
}

/// The lab's arrays and its query pool are made for this range.
fn checked_passes(passes: u8) -> Result<u8, RenderError> {
    if (1..=MAX_REPLAY_PASSES).contains(&passes) {
        Ok(passes)
    } else {
        Err(RenderError::Unsupported("replay passes"))
    }
}

/// 0 passes are allowed only for a readback check without replay.
fn lab_passes(passes: u8, identity_asked: bool) -> Result<u8, RenderError> {
    if passes == 0 && identity_asked {
        return Ok(0);
    }
    checked_passes(passes)
}

/// Replay needs GPU time and the check does not, so the check can work without replay.
fn retries_check_alone(passes: u8, identity_asked: bool) -> bool {
    passes > 0 && identity_asked
}

/// The memory type of the last image, when the new one allows it. A lookup allocates, so only the
/// first lab frame does one.
fn reusable_memory_type(cached: Option<u32>, type_bits: u32) -> Option<u32> {
    let index = cached?;
    let bit = 1_u32.checked_shl(index)?;
    (type_bits & bit != 0).then_some(index)
}

/// How a lab frame failed.
enum LabFailure {
    /// The GPU uses nothing of the lab.
    Clean,
    /// The wait failed, so the GPU may still use the image.
    GpuMayStillUse,
}

impl LabFailure {
    /// Whether the lab must be kept for the backend's drop to destroy.
    fn must_strand(&self) -> bool {
        matches!(self, LabFailure::GpuMayStillUse)
    }
}

/// The failure after a failed wait for the lab's fence. `idle` is how the wait for an idle device
/// ended.
fn after_failed_wait(idle: Result<(), vk::Result>) -> LabFailure {
    match teardown_after(idle) {
        Teardown::Destroy => LabFailure::Clean,
        Teardown::Leak => LabFailure::GpuMayStillUse,
    }
}

/// The lab's objects and results.
pub(super) struct Lab {
    /// 0 passes when only a check wants the lab.
    state: ReplayState,
    /// `Some` when `state` has passes.
    clock: Option<TimestampClock>,
    /// The readback check.
    identity: Option<IdentityState>,
    /// [`IdentityCheck::Partial`].
    partial: Option<PartialCheck>,
    /// [`IdentityCheck::Opaque`].
    opaque: Option<OpaqueState>,
    render_pass: vk::RenderPass,
    /// `None` in runs mode.
    depth: Option<LabDepth>,
    /// Null without passes.
    pool: vk::QueryPool,
    /// The backend's command pool frees it.
    cmd: vk::CommandBuffer,
    /// Reset before each submit, so it is unsignalled only until the first.
    fence: vk::Fence,
    /// See [`reusable_memory_type`].
    memory_type: Option<u32>,
    /// The image of a failed frame, which the GPU may still use.
    stranded_target: Option<Target>,
    /// The buffers of a failed check frame, which the GPU may still write.
    stranded_buffers: Option<ReadbackBuffers>,
}

impl Lab {
    /// Makes the lab for `passes` replay passes and the readback check `identity`. An error when
    /// neither is asked for, or when replay is and the device gives no GPU time.
    ///
    /// # Safety
    /// `gpu` is valid. `command_pool` belongs to it, has `RESET_COMMAND_BUFFER` and outlives the
    /// lab. `format` is the swapchain's.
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
        // SAFETY: this function's contract.
        match unsafe { lab.fill(gpu, (command_pool, format), depth_mode) } {
            Ok(()) => Ok(lab),
            Err(e) => {
                // SAFETY: nothing was submitted with these objects. Null handles are ignored.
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
        // SAFETY: the device and the command pool are valid (caller), and the create infos outlive
        // their calls.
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

    fn replays(&self) -> bool {
        self.state.passes() > 0
    }

    /// Makes an offscreen image, with a depth image when `with_depth` is set.
    ///
    /// # Safety
    /// `gpu` is the lab's device, and `format` the swapchain's.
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
        // SAFETY: the passes were made on this device for `format`.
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

    /// The median once the window is full.
    pub(super) fn median_ns(&self) -> Option<u64> {
        self.state.median_ns()
    }

    /// The replay line that is due.
    pub(super) fn take_line(&mut self) -> Option<String> {
        self.state.take_line()
    }

    /// The readback line that is due.
    pub(super) fn take_identity_line(&mut self) -> Option<String> {
        self.identity.as_mut().and_then(IdentityState::take_line)
    }

    /// Saves the lines that are due from a lab that is about to end.
    fn drain_due_lines(&mut self, kept: &mut KeptLines) {
        kept.keep_from(&mut self.state, self.identity.as_mut());
    }

    /// A lab without GPU objects.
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

    /// Keeps an image the GPU may still use, for [`Lab::destroy`].
    fn strand(&mut self, target: Target) {
        self.stranded_target = Some(target);
    }

    /// Keeps buffers the GPU may still write, for [`Lab::destroy`].
    fn strand_buffers(&mut self, buffers: ReadbackBuffers) {
        self.stranded_buffers = Some(buffers);
    }

    /// # Safety
    /// `d` is the lab's device, `command_pool` is the pool of its command buffer, and no submission
    /// that uses the lab is pending. The partial check's rotation images were cleared
    /// ([`VulkanBackend::clear_rotation_of`]), unless the device is lost.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device, command_pool: vk::CommandPool) {
        // SAFETY: this function's contract. Null handles are ignored.
        unsafe {
            if let Some(mut target) = self.stranded_target.take() {
                target.destroy(d);
            }
            if let Some(mut buffers) = self.stranded_buffers.take() {
                buffers.destroy(d);
            }
            if let Some(mut check) = self.partial.take() {
                check.destroy(d);
            }
            if self.cmd != vk::CommandBuffer::null() {
                d.free_command_buffers(command_pool, &[self.cmd]);
                self.cmd = vk::CommandBuffer::null();
            }
            d.destroy_fence(self.fence, None);
            d.destroy_query_pool(self.pool, None);
            if let Some(mut depth) = self.depth.take() {
                // After every framebuffer that was made for its pass.
                depth.destroy(d);
            }
            d.destroy_render_pass(self.render_pass, None);
        }
    }
}

/// The offscreen image of a lab frame.
struct Target {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
    /// For depth frames.
    depth: Option<TargetDepth>,
}

impl Target {
    /// Makes an image that `render_pass` draws into, with a depth image when `depth` is given.
    /// `memory_type` is the lab's cached one. An image over [`MAX_REPLAY_TARGET_BYTES`] is an
    /// error.
    ///
    /// # Safety
    /// `gpu` is valid, and `render_pass` and `depth` were made on it for `format`.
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
        // SAFETY: this function's contract.
        match unsafe { target.fill(gpu, (render_pass, depth), format, extent, memory_type) } {
            Ok(()) => Ok(target),
            Err(e) => {
                // SAFETY: the GPU never used these objects. Null handles are ignored.
                unsafe { target.destroy(&gpu.device) };
                Err(e)
            }
        }
    }

    /// The depth pass when the target has a depth image, else `colour_pass`.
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
        // SAFETY: the device and the pass are valid (caller), and the create infos outlive their
        // calls.
        unsafe {
            self.image = d.create_image(&info, None).map_err(vk_err)?;
            let req = d.get_image_memory_requirements(self.image);
            let type_index = match reusable_memory_type(*memory_type, req.memory_type_bits) {
                Some(index) => index,
                // Allocates, but usually only in the first lab frame.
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
            // SAFETY: the colour view has `extent` and the format of the depth pass, and the target
            // destroys the depth half before it.
            self.depth = Some(unsafe { TargetDepth::new(d, depth, (self.view, extent)) }?);
        }
        Ok(())
    }

    /// # Safety
    /// No submission that uses the image is pending.
    unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. The depth half goes first, since its framebuffer names
        // the colour view. Null handles are ignored.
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

/// What a lab frame draws.
struct ReplayFrame<'a> {
    scene: &'a Scene,
    clear: Rgba,
    offsets: [(u64, u32); ARRAYS],
    extent: vk::Extent2D,
}

impl VulkanBackend {
    /// Makes the lab for what was asked for, and counts a warning for each part that cannot start.
    /// When replay cannot, the check still gets a lab of its own.
    ///
    /// # Safety
    /// `init` has run, and no command buffer is recording.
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
            // SAFETY: this function's contract.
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

    /// # Safety
    /// As [`VulkanBackend::start_lab_features`].
    unsafe fn make_lab(
        &self,
        passes: u8,
        identity: Option<IdentityCheck>,
    ) -> Result<Lab, RenderError> {
        // SAFETY: `init` made the pool with `RESET_COMMAND_BUFFER`, and the backend destroys the
        // lab before it.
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

    /// Returns `identity` when the backend has what the check compares, and otherwise counts a
    /// warning. The position pipelines are made here if needed.
    ///
    /// # Safety
    /// As [`VulkanBackend::start_lab_features`].
    unsafe fn identity_with_its_pipelines(
        &mut self,
        identity: Option<IdentityCheck>,
    ) -> Option<IdentityCheck> {
        let check = identity?;
        if matches!(check, IdentityCheck::Partial | IdentityCheck::Opaque) {
            // Without the stage in use, a check that passes would prove nothing.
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
        // SAFETY: the pipelines and the device exist (caller). The call only adds pipelines.
        let position = unsafe { self.pipelines.create_position_set(&self.gpu.device) }.is_ok();
        let clamped = check != IdentityCheck::Clamp || self.pipelines.has_clamped_set();
        if position && clamped {
            return Some(check);
        }
        self.warn(WARN_IDENTITY_UNAVAILABLE);
        None
    }

    pub(super) fn lab_replays(&self) -> bool {
        self.lab.as_ref().is_some_and(Lab::replays)
    }

    /// What the lab runs. All false without a lab.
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

    /// Whether the lab draws before the frame's own commands run.
    pub(super) fn lab_draws_ahead(&self) -> bool {
        self.lab.as_ref().is_some_and(|lab| {
            let reads_back = lab.identity.as_ref().is_some_and(IdentityState::reads_back);
            (lab.replays() && !self.glass_again) || reads_back || lab.opaque.is_some()
        })
    }

    /// Replays the frame when replay is on. A failure ends the lab.
    ///
    /// # Safety
    /// The frame's fence was waited on and its instances are at `offsets` in its ring slice. The
    /// atlases are not being recreated, and no lab submission is pending.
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
        // SAFETY: this function's contract. The lab was made on this device.
        match unsafe { self.replay_once(&mut lab, &frame) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_REPLAY_FAILED),
        }
    }

    /// Ends the lab after a failed frame. The lines that were due are kept. A lab the GPU may still
    /// use is stranded for the backend's drop.
    fn stop_lab(&mut self, mut lab: Lab, failure: &LabFailure, kind: &'static str) {
        self.warn(kind);
        lab.drain_due_lines(&mut self.kept_lines);
        if failure.must_strand() || !self.rotation_cleared_after_idle(&mut lab) {
            self.stranded_lab = Some(lab);
            return;
        }
        // SAFETY: nothing of the lab is pending.
        unsafe { lab.destroy(&self.gpu.device, self.command_pool) };
    }

    /// Clears the rotation images that hold a frame, after a wait for an idle device. False when
    /// the lab cannot be destroyed yet.
    fn rotation_cleared_after_idle(&mut self, lab: &mut Lab) -> bool {
        if !lab.holds_rotation_pixels() {
            return true;
        }
        // SAFETY: the device is valid, and only this thread uses its queue.
        let idle = unsafe { self.gpu.device.device_wait_idle() };
        if teardown_after(idle) == Teardown::Leak {
            return false;
        }
        // SAFETY: no submission is pending after the wait.
        let cleared = unsafe { self.clear_rotation_of(lab) };
        matches!(cleared, Ok(()) | Err(vk::Result::ERROR_DEVICE_LOST))
    }

    /// # Safety
    /// As [`VulkanBackend::replay_frame`], with `lab` made on this device.
    unsafe fn replay_once(
        &mut self,
        lab: &mut Lab,
        frame: &ReplayFrame<'_>,
    ) -> Result<(), LabFailure> {
        // SAFETY: this function's contract.
        let mut target = unsafe { self.make_target(lab, frame, self.frame_layout) }?;
        // SAFETY: this function's contract. `target` was made for the lab's pass and this extent.
        let outcome = unsafe { self.run_passes(lab, &target, frame) };
        if matches!(&outcome, Err(failure) if failure.must_strand()) {
            lab.strand(target);
        } else {
            // SAFETY: the submission has finished or was never made, or the device is lost.
            unsafe { target.destroy(&self.gpu.device) };
        }
        if let Ok(Some(median_ns)) = outcome {
            let surface_px = u64::from(frame.extent.width) * u64::from(frame.extent.height);
            lab.state.note(median_ns, surface_px);
        }
        outcome.map(|_| ())
    }

    /// Makes the offscreen image for a frame of `layout`.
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
        // SAFETY: this function's contract. `format` is the swapchain's.
        unsafe { lab.new_target(&self.gpu, self.format.format, frame.extent, with_depth) }
            .map_err(|_| LabFailure::Clean)
    }

    /// Draws the passes into `target` and returns their median time, or `None` when there is none.
    ///
    /// # Safety
    /// As [`VulkanBackend::replay_once`], with `target` made for the lab's pass and this extent.
    unsafe fn run_passes(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
    ) -> Result<Option<u64>, LabFailure> {
        // SAFETY: this function's contract. Every lab frame waits for its submission, so the
        // command buffer is not pending.
        unsafe { self.record_passes(lab, target, frame) }.map_err(|_| LabFailure::Clean)?;
        // SAFETY: the buffer was just recorded, and only this thread uses the queue.
        unsafe { self.submit_and_wait(lab) }?;
        let d = &self.gpu.device;
        let median = lab.clock.and_then(|clock| {
            frame_median_ns(clock, lab.state.passes(), |stamps| {
                // SAFETY: the submission that wrote the queries has finished. The pool has at least
                // as many queries as `stamps`.
                unsafe {
                    d.get_query_pool_results(lab.pool, 0, stamps, vk::QueryResultFlags::TYPE_64)
                }
            })
        });
        Ok(median)
    }

    /// Submits the lab's command buffer and waits for its fence. When that fails, waits until the
    /// device is idle.
    ///
    /// # Safety
    /// The command buffer is recorded and not pending, and only this thread uses the queue.
    unsafe fn submit_and_wait(&self, lab: &Lab) -> Result<(), LabFailure> {
        let d = &self.gpu.device;
        let cmds = [lab.cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        // SAFETY: the fence and the buffer belong to this device, and no submission uses the fence.
        unsafe {
            d.reset_fences(&[lab.fence])
                .map_err(|_| LabFailure::Clean)?;
            d.queue_submit(self.gpu.queue, &[submit], lab.fence)
                .map_err(|_| LabFailure::Clean)?;
        }
        // SAFETY: the fence belongs to this device and outlives the wait.
        let waited = unsafe { d.wait_for_fences(&[lab.fence], true, WAIT_TIMEOUT_NS) };
        if waited.is_err() {
            // SAFETY: the device is valid, and only this thread uses its queue.
            return Err(after_failed_wait(unsafe { d.device_wait_idle() }));
        }
        Ok(())
    }

    /// Records each pass between two timestamps, then the clear of the image.
    ///
    /// # Safety
    /// The lab's command buffer is not pending, and the lab replays. `frame.offsets` are in the
    /// ring slice, and `target` was made for the lab's pass and `frame.extent`.
    unsafe fn record_passes(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
    ) -> Result<(), vk::Result> {
        let cmd = lab.cmd;
        let queries = 2 * u32::from(lab.state.passes());
        let d = &self.gpu.device;
        // SAFETY: the buffer is not pending (caller), and its pool allows a reset. `queries` is at
        // most the size of the pool (`checked_passes`).
        unsafe {
            restart_commands(d, cmd)?;
            d.cmd_reset_query_pool(cmd, lab.pool, 0, queries);
        }
        for pass in 0..u32::from(lab.state.passes()) {
            // SAFETY: `cmd` is recording outside a render pass, and both queries were reset above.
            unsafe { self.record_pass(lab, target, frame, 2 * pass) };
        }
        let d = &self.gpu.device;
        // SAFETY: `cmd` is recording outside a render pass, and the last pass left the image in the
        // layout of `ImageUse::ColourWrite`.
        unsafe {
            record_clear(d, cmd, target.image, ImageUse::ColourWrite);
            d.end_command_buffer(cmd)
        }
    }

    /// Records one pass between the timestamps `first` and `first + 1`. A barrier makes the next
    /// pass wait for this one.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_passes`]. `lab.cmd` is recording outside a render pass, and both
    /// queries were reset in it.
    unsafe fn record_pass(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        first: u32,
    ) {
        let cmd = lab.cmd;
        // SAFETY: `cmd` is recording outside a render pass, and the query was reset (caller).
        unsafe {
            self.gpu.device.cmd_write_timestamp(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                lab.pool,
                first,
            );
        }
        // SAFETY: this function's contract. The pipelines of the set in use exist.
        unsafe { self.record_scene_pass(lab, target, frame, self.pipeline_set) };
        // SAFETY: `cmd` is outside a render pass again, and the query was reset (caller).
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

    /// Draws the frame into `target` with the pipelines of `set`. The image ends in
    /// [`TARGET_FINAL_LAYOUT`].
    ///
    /// # Safety
    /// `lab.cmd` is recording outside a render pass. `target` was made for the lab's pass,
    /// `frame.extent` and the frame's layout. `frame.offsets` are in the ring slice, and the
    /// pipelines of `set` exist.
    unsafe fn record_scene_pass(
        &mut self,
        lab: &Lab,
        target: &Target,
        frame: &ReplayFrame<'_>,
        set: PipelineSet,
    ) {
        let atlases = AtlasUse::holding_pixels(self);
        // SAFETY: this function's contract. The atlases that hold pixels were written by earlier
        // submissions.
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

    /// Draws the frame into `pass` with the pipelines of `set`.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass. `pass.framebuffer` has `frame.extent`, and `pass`
    /// is the depth pass exactly when the frame is a depth frame. `frame.offsets` are in the ring
    /// slice, and the pipelines of `set` exist. Each atlas in `atlases` is in
    /// `SHADER_READ_ONLY_OPTIMAL` when `cmd` reaches the draws.
    unsafe fn record_scene_into(
        &mut self,
        cmd: vk::CommandBuffer,
        pass: LabPass,
        frame: &ReplayFrame<'_>,
        set: PipelineSet,
        atlases: AtlasUse,
    ) {
        // SAFETY: this function's contract.
        let viewport = unsafe { self.begin_lab_pass(cmd, pass, frame) };
        // SAFETY: `cmd` is recording inside the pass, which suits the frame's layout (caller). A
        // frame is split or drawn with depth only when the pipelines for that exist.
        unsafe { self.draw_own_batches(cmd, frame.scene, frame.offsets, viewport, atlases, set) };
        // SAFETY: `cmd` is inside the pass begun above.
        unsafe { self.gpu.device.cmd_end_render_pass(cmd) };
    }

    /// Begins `pass` and sets the viewport, which it returns, and the scissor.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_scene_into`].
    unsafe fn begin_lab_pass(
        &self,
        cmd: vk::CommandBuffer,
        pass: LabPass,
        frame: &ReplayFrame<'_>,
    ) -> vk::Viewport {
        let d = &self.gpu.device;
        if pass.with_depth {
            // SAFETY: this function's contract. The pass is the lab's depth pass.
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
        // SAFETY: this function's contract.
        unsafe {
            d.cmd_begin_render_pass(cmd, &begin, vk::SubpassContents::INLINE);
            d.cmd_set_viewport(cmd, 0, &[viewport]);
            d.cmd_set_scissor(cmd, 0, &[area]);
        }
        viewport
    }
}

/// Makes everything after it wait for every write before it. The next pass clears the image from
/// `UNDEFINED`, which nothing else would order after the pass or copy before.
///
/// # Safety
/// `cmd` is recording outside a render pass.
unsafe fn record_pass_barrier(d: &ash::Device, cmd: vk::CommandBuffer) {
    let barrier = [vk::MemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
        .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)];
    // SAFETY: this function's contract.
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

/// A use of an image: its layout, and the stage and access of the commands that use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum ImageUse {
    /// A render pass writes it. The lab's passes end in this layout.
    ColourWrite,
    /// Copied to a buffer.
    TransferRead,
    /// Cleared.
    TransferWrite,
    /// A swapchain image that was presented and acquired again. The stage is the one at which the
    /// submit waits for the acquire semaphore. No access is needed, since the semaphore makes the
    /// content available.
    Presentable,
    /// A render pass loads and writes it.
    ColourReadWrite,
    /// Its content is not needed any more. It can be in any layout.
    Discarded,
}

/// The barrier before a pass that loads a swapchain image.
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

/// Moves the whole image from one use to the next. The render pass does not do it, because its
/// implicit dependency at the end orders nothing that comes after the pass.
///
/// # Safety
/// `cmd` is recording outside a render pass. `image` has the usages that both layouts need, and it
/// is in the layout of `from` when `cmd` gets here, or in any layout for [`ImageUse::Discarded`].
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
    // SAFETY: this function's contract.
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

/// Clears `image` to zero after its last use.
///
/// # Safety
/// As [`record_image_barrier`], with `last` as the first use.
unsafe fn record_clear(d: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image, last: ImageUse) {
    // SAFETY: this function's contract.
    unsafe {
        record_image_barrier(d, cmd, image, last, ImageUse::TransferWrite);
        clear_image(d, cmd, image);
    }
}
