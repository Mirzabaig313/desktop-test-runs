//! Compares each frame drawn with partial redraw with the same frame drawn in full
//! (`identity=partial`).
//!
//! The frame's own command buffer also copies what was drawn to a buffer, draws the frame in full
//! into an offscreen image and copies that too. The buffers are compared after the frame's fence,
//! then wiped and freed. A depth frame is always drawn in full, so it is not checked.
//!
//! What was drawn is read from one of two places:
//!
//! - [`CheckSource::Swapchain`]: the presented image. This also tests that the device keeps the
//!   image's content, but on a swapchain with `TRANSFER_SRC`, which a driver may allocate
//!   differently from an app's.
//! - [`CheckSource::Rotation`]: when the surface does not allow that, offscreen images of the
//!   backend's own, one for each swapchain image, into which each frame is drawn again with the
//!   same plan. Nothing takes these images away between frames, so they do not test the device. One
//!   that missed a frame is stale and is drawn in full before it is compared again
//!   ([`RotationRole::Refresh`]).
//!
//! The rotation images hold what was on screen, so they are cleared before they are freed and after
//! a purge ([`VulkanBackend::clear_check_images_now`]).

use ash::vk;

use super::depth::{LabPass, TargetDepth, rotation_wants_depth, target_wants_depth};
use super::readback::{
    ReadbackBuffers, Verdict, check_verdict, record_buffers_to_host, record_copy_to_buffer,
};
use super::retention::wait_for_copy;
use super::{
    ImageUse, Lab, LabFailure, ReplayFrame, Target, WARN_IDENTITY_FAILED,
    WARN_IDENTITY_UNAVAILABLE, record_clear, record_image_barrier,
};
use crate::backend::RenderError;
use crate::color::Rgba;
use crate::damage::MAX_DAMAGE_FRAMES;
use crate::draw_plan::{FrameLayout, lab_users_run};
use crate::frame::{AtlasUse, PassPlan};
use crate::identity::SizesDiffer;
use crate::pack::ARRAYS;
use crate::renderer_config::IdentityCheck;
use crate::scene::Scene;
use crate::vulkan::VulkanBackend;
use crate::vulkan::device::Gpu;
use crate::vulkan::partial::{
    PassCommands, PassHandles, PassTarget, begin_pass_with_state, choose_pass,
};
use crate::vulkan::pipelines::{AttachmentPlan, create_pass};
use crate::vulkan::purge::submit_and_wait;

/// The surface does not allow `TRANSFER_SRC`, so the check does not test that the device keeps its
/// images.
pub(in crate::vulkan) const WARN_IDENTITY_ROTATION: &str = "IdentityRotation";

/// One for each swapchain image. More of them than this end the check.
pub(super) const MAX_ROTATION_IMAGES: usize = MAX_DAMAGE_FRAMES;

/// The lab's pass leaves the image in the first layout, and the copy reads it in the second.
const BEFORE_FRAME_COPY: (ImageUse, ImageUse) = (ImageUse::ColourWrite, ImageUse::TransferRead);

/// Back to the layout in which the image is presented.
const AFTER_FRAME_COPY: (ImageUse, ImageUse) = (ImageUse::TransferRead, ImageUse::Presentable);

/// For a frame whose copy was not recorded.
const AFTER_PASS_UNCOPIED: (ImageUse, ImageUse) = (ImageUse::ColourWrite, ImageUse::Presentable);

/// A rotation image goes back to the layout in which a pass that loads begins.
const AFTER_ROTATION_COPY: (ImageUse, ImageUse) =
    (ImageUse::TransferRead, ImageUse::ColourReadWrite);

/// Whether a check copies the swapchain's images.
pub(in crate::vulkan) fn wants_transfer_src(
    retention_bytes: bool,
    identity: Option<IdentityCheck>,
) -> bool {
    retention_bytes || identity == Some(IdentityCheck::Partial)
}

/// Where the check reads what was drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CheckSource {
    /// The swapchain image.
    Swapchain,
    /// An offscreen image for each swapchain image.
    Rotation,
}

pub(super) fn check_source(transfer_src: bool) -> CheckSource {
    if transfer_src {
        CheckSource::Swapchain
    } else {
        CheckSource::Rotation
    }
}

/// Whether the lab's pass left the swapchain image in its layout and no copy moved it on.
fn leaves_pass_layout(source: CheckSource, recorded: bool) -> bool {
    source == CheckSource::Swapchain && !recorded
}

/// Whether the frame is drawn in the lab's pass, which leaves the image ready for the copy.
fn swaps_frame_pass(armed: bool, source: CheckSource) -> bool {
    armed && source == CheckSource::Swapchain
}

/// How a frame is drawn into a rotation image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RotationDraw {
    /// With depth.
    DepthPass(LabPass),
    /// With the frame's own plan.
    Plan,
}

/// `None` when a depth frame has no depth image to be drawn with.
fn rotation_draw_of(layout: FrameLayout, depth: Option<LabPass>) -> Option<RotationDraw> {
    match layout {
        FrameLayout::Depth => depth.map(RotationDraw::DepthPass),
        FrameLayout::Plain | FrameLayout::Runs => Some(RotationDraw::Plan),
    }
}

/// The stages that some checks need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct IdentityNeeds {
    /// Partial redraw is on.
    pub(super) partial_redraw: bool,
    /// The opaque path is on (`draw_plan::opaque_path_ready`).
    pub(super) opaque_path: bool,
}

/// Whether the check has what it needs. Without the stage it tests, a result would mean nothing.
pub(super) fn identity_available(check: IdentityCheck, started: IdentityNeeds) -> bool {
    match check {
        IdentityCheck::Partial => started.partial_redraw,
        IdentityCheck::Opaque => started.opaque_path,
        IdentityCheck::Coordinates | IdentityCheck::SelfCheck | IdentityCheck::Clamp => true,
    }
}

pub(super) fn rotation_fits(images: usize) -> bool {
    (1..=MAX_ROTATION_IMAGES).contains(&images)
}

/// The commands that draw the frame into a rotation image. They need no barrier, since the last
/// copy left the image in the layout a loading pass begins in.
fn rotation_commands(
    plan: PassPlan,
    surface: (u32, u32),
    handles: PassHandles,
) -> (vk::RenderPass, PassCommands) {
    let (pass, mut commands) = choose_pass(plan, surface, handles);
    commands.barrier = None;
    (pass, commands)
}

/// The rotation images that missed a frame of their swapchain image, by index. Loading one would
/// compare the wrong content.
#[derive(Clone, Copy, Debug, Default)]
struct StaleImages([bool; MAX_ROTATION_IMAGES]);

impl StaleImages {
    /// An index out of range is ignored.
    fn mark(&mut self, image: u32) {
        if let Some(flag) = self.0.get_mut(image as usize) {
            *flag = true;
        }
    }

    fn is_stale(&self, image: u32) -> bool {
        self.0.get(image as usize).copied().unwrap_or(false)
    }

    /// The rotation image was drawn in full.
    fn clear(&mut self, image: u32) {
        if let Some(flag) = self.0.get_mut(image as usize) {
            *flag = false;
        }
    }
}

/// What a frame does with its rotation image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RotationRole {
    /// Draws it with the frame's plan and compares it.
    Check,
    /// Draws it in full, since it is stale, and compares nothing.
    Refresh,
}

impl RotationRole {
    fn of(stale: bool) -> Self {
        if stale { Self::Refresh } else { Self::Check }
    }

    /// The plan for the rotation image. `frame` is the frame's own.
    fn plan(self, frame: PassPlan) -> PassPlan {
        match self {
            Self::Check => frame,
            Self::Refresh => PassPlan::Clear,
        }
    }

    fn compares(self) -> bool {
        self == Self::Check
    }
}

/// Whether the rotation image missed this frame. A frame that is not the app's makes the next one
/// draw in full anyway.
fn misses_rotation(app_frame: bool, recorded: bool) -> bool {
    app_frame && !recorded
}

/// Compares what was drawn with the full redraw. Each image has 4 bytes per pixel and rows of
/// `width` pixels.
pub(super) fn partial_verdict(
    images: (&[u8], &[u8]),
    width: u32,
    pixels: u64,
) -> Result<Verdict, SizesDiffer> {
    let (presented, full) = images;
    check_verdict(IdentityCheck::Partial, presented, full, width, pixels)
}

/// The objects of a check frame, which live until its fence.
pub(super) struct PendingFrame {
    target: Target,
    buffers: ReadbackBuffers,
    /// The slot of the frame that records the check.
    frame: usize,
    /// Whether the check's commands were recorded.
    recorded: bool,
    /// Whether the frame was submitted, so its fence can be waited for.
    submitted: bool,
    /// The swapchain image.
    image: u32,
    role: RotationRole,
}

/// A rotation image, and whether there is a frame in it to clear.
struct RotationImage {
    target: Target,
    holds_pixels: bool,
}

/// The state of the partial check.
pub(super) struct PartialCheck {
    source: CheckSource,
    /// Whether the current swapchain was made for the check.
    current: bool,
    /// Loads the image and leaves it in `COLOR_ATTACHMENT_OPTIMAL`.
    load_pass: vk::RenderPass,
    rotation: Vec<RotationImage>,
    stale: StaleImages,
    pending: Option<PendingFrame>,
}

impl PartialCheck {
    pub(super) fn new() -> Self {
        Self {
            source: CheckSource::Swapchain,
            current: false,
            load_pass: vk::RenderPass::null(),
            rotation: Vec::with_capacity(MAX_ROTATION_IMAGES),
            stale: StaleImages::default(),
            pending: None,
        }
    }

    /// No image of a new swapchain is stale, since each starts with a full redraw.
    fn set_rotation(&mut self, images: Vec<RotationImage>) {
        self.rotation = images;
        self.stale = StaleImages::default();
    }

    /// What the frame on `image` does with its rotation image.
    fn role_for(&self, image: u32) -> RotationRole {
        match self.source {
            CheckSource::Rotation => RotationRole::of(self.stale.is_stale(image)),
            CheckSource::Swapchain => RotationRole::Check,
        }
    }

    /// Marks the rotation image stale when it missed an app frame. `recorded` is whether the check
    /// drew the frame into it.
    fn note_rotation_frame(&mut self, app_frame: bool, recorded: bool, image: u32) {
        if self.source == CheckSource::Rotation && misses_rotation(app_frame, recorded) {
            self.stale.mark(image);
        }
    }

    /// The frame that drew the rotation image in full has finished.
    fn note_refreshed(&mut self, image: u32) {
        self.stale.clear(image);
    }

    /// Another swapchain would change nothing. This is the case when the retention check has
    /// replaced it already.
    fn swapchain_is_current(&self) -> bool {
        self.current
    }

    /// # Safety
    /// `d` is valid, and `format` is the swapchain's.
    pub(super) unsafe fn make_pass(
        &mut self,
        d: &ash::Device,
        format: vk::Format,
    ) -> Result<(), RenderError> {
        let plan = AttachmentPlan {
            final_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            ..AttachmentPlan::colour_loaded(format)
        };
        // SAFETY: valid device (caller).
        self.load_pass = unsafe { create_pass(d, plan) }?;
        Ok(())
    }

    /// Whether slot `fi` has a check that is not submitted yet.
    fn is_armed_for(&self, fi: usize) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.frame == fi && !p.submitted)
    }

    /// Frees what a frame left that was never submitted.
    ///
    /// # Safety
    /// `d` is the device of the objects.
    unsafe fn discard_unsubmitted(&mut self, d: &ash::Device) {
        let Some(mut pending) = self.pending.take_if(|p| !p.submitted) else {
            return;
        };
        // SAFETY: nothing was submitted with these objects.
        unsafe { pending.destroy(d) };
    }

    /// The rotation images that need a clear.
    fn images_holding_pixels(&self) -> impl Iterator<Item = vk::Image> + '_ {
        self.rotation
            .iter()
            .filter(|r| r.holds_pixels)
            .map(|r| r.target.image)
    }

    /// # Safety
    /// `d` is the device of the images, no submission that uses them is pending, and those that
    /// held a frame were cleared or the device is lost.
    unsafe fn destroy_rotation(&mut self, d: &ash::Device) {
        for mut image in self.rotation.drain(..) {
            // SAFETY: this function's contract.
            unsafe { image.target.destroy(d) };
        }
    }

    /// # Safety
    /// `d` is the device of the objects, no submission that uses them is pending, and the rotation
    /// images were cleared.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. Null handles are ignored.
        unsafe {
            if let Some(mut pending) = self.pending.take() {
                pending.destroy(d);
            }
            self.destroy_rotation(d);
            d.destroy_render_pass(self.load_pass, None);
        }
        self.load_pass = vk::RenderPass::null();
    }
}

impl PendingFrame {
    /// Wipes the buffers and frees everything.
    ///
    /// # Safety
    /// No submission that uses the objects is pending.
    unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. The frame's own commands cleared the image.
        unsafe {
            self.buffers.destroy(d);
            self.target.destroy(d);
        }
    }
}

/// The frame to check, as it was drawn.
pub(in crate::vulkan) struct CheckFrame<'a> {
    pub scene: &'a Scene,
    pub clear: Rgba,
    pub offsets: [(u64, u32); ARRAYS],
    pub image: u32,
    pub frame: usize,
    pub plan: PassPlan,
}

/// The image with what was drawn.
#[derive(Clone, Copy)]
enum Shown {
    Swapchain(vk::Image),
    /// The rotation image for the swapchain image.
    Rotation {
        image: vk::Image,
        framebuffer: vk::Framebuffer,
        /// The depth pass with this image's framebuffer.
        depth: Option<LabPass>,
    },
}

impl Shown {
    fn image(self) -> vk::Image {
        match self {
            Shown::Swapchain(image) | Shown::Rotation { image, .. } => image,
        }
    }

    /// A depth frame needs a depth image to be drawn into a rotation image.
    fn can_draw(self, layout: FrameLayout) -> bool {
        match self {
            Shown::Swapchain(_) => true,
            Shown::Rotation { depth, .. } => rotation_draw_of(layout, depth).is_some(),
        }
    }
}

/// Each image with the index of its buffer: what was drawn first, then the full redraw.
fn copy_plan(shown: vk::Image, offscreen: vk::Image) -> [(vk::Image, usize); 2] {
    [(shown, 0), (offscreen, 1)]
}

impl VulkanBackend {
    pub(in crate::vulkan) fn swapchain_wants_transfer_src(&self) -> bool {
        let identity = self
            .lab
            .as_ref()
            .is_some_and(|lab| lab.partial.is_some())
            .then_some(IdentityCheck::Partial);
        wants_transfer_src(self.retention_wants_transfer_src(), identity)
    }

    /// Replaces the swapchain with one the check can read. An error ends the check.
    ///
    /// # Safety
    /// `init` has run, the lab was made, and no command buffer is recording.
    pub(in crate::vulkan) unsafe fn start_partial_check(&mut self) {
        let current = self
            .lab
            .as_ref()
            .and_then(|lab| lab.partial.as_ref())
            .map(PartialCheck::swapchain_is_current);
        // There is no check, or the swapchain was already replaced for it. A second time would
        // count `IdentityRotation` again.
        if current != Some(false) {
            return;
        }
        if self.recreate_swapchain().is_err()
            && let Some(lab) = self.lab.take()
        {
            self.stop_lab(lab, &LabFailure::Clean, WARN_IDENTITY_UNAVAILABLE);
        }
    }

    /// Makes the rotation images for a new swapchain, if the check needs them. An error ends the
    /// check.
    ///
    /// # Safety
    /// The device is idle, and the frames have their command buffers.
    pub(in crate::vulkan) unsafe fn remake_check_images(&mut self) {
        let Some(mut lab) = self.lab.take() else {
            return;
        };
        if lab.partial.is_none() {
            self.lab = Some(lab);
            return;
        }
        // SAFETY: this function's contract.
        match unsafe { self.remake_rotation(&mut lab) } {
            Ok(rotated) => {
                self.lab = Some(lab);
                if rotated {
                    self.warn(WARN_IDENTITY_ROTATION);
                }
            }
            Err(_) => self.stop_lab(lab, &LabFailure::Clean, WARN_IDENTITY_UNAVAILABLE),
        }
    }

    /// Returns whether there are rotation images now.
    ///
    /// # Safety
    /// As [`VulkanBackend::remake_check_images`], with `lab` made on this device.
    unsafe fn remake_rotation(&mut self, lab: &mut Lab) -> Result<bool, RenderError> {
        // SAFETY: the device is idle (caller).
        unsafe { self.clear_rotation_of(lab) }.map_err(|_| RenderError::Unsupported("clear"))?;
        let Some(check) = lab.partial.as_mut() else {
            return Ok(false);
        };
        // SAFETY: the images were just cleared, and nothing uses them.
        unsafe { check.destroy_rotation(&self.gpu.device) };
        let Some(sc) = self.swapchain.as_ref() else {
            check.source = CheckSource::Swapchain;
            return Ok(false);
        };
        check.current = true;
        check.source = check_source(sc.transfer_src);
        if check.source == CheckSource::Swapchain {
            return Ok(false);
        }
        let images = sc.image_count() as usize;
        if !rotation_fits(images) {
            return Err(RenderError::Unsupported("rotation images"));
        }
        let extent = sc.extent;
        // SAFETY: this function's contract.
        unsafe { self.make_rotation(lab, images, extent) }.map(|()| true)
    }

    /// Makes `images` rotation images, with depth images in depth mode.
    ///
    /// # Safety
    /// `lab` was made on this device.
    unsafe fn make_rotation(
        &self,
        lab: &mut Lab,
        images: usize,
        extent: vk::Extent2D,
    ) -> Result<(), RenderError> {
        let mut made: Vec<RotationImage> = Vec::with_capacity(images);
        let with_depth = rotation_wants_depth(self.depth_mode, lab.depth.is_some());
        for _ in 0..images {
            // SAFETY: this function's contract. `format` is the swapchain's.
            let target =
                unsafe { lab.new_target(&self.gpu, self.format.format, extent, with_depth) };
            match target {
                Ok(target) => made.push(RotationImage {
                    target,
                    holds_pixels: false,
                }),
                Err(e) => {
                    for mut image in made {
                        // SAFETY: the GPU never used these images.
                        unsafe { image.target.destroy(&self.gpu.device) };
                    }
                    return Err(e);
                }
            }
        }
        if let Some(check) = lab.partial.as_mut() {
            check.set_rotation(made);
        }
        Ok(())
    }

    /// Clears every rotation image that holds a frame. After an error nothing more is submitted,
    /// since the device may still use the command buffer.
    ///
    /// # Safety
    /// The device is idle.
    pub(in crate::vulkan) unsafe fn clear_check_images_now(&mut self) -> Result<(), vk::Result> {
        let mut result = Ok(());
        if let Some(mut lab) = self.lab.take() {
            // SAFETY: this function's contract.
            result = unsafe { self.clear_rotation_of(&mut lab) };
            self.lab = Some(lab);
        }
        // A stranded lab can have rotation images too.
        if result.is_ok()
            && let Some(mut lab) = self.stranded_lab.take()
        {
            // SAFETY: this function's contract. The clear above left the device idle.
            result = unsafe { self.clear_rotation_of(&mut lab) };
            self.stranded_lab = Some(lab);
        }
        result
    }

    /// A purge could not clear the rotation images. Ends the lab, which tries once more or leaves
    /// them to the backend's drop.
    pub(in crate::vulkan) fn end_check_after_failed_clear(&mut self) {
        if let Some(lab) = self.lab.take() {
            self.stop_lab(lab, &LabFailure::Clean, WARN_IDENTITY_FAILED);
        }
    }

    /// # Safety
    /// The device is idle.
    pub(in crate::vulkan) unsafe fn clear_rotation_of(
        &self,
        lab: &mut Lab,
    ) -> Result<(), vk::Result> {
        let (Some(check), Some(cmd)) = (lab.partial.as_mut(), self.frames.first().map(|f| f.cmd))
        else {
            return Ok(());
        };
        let images: Vec<vk::Image> = check.images_holding_pixels().collect();
        if images.is_empty() {
            return Ok(());
        }
        // SAFETY: the device is idle (caller), so `cmd` is not pending, and its pool has
        // `RESET_COMMAND_BUFFER`.
        unsafe { clear_images_now(&self.gpu, cmd, &images) }?;
        for image in &mut check.rotation {
            image.holds_pixels = false;
        }
        Ok(())
    }

    /// Prepares the check of the frame in slot `fi`, if it is one the check can draw. A failure
    /// ends the lab, and the frame is drawn without a check.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, `image` was acquired, and no command buffer is recording.
    pub(in crate::vulkan) unsafe fn begin_check_frame(&mut self, fi: usize, image: u32) {
        let checked = lab_users_run(
            self.retention_frame_kind().runs_lab_passes(),
            self.frame_layout,
            self.lab_features().depth,
        )
        .partial;
        let Some(mut lab) = self.lab.take() else {
            return;
        };
        if let Some(check) = lab.partial.as_mut() {
            // SAFETY: valid device, and the objects were never submitted.
            unsafe { check.discard_unsubmitted(&self.gpu.device) };
        }
        if !checked || lab.partial.is_none() {
            self.lab = Some(lab);
            return;
        }
        // SAFETY: this function's contract. The lab was made on this device.
        match unsafe { self.make_pending(&mut lab, fi, image, self.frame_layout) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// # Safety
    /// As [`VulkanBackend::begin_check_frame`], with `lab` made on this device.
    unsafe fn make_pending(
        &mut self,
        lab: &mut Lab,
        fi: usize,
        image: u32,
        layout: FrameLayout,
    ) -> Result<(), LabFailure> {
        let Some(extent) = self.swapchain.as_ref().map(|sc| sc.extent) else {
            return Ok(());
        };
        let Some(check) = lab.partial.as_ref() else {
            return Ok(());
        };
        if self.shown_image(check, image).is_none() {
            // The frame goes unchecked, which is no error.
            return Ok(());
        }
        let role = check.role_for(image);
        let with_depth = target_wants_depth(layout, lab.depth.is_some());
        // SAFETY: this function's contract.
        let (target, buffers) = unsafe { self.make_pair(lab, extent, with_depth) }?;
        if let Some(check) = lab.partial.as_mut() {
            check.pending = Some(PendingFrame {
                target,
                buffers,
                frame: fi,
                recorded: false,
                submitted: false,
                image,
                role,
            });
        }
        Ok(())
    }

    /// `None` when the check cannot read the frame in `image`.
    fn shown_image(&self, check: &PartialCheck, image: u32) -> Option<Shown> {
        match check.source {
            CheckSource::Swapchain => {
                let sc = self.swapchain.as_ref().filter(|sc| sc.transfer_src)?;
                sc.image_handle(image).map(Shown::Swapchain)
            }
            CheckSource::Rotation => {
                let shown = check.rotation.get(image as usize)?;
                Some(Shown::Rotation {
                    image: shown.target.image,
                    framebuffer: shown.target.framebuffer,
                    depth: shown.target.depth.as_ref().map(TargetDepth::lab_pass),
                })
            }
        }
    }

    /// The lab and its check, when the frame in slot `fi` is drawn in the lab's pass.
    fn swapped_check(&self, fi: usize) -> Option<(&Lab, &PartialCheck)> {
        let lab = self.lab.as_ref()?;
        let check = lab.partial.as_ref()?;
        swaps_frame_pass(check.is_armed_for(fi), check.source).then_some((lab, check))
    }

    /// The render passes for the frame in slot `fi`: the lab's when the check copies the swapchain
    /// image, else `handles`.
    pub(in crate::vulkan) fn check_pass_handles(
        &self,
        fi: usize,
        handles: PassHandles,
    ) -> PassHandles {
        let Some((lab, check)) = self.swapped_check(fi) else {
            return handles;
        };
        PassHandles {
            production: lab.render_pass,
            load: handles.load.map(|_| check.load_pass),
            ..handles
        }
    }

    /// The depth pass for the frame in slot `fi`: the lab's when the check copies the swapchain
    /// image, else `production`.
    pub(in crate::vulkan) fn check_depth_pass(
        &self,
        fi: usize,
        production: vk::RenderPass,
    ) -> vk::RenderPass {
        self.swapped_check(fi)
            .and_then(|(lab, _)| lab.depth.as_ref())
            .map_or(production, |depth| depth.pass)
    }

    /// Records the check after the frame's pass. Does nothing for a frame without a check.
    ///
    /// # Safety
    /// `cmd` is the command buffer of the frame and is recording outside a render pass, after the
    /// frame's uploads and its pass. That pass came from [`Self::check_pass_handles`] or
    /// [`Self::check_depth_pass`]. `frame.offsets` are in the ring slice, and the frame's fence was
    /// waited on.
    pub(in crate::vulkan) unsafe fn record_check_commands(
        &mut self,
        cmd: vk::CommandBuffer,
        frame: &CheckFrame<'_>,
    ) {
        let Some(mut lab) = self.lab.take() else {
            return;
        };
        let app_frame = self.retention_frame_kind().runs_lab_passes();
        let armed = lab
            .partial
            .as_ref()
            .is_some_and(|check| check.is_armed_for(frame.frame));
        let mut recorded = false;
        if armed {
            // SAFETY: this function's contract.
            recorded = unsafe { self.record_check_in(&lab, cmd, frame) };
            let mut source = None;
            if let Some(check) = lab.partial.as_mut() {
                check.note_recorded(recorded, frame.image);
                source = Some(check.source);
            }
            if source.is_some_and(|source| leaves_pass_layout(source, recorded)) {
                // SAFETY: this function's contract. The frame's pass was the lab's.
                unsafe { self.leave_image_presentable(cmd, frame.image) };
            }
        }
        if let Some(check) = lab.partial.as_mut() {
            check.note_rotation_frame(app_frame, recorded, frame.image);
        }
        self.lab = Some(lab);
    }

    /// Moves the swapchain image to the layout for its present, when no copy did. The next frame is
    /// then drawn in full.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, after the frame's pass, which was the lab's and
    /// left the image in `COLOR_ATTACHMENT_OPTIMAL`.
    unsafe fn leave_image_presentable(&mut self, cmd: vk::CommandBuffer, image: u32) {
        if let Some(partial) = self.partial.as_mut() {
            partial.fail();
        }
        let Some(handle) = self
            .swapchain
            .as_ref()
            .and_then(|sc| sc.image_handle(image))
        else {
            return;
        };
        // SAFETY: this function's contract.
        unsafe {
            record_image_barrier(
                &self.gpu.device,
                cmd,
                handle,
                AFTER_PASS_UNCOPIED.0,
                AFTER_PASS_UNCOPIED.1,
            );
        }
    }

    /// Returns whether the check was recorded.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_check_commands`], with `lab` made on this device.
    unsafe fn record_check_in(
        &mut self,
        lab: &Lab,
        cmd: vk::CommandBuffer,
        frame: &CheckFrame<'_>,
    ) -> bool {
        let Some(check) = lab.partial.as_ref() else {
            return false;
        };
        let (Some(pending), Some(shown), Some(extent)) = (
            check.pending.as_ref(),
            self.shown_image(check, frame.image),
            self.swapchain.as_ref().map(|sc| sc.extent),
        ) else {
            return false;
        };
        // Every rotation image has a depth image in depth mode, so this is only a safeguard.
        if !shown.can_draw(self.frame_layout) {
            return false;
        }
        let buffers = [pending.buffers.first.buffer, pending.buffers.second.buffer];
        let offscreen = (
            pending.target.image,
            pending.target.lab_pass(lab.render_pass),
        );
        let [(shown_image, shown_slot), (full_image, full_slot)] =
            copy_plan(shown.image(), offscreen.0);
        // SAFETY: this function's contract.
        unsafe {
            self.record_shown_copy(
                lab,
                cmd,
                (shown, frame),
                extent,
                (shown_image, buffers[shown_slot]),
            );
            self.record_full_copy(
                cmd,
                (offscreen.1, frame),
                extent,
                (full_image, buffers[full_slot]),
            );
            record_buffers_to_host(&self.gpu.device, cmd, buffers);
            // SAFETY: the image was last read by its copy.
            record_clear(&self.gpu.device, cmd, offscreen.0, ImageUse::TransferRead);
        }
        true
    }

    /// Copies what was drawn into a buffer. A rotation image is drawn first.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_check_commands`]. The image is that of `shown`, and the buffer
    /// has `TRANSFER_DST` usage and holds the image.
    unsafe fn record_shown_copy(
        &mut self,
        lab: &Lab,
        cmd: vk::CommandBuffer,
        (shown, frame): (Shown, &CheckFrame<'_>),
        extent: vk::Extent2D,
        (image, buffer): (vk::Image, vk::Buffer),
    ) {
        let d = &self.gpu.device;
        match shown {
            Shown::Swapchain(_) => {
                // SAFETY: the lab's pass left the image in `COLOR_ATTACHMENT_OPTIMAL` (caller), and
                // it has `TRANSFER_SRC` usage (`shown_image`). The second barrier moves it to
                // `PRESENT_SRC_KHR` for the present.
                unsafe {
                    record_image_barrier(d, cmd, image, BEFORE_FRAME_COPY.0, BEFORE_FRAME_COPY.1);
                    record_copy_to_buffer(d, cmd, image, buffer, extent);
                    record_image_barrier(d, cmd, image, AFTER_FRAME_COPY.0, AFTER_FRAME_COPY.1);
                }
            }
            Shown::Rotation {
                framebuffer, depth, ..
            } => {
                // `Some` for every frame that `Shown::can_draw` lets through.
                if let Some(draw) = rotation_draw_of(self.frame_layout, depth) {
                    // SAFETY: this function's contract.
                    unsafe {
                        self.record_rotation_pass(
                            lab,
                            cmd,
                            (image, framebuffer),
                            draw,
                            (frame, extent),
                        )
                    };
                }
                let d = &self.gpu.device;
                // SAFETY: the pass left the image in `COLOR_ATTACHMENT_OPTIMAL`. The last barrier
                // leaves it where a pass that loads begins.
                unsafe {
                    record_image_barrier(d, cmd, image, BEFORE_FRAME_COPY.0, BEFORE_FRAME_COPY.1);
                    record_copy_to_buffer(d, cmd, image, buffer, extent);
                    record_image_barrier(
                        d,
                        cmd,
                        image,
                        AFTER_ROTATION_COPY.0,
                        AFTER_ROTATION_COPY.1,
                    );
                }
            }
        }
    }

    /// Draws the frame into a rotation image, with its own plan or in full.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_shown_copy`]. `rotation` is the image and its framebuffer, and
    /// `draw` comes from [`rotation_draw_of`]. The image is in `COLOR_ATTACHMENT_OPTIMAL` when its
    /// plan loads.
    unsafe fn record_rotation_pass(
        &mut self,
        lab: &Lab,
        cmd: vk::CommandBuffer,
        rotation: (vk::Image, vk::Framebuffer),
        draw: RotationDraw,
        (frame, extent): (&CheckFrame<'_>, vk::Extent2D),
    ) {
        let (image, framebuffer) = rotation;
        if let RotationDraw::DepthPass(pass) = draw {
            // SAFETY: this function's contract. The frame is a depth frame, and the pass is the
            // lab's depth pass.
            unsafe { self.record_check_scene(cmd, pass, (frame, extent)) };
            return;
        }
        let Some(check) = lab.partial.as_ref() else {
            return;
        };
        let handles = PassHandles {
            hold: None,
            production: lab.render_pass,
            load: Some(check.load_pass),
        };
        let role = check
            .pending
            .as_ref()
            .map_or(RotationRole::Check, |pending| pending.role);
        let (render_pass, commands) = rotation_commands(
            role.plan(frame.plan),
            (extent.width, extent.height),
            handles,
        );
        let target = PassTarget {
            render_pass,
            framebuffer,
            image,
        };
        let atlases = AtlasUse::existing(self);
        let set = self.pipeline_set;
        // SAFETY: this function's contract. The pass loads exactly when `commands.load` is set.
        // `commands` has no barrier, since the image is in the pass's initial layout already.
        unsafe {
            let viewport = begin_pass_with_state(
                &self.gpu.device,
                cmd,
                &target,
                &commands,
                (frame.clear, extent),
            );
            if commands.draws {
                // SAFETY: `cmd` is recording inside a colour-only pass, and the frame drew with the
                // same pipelines and instances.
                self.draw_own_batches(cmd, frame.scene, frame.offsets, viewport, atlases, set);
            }
            self.gpu.device.cmd_end_render_pass(cmd);
        }
    }

    /// Draws the frame in full into the offscreen image and copies it.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_shown_copy`]. `pass` was made for this frame's layout and the
    /// image.
    unsafe fn record_full_copy(
        &mut self,
        cmd: vk::CommandBuffer,
        (pass, frame): (LabPass, &CheckFrame<'_>),
        extent: vk::Extent2D,
        (image, buffer): (vk::Image, vk::Buffer),
    ) {
        // SAFETY: this function's contract.
        unsafe { self.record_check_scene(cmd, pass, (frame, extent)) };
        let d = &self.gpu.device;
        // SAFETY: the lab's pass left the image in `COLOR_ATTACHMENT_OPTIMAL`, and the buffer holds
        // it (caller).
        unsafe {
            record_image_barrier(d, cmd, image, BEFORE_FRAME_COPY.0, BEFORE_FRAME_COPY.1);
            record_copy_to_buffer(d, cmd, image, buffer, extent);
        }
    }

    /// Draws the frame into `pass` with the pipelines the frame was drawn with.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, after the frame's uploads. `pass` has a
    /// framebuffer of `extent` and is the depth pass exactly when the frame is a depth frame. The
    /// ring slice holds `frame.offsets`.
    unsafe fn record_check_scene(
        &mut self,
        cmd: vk::CommandBuffer,
        pass: LabPass,
        (frame, extent): (&CheckFrame<'_>, vk::Extent2D),
    ) {
        let replay = ReplayFrame {
            scene: frame.scene,
            clear: frame.clear,
            offsets: frame.offsets,
            extent,
        };
        let atlases = AtlasUse::existing(self);
        let set = self.pipeline_set;
        // SAFETY: this function's contract. The frame drew with the same pipelines.
        unsafe { self.record_scene_into(cmd, pass, &replay, set, atlases) };
    }

    /// Finishes the check of slot `fi`: waits for the fence, compares and frees the objects. A
    /// failure ends the lab. The frame was drawn in any case.
    ///
    /// # Safety
    /// Frame `fi` was just submitted with its `in_flight` fence.
    pub(in crate::vulkan) unsafe fn finish_check_frame(&mut self, fi: usize) {
        let Some(mut lab) = self.lab.take() else {
            return;
        };
        let armed = lab.partial.as_ref().is_some_and(|c| c.is_armed_for(fi));
        if !armed {
            self.lab = Some(lab);
            return;
        }
        // SAFETY: this function's contract.
        match unsafe { self.read_and_wipe(&mut lab, fi) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// # Safety
    /// As [`VulkanBackend::finish_check_frame`], with `lab` made on this device.
    unsafe fn read_and_wipe(&mut self, lab: &mut Lab, fi: usize) -> Result<(), LabFailure> {
        let Some(mut pending) = lab.partial.as_mut().and_then(|c| c.pending.take()) else {
            return Ok(());
        };
        pending.submitted = true;
        let d = &self.gpu.device;
        // SAFETY: the fence belongs to this device and outlives the wait. Only this thread uses the
        // queue.
        let failure = unsafe { wait_for_copy(d, self.frames[fi].in_flight) };
        if let Some(failure) = failure {
            if failure.must_strand() {
                lab.strand(pending.target);
                lab.strand_buffers(pending.buffers);
            } else {
                // SAFETY: the device is idle or lost.
                unsafe { pending.destroy(d) };
            }
            return Err(failure);
        }
        if !pending.role.compares() && pending.recorded {
            // There is nothing to compare. A refresh that was not recorded fails below, like any
            // other frame.
            let image = pending.image;
            // SAFETY: the submission has finished.
            unsafe { pending.destroy(d) };
            if let Some(check) = lab.partial.as_mut() {
                check.note_refreshed(image);
            }
            return Ok(());
        }
        let extent = self.swapchain.as_ref().map(|sc| sc.extent);
        // SAFETY: the submission has finished, and it ended with a barrier to the host on each
        // buffer.
        let verdict = unsafe { pending.compare(d, extent) };
        // SAFETY: the submission has finished.
        unsafe { pending.destroy(d) };
        let verdict = verdict.ok_or(LabFailure::Clean)?;
        if let Some(state) = lab.identity.as_mut() {
            state.note(verdict);
        }
        Ok(())
    }
}

impl Lab {
    /// Whether a rotation image has to be cleared before the lab is destroyed.
    pub(super) fn holds_rotation_pixels(&self) -> bool {
        self.partial
            .as_ref()
            .is_some_and(|check| check.images_holding_pixels().next().is_some())
    }
}

impl PartialCheck {
    /// When the check was recorded, the rotation image of `image` holds the frame.
    fn note_recorded(&mut self, recorded: bool, image: u32) {
        if let Some(pending) = self.pending.as_mut() {
            pending.recorded = recorded;
        }
        if let Some(shown) = self.rotation.get_mut(image as usize).filter(|_| recorded) {
            shown.holds_pixels = true;
        }
    }
}

impl PendingFrame {
    /// `None` when nothing was recorded or the buffers cannot be read.
    ///
    /// # Safety
    /// The submission that wrote the buffers has finished, and it ended with a barrier to the host
    /// on each. `d` is their device.
    unsafe fn compare(&self, d: &ash::Device, extent: Option<vk::Extent2D>) -> Option<Verdict> {
        let extent = extent.filter(|_| self.recorded)?;
        // SAFETY: this function's contract.
        let images = unsafe { self.buffers.read(d) }.ok()?;
        let pixels = u64::from(extent.width) * u64::from(extent.height);
        partial_verdict(images, extent.width, pixels).ok()
    }
}

/// Clears `images` to zero and waits until the device is idle.
///
/// # Safety
/// The device is idle, the pool of `cmd` has `RESET_COMMAND_BUFFER`, and each image has
/// `TRANSFER_DST` usage.
unsafe fn clear_images_now(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    images: &[vk::Image],
) -> Result<(), vk::Result> {
    let d = &gpu.device;
    // SAFETY: this function's contract.
    unsafe {
        submit_and_wait(gpu, cmd, |cmd| {
            for &image in images {
                record_clear(d, cmd, image, ImageUse::Discarded);
            }
        })
    }
}

#[cfg(test)]
mod tests;
