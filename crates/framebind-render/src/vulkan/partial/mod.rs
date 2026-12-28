//! Partial redraw: a frame redraws only what changed since its swapchain image was last drawn, in a
//! render pass that loads the image. Only builds with the `lab` feature have it, apart from
//! [`PassCommands`] and the pass that clears.
//!
//! An image gets a frame number only when a present of that frame went through
//! ([`PartialRedraw::commit`]), so an image that is loaded is in `PRESENT_SRC_KHR` and holds that
//! frame. Any other image is drawn in full, and so is the frame after one that failed.
//!
//! The pass that loads is compatible with the pipelines and framebuffers of the pass that clears.
//! Its render area and scissor are the bounding box of the region, but its viewport is the whole
//! surface, so each pixel is shaded as in a full frame. The box is cleared first, since a
//! background quad in the clear colour is not in the batches. Clearing only the region's rectangles
//! would blend twice in the gaps between them.

#[cfg(any(test, feature = "lab"))]
mod backend;

#[cfg(any(test, feature = "lab"))]
use std::time::Instant;

use ash::vk;

use super::frame::full_viewport;
#[cfg(any(test, feature = "lab"))]
use super::lab::{BEFORE_LOAD_PASS, ImageUse, record_image_barrier};
#[cfg(any(test, feature = "lab"))]
use super::pipelines::{AttachmentPlan, create_pass};
#[cfg(any(test, feature = "lab"))]
use crate::backend::RenderError;
use crate::clip::PixelRect;
use crate::color::{Rgba, to_linear_premul};
#[cfg(any(test, feature = "lab"))]
use crate::damage::{Damage, DamageTracker, FrameFacts};
#[cfg(any(test, feature = "lab"))]
use crate::draw_plan::GlassForm;
use crate::frame::PassPlan;
#[cfg(any(test, feature = "lab"))]
use crate::geometry::Size;
#[cfg(any(test, feature = "lab"))]
use crate::pack::Tracking;
#[cfg(any(test, feature = "lab"))]
use crate::renderer_config::{RendererConfig, RendererStage};

/// The render pass that loads could not be made, so every frame is drawn in full.
#[cfg(any(test, feature = "lab"))]
pub(super) const WARN_PARTIAL_UNAVAILABLE: &str = "PartialRedrawUnavailable";

/// The swapchain has more images than the damage history covers, so every frame is drawn in full.
#[cfg(any(test, feature = "lab"))]
pub(super) const WARN_DAMAGE_HISTORY_SHORT: &str = "DamageHistoryShort";

/// When two frames start this far apart, the screen was still in between, and the damage tracker
/// hashes again. It is longer than a frame of a fling and shorter than the step of a slow animation
/// such as a caret.
#[cfg(any(test, feature = "lab"))]
pub(super) const MIN_IDLE_GAP_NS: i64 = 50_000_000;

/// Tells when a frame follows a rest.
#[cfg(any(test, feature = "lab"))]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct IdleGap {
    last: Option<Instant>,
}

#[cfg(any(test, feature = "lab"))]
impl IdleGap {
    /// Notes a frame that starts at `now`. Returns whether it follows a rest of at least
    /// [`MIN_IDLE_GAP_NS`]. The first frame does not.
    pub(super) fn frame_follows_rest(&mut self, now: Instant) -> bool {
        let rest = self.last.is_some_and(|last| {
            let gap = now.saturating_duration_since(last);
            i64::try_from(gap.as_nanos()).unwrap_or(i64::MAX) >= MIN_IDLE_GAP_NS
        });
        self.last = Some(now);
        rest
    }
}

/// The render area when nothing changed, since an empty one is not allowed.
#[cfg(any(test, feature = "lab"))]
const ONE_PIXEL: PixelRect = PixelRect {
    x: 0,
    y: 0,
    w: 1,
    h: 1,
};

/// Partial redraw relies on the swapchain images keeping their content, which not every device may
/// do. So the stage counts only with the lab override.
#[cfg(any(test, feature = "lab"))]
pub(super) fn partial_redraw_choice(config: &RendererConfig) -> bool {
    config.allows_lab_override() && config.is_stage_on(RendererStage::PartialRedraw)
}

/// Whether to use `VK_KHR_incremental_present`, for the lab only. It is not checked on a device how
/// a compositor reads the rectangles of a rotated window, and a wrong region leaves stale pixels.
#[cfg(any(test, feature = "lab"))]
pub(super) fn incremental_present_choice(config: &RendererConfig) -> bool {
    config.incremental_present_asked() && partial_redraw_choice(config)
}

/// Whether the lab asked for incremental present without partial redraw, which gives the
/// rectangles.
#[cfg(any(test, feature = "lab"))]
pub(super) fn incremental_present_needs_partial_redraw(config: &RendererConfig) -> bool {
    config.incremental_present_asked()
        && config.allows_lab_override()
        && !partial_redraw_choice(config)
}

/// [`FrameReport::damage_pixels`](crate::report::FrameReport::damage_pixels), `None` without
/// partial redraw.
#[cfg(any(test, feature = "lab"))]
pub(super) fn damage_pixels_of(partial: Option<&PartialRedraw>) -> Option<u64> {
    partial.map(PartialRedraw::redrawn_pixels)
}

/// As the pass that clears, but it keeps what the image holds.
#[cfg(any(test, feature = "lab"))]
pub(super) fn load_attachment(format: vk::Format) -> AttachmentPlan {
    AttachmentPlan::colour_loaded(format)
}

/// The frame each swapchain image was last drawn with. A new swapchain starts with none.
#[cfg(any(test, feature = "lab"))]
#[derive(Clone, Debug, Default)]
pub(crate) struct ImageHistory {
    drawn: Vec<Option<u64>>,
}

#[cfg(any(test, feature = "lab"))]
impl ImageHistory {
    pub(super) fn new(images: usize) -> Self {
        Self {
            drawn: vec![None; images],
        }
    }

    /// `None` for an image that was never presented.
    pub(super) fn last_drawn(&self, image: u32) -> Option<u64> {
        self.drawn.get(image as usize).copied().flatten()
    }

    pub(super) fn set(&mut self, image: u32, frame: Option<u64>) {
        if let Some(slot) = self.drawn.get_mut(image as usize) {
            *slot = frame;
        }
    }
}

/// How a frame's render pass is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PassCommands {
    /// Whether the pass loads the image or clears it.
    #[cfg(any(test, feature = "lab"))]
    pub load: bool,
    /// The image barrier before the pass, from one use to the next.
    #[cfg(any(test, feature = "lab"))]
    pub barrier: Option<(ImageUse, ImageUse)>,
    pub area: PixelRect,
    pub scissor: PixelRect,
    /// The rectangle to clear right after the pass begins.
    #[cfg(any(test, feature = "lab"))]
    pub clear: Option<PixelRect>,
    /// False for a pass that only keeps what the image holds.
    pub draws: bool,
}

impl PassCommands {
    /// A region that reaches past the surface is drawn in full. When nothing changed, the pass
    /// loads one pixel and draws nothing.
    #[cfg(any(test, feature = "lab"))]
    pub(super) fn of(plan: PassPlan, surface: (u32, u32)) -> Self {
        let PassPlan::Load(region) = plan else {
            return Self::clearing(surface);
        };
        let bounds = region.bounds();
        let area = if bounds.is_empty() { ONE_PIXEL } else { bounds };
        if !fits(&area, surface) {
            return Self::clearing(surface);
        }
        if bounds.is_empty() {
            return Self {
                barrier: Some(BEFORE_LOAD_PASS),
                ..Self::held()
            };
        }
        Self {
            load: true,
            barrier: Some(BEFORE_LOAD_PASS),
            area,
            scissor: area,
            clear: Some(area),
            draws: true,
        }
    }

    /// The pixels this pass shades.
    #[cfg(any(test, feature = "lab"))]
    pub(super) fn redrawn_pixels(&self) -> u64 {
        if self.draws {
            u64::from(self.area.w) * u64::from(self.area.h)
        } else {
            0
        }
    }

    /// Clears and draws the whole surface.
    pub(super) fn clearing(surface: (u32, u32)) -> Self {
        let whole = PixelRect {
            x: 0,
            y: 0,
            w: surface.0,
            h: surface.1,
        };
        Self {
            #[cfg(any(test, feature = "lab"))]
            load: false,
            #[cfg(any(test, feature = "lab"))]
            barrier: None,
            area: whole,
            scissor: whole,
            #[cfg(any(test, feature = "lab"))]
            clear: None,
            draws: true,
        }
    }

    /// The held frame of the retention check, which records its own barrier.
    #[cfg(any(test, feature = "lab"))]
    pub(super) fn held() -> Self {
        Self {
            load: true,
            barrier: None,
            area: ONE_PIXEL,
            scissor: ONE_PIXEL,
            clear: None,
            draws: false,
        }
    }
}

/// The render pass and its commands for `plan`.
pub(super) fn choose_pass(
    plan: PassPlan,
    surface: (u32, u32),
    passes: PassHandles,
) -> (vk::RenderPass, PassCommands) {
    match plan {
        #[cfg(any(test, feature = "lab"))]
        plan => lab_pass(plan, surface, passes),
        #[cfg(not(any(test, feature = "lab")))]
        PassPlan::Clear => (passes.production, PassCommands::clearing(surface)),
    }
}

/// Falls back to the pass that clears when `plan` cannot be carried out.
#[cfg(any(test, feature = "lab"))]
fn lab_pass(
    plan: PassPlan,
    surface: (u32, u32),
    passes: PassHandles,
) -> (vk::RenderPass, PassCommands) {
    if let Some(hold) = passes.hold {
        return (hold, PassCommands::held());
    }
    let commands = match passes.load {
        Some(_) => PassCommands::of(plan, surface),
        None => PassCommands::clearing(surface),
    };
    let pass = match passes.load {
        Some(load) if commands.load => load,
        _ => passes.production,
    };
    (pass, commands)
}

/// The render passes a frame may use.
#[derive(Clone, Copy, Debug)]
pub(super) struct PassHandles {
    /// For the held frame of the retention check.
    #[cfg(any(test, feature = "lab"))]
    pub hold: Option<vk::RenderPass>,
    /// The pass that clears.
    pub production: vk::RenderPass,
    /// The pass that loads, with partial redraw on.
    #[cfg(any(test, feature = "lab"))]
    pub load: Option<vk::RenderPass>,
}

#[cfg(any(test, feature = "lab"))]
fn fits(rect: &PixelRect, surface: (u32, u32)) -> bool {
    rect.x.saturating_add(rect.w) <= surface.0 && rect.y.saturating_add(rect.h) <= surface.1
}

/// What a frame's pass clears to and what it redraws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PassRequest {
    pub clear: Rgba,
    pub plan: PassPlan,
}

/// The state of partial redraw.
#[cfg(any(test, feature = "lab"))]
pub(super) struct PartialRedraw {
    tracker: DamageTracker,
    /// Null in tests.
    load_pass: vk::RenderPass,
    /// [`FrameReport::damage_pixels`](crate::report::FrameReport::damage_pixels).
    redrawn_pixels: u64,
    idle: IdleGap,
}

#[cfg(any(test, feature = "lab"))]
impl PartialRedraw {
    /// # Safety
    /// `d` is valid and outlives the pass, which [`Self::destroy`] destroys.
    pub(super) unsafe fn new(d: &ash::Device, format: vk::Format) -> Result<Self, RenderError> {
        // SAFETY: valid device (caller).
        let load_pass = unsafe { create_pass(d, load_attachment(format)) }?;
        Ok(Self {
            tracker: DamageTracker::new(),
            load_pass,
            redrawn_pixels: 0,
            idle: IdleGap::default(),
        })
    }

    /// Without a device object.
    #[cfg(test)]
    pub(super) fn bare() -> Self {
        Self {
            tracker: DamageTracker::new(),
            load_pass: vk::RenderPass::null(),
            redrawn_pixels: 0,
            idle: IdleGap::default(),
        }
    }

    /// A frame starts at `now`. After a rest the tracker hashes again at once, so a small change
    /// after a fling is redrawn in its region.
    pub(super) fn note_frame_start(&mut self, now: Instant) {
        if self.idle.frame_follows_rest(now) {
            self.tracker.end_skip();
        }
    }

    /// Notes the pass of the app's frame for the report.
    pub(super) fn note_redrawn(&mut self, commands: &PassCommands) {
        self.redrawn_pixels = commands.redrawn_pixels();
    }

    pub(super) fn redrawn_pixels(&self) -> u64 {
        self.redrawn_pixels
    }

    pub(super) fn load_pass(&self) -> vk::RenderPass {
        self.load_pass
    }

    pub(super) fn tracking(&mut self, facts: FrameFacts) -> Tracking<'_> {
        (&mut self.tracker, facts)
    }

    /// What the tracker needs to know about the next frame. `None` for a frame of the retention
    /// check (`app_frame` is false), which the tracker cannot compare. Its image is unknown
    /// afterwards.
    pub(super) fn frame_facts(
        &mut self,
        app_frame: bool,
        surface: Size,
        clear: Rgba,
        uploaded: bool,
    ) -> Option<FrameFacts> {
        if !app_frame {
            self.fail();
            return None;
        }
        Some(FrameFacts {
            surface,
            clear,
            atlas_uploaded: uploaded,
        })
    }

    /// Adds the glass surfaces that show a changed pixel to the frame's damage. Call it before
    /// [`Self::plan`].
    pub(super) fn grow(&mut self, glass: GlassForm<'_>) {
        self.tracker
            .grow_pending(|damage| glass.grow_damage(damage));
    }

    /// What `image` has to redraw to show the frame just hashed.
    pub(super) fn plan(&self, history: &ImageHistory, image: u32) -> PassPlan {
        PassPlan::of(self.tracker.region_for_image(history.last_drawn(image)))
    }

    /// What this frame alone changed, for an incremental present. `None` when no frame is pending.
    pub(super) fn frame_damage(&self) -> Option<Damage> {
        self.tracker.frame_damage()
    }

    /// The frame was presented in `image`. Without a pending frame the image becomes unknown.
    pub(super) fn commit(&mut self, history: &mut ImageHistory, image: u32) {
        history.set(image, self.tracker.commit());
    }

    /// The frame was not presented or not hashed, so the next one is drawn in full.
    pub(super) fn fail(&mut self) {
        self.tracker.frame_failed();
    }

    /// Wipes the hashes, so the next frame is drawn in full. For a purge, and for a change of
    /// pipelines, which changes pixels the hashes do not show.
    pub(super) fn purge(&mut self) {
        self.tracker.purge();
    }

    /// A swapchain with `images` images was made, 0 for none. Returns its history, and whether it
    /// has more images than the damage history covers.
    pub(super) fn new_swapchain(&mut self, images: usize) -> (ImageHistory, bool) {
        let short = self.tracker.new_swapchain(images);
        (ImageHistory::new(images), short)
    }

    #[cfg(test)]
    pub(super) fn committed(&self) -> u64 {
        self.tracker.committed()
    }

    /// # Safety
    /// `d` made the pass, and no submission that uses it is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract.
        unsafe { d.destroy_render_pass(self.load_pass, None) };
        self.load_pass = vk::RenderPass::null();
    }
}

/// The render pass of a frame and what it draws into.
pub(super) struct PassTarget {
    pub render_pass: vk::RenderPass,
    pub framebuffer: vk::Framebuffer,
    /// The image of `framebuffer`.
    #[cfg(any(test, feature = "lab"))]
    pub image: vk::Image,
}

/// A surface side is at most 16,384 pixels, so the conversion is exact.
pub(super) fn rect2d(rect: &PixelRect) -> vk::Rect2D {
    let signed = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    vk::Rect2D {
        offset: vk::Offset2D {
            x: signed(rect.x),
            y: signed(rect.y),
        },
        extent: vk::Extent2D {
            width: rect.w,
            height: rect.h,
        },
    }
}

/// Records the barrier, the start of the pass and the clear of its region. The caller sets the
/// viewport and the scissor.
///
/// # Safety
/// `cmd` is recording outside a render pass. `target` is the swapchain image acquired for this
/// frame, with its framebuffer, and the submit waits for the acquire semaphore at
/// `COLOR_ATTACHMENT_OUTPUT`. A pass that loads gets a pass of [`load_attachment`], and the image
/// is in the layout its barrier starts from, or in `COLOR_ATTACHMENT_OPTIMAL` without one. The
/// areas of `commands` lie inside the framebuffer.
pub(super) unsafe fn begin_pass(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    target: &PassTarget,
    commands: &PassCommands,
    clear: Rgba,
) {
    let clear_value = vk::ClearValue {
        color: vk::ClearColorValue {
            float32: to_linear_premul(clear),
        },
    };
    let clear_values = [clear_value];
    let begin = vk::RenderPassBeginInfo::default()
        .render_pass(target.render_pass)
        .framebuffer(target.framebuffer)
        .render_area(rect2d(&commands.area))
        .clear_values(&clear_values);
    // SAFETY: this function's contract. The barrier starts at `COLOR_ATTACHMENT_OUTPUT`, where the
    // submit waits for the acquire, so it runs after it. The pass's external dependency then chains
    // from the same stage. The clear rectangle is the render area.
    unsafe {
        #[cfg(any(test, feature = "lab"))]
        if let Some((from, to)) = commands.barrier {
            record_image_barrier(d, cmd, target.image, from, to);
        }
        d.cmd_begin_render_pass(cmd, &begin, vk::SubpassContents::INLINE);
        #[cfg(any(test, feature = "lab"))]
        if let Some(rect) = &commands.clear {
            let attachment = vk::ClearAttachment {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                color_attachment: 0,
                clear_value,
            };
            let area = vk::ClearRect {
                rect: rect2d(rect),
                base_array_layer: 0,
                layer_count: 1,
            };
            d.cmd_clear_attachments(cmd, &[attachment], &[area]);
        }
    }
}

/// [`begin_pass`], then the viewport over the whole `extent` and the scissor. Returns the viewport.
///
/// # Safety
/// As [`begin_pass`], and `extent` is the framebuffer's.
pub(super) unsafe fn begin_pass_with_state(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    target: &PassTarget,
    commands: &PassCommands,
    (clear, extent): (Rgba, vk::Extent2D),
) -> vk::Viewport {
    let viewport = full_viewport(extent);
    // SAFETY: this function's contract.
    unsafe {
        begin_pass(d, cmd, target, commands, clear);
        d.cmd_set_viewport(cmd, 0, &[viewport]);
        d.cmd_set_scissor(cmd, 0, &[rect2d(&commands.scissor)]);
    }
    viewport
}

#[cfg(test)]
mod tests;
