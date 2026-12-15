//! The lab's partial redraw check (`identity=partial`): it compares each frame drawn by
//! `RendererStage::PartialRedraw` with the same frame drawn in full. It is for the lab only: the app allowed the lab override
//! and the lab property set `identity=partial` with `partial=1` (`BackendChoices`; without the
//! stage the backend counts one `IdentityUnavailable` warning, so that a passing line always means
//! partial redraw drew the frame). With the check off nothing here exists and a frame records the
//! commands it did before.
//!
//! For each frame the app draws, the frame's own command buffer also records, after the frame's
//! pass: the copy of what the backend drew to a host buffer, the same scene drawn in full into
//! stage 0's offscreen image ([`Target`]) with the pipeline set the frame used, the copy of that
//! image to a second host buffer, and the clear of the offscreen image to zero. A depth frame
//! (every app frame in depth mode with the opaque path on) is not checked: it takes the whole
//! surface, so the frame the backend drew is already a full redraw and the comparison would be
//! two full redraws that always pass. `draw_plan::lab_users_run` leaves the check unarmed for
//! it and `IdentityUnavailable` is counted once; the check needs the opaque path opted out
//! (`opaque=0`) or in runs (`depth=0`) on a device with depth. The code that draws a depth frame
//! here (the lab's depth pass swap, [`VulkanBackend::check_depth_pass`], the rotation image's
//! depth half) stays for a frame the gate would arm, and nothing arms one. The frame's fence
//! is waited for right after the submit ([`VulkanBackend::finish_check_frame`]), the two buffers
//! are compared on the render thread (`partial_verdict`), and the verdict is logged as
//! `identity stage=partial differing=<n> pixels=<n> pass=<0|1>`: counts only, never a pixel, a
//! hash or a position. Both buffers are wiped and freed in the same call, and the offscreen image
//! was cleared by its own commands. Doing the full redraw after the frame's uploads (in the same
//! command buffer) means the full redraw samples the atlas the frame sampled.
//!
//! Where the backend drew, by [`CheckSource`]:
//!
//! - [`CheckSource::Swapchain`]: the presented image. The swapchain is made with `TRANSFER_SRC`
//!   usage (lab only, [`wants_transfer_src`]). The frame's pass is the lab's, which ends in
//!   `COLOR_ATTACHMENT_OPTIMAL` instead of `PRESENT_SRC_KHR`, so no final-layout change leaves the
//!   copy unordered after the pass: a barrier orders the colour writes before the transfer read,
//!   and a second moves the image to `PRESENT_SRC_KHR` for the present. This proves, together
//!   with LOAD, scissor and history, that the image a device hands back holds what the history
//!   says (retention) on a swapchain made with `TRANSFER_SRC`, which a driver may allocate
//!   differently from the production swapchain (compression, for example); it is not a proof
//!   for the production swapchain.
//! - [`CheckSource::Rotation`], where the surface does not allow `TRANSFER_SRC`: the backend keeps
//!   its own offscreen images, one for each swapchain image, at most [`MAX_ROTATION_IMAGES`], and
//!   draws each frame into the one of the acquired image's index with the frame's own pass plan
//!   (LOAD and scissor as on the swapchain, so each rotation image follows the history of its
//!   swapchain image). The copy is of that image. This proves LOAD plus scissor plus history, not
//!   retention: nothing takes these images away between frames. The backend counts one
//!   [`WARN_IDENTITY_ROTATION`] for each swapchain so a reading of this kind is known. While the
//!   depth mode is depth each rotation image has a depth half of its own (a lazily allocated
//!   image, a view and a framebuffer: one for each image rather than one shared, so every image
//!   is made by the one path of [`Lab::new_target`] and no frame depends on the depth image of
//!   another; [`rotation_wants_depth`]), and a depth frame is drawn into it with the lab's depth
//!   pass. A rotation image follows its swapchain image's history only through the frames the
//!   check draws into it, and any app frame the check did not record moves that history without
//!   it. The check keeps one stale flag for each rotation image, set by such a frame
//!   ([`PartialCheck::note_rotation_frame`]). The next armed frame on a stale image is a refresh
//!   ([`RotationRole::Refresh`]): its rotation pass clears, nothing is compared or noted for it,
//!   and the flag is cleared once the frame's fence was waited on. A new rotation has no stale
//!   image, because a new swapchain starts with full damage.
//!
//! What holds pixels, and who clears it: the two host buffers and the offscreen image of one check
//! frame ([`PendingFrame`]) live from the frame's record to its fence and are wiped and freed
//! there (a stranded pair waits in the lab, like the readback check's). The rotation images live
//! with the swapchain: they are cleared to zero on the GPU before they are freed, when the
//! swapchain is made again, when the lab ends, when the backend drops and after a purge
//! ([`VulkanBackend::clear_check_images_now`]). One frame at most holds a pending pair.
//!
//! Everything that touches Vulkan runs only on a device; the choices and the verdict are pure and
//! tested without one.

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

/// Reported once for each swapchain whose images cannot be copied (the surface does not allow
/// `TRANSFER_SRC`): the check reads the backend's own rotation of offscreen images, which proves
/// LOAD, scissor and history but not that the device keeps its images between frames.
pub(in crate::vulkan) const WARN_IDENTITY_ROTATION: &str = "IdentityRotation";

/// The most offscreen images the rotation fallback keeps: one for each swapchain image. A
/// swapchain with more images ends the check (`IdentityUnavailable`): past
/// `MAX_DAMAGE_FRAMES` (the same number) every frame is full damage anyway. Each image is the
/// surface's size (about 14 MB on the Poco), and they exist only in the lab.
pub(super) const MAX_ROTATION_IMAGES: usize = MAX_DAMAGE_FRAMES;

/// The swapchain image after the frame's pass (the lab pass ends in
/// `COLOR_ATTACHMENT_OPTIMAL`) to the layout the copy reads in.
const BEFORE_FRAME_COPY: (ImageUse, ImageUse) = (ImageUse::ColourWrite, ImageUse::TransferRead);

/// The swapchain image after the copy back to the layout it is presented in. The copy leaves it in
/// `PRESENT_SRC_KHR`: an image left in any other layout would be presented in the wrong one.
const AFTER_FRAME_COPY: (ImageUse, ImageUse) = (ImageUse::TransferRead, ImageUse::Presentable);

/// The swapchain image after the frame's pass when no copy was recorded for it: straight from the
/// lab pass's layout to `PRESENT_SRC_KHR`, so the frame is presented in the layout the present
/// needs.
const AFTER_PASS_UNCOPIED: (ImageUse, ImageUse) = (ImageUse::ColourWrite, ImageUse::Presentable);

/// A rotation image after its copy: back to the layout the pass that loads begins in, ordered
/// after the copy's read.
const AFTER_ROTATION_COPY: (ImageUse, ImageUse) =
    (ImageUse::TransferRead, ImageUse::ColourReadWrite);

/// Whether the swapchain is made with `TRANSFER_SRC` usage (lab only): the retention check's byte
/// mode asks for it, and so does the partial check, which copies the presented image.
pub(in crate::vulkan) fn wants_transfer_src(
    retention_bytes: bool,
    identity: Option<IdentityCheck>,
) -> bool {
    retention_bytes || identity == Some(IdentityCheck::Partial)
}

/// Where the check reads the frame the backend drew: the swapchain's image when the swapchain has
/// `TRANSFER_SRC` usage, the backend's own rotation otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CheckSource {
    /// The presented swapchain image.
    Swapchain,
    /// An offscreen image kept by the backend for each swapchain image.
    Rotation,
}

/// The source for a swapchain whose images do (`transfer_src`) or do not have `TRANSFER_SRC`.
pub(super) fn check_source(transfer_src: bool) -> CheckSource {
    if transfer_src {
        CheckSource::Swapchain
    } else {
        CheckSource::Rotation
    }
}

/// Whether a frame armed for the check leaves its image in the lab pass's layout with no copy to
/// move it on: the swapchain source swapped the frame's pass for the lab's, and the copy that
/// would return the image to `PRESENT_SRC_KHR` was not recorded. Such a frame is moved to
/// `PRESENT_SRC_KHR` by [`AFTER_PASS_UNCOPIED`] and joins no history. The rotation source leaves
/// the frame's own pass as it was.
fn leaves_pass_layout(source: CheckSource, recorded: bool) -> bool {
    source == CheckSource::Swapchain && !recorded
}

/// Whether the pass of an armed frame becomes the lab's: only with the swapchain source, which
/// draws the frame itself and needs the colour attachment to end in `COLOR_ATTACHMENT_OPTIMAL` so
/// that the check's copy follows the pass in order. The rotation source draws its own images and
/// leaves the frame's pass alone.
fn swaps_frame_pass(armed: bool, source: CheckSource) -> bool {
    armed && source == CheckSource::Swapchain
}

/// How the check draws a frame into a rotation image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RotationDraw {
    /// A depth frame, in the image's depth pass and framebuffer.
    DepthPass(LabPass),
    /// A plain or runs frame, with the frame's own pass plan.
    Plan,
}

/// How a frame of `layout` is drawn into a rotation image whose depth half draws with `depth`:
/// a depth frame in the depth half's pass, so none when the image has no depth half; any other
/// frame by its plan. The check records a frame only when this is `Some`.
fn rotation_draw_of(layout: FrameLayout, depth: Option<LabPass>) -> Option<RotationDraw> {
    match layout {
        FrameLayout::Depth => depth.map(RotationDraw::DepthPass),
        FrameLayout::Plain | FrameLayout::Runs => Some(RotationDraw::Plan),
    }
}

/// The stages a check needs before it can run, as the backend has them when the lab starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct IdentityNeeds {
    /// Partial redraw is on.
    pub(super) partial_redraw: bool,
    /// The opaque path is started: the numbers, the flat pipeline and the clamped set
    /// (`draw_plan::opaque_path_ready`).
    pub(super) opaque_path: bool,
}

/// Whether the check can run: `identity=partial` needs the stage on, so a passing line always
/// means partial redraw drew the frame, and `identity=opaque` needs the opaque path started, so a
/// passing line always compares stage 2's own packings. Any other check needs nothing of them.
pub(super) fn identity_available(check: IdentityCheck, started: IdentityNeeds) -> bool {
    match check {
        IdentityCheck::Partial => started.partial_redraw,
        IdentityCheck::Opaque => started.opaque_path,
        IdentityCheck::Coordinates | IdentityCheck::SelfCheck | IdentityCheck::Clamp => true,
    }
}

/// Whether a swapchain of `images` images fits the rotation.
pub(super) fn rotation_fits(images: usize) -> bool {
    (1..=MAX_ROTATION_IMAGES).contains(&images)
}

/// The commands of the rotation image's pass for a frame whose plan is `plan`: the swapchain's
/// own ([`PassCommands::of`](crate::vulkan::partial::PassCommands::of)), so the rotation follows
/// the history of its swapchain image, without the barrier from `PRESENT_SRC_KHR`: the rotation
/// image was left in the layout the loading pass begins in, after its last copy
/// ([`AFTER_ROTATION_COPY`]).
fn rotation_commands(
    plan: PassPlan,
    surface: (u32, u32),
    handles: PassHandles,
) -> (vk::RenderPass, PassCommands) {
    let (pass, mut commands) = choose_pass(plan, surface, handles);
    commands.barrier = None;
    (pass, commands)
}

/// Which rotation images hold a frame older than their swapchain image's history says: one flag
/// for each swapchain image index, in a fixed array. A rotation image follows its swapchain
/// image's history only through the frames the check draws into it; an app frame drawn on the
/// swapchain image that the check failed to record still moves that history, so the next frame
/// that loads a region would load a rotation image that does not hold what the history names.
#[derive(Clone, Copy, Debug, Default)]
struct StaleImages([bool; MAX_ROTATION_IMAGES]);

impl StaleImages {
    /// Marks the rotation image of `image`. An index past the bound changes nothing.
    fn mark(&mut self, image: u32) {
        if let Some(flag) = self.0.get_mut(image as usize) {
            *flag = true;
        }
    }

    /// Whether the rotation image of `image` is stale.
    fn is_stale(&self, image: u32) -> bool {
        self.0.get(image as usize).copied().unwrap_or(false)
    }

    /// The rotation image of `image` was drawn in full: it holds the frame again.
    fn clear(&mut self, image: u32) {
        if let Some(flag) = self.0.get_mut(image as usize) {
            *flag = false;
        }
    }
}

/// What an armed frame on a rotation image is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RotationRole {
    /// The rotation image is in step with the history: it is drawn with the frame's plan and
    /// compared with the full redraw.
    Check,
    /// The rotation image is stale: it is drawn in full to bring it level, and nothing is compared
    /// or noted for the frame.
    Refresh,
}

impl RotationRole {
    fn of(stale: bool) -> Self {
        if stale { Self::Refresh } else { Self::Check }
    }

    /// The plan the rotation image's pass takes for a frame whose own plan is `frame`: a refresh
    /// clears, so the image holds the frame whatever it held before.
    fn plan(self, frame: PassPlan) -> PassPlan {
        match self {
            Self::Check => frame,
            Self::Refresh => PassPlan::Clear,
        }
    }

    /// Whether the frame's two images are compared.
    fn compares(self) -> bool {
        self == Self::Check
    }
}

/// Whether an app frame leaves its rotation image behind the history: the frame was drawn on the
/// swapchain image (`app_frame`) and the check did not record it into the rotation image
/// (`recorded` false), as for a frame whose rotation image could not be read. A frame that is not
/// the app's leaves its image unknown, which the next app frame redraws in full, so it needs no
/// mark.
fn misses_rotation(app_frame: bool, recorded: bool) -> bool {
    app_frame && !recorded
}

/// How the two images read: `presented` is what the backend drew, `full` the same frame drawn in
/// full. Each is `4` bytes a pixel, rows of `width` pixels, `pixels` pixels in all. The check
/// passes only when they are equal.
pub(super) fn partial_verdict(
    images: (&[u8], &[u8]),
    width: u32,
    pixels: u64,
) -> Result<Verdict, SizesDiffer> {
    let (presented, full) = images;
    check_verdict(IdentityCheck::Partial, presented, full, width, pixels)
}

/// One check frame's objects, from the frame's record to its fence: the offscreen image of the
/// full redraw and the two buffers its copies go to.
pub(super) struct PendingFrame {
    target: Target,
    buffers: ReadbackBuffers,
    /// The frame in flight whose command buffer records the check.
    frame: usize,
    /// Whether the commands were recorded into that command buffer.
    recorded: bool,
    /// Whether that frame was submitted: only then has it a fence to wait for.
    submitted: bool,
    /// The swapchain image the frame draws into.
    image: u32,
    /// What the frame is for on the rotation source; always a check on the swapchain source.
    role: RotationRole,
}

/// An offscreen image of the rotation, with whether it holds a frame (so it is worth clearing).
struct RotationImage {
    target: Target,
    holds_pixels: bool,
}

/// What the lab keeps of the partial check.
pub(super) struct PartialCheck {
    source: CheckSource,
    /// Whether the current swapchain was made while the check existed, so its usage and the
    /// rotation are the check's already ([`PartialCheck::swapchain_is_current`]).
    current: bool,
    /// The pass that loads and ends in `COLOR_ATTACHMENT_OPTIMAL`, for the rotation and for the
    /// frames of the swapchain source whose region is a load. Null until [`Lab`] makes it.
    load_pass: vk::RenderPass,
    rotation: Vec<RotationImage>,
    /// The rotation images that fell behind their swapchain images' history; all clear when the
    /// rotation is made.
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

    /// Takes `images` as the rotation of a new swapchain: none is stale, because a new swapchain
    /// starts with full damage on every image.
    fn set_rotation(&mut self, images: Vec<RotationImage>) {
        self.rotation = images;
        self.stale = StaleImages::default();
    }

    /// What the armed frame on `image` is for: with the rotation source, a refresh when the
    /// image's rotation image is stale, else a check.
    fn role_for(&self, image: u32) -> RotationRole {
        match self.source {
            CheckSource::Rotation => RotationRole::of(self.stale.is_stale(image)),
            CheckSource::Swapchain => RotationRole::Check,
        }
    }

    /// Notes how a frame drawn on `image` stood to the rotation: `app_frame` says it was the
    /// app's own, `recorded` that the check recorded it into the rotation image. An app frame the
    /// check did not record leaves the image's rotation image stale. The swapchain source keeps
    /// no rotation.
    fn note_rotation_frame(&mut self, app_frame: bool, recorded: bool, image: u32) {
        if self.source == CheckSource::Rotation && misses_rotation(app_frame, recorded) {
            self.stale.mark(image);
        }
    }

    /// The refresh frame of `image` was submitted and its fence waited on: the rotation image
    /// holds the frame, so the next frame on `image` is a check again.
    fn note_refreshed(&mut self, image: u32) {
        self.stale.clear(image);
    }

    /// Whether the current swapchain was made after the check existed, so that another swapchain
    /// would only repeat it: with `retain=1` as well the retention check makes the swapchain
    /// again at start, with the usage and the rotation the check wants.
    fn swapchain_is_current(&self) -> bool {
        self.current
    }

    /// Makes the pass that loads and ends in the layout the lab pass ends in, so that it and the
    /// lab pass are the two passes of every check frame.
    ///
    /// # Safety
    /// `d` is valid and `format` is the swapchain's.
    pub(super) unsafe fn make_pass(
        &mut self,
        d: &ash::Device,
        format: vk::Format,
    ) -> Result<(), RenderError> {
        let plan = AttachmentPlan {
            final_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            ..AttachmentPlan::colour_loaded(format)
        };
        // SAFETY: the device is valid (caller).
        self.load_pass = unsafe { create_pass(d, plan) }?;
        Ok(())
    }

    /// Whether the frame in flight `fi` has commands recorded for the check and is not yet
    /// submitted: its pass is the lab's.
    fn is_armed_for(&self, fi: usize) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.frame == fi && !p.submitted)
    }

    /// Destroys what a frame that never reached its submit left: the pair was never used by the
    /// GPU, so it is wiped and freed at once.
    ///
    /// # Safety
    /// `d` is the device the pair was made on.
    unsafe fn discard_unsubmitted(&mut self, d: &ash::Device) {
        let Some(mut pending) = self.pending.take_if(|p| !p.submitted) else {
            return;
        };
        // SAFETY: nothing was submitted with these objects (just checked).
        unsafe { pending.destroy(d) };
    }

    /// The rotation images that hold a frame, for the clear.
    fn images_holding_pixels(&self) -> impl Iterator<Item = vk::Image> + '_ {
        self.rotation
            .iter()
            .filter(|r| r.holds_pixels)
            .map(|r| r.target.image)
    }

    /// Destroys the rotation images, which must have been cleared first.
    ///
    /// # Safety
    /// `d` is the device they were made on, no submission that uses them is pending, and
    /// [`VulkanBackend::clear_check_images_now`] ran since they last held a frame (or the device
    /// is lost).
    unsafe fn destroy_rotation(&mut self, d: &ash::Device) {
        for mut image in self.rotation.drain(..) {
            // SAFETY: nothing uses the image (caller); reverse creation order is kept by the
            // target's own destroy.
            unsafe { image.target.destroy(d) };
        }
    }

    /// Destroys the check's objects: a pending pair (wiped first), the rotation and the pass.
    ///
    /// # Safety
    /// `d` is the device they were made on, no submission that uses them is pending, and the
    /// rotation images were cleared ([`PartialCheck::destroy_rotation`]).
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: nothing is pending (caller); null handles are ignored.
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
    /// Wipes the two buffers and frees them, and frees the offscreen image.
    ///
    /// # Safety
    /// No submission that uses the objects is pending: the fence of the frame that recorded the
    /// check was waited on, or nothing was submitted, or the device is idle or lost.
    unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: nothing uses them (caller); `ReadbackBuffers::destroy` wipes each mapping
        // first, and the image was cleared by the frame's own commands.
        unsafe {
            self.buffers.destroy(d);
            self.target.destroy(d);
        }
    }
}

/// What one check frame records: the scene as the frame drew it, where its instances sit in the
/// ring, the acquired image, and what the frame's pass was.
pub(in crate::vulkan) struct CheckFrame<'a> {
    pub scene: &'a Scene,
    pub clear: Rgba,
    pub offsets: [(u64, u32); ARRAYS],
    pub image: u32,
    pub frame: usize,
    pub plan: PassPlan,
}

/// The image the first buffer is copied from, with what a copy of it needs.
#[derive(Clone, Copy)]
enum Shown {
    /// The acquired swapchain image.
    Swapchain(vk::Image),
    /// The rotation image of the acquired image's index.
    Rotation {
        image: vk::Image,
        framebuffer: vk::Framebuffer,
        /// The lab's depth pass and the rotation image's framebuffer for it, when the image has
        /// a depth half.
        depth: Option<LabPass>,
    },
}

impl Shown {
    /// The image the first buffer is copied from.
    fn image(self) -> vk::Image {
        match self {
            Shown::Swapchain(image) | Shown::Rotation { image, .. } => image,
        }
    }

    /// Whether the check can draw a frame of `layout` into this image: a depth frame needs the
    /// rotation image's depth half (the swapchain's own image is drawn by the frame itself).
    fn can_draw(self, layout: FrameLayout) -> bool {
        match self {
            Shown::Swapchain(_) => true,
            Shown::Rotation { depth, .. } => rotation_draw_of(layout, depth).is_some(),
        }
    }
}

/// Which image each of the two buffers receives, as `(image, buffer index)`: the first buffer
/// the image the backend drew (`shown`), the second the full redraw's offscreen image. The
/// verdict compares the first with the second, so the two must differ and each index appears
/// once.
fn copy_plan(shown: vk::Image, offscreen: vk::Image) -> [(vk::Image, usize); 2] {
    [(shown, 0), (offscreen, 1)]
}

impl VulkanBackend {
    /// Whether the swapchain is made with `TRANSFER_SRC` usage: the retention check's byte mode
    /// asks, or a live partial check does.
    pub(in crate::vulkan) fn swapchain_wants_transfer_src(&self) -> bool {
        let identity = self
            .lab
            .as_ref()
            .is_some_and(|lab| lab.partial.is_some())
            .then_some(IdentityCheck::Partial);
        wants_transfer_src(self.retention_wants_transfer_src(), identity)
    }

    /// Makes the swapchain again once the check exists, so that it has the usage the check wants
    /// and its images; the swapchain `init` made came before the lab. An error ends the check
    /// with `IdentityUnavailable`. Nothing without a check.
    ///
    /// # Safety
    /// `init` has run, the lab was made, and no command buffer recorded before this call is still
    /// being recorded.
    pub(in crate::vulkan) unsafe fn start_partial_check(&mut self) {
        let current = self
            .lab
            .as_ref()
            .and_then(|lab| lab.partial.as_ref())
            .map(PartialCheck::swapchain_is_current);
        // `None`: no check. `Some(true)`: the retention check's remake already made the swapchain
        // for the check, and a second one would count `IdentityRotation` again.
        if current != Some(false) {
            return;
        }
        if self.recreate_swapchain().is_err()
            && let Some(lab) = self.lab.take()
        {
            self.stop_lab(lab, &LabFailure::Clean, WARN_IDENTITY_UNAVAILABLE);
        }
    }

    /// Makes the rotation for the swapchain that was just made: the old images are cleared and
    /// freed, and with a swapchain that cannot be copied one offscreen image is made for each of
    /// its images. Counts one [`WARN_IDENTITY_ROTATION`] when the rotation is made. A failure
    /// ends the check. Nothing without a check.
    ///
    /// # Safety
    /// The device is idle (the swapchain was just replaced after a wait for idle), so nothing uses
    /// the old rotation images, and `self.frames` have their command buffers.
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

    /// Clears and frees the old rotation, then makes the new one for the current swapchain when
    /// its images cannot be copied. Whether a rotation was made.
    ///
    /// # Safety
    /// As [`VulkanBackend::remake_check_images`], with `lab` made on this device.
    unsafe fn remake_rotation(&mut self, lab: &mut Lab) -> Result<bool, RenderError> {
        // SAFETY: the device is idle (caller), so the old images are unused; they are cleared
        // before they are destroyed.
        unsafe { self.clear_rotation_of(lab) }.map_err(|_| RenderError::Unsupported("clear"))?;
        let Some(check) = lab.partial.as_mut() else {
            return Ok(false);
        };
        // SAFETY: cleared just above, and nothing uses them (the device is idle).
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
        // SAFETY: the device is valid; the lab's pass is for the swapchain's format.
        unsafe { self.make_rotation(lab, images, extent) }.map(|()| true)
    }

    /// Makes `images` rotation images of `extent`, each with a depth half while the depth mode is
    /// depth ([`rotation_wants_depth`]): a depth frame is drawn into the rotation image with it,
    /// and the depth image of each takes its memory from the lazily allocated type only. An error
    /// leaves none.
    ///
    /// # Safety
    /// `lab` was made on this device; the device is idle.
    unsafe fn make_rotation(
        &self,
        lab: &mut Lab,
        images: usize,
        extent: vk::Extent2D,
    ) -> Result<(), RenderError> {
        let mut made: Vec<RotationImage> = Vec::with_capacity(images);
        let with_depth = rotation_wants_depth(self.depth_mode, lab.depth.is_some());
        for _ in 0..images {
            // SAFETY: the device and the passes are valid (caller); the image is the surface's
            // size.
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

    /// Clears to zero on the GPU every rotation image that holds a frame, and waits for it, so
    /// that the images can be freed or stay (after a purge) with no screen content in them.
    ///
    /// # Safety
    /// The device is idle: no submission is pending.
    pub(in crate::vulkan) unsafe fn clear_check_images_now(&mut self) -> Result<(), vk::Result> {
        let mut result = Ok(());
        if let Some(mut lab) = self.lab.take() {
            // SAFETY: this function's contract.
            result = unsafe { self.clear_rotation_of(&mut lab) };
            self.lab = Some(lab);
        }
        // The stranded lab (kept after a failed wait) holds rotation images too.
        if let Some(mut lab) = self.stranded_lab.take() {
            // SAFETY: this function's contract.
            result = result.and(unsafe { self.clear_rotation_of(&mut lab) });
            self.stranded_lab = Some(lab);
        }
        result
    }

    /// A purge could not clear the rotation images: the check is over. Counts one `IdentityFailed`
    /// warning and ends the lab, as every other `IdentityFailed` does; `stop_lab` waits for the
    /// device and tries the clear once more before it destroys the images, or keeps them for the
    /// backend's drop when it cannot.
    pub(in crate::vulkan) fn end_check_after_failed_clear(&mut self) {
        if let Some(lab) = self.lab.take() {
            self.stop_lab(lab, &LabFailure::Clean, WARN_IDENTITY_FAILED);
        }
    }

    /// Clears the rotation images of `lab` that hold a frame (none when there are none), and marks
    /// them as holding nothing.
    ///
    /// # Safety
    /// The device is idle: no submission is pending.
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
        // SAFETY: the device is idle (caller), so `cmd` is not pending; it was allocated in `init`
        // from a pool made with `RESET_COMMAND_BUFFER`.
        unsafe { clear_images_now(&self.gpu, cmd, &images) }?;
        for image in &mut check.rotation {
            image.holds_pixels = false;
        }
        Ok(())
    }

    /// Prepares the check for the frame about to record in frame slot `fi` into `image`: any pair
    /// a frame that never reached its submit left is freed, and for a frame the check runs for
    /// (`lab_users_run`: the app's own frame, whose layout the lab can draw) a new pair is made.
    /// A frame the check does not run for, or a swapchain the check cannot read, gets none. A pair
    /// that cannot be made ends the check with `IdentityFailed`; the frame is drawn without it.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, `image` was acquired, and no command buffer of this
    /// backend is recording.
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
            // SAFETY: the device is valid; the pair was never submitted.
            unsafe { check.discard_unsubmitted(&self.gpu.device) };
        }
        if !checked || lab.partial.is_none() {
            self.lab = Some(lab);
            return;
        }
        // SAFETY: this function's contract; the lab was made on this device.
        match unsafe { self.make_pending(&mut lab, fi, image, self.frame_layout) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// Makes the offscreen image and the two buffers of the frame in slot `fi`, when the check can
    /// read the frame's image; the image has a depth half when `layout` is a depth layout.
    ///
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
            // Not an error of the lab: the frame of an image the check cannot read is not checked.
            return Ok(());
        }
        let role = check.role_for(image);
        let with_depth = target_wants_depth(layout, lab.depth.is_some());
        // SAFETY: the lab was made on this device (caller), the readback check's own pair, with
        // a depth half for a depth frame.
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

    /// The image the check reads for the frame of `image`: the swapchain's when the check reads
    /// it, the rotation's otherwise; `None` when the swapchain does not list the image or the
    /// rotation has none.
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

    /// The lab and its partial check when the frame in slot `fi` is armed and the check reads the
    /// swapchain's own image: the frame's pass is then swapped for the lab's ([`swaps_frame_pass`]).
    fn swapped_check(&self, fi: usize) -> Option<(&Lab, &PartialCheck)> {
        let lab = self.lab.as_ref()?;
        let check = lab.partial.as_ref()?;
        swaps_frame_pass(check.is_armed_for(fi), check.source).then_some((lab, check))
    }

    /// The pass handles of the frame in slot `fi`: the check's, when the frame's pass is swapped
    /// (the production pass becomes the lab's, which ends in `COLOR_ATTACHMENT_OPTIMAL`, and the
    /// pass that loads becomes the check's, with the same end), else `handles` as they are. With
    /// the rotation source the frame's own pass stays the swapchain's.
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

    /// The depth pass of the depth frame in slot `fi`: `production` (the swapchain's depth pass),
    /// or, when the frame's pass is swapped, the lab's depth pass, which ends the colour
    /// attachment in `COLOR_ATTACHMENT_OPTIMAL` so the check's copy follows in order
    /// ([`swaps_frame_pass`]).
    pub(in crate::vulkan) fn check_depth_pass(
        &self,
        fi: usize,
        production: vk::RenderPass,
    ) -> vk::RenderPass {
        self.swapped_check(fi)
            .and_then(|(lab, _)| lab.depth.as_ref())
            .map_or(production, |depth| depth.pass)
    }

    /// Records the check into `cmd`, after the frame's pass: the copy of what the backend drew,
    /// the full redraw, its copy, the buffers' barrier to the host and the clear of the offscreen
    /// image. Nothing for a frame that is not armed. With the rotation source, an app frame that
    /// is not recorded (a frame the check could not record) marks its image's rotation image
    /// stale.
    ///
    /// # Safety
    /// `cmd` is frame `frame.frame`'s command buffer, recording outside a render pass, after the
    /// frame's pass: with the swapchain source that pass was the lab's (`check_pass_handles`), so
    /// the image is in `COLOR_ATTACHMENT_OPTIMAL` with the colour writes pending. The frame's
    /// uploads were recorded before its pass, so the atlases are sampleable. `frame.offsets` are
    /// in the frame's ring slice and the frame's fence was waited on.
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
            // SAFETY: this function's contract; the pair was made for this frame's slot.
            recorded = unsafe { self.record_check_in(&lab, cmd, frame) };
            let mut source = None;
            if let Some(check) = lab.partial.as_mut() {
                check.note_recorded(recorded, frame.image);
                source = Some(check.source);
            }
            if source.is_some_and(|source| leaves_pass_layout(source, recorded)) {
                // SAFETY: this function's contract.
                unsafe { self.leave_image_presentable(cmd, frame.image) };
            }
        }
        if let Some(check) = lab.partial.as_mut() {
            check.note_rotation_frame(app_frame, recorded, frame.image);
        }
        self.lab = Some(lab);
    }

    /// The frame's pass was the lab's and no copy was recorded: the frame joins no history (the
    /// image becomes unknown and the next frame is full damage), and the image goes to
    /// `PRESENT_SRC_KHR` so that the present finds it in the layout it needs. The check then ends
    /// with `IdentityFailed` when the frame's fence is waited for (`finish_check_frame`: nothing
    /// was recorded to compare).
    ///
    /// # Safety
    /// `cmd` is the frame's command buffer, recording outside a render pass, after the frame's
    /// pass, which was the lab's: the image is in `COLOR_ATTACHMENT_OPTIMAL` with its colour
    /// writes pending.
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
        // SAFETY: the caller's duties: the image is in `COLOR_ATTACHMENT_OPTIMAL`, where the lab
        // pass left it, and has `COLOR_ATTACHMENT` usage; the barrier orders the writes before the
        // present's wait and moves the image to `PRESENT_SRC_KHR`.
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

    /// Records the check's commands; whether they were recorded (false when the image or the
    /// pair is not there, which `begin_check_frame` already ruled out).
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
        // A depth frame needs its rotation image's depth half, which every rotation image has
        // while the mode is depth (`rotation_wants_depth`); defensive otherwise.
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
        // SAFETY: the caller's duties; each step names its own below.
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
            // SAFETY: the offscreen image's last use was the transfer read of its copy.
            record_clear(&self.gpu.device, cmd, offscreen.0, ImageUse::TransferRead);
        }
        true
    }

    /// Records the copy of what the backend drew, `copy.0`, into `copy.1`: the swapchain image
    /// (and its way back to `PRESENT_SRC_KHR`), or the rotation image of the frame, drawn first
    /// with the frame's own plan.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_check_commands`], `copy.0` is `shown`'s image, and `copy.1` is a
    /// `TRANSFER_DST` buffer of at least the image's bytes.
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
                // SAFETY: the image is in `COLOR_ATTACHMENT_OPTIMAL` with its colour writes pending
                // (the lab pass ended in that layout, caller), and has `TRANSFER_SRC` usage
                // (`shown_image` checked `Swapchain::transfer_src`). The first barrier orders the
                // writes before the transfer read; the second moves the image to `PRESENT_SRC_KHR`
                // for the present, which the submit's signal semaphore orders after the copy.
                unsafe {
                    record_image_barrier(d, cmd, image, BEFORE_FRAME_COPY.0, BEFORE_FRAME_COPY.1);
                    record_copy_to_buffer(d, cmd, image, buffer, extent);
                    record_image_barrier(d, cmd, image, AFTER_FRAME_COPY.0, AFTER_FRAME_COPY.1);
                }
            }
            Shown::Rotation {
                framebuffer, depth, ..
            } => {
                // `record_check_in` recorded the frame only when the image can draw it
                // (`Shown::can_draw`), so there is a draw.
                if let Some(draw) = rotation_draw_of(self.frame_layout, depth) {
                    // SAFETY: the caller's duties; the pass is recorded by `record_rotation_pass`.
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
                // SAFETY: the pass ended in `COLOR_ATTACHMENT_OPTIMAL` (the lab's passes), so the
                // barrier moves it to the transfer read; the copy reads in that layout into
                // `buffer`; the last barrier leaves the image where a loading pass begins.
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

    /// Records the frame's pass into a rotation image: the swapchain's own plan, with the lab's
    /// passes, so a region loads what the image held and a full redraw clears it; a refresh frame
    /// ([`RotationRole::Refresh`]) takes a full redraw whatever the swapchain's plan is. A depth
    /// frame is a full redraw (`FrameLayout::pass_plan`): `draw` is then the image's depth pass,
    /// and the frame is drawn with it into the depth framebuffer, which clears colour and depth.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_shown_copy`]. The image is in `COLOR_ATTACHMENT_OPTIMAL` when
    /// its plan loads (it was left there by its last copy), and a plan that clears starts from
    /// `UNDEFINED`. `rotation` is the image and its colour framebuffer, and `draw` is
    /// [`rotation_draw_of`] for the frame's layout and the image's depth half.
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
            // SAFETY: the caller's duties: `cmd` is outside a render pass, the framebuffer is
            // the rotation image's for the lab's depth pass and the extent, the frame is a
            // depth frame, so its pipelines are made for a pass compatible with it, and the
            // rest is as for `record_full_copy`.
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
        // SAFETY: `cmd` is recording outside a render pass (caller); the pass is the lab's or the
        // check's, which load exactly when `commands.load` says; the barrier is `None`, so the
        // layout the image was left in is the pass's initial one (caller); the areas lie inside
        // the framebuffer (`PassCommands::of` checked the surface), whose extent this is.
        unsafe {
            let viewport = begin_pass_with_state(
                &self.gpu.device,
                cmd,
                &target,
                &commands,
                (frame.clear, extent),
            );
            if commands.draws {
                // SAFETY: `cmd` is recording inside a pass every pipeline is compatible with; the
                // ring slice holds `frame.offsets`; the pipelines of `set` exist (the frame drew
                // with them), and so does the flat pipeline a split frame binds
                // (`split_surface` packs a frame split only with `has_opaque_runs`, and this
                // pass is colour-only, so no depth pipeline is bound: a depth frame took the
                // depth branch above).
                self.draw_own_batches(cmd, frame.scene, frame.offsets, viewport, atlases, set);
            }
            self.gpu.device.cmd_end_render_pass(cmd);
        }
    }

    /// Records the full redraw of the frame into the offscreen target's pass (the depth pass for
    /// a depth frame) and the copy of its image into `copy.1`.
    ///
    /// # Safety
    /// As [`VulkanBackend::record_shown_copy`], with `copy.0` the offscreen image and `pass` the
    /// pair's pass and framebuffer, made for this frame's layout.
    unsafe fn record_full_copy(
        &mut self,
        cmd: vk::CommandBuffer,
        (pass, frame): (LabPass, &CheckFrame<'_>),
        extent: vk::Extent2D,
        (image, buffer): (vk::Image, vk::Buffer),
    ) {
        // SAFETY: the caller's duties: `cmd` is recording outside a render pass, `pass` matches
        // the extent and the frame's layout.
        unsafe { self.record_check_scene(cmd, pass, (frame, extent)) };
        let d = &self.gpu.device;
        // SAFETY: the lab pass ended in `COLOR_ATTACHMENT_OPTIMAL`; the barrier moves the image to
        // the transfer read, and the copy reads in that layout into `buffer`, which has
        // `TRANSFER_DST` usage and the image's size.
        unsafe {
            record_image_barrier(d, cmd, image, BEFORE_FRAME_COPY.0, BEFORE_FRAME_COPY.1);
            record_copy_to_buffer(d, cmd, image, buffer, extent);
        }
    }

    /// Records the frame's scene into `pass` as the check's own draw: the frame's instances in its
    /// ring slice, the pipelines of the set it drew with, and the atlases that hold pixels. The
    /// pass clears, and ends in `COLOR_ATTACHMENT_OPTIMAL`.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass; `pass` is a lab pass over a framebuffer of
    /// `extent`, the depth pass exactly when the frame is a depth frame; the ring slice holds
    /// `frame.offsets`; and the atlases the frame sampled are sampleable (its uploads were
    /// recorded earlier in the same command buffer).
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
        // SAFETY: the caller's duties; the pipelines of `set` exist (the frame drew with them).
        unsafe { self.record_scene_into(cmd, pass, &replay, set, atlases) };
    }

    /// Finishes the check of the frame in slot `fi`, right after its submit: waits for the
    /// frame's fence, compares the two buffers, notes the verdict, and wipes and frees the pair.
    /// A failure counts one `IdentityFailed` warning and ends the lab, as the readback check's
    /// does; the frame itself was drawn and is presented.
    ///
    /// # Safety
    /// Frame `fi` was just submitted with its `in_flight` fence, and the backend is used from one
    /// thread.
    pub(in crate::vulkan) unsafe fn finish_check_frame(&mut self, fi: usize) {
        let Some(mut lab) = self.lab.take() else {
            return;
        };
        let armed = lab.partial.as_ref().is_some_and(|c| c.is_armed_for(fi));
        if !armed {
            self.lab = Some(lab);
            return;
        }
        // SAFETY: this function's contract; the pair was made on this device.
        match unsafe { self.read_and_wipe(&mut lab, fi) } {
            Ok(()) => self.lab = Some(lab),
            Err(failure) => self.stop_lab(lab, &failure, WARN_IDENTITY_FAILED),
        }
    }

    /// Waits for the frame's fence, then compares and notes the verdict, and wipes and frees the
    /// pair; or keeps the pair in the lab when the GPU may still use it.
    ///
    /// # Safety
    /// As [`VulkanBackend::finish_check_frame`], with `lab` made on this device and holding the
    /// frame's armed pair.
    unsafe fn read_and_wipe(&mut self, lab: &mut Lab, fi: usize) -> Result<(), LabFailure> {
        let Some(mut pending) = lab.partial.as_mut().and_then(|c| c.pending.take()) else {
            return Ok(());
        };
        pending.submitted = true;
        let d = &self.gpu.device;
        // SAFETY: the fence is the in-flight fence of frame `fi`, of this device, not destroyed
        // while waited on; this thread is the only one using the queue.
        let failure = unsafe { wait_for_copy(d, self.frames[fi].in_flight) };
        if let Some(failure) = failure {
            if failure.must_strand() {
                lab.strand(pending.target);
                lab.strand_buffers(pending.buffers);
            } else {
                // SAFETY: the device is idle or lost (`LabFailure::Clean`).
                unsafe { pending.destroy(d) };
            }
            return Err(failure);
        }
        if !pending.role.compares() && pending.recorded {
            // A recorded refresh frame brought a stale rotation image level: nothing to compare.
            // One that was not recorded falls through to the failure below, as any frame of the
            // check that was not recorded does.
            let image = pending.image;
            // SAFETY: the fence was waited on, so the GPU is done with the pair.
            unsafe { pending.destroy(d) };
            if let Some(check) = lab.partial.as_mut() {
                check.note_refreshed(image);
            }
            return Ok(());
        }
        let extent = self.swapchain.as_ref().map(|sc| sc.extent);
        // SAFETY: the wait returned `Ok`, so the submission, which ended with a `HOST_READ`
        // barrier on each buffer, has finished.
        let verdict = unsafe { pending.compare(d, extent) };
        // SAFETY: the fence was waited on, so the GPU is done with the pair.
        unsafe { pending.destroy(d) };
        let verdict = verdict.ok_or(LabFailure::Clean)?;
        if let Some(state) = lab.identity.as_mut() {
            state.note(verdict);
        }
        Ok(())
    }
}

impl Lab {
    /// Whether the partial check keeps a rotation image that holds a frame.
    pub(super) fn holds_rotation_pixels(&self) -> bool {
        self.partial
            .as_ref()
            .is_some_and(|check| check.images_holding_pixels().next().is_some())
    }
}

impl PartialCheck {
    /// Notes that the commands of the pending frame were (or were not) recorded, and, with the
    /// rotation source, that the rotation image of `image` now holds the frame, so it is cleared
    /// before it is freed.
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
    /// The verdict of the two buffers, or `None` when the check was not recorded, the extent is
    /// gone, an invalidate failed or the sizes differ.
    ///
    /// # Safety
    /// The fence of the submission that filled both buffers was waited on, and that submission
    /// ended with a `HOST_READ` barrier on each; `d` is the buffers' device.
    unsafe fn compare(&self, d: &ash::Device, extent: Option<vk::Extent2D>) -> Option<Verdict> {
        let extent = extent.filter(|_| self.recorded)?;
        // SAFETY: the caller's duties are `ReadbackBuffers::read`'s.
        let images = unsafe { self.buffers.read(d) }.ok()?;
        let pixels = u64::from(extent.width) * u64::from(extent.height);
        partial_verdict(images, extent.width, pixels).ok()
    }
}

/// Clears each of `images` to zero on the GPU with `cmd`, submits, and waits for the device to go
/// idle, so the images can be freed with no frame in their memory. Each barrier starts from
/// `UNDEFINED` ([`ImageUse::Discarded`]): the contents are about to be overwritten.
///
/// # Safety
/// The device is idle, so `cmd` is not pending and nothing reads the images; `cmd` was allocated
/// from a pool created with `RESET_COMMAND_BUFFER`; each image has `TRANSFER_DST` usage.
unsafe fn clear_images_now(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    images: &[vk::Image],
) -> Result<(), vk::Result> {
    let d = &gpu.device;
    // SAFETY (whole body): the device is idle and `cmd`'s pool allows a reset (caller); the queue
    // is used only by this thread; the wait at the end makes the clears finish before the caller
    // frees the images.
    unsafe {
        d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        d.begin_command_buffer(cmd, &begin)?;
        for &image in images {
            record_clear(d, cmd, image, ImageUse::Discarded);
        }
        d.end_command_buffer(cmd)?;
        let cmds = [cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        d.queue_submit(gpu.queue, &[submit], vk::Fence::null())?;
        d.device_wait_idle()
    }
}

#[cfg(test)]
mod tests;
