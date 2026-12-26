//! Partial redraw in the Vulkan backend: a frame redraws only the region
//! that changed since its swapchain image was last drawn, with a render pass that loads the
//! image instead of clearing it. The choice, the pass plan and the history are pure and tested
//! without a device; the Vulkan calls that carry the plan out are in [`begin_pass`].
//!
//! **The lab's.** All of it is part of a build with the crate's `lab` feature only, but the pass that
//! clears and the types a frame's pass is recorded with, which every build uses.
//!
//! **Off means off.** The path exists only when [`partial_redraw_choice`] says so: the stage on
//! with the lab override allowed, and no other config. Otherwise the backend has no
//! [`PartialRedraw`], hashes nothing, makes no second render pass and records the commands it
//! always recorded. The incremental present is a choice of its own
//! ([`incremental_present_choice`]): only the lab's `present` key turns it on, with the path on,
//! so with the path on and no key a present still carries no region. The per-frame cost with the
//! path off is a few `Option` tests in
//! `frame.rs`, the two hooks of `FrameOps` (each an `Option` test in
//! `Draw`), one [`PassCommands`] value built for the clearing pass, and, in the frame loop, the
//! `present_region` call of `Draw::present` (an `Option` lookup, a small copy and the test of the
//! device extension, which is off too), two small stack values that no present chains, and the
//! `PresentSignal` update in `Draw::acquire` and `Draw::present`.
//!
//! **One tracker for each backend.** [`PartialRedraw`] owns the one [`DamageTracker`]. A frame
//! the app draws is packed with it (`pack_with` hashes each instance as it writes it); the
//! acquired image's region is the union of the damage of every frame since the image was last
//! drawn ([`DamageTracker::region_for_image`]). The frame number each image was last drawn with
//! is in [`ImageHistory`], which the [`Swapchain`](super::swapchain::Swapchain) holds, so a new
//! swapchain starts with every image unknown ([`PartialRedraw::new_swapchain`], which also
//! tells the tracker; it runs for the first swapchain too).
//!
//! **One rule makes the loaded pixels sound.** An image gets a frame number only when a present
//! of the frame drawn into it went through ([`PartialRedraw::commit`]); `commit` gives `None`
//! when no frame is pending. So an image that can take a region was presented, and holds
//! `PRESENT_SRC_KHR` with the pixels of that frame when it is acquired again. An image never
//! presented, or last drawn by a frame that did not come from the app (the retention check's
//! marker), is unknown: it takes full damage and the pass that clears from `UNDEFINED`. A frame
//! that fails after it was hashed ([`PartialRedraw::fail`]) joins no history, and the next frame
//! is full damage.
//!
//! **The two passes.** Full damage records the production pass, which clears the whole surface
//! by its load operation. A region records a second pass, which loads. It is made from
//! `AttachmentPlan::colour_loaded`: the production pass's attachment, but with `LOAD` and
//! `COLOR_ATTACHMENT_OPTIMAL` as its initial layout, and the production pass's external
//! dependency byte for byte, so that every pipeline and framebuffer of the production pass is
//! compatible with it. Its reads are made visible by an image barrier before the pass
//! (`BEFORE_LOAD_PASS`), not by its dependency. The render area and the scissor are the region's
//! bounding box, the viewport and the push constants stay the whole surface (so every pixel is
//! shaded as in a full frame), and every batch is still issued (but see the empty region
//! below). A `LOAD` keeps the old pixels, and the clear-colour rule drops a background quad
//! drawn in the clear colour, so the pass clears the colour over the whole box
//! (`cmd_clear_attachments`) before the batches: clearing only the region's rectangles while
//! drawing the whole box would blend twice in the gaps between the rectangles.
//!
//! A region with no pixel (nothing changed since the image was drawn) cannot be a render area of
//! no pixels: the pass then loads one pixel, with the barrier before it, and clears and draws
//! nothing, so the image stays as it is.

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

/// Reported once when the render pass that loads could not be made: the backend draws every
/// frame in full, as with the path off.
#[cfg(any(test, feature = "lab"))]
pub(super) const WARN_PARTIAL_UNAVAILABLE: &str = "PartialRedrawUnavailable";

/// Noted once for a swapchain of more images than the damage history reaches back
/// (`MAX_DAMAGE_FRAMES`): every frame of it is drawn in full.
#[cfg(any(test, feature = "lab"))]
pub(super) const WARN_DAMAGE_HISTORY_SHORT: &str = "DamageHistoryShort";

/// The time between two frame starts, in ns, from which the second frame follows a rest: the
/// screen was still, so a skip run of the damage tracker (frames that change the whole surface)
/// is over. 50 ms is 3 frames at 60 Hz and 6 at 120 Hz, longer than any frame of a fling and
/// shorter than the step of any animation that matters (a caret blinks at 500 ms). A frame
/// that is late by this much ends a skip run it need not have: the cost is one probe (at least
/// two hashed frames).
#[cfg(any(test, feature = "lab"))]
pub(super) const MIN_IDLE_GAP_NS: i64 = 50_000_000;

/// The start of the last frame, to tell when a frame follows a rest.
#[cfg(any(test, feature = "lab"))]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct IdleGap {
    last: Option<Instant>,
}

#[cfg(any(test, feature = "lab"))]
impl IdleGap {
    /// Notes a frame starting at `now`; true when it starts [`MIN_IDLE_GAP_NS`] or more after
    /// the frame before it. The first frame follows no rest.
    pub(super) fn frame_follows_rest(&mut self, now: Instant) -> bool {
        let rest = self.last.is_some_and(|last| {
            let gap = now.saturating_duration_since(last);
            i64::try_from(gap.as_nanos()).unwrap_or(i64::MAX) >= MIN_IDLE_GAP_NS
        });
        self.last = Some(now);
        rest
    }
}

/// The area of a pass whose region holds no pixel.
#[cfg(any(test, feature = "lab"))]
const ONE_PIXEL: PixelRect = PixelRect {
    x: 0,
    y: 0,
    w: 1,
    h: 1,
};

/// Whether the backend records partial redraw: the stage is on and the config allows the lab
/// override. The path draws over pixels the swapchain image kept from an earlier frame, and the
/// retention check asks device by device whether it does (D-RENDER-20), so while the stage is in
/// its Lab state only the lab turns it on: the config's own `On` without the override is
/// ignored.
#[cfg(any(test, feature = "lab"))]
pub(super) fn partial_redraw_choice(config: &RendererConfig) -> bool {
    config.allows_lab_override() && config.is_stage_on(RendererStage::PartialRedraw)
}

/// Whether the backend asks for `VK_KHR_incremental_present`, which lets a present carry the
/// frame's change: the config asked for it (`with_incremental_present`, the lab property's
/// `present=1`), the lab override is allowed, and partial redraw is on ([`partial_redraw_choice`]).
/// The device must also list the extension (`incremental_present_available`). It is a lab check
/// of what the compositor receives and not a production switch: the rectangles are in the image's
/// own coordinates, whether the compositor reads them in that space after a rotation is not
/// confirmed on a device, and a wrong region leaves stale pixels. So the stage alone, and the key
/// without the override, turn nothing on.
#[cfg(any(test, feature = "lab"))]
pub(super) fn incremental_present_choice(config: &RendererConfig) -> bool {
    config.incremental_present_asked() && partial_redraw_choice(config)
}

/// Whether the backend counts one `RendererStageNeeds` warning for incremental present: the lab
/// asked for it and may ask, but partial redraw is not on, which the present's rectangles need.
#[cfg(any(test, feature = "lab"))]
pub(super) fn incremental_present_needs_partial_redraw(config: &RendererConfig) -> bool {
    config.incremental_present_asked()
        && config.allows_lab_override()
        && !partial_redraw_choice(config)
}

/// The `damage_pixels` of a frame report: the pixels the last app frame redrew, or `None` with
/// partial redraw off.
#[cfg(any(test, feature = "lab"))]
pub(super) fn damage_pixels_of(partial: Option<&PartialRedraw>) -> Option<u64> {
    partial.map(PartialRedraw::redrawn_pixels)
}

/// The attachment of the pass that loads: the production pass's, keeping what the image holds.
/// Its dependency is the production pass's ([`AttachmentPlan::dependency`]).
#[cfg(any(test, feature = "lab"))]
pub(super) fn load_attachment(format: vk::Format) -> AttachmentPlan {
    AttachmentPlan::colour_loaded(format)
}

/// The frame number each swapchain image was last drawn with, from the damage tracker's
/// [`DamageTracker::commit`]. Made for a swapchain's image count, so a new swapchain starts with
/// every image unknown. The default holds no image, and every image reads as unknown.
#[cfg(any(test, feature = "lab"))]
#[derive(Clone, Debug, Default)]
pub(crate) struct ImageHistory {
    drawn: Vec<Option<u64>>,
}

#[cfg(any(test, feature = "lab"))]
impl ImageHistory {
    /// A history for a swapchain of `images` images, none drawn.
    pub(super) fn new(images: usize) -> Self {
        Self {
            drawn: vec![None; images],
        }
    }

    /// The frame number `image` was last drawn with; `None` when it was never presented or the
    /// swapchain has no such image.
    pub(super) fn last_drawn(&self, image: u32) -> Option<u64> {
        self.drawn.get(image as usize).copied().flatten()
    }

    /// Records the frame `image` was drawn with. An index the swapchain does not have is
    /// ignored.
    pub(super) fn set(&mut self, image: u32, frame: Option<u64>) {
        if let Some(slot) = self.drawn.get_mut(image as usize) {
            *slot = frame;
        }
    }
}

/// How one frame's render pass is recorded, as plain values: which pass, the barrier before it,
/// its render area and scissor, and the colour clear inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PassCommands {
    /// Whether the pass loads; false for the production pass, which clears by its load operation.
    #[cfg(any(test, feature = "lab"))]
    pub load: bool,
    /// The image barrier recorded before the pass, as the uses it moves the image between.
    #[cfg(any(test, feature = "lab"))]
    pub barrier: Option<(ImageUse, ImageUse)>,
    /// The render area.
    pub area: PixelRect,
    /// The scissor.
    pub scissor: PixelRect,
    /// The rectangle `cmd_clear_attachments` clears with the frame's clear colour, right after
    /// the pass begins.
    #[cfg(any(test, feature = "lab"))]
    pub clear: Option<PixelRect>,
    /// Whether the frame's batches are recorded. False for a pass that only keeps what the image
    /// holds: the look check's held frame, and a region with no pixel.
    pub draws: bool,
}

impl PassCommands {
    /// The commands for `plan` on a surface of `surface` pixels. A box that does not fit the
    /// surface is a clear: the render area would reach past the framebuffer. A region with no
    /// pixel (nothing changed since the image was drawn) cannot be a render area of no pixels:
    /// the pass loads one pixel, clears nothing and draws no batch, so the image stays as it is.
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

    /// The pixels this pass shades: its render area when it records the batches, 0 when it only
    /// keeps what the image holds (the held frame, a region with no pixel).
    #[cfg(any(test, feature = "lab"))]
    pub(super) fn redrawn_pixels(&self) -> u64 {
        if self.draws {
            u64::from(self.area.w) * u64::from(self.area.h)
        } else {
            0
        }
    }

    /// The production pass over a surface of `surface` pixels.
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

    /// The look check's held frame: the pass that loads with one pixel as its area, no clear, no
    /// batch and no barrier (the retention check records its own before the pass).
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

/// The render pass and the commands of a frame whose plan is `plan` on a surface of `surface`
/// pixels: the production pass, which clears, unless the lab has another ([`lab_pass`]).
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

/// [`choose_pass`] with the lab's passes: `hold` is the look check's pass for its held frame,
/// `production` the pass that clears, and `load` the pass that loads, which exists only with
/// partial redraw on. Every plan that cannot be carried out is a clear with the production pass: a
/// load plan without a loading pass, and a box that does not fit. The pass and the commands always
/// agree: the loading pass goes only with commands that load.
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
    /// The look check's pass, for its held frame.
    #[cfg(any(test, feature = "lab"))]
    pub hold: Option<vk::RenderPass>,
    /// The production pass, which clears.
    pub production: vk::RenderPass,
    /// The pass that loads, with partial redraw on.
    #[cfg(any(test, feature = "lab"))]
    pub load: Option<vk::RenderPass>,
}

/// Whether `rect` lies inside a surface of `surface` pixels.
#[cfg(any(test, feature = "lab"))]
fn fits(rect: &PixelRect, surface: (u32, u32)) -> bool {
    rect.x.saturating_add(rect.w) <= surface.0 && rect.y.saturating_add(rect.h) <= surface.1
}

/// What a frame's pass is for: the colour it clears to and what it redraws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PassRequest {
    pub clear: Rgba,
    pub plan: PassPlan,
}

/// The backend's partial redraw state: the one damage tracker and the render pass that loads.
#[cfg(any(test, feature = "lab"))]
pub(super) struct PartialRedraw {
    tracker: DamageTracker,
    /// The pass of [`load_attachment`]; null where no device made one (the tests').
    load_pass: vk::RenderPass,
    /// The pixels the last app frame's pass shaded (`FrameReport::damage_pixels`); 0 before the
    /// first frame. A number, never a pixel.
    redrawn_pixels: u64,
    /// When the last frame started, for the rest that ends a skip run.
    idle: IdleGap,
}

#[cfg(any(test, feature = "lab"))]
impl PartialRedraw {
    /// The state for a backend whose swapchain format is `format`.
    ///
    /// # Safety
    /// `d` is a valid device, and the pass is destroyed with [`Self::destroy`] before it goes.
    pub(super) unsafe fn new(d: &ash::Device, format: vk::Format) -> Result<Self, RenderError> {
        // SAFETY: the device is valid (caller); the plan is the swapchain's attachment that
        // loads, with the production dependency.
        let load_pass = unsafe { create_pass(d, load_attachment(format)) }?;
        Ok(Self {
            tracker: DamageTracker::new(),
            load_pass,
            redrawn_pixels: 0,
            idle: IdleGap::default(),
        })
    }

    /// A state with no device object, for the tests of what is pure in it.
    #[cfg(test)]
    pub(super) fn bare() -> Self {
        Self {
            tracker: DamageTracker::new(),
            load_pass: vk::RenderPass::null(),
            redrawn_pixels: 0,
            idle: IdleGap::default(),
        }
    }

    /// A frame starts at `now`. After a rest (the frame before it started [`MIN_IDLE_GAP_NS`]
    /// or more ago) the tracker's skip run ends, so a small change after a fling is hashed and
    /// redrawn in its region at once, however long the run was.
    pub(super) fn note_frame_start(&mut self, now: Instant) {
        if self.idle.frame_follows_rest(now) {
            self.tracker.end_skip();
        }
    }

    /// Notes the pass of the app frame just recorded, for the frame report.
    pub(super) fn note_redrawn(&mut self, commands: &PassCommands) {
        self.redrawn_pixels = commands.redrawn_pixels();
    }

    /// The pixels the last app frame's pass shaded.
    pub(super) fn redrawn_pixels(&self) -> u64 {
        self.redrawn_pixels
    }

    /// The render pass that loads.
    pub(super) fn load_pass(&self) -> vk::RenderPass {
        self.load_pass
    }

    /// What the packer needs to hash the frame with `facts`.
    pub(super) fn tracking(&mut self, facts: FrameFacts) -> Tracking<'_> {
        (&mut self.tracker, facts)
    }

    /// What the tracker needs to know about a frame about to be packed on a surface of `surface`
    /// pixels, cleared to `clear`, with `uploaded` saying whether an atlas upload is part of it.
    /// A frame that is not the app's (`app_frame` false: the retention check's marker, filler,
    /// copy or held frame) draws into its image without the tracker: it gets `None`, and the
    /// tracker is told the frame is not one it can compare against ([`Self::fail`]); its image
    /// becomes unknown when the frame is presented ([`Self::commit`]).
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

    /// Grows what the frame just hashed changes by the pixels of each glass surface that shows a changed
    /// one. It comes before [`Self::plan`], whose bound on a region then holds the grown one. Nothing when
    /// the frame was not hashed.
    pub(super) fn grow(&mut self, glass: GlassForm<'_>) {
        self.tracker
            .grow_pending(|damage| glass.grow_damage(damage));
    }

    /// What `image` redraws to show the frame just hashed: full damage for an image never
    /// presented, the union of the damage since its frame otherwise.
    pub(super) fn plan(&self, history: &ImageHistory, image: u32) -> PassPlan {
        PassPlan::of(self.tracker.region_for_image(history.last_drawn(image)))
    }

    /// What an incremental present passes for the frame just hashed: the frame's own change, not
    /// the union its image redraws ([`DamageTracker::frame_damage`]). Read while the frame is
    /// pending, before [`Self::commit`]; `None` with no frame pending.
    pub(super) fn frame_damage(&self) -> Option<Damage> {
        self.tracker.frame_damage()
    }

    /// The frame just hashed was presented into `image`: it joins the history, and `image` keeps
    /// its number. With no frame pending (a frame that did not come from the app, or one that
    /// failed) the image becomes unknown.
    pub(super) fn commit(&mut self, history: &mut ImageHistory, image: u32) {
        history.set(image, self.tracker.commit());
    }

    /// The frame was not presented, or it did not come from the app and drew into its image
    /// without the tracker: it joins no history, and the next frame is full damage.
    pub(super) fn fail(&mut self) {
        self.tracker.frame_failed();
    }

    /// The screen's content must not stay in memory (a purge), or the pixels are no longer what
    /// the hashes describe (the pipelines changed): the hashes are wiped and the next frame is
    /// full damage.
    pub(super) fn purge(&mut self) {
        self.tracker.purge();
    }

    /// A swapchain of `images` images was made (`0` for none): the tracker forgets its frames,
    /// and the swapchain gets a history of unknown images. Also whether the swapchain has more
    /// images than the damage history reaches back, for the caller's one
    /// [`WARN_DAMAGE_HISTORY_SHORT`].
    pub(super) fn new_swapchain(&mut self, images: usize) -> (ImageHistory, bool) {
        let short = self.tracker.new_swapchain(images);
        (ImageHistory::new(images), short)
    }

    /// The frames committed so far.
    #[cfg(test)]
    pub(super) fn committed(&self) -> u64 {
        self.tracker.committed()
    }

    /// Destroys the pass that loads.
    ///
    /// # Safety
    /// `d` is the device it was made on, and no submission that uses it is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: nothing is pending (caller); a null handle is ignored.
        unsafe { d.destroy_render_pass(self.load_pass, None) };
        self.load_pass = vk::RenderPass::null();
    }
}

/// The render pass of a frame and the framebuffer and image it draws into.
pub(super) struct PassTarget {
    pub render_pass: vk::RenderPass,
    pub framebuffer: vk::Framebuffer,
    /// The acquired swapchain image `framebuffer` was made for.
    #[cfg(any(test, feature = "lab"))]
    pub image: vk::Image,
}

/// `rect` as a Vulkan rectangle. A surface side is at most 16,384 pixels, so the conversion is
/// exact; the saturation only guards a caller that skipped that bound.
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

/// Records `commands` into `cmd`: the barrier, the pass with its render area, and the colour clear
/// of the region. The caller sets the viewport and then the scissor (`commands.scissor`), as a
/// frame always did: the clearing pass records begin, viewport, scissor and nothing else.
///
/// # Safety
/// `cmd` is recording outside a render pass. `target.image` is the swapchain image that was
/// acquired for this frame, whose submit waits for the acquire semaphore at
/// `COLOR_ATTACHMENT_OUTPUT`, and `target.framebuffer` was made for it. The image holds the layout
/// the first use names: `PRESENT_SRC_KHR` for the barrier of a loading pass, because only an image
/// that a present went through gets a region ([`PartialRedraw::commit`]), and any layout for the
/// pass that clears, which starts from `UNDEFINED`; for the look check's held frame (no barrier
/// in `commands`) the retention check recorded its own barrier, which left the image in
/// `COLOR_ATTACHMENT_OPTIMAL`.
/// `target.render_pass` is the production pass or a pass of [`load_attachment`], which loads
/// exactly when `commands.load` is set, and the areas of `commands` lie inside the framebuffer
/// ([`PassCommands::of`] checked).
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
    // SAFETY: the caller's duties. The barrier's source stage is `COLOR_ATTACHMENT_OUTPUT` with no
    // source access, the stage the submit waits at for the acquire semaphore, so it runs after
    // the acquire; it moves the image from `PRESENT_SRC_KHR`, the layout it holds, to
    // `COLOR_ATTACHMENT_OPTIMAL`, the loading pass's initial layout, and grants the colour read
    // the load needs. The pass's external dependency (the production one) then chains from the
    // same stage. The clear rectangle is the render area, which `cmd_clear_attachments` accepts
    // inside a pass, and attachment 0 is the pass's one colour attachment.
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

/// [`begin_pass`], then the viewport (the whole `extent`, in every case) and the scissor
/// (`commands.scissor`) a frame's pass is recorded with. Gives the viewport, which the batches'
/// push constants read. The frame's own pass and the partial check's rotation pass both begin
/// this way.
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
    // SAFETY: the caller's duties are `begin_pass`'s; the pass is begun first, so `cmd` records
    // inside it when the viewport and the scissor are set.
    unsafe {
        begin_pass(d, cmd, target, commands, clear);
        d.cmd_set_viewport(cmd, 0, &[viewport]);
        d.cmd_set_scissor(cmd, 0, &[rect2d(&commands.scissor)]);
    }
    viewport
}

#[cfg(test)]
mod tests;
