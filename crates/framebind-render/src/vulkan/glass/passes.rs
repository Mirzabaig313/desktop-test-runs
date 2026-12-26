//! Carrying out the glass plan's steps: for each layer that is not reused, two render passes for each row
//! of strips of a surface's page, one that draws the strips on the page and one that shrinks them into the
//! surface's place; then one render pass for each pass of the blur, over the places of the surfaces that
//! need what it writes.
//!
//! **What a pass loads and stores.** Each stores its attachment, since the next one or the composite samples
//! it at other pixels than its own, which no attachment kept in tile memory can give: so no image here is a
//! transient one. A pass that writes a level whole ([`Start::Replace`]) starts from `UNDEFINED` and clears,
//! which a tile-based GPU does for nothing and which leaves no earlier frame's pixels outside the places.
//! Two passes keep what is there: a shrink after a layer's first ([`Start::Keep`]), which loads, and a pass
//! over the page, which clears its render area alone. Each has a render area of the pixels it draws on, on
//! whole tiles ([`TILE_PX`]): the page's strips, or the surface's place. So a small surface on a page made
//! for a larger one clears and stores its own pixels, with no tile loaded for its other half, and a shrink
//! loads and stores no other surface's place. What lies past it is zero or an earlier pass's, which no shrink
//! reads: each is held to its surface's reach inside its strip.
//!
//! **Order.** Each pass has two external dependencies ([`dependencies`]): it waits for every earlier read and
//! write of its image, those of the frame in flight before this one among them, and its writes are visible to
//! every later read. With one layout between passes (`image.rs`) no other barrier is needed.

use ash::vk;
use bytemuck::bytes_of;

use super::super::device::Gpu;
use super::super::frame::full_viewport;
use super::super::partial::rect2d;
use super::super::pictures::{PictureSlots, SlotTexture};
use super::super::pipelines::AttachmentPlan;
use super::super::vk_err;
use super::image::{DRAWN_FORMAT, GlassImage, LEVEL_FORMAT, REST_LAYOUT};
use super::pipelines::GlassPipelines;
use super::targets::{LayerTarget, PageTarget};
use crate::backend::{Atlas, RenderError, TextureSlot};
use crate::clip::PixelRect;
use crate::color::{Rgba, to_linear_premul};
use crate::draw_plan::glass::{
    BlurParams, GlassPlan, GlassStep, GlassSurface, MAX_GLASS_LAYERS, PageStrip,
};
use crate::geometry::Size;
use crate::glass::{Pass, level_region, rung_level};
use crate::pack::{Packed, SceneArray};
use crate::pipelines::PushBlock;
use crate::scene::{Kind, kind_index};

/// The refusal of a step whose layer, surface, strip or order the plan never gives, and of steps with no
/// page to draw them on.
pub(super) const BAD_STEP: RenderError = RenderError::Unsupported("vulkan glass step");

/// The side of the largest tile a phone's GPU draws in, in pixels: the render area of a pass that keeps what
/// lies past it has edges that are multiples of it. The sides of a page and of a target are multiples of twice it
/// ([`TARGET_STEP_PX`](crate::draw_plan::glass::TARGET_STEP_PX)).
const TILE_PX: u32 = 64;

const _: () = assert!(crate::draw_plan::glass::TARGET_STEP_PX.is_multiple_of(TILE_PX));

/// What a pass does with what its image holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Start {
    /// It clears the whole of it: the old content is not looked at.
    Replace,
    /// It clears its render area and keeps the rest.
    ClearArea,
    /// It keeps all of it.
    Keep,
}

/// The one attachment of a pass that writes an image of `format`: it is stored, and ends in the layout the
/// next pass samples it in.
pub(super) fn attachment(format: vk::Format, start: Start) -> AttachmentPlan {
    let written = AttachmentPlan::colour(format, REST_LAYOUT);
    match start {
        Start::Replace => written,
        Start::ClearArea => AttachmentPlan {
            initial_layout: REST_LAYOUT,
            ..written
        },
        Start::Keep => AttachmentPlan {
            initial_layout: REST_LAYOUT,
            load_op: vk::AttachmentLoadOp::LOAD,
            ..written
        },
    }
}

/// The external dependencies of every pass, the same for all, which render pass compatibility asks for.
/// Before it: every earlier pass that wrote the image, in this frame or the one in flight before it, and
/// every earlier fragment shader that samples it, which the attachment stage of its own draw follows. After it: every later fragment shader reads what it
/// wrote.
pub(super) fn dependencies() -> [vk::SubpassDependency; 2] {
    let written = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
    let sampled = vk::PipelineStageFlags::FRAGMENT_SHADER;
    [
        vk::SubpassDependency {
            src_subpass: vk::SUBPASS_EXTERNAL,
            dst_subpass: 0,
            src_stage_mask: written,
            dst_stage_mask: written,
            // A read before a write needs the order alone.
            src_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_READ
                | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            dependency_flags: vk::DependencyFlags::empty(),
        },
        vk::SubpassDependency {
            src_subpass: 0,
            dst_subpass: vk::SUBPASS_EXTERNAL,
            src_stage_mask: written,
            dst_stage_mask: sampled,
            src_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            dst_access_mask: vk::AccessFlags::SHADER_READ,
            dependency_flags: vk::DependencyFlags::empty(),
        },
    ]
}

/// The render passes of the glass.
pub(super) struct RenderPasses {
    /// Over the page, through its view that blends in linear light ([`Start::ClearArea`]).
    page: vk::RenderPass,
    /// Over any mip level, whole ([`Start::Replace`]).
    level: vk::RenderPass,
    /// Over a level that holds an earlier shrink's texels ([`Start::Keep`]).
    keep: vk::RenderPass,
}

impl RenderPasses {
    /// # Safety
    /// `d` is valid.
    pub(super) unsafe fn new(d: &ash::Device) -> Result<RenderPasses, RenderError> {
        let mut passes = RenderPasses {
            page: vk::RenderPass::null(),
            level: vk::RenderPass::null(),
            keep: vk::RenderPass::null(),
        };
        let made = [
            (&mut passes.page, DRAWN_FORMAT, Start::ClearArea),
            (&mut passes.level, LEVEL_FORMAT, Start::Replace),
            (&mut passes.keep, LEVEL_FORMAT, Start::Keep),
        ]
        .into_iter()
        .try_for_each(|(pass, format, start)| {
            // SAFETY: valid device (caller).
            *pass = unsafe { create_pass(d, attachment(format, start)) }?;
            Ok(())
        });
        match made {
            Ok(()) => Ok(passes),
            Err(e) => {
                // SAFETY: nothing was recorded with them.
                unsafe { passes.destroy(d) };
                Err(e)
            }
        }
    }

    /// The pass over the page.
    pub(super) fn page(&self) -> vk::RenderPass {
        self.page
    }

    /// The pass over a mip level. One that keeps its texels is compatible with it, so what is made for this
    /// one draws in both.
    pub(super) fn level(&self) -> vk::RenderPass {
        self.level
    }

    /// # Safety
    /// `d` made the passes, and no submission that uses one is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        for pass in [&mut self.page, &mut self.level, &mut self.keep] {
            // SAFETY: the caller's duty; a null handle is ignored.
            unsafe { d.destroy_render_pass(*pass, None) };
            *pass = vk::RenderPass::null();
        }
    }
}

/// # Safety
/// `d` is valid.
unsafe fn create_pass(
    d: &ash::Device,
    plan: AttachmentPlan,
) -> Result<vk::RenderPass, RenderError> {
    let attachments = [plan.description()];
    let colour = [vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    }];
    let subpasses = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&colour)];
    let dependencies = dependencies();
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(&subpasses)
        .dependencies(&dependencies);
    // SAFETY: valid device (caller); the arrays outlive the call.
    unsafe { d.create_render_pass(&info, None) }.map_err(vk_err)
}

/// Where a pass draws: its framebuffer, how much of it the viewport maps to, from its corner, the pixels the
/// pass loads or clears and stores, and what they are cleared to.
struct Area {
    framebuffer: vk::Framebuffer,
    viewport: Size,
    covered: PixelRect,
    clear: Rgba,
}

impl Area {
    /// The first `size` pixels of `framebuffer`, all covered.
    fn first(framebuffer: vk::Framebuffer, size: Size, clear: Rgba) -> Area {
        Area {
            framebuffer,
            viewport: size,
            covered: whole(size),
            clear,
        }
    }
}

/// Every pixel of `size`.
fn whole(size: Size) -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        w: size.w,
        h: size.h,
    }
}

/// Begins `pass` in `cmd` over `area`, with the viewport set to its own and the scissor to what it covers.
///
/// # Safety
/// `cmd` is recording outside a render pass; the framebuffer is of a pass compatible with `pass` and holds
/// what `area` covers; its image is in [`REST_LAYOUT`] when `cmd` gets there, or in any layout for the pass
/// that replaces it.
unsafe fn begin(d: &ash::Device, cmd: vk::CommandBuffer, pass: vk::RenderPass, area: &Area) {
    let clear = [vk::ClearValue {
        color: vk::ClearColorValue {
            float32: to_linear_premul(area.clear),
        },
    }];
    let extent = vk::Extent2D {
        width: area.viewport.w,
        height: area.viewport.h,
    };
    let covered = [rect2d(&area.covered)];
    let info = vk::RenderPassBeginInfo::default()
        .render_pass(pass)
        .framebuffer(area.framebuffer)
        .render_area(covered[0])
        .clear_values(&clear);
    // SAFETY: the caller's duties; the pass is begun first, so the viewport and the scissor are set in it.
    unsafe {
        d.cmd_begin_render_pass(cmd, &info, vk::SubpassContents::INLINE);
        d.cmd_set_viewport(cmd, 0, &[full_viewport(extent)]);
        d.cmd_set_scissor(cmd, 0, &covered);
    }
}

/// Records the zeroing of every mip level of `image`, whatever it holds: a new image's before its first
/// read, and an old one's before its memory goes.
///
/// # Safety
/// `cmd` is recording outside a render pass on the device of `image` and `passes`.
pub(super) unsafe fn record_zeroes(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    passes: &RenderPasses,
    image: &GlassImage,
) {
    let plan = image.plan();
    for mip in 0..plan.mips {
        let area = Area::first(image.framebuffer(mip), plan.mip_size(mip), NOTHING);
        // SAFETY: the caller's duties; the framebuffer was made for the level pass with the mip level's
        // size, and that pass starts from `UNDEFINED`, right for any layout.
        unsafe {
            begin(d, cmd, passes.level, &area);
            d.cmd_end_render_pass(cmd);
        }
    }
}

/// No colour.
const NOTHING: Rgba = Rgba(0, 0, 0, 0);

/// What the backdrops are drawn from: the ring that holds the frame's instances, the atlases and the picture
/// slots.
pub(in crate::vulkan) struct BackdropSource<'a> {
    pub(in crate::vulkan) ring: vk::Buffer,
    /// The set and the side of the grey atlas and of the colour one; `None` for one with no texture.
    pub(in crate::vulkan) atlases: [Option<(vk::DescriptorSet, u32)>; 2],
    /// The slots, with the frame's picture steps carried out.
    pub(in crate::vulkan) pictures: &'a PictureSlots<SlotTexture>,
    /// What each pass over the page is cleared to: the frame's clear colour.
    pub(in crate::vulkan) clear: Rgba,
}

/// What the passes read.
pub(super) struct Inputs<'a> {
    pub(super) plan: &'a GlassPlan,
    pub(super) passes: &'a RenderPasses,
    pub(super) pipelines: &'a GlassPipelines,
    pub(super) targets: &'a [Option<LayerTarget>; MAX_GLASS_LAYERS],
    /// What each surface's backdrop is drawn on.
    pub(super) page: &'a PageTarget,
    /// Where each array of instances lies in the ring and how many it kept.
    pub(super) packed: &'a Packed,
    pub(super) source: &'a BackdropSource<'a>,
}

impl Inputs<'_> {
    /// The instances of `kind` in the scene's order, as the ring kept them: the packer cuts the quads of a
    /// frame drawn by the opaque path and writes those a backdrop draws whole.
    fn instances(&self, kind: Kind) -> SceneArray {
        if kind == Kind::Quad {
            return self.packed.whole_quads;
        }
        let (start, count) = self.packed.arrays[kind_index(kind)];
        SceneArray {
            start,
            first: 0,
            count,
        }
    }
}

/// Records every step of the plan into `cmd`.
///
/// # Safety
/// `cmd` is recording outside a render pass. Every image of `inputs` is in [`REST_LAYOUT`] when `cmd` gets
/// there, the ring holds the arrays `inputs` names, and each atlas and each picture slot's texture it names is
/// in `SHADER_READ_ONLY_OPTIMAL`, all until the submission has completed.
pub(super) unsafe fn record(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    inputs: &Inputs<'_>,
) -> Result<(), RenderError> {
    let mut walk = Walk {
        d: &gpu.device,
        cmd,
        inputs,
        open: None,
        bound: None,
    };
    let mut result = Ok(());
    inputs.plan.steps(&mut |step| {
        if result.is_ok() {
            // SAFETY: this function's contract; the walk ends the pass before it, if one is open.
            result = unsafe { walk.carry_out(step) };
        }
    });
    walk.close();
    result
}

/// The pass that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// Over the first pixels of the page, as many as the size says.
    Page(Size),
    Shrink,
    /// Of a layer from a level: down, or up to its rung.
    Blur(u8, Pass, u8),
}

/// What a draw into a backdrop draws, and where.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DrawOf {
    surface: u16,
    strip: u16,
    kind: Kind,
    /// The slot of a run of pictures.
    texture: Option<TextureSlot>,
}

/// What a kind's draws sample: the set that names it and its width and height in texels, or none and 1 by 1.
#[derive(Clone, Copy)]
struct Sampled {
    set: Option<vk::DescriptorSet>,
    size: [f32; 2],
}

struct Walk<'a> {
    d: &'a ash::Device,
    cmd: vk::CommandBuffer,
    inputs: &'a Inputs<'a>,
    open: Option<Open>,
    /// The draw whose pipeline, place, instances and texture the pass over the page has bound.
    bound: Option<DrawOf>,
}

impl Walk<'_> {
    /// # Safety
    /// As [`record`], with the open pass, if any, begun by this walk.
    unsafe fn carry_out(&mut self, step: GlassStep) -> Result<(), RenderError> {
        // SAFETY (whole match): this function's contract is each one's.
        unsafe {
            match step {
                GlassStep::BackdropBegin { .. } | GlassStep::BackdropEnd { .. } => {
                    self.close();
                    Ok(())
                }
                GlassStep::PageBegin { extent, .. } => self.begin_page(extent),
                GlassStep::BackdropDraw {
                    surface,
                    strip,
                    kind,
                    texture,
                    first,
                    count,
                } => {
                    let of = DrawOf {
                        surface,
                        strip,
                        kind,
                        texture,
                    };
                    self.draw_backdrop(of, (first, count))
                }
                GlassStep::ShrinkBegin { surface, keep } => self.begin_shrink(surface, keep),
                GlassStep::ShrinkStrip { surface, strip } => self.shrink(surface, strip),
                GlassStep::Blur {
                    layer,
                    pass,
                    source,
                } => self.begin_blur(layer, pass, source),
                GlassStep::BlurRegion { surface } => self.blur(surface),
            }
        }
    }

    /// Ends the open pass.
    fn close(&mut self) {
        if self.open.take().is_some() {
            // SAFETY: `open` says that this walk began a pass in `cmd` and did not end it.
            unsafe { self.d.cmd_end_render_pass(self.cmd) };
        }
        self.bound = None;
    }

    /// Begins a pass over the first `extent` pixels of the page, cleared to the frame's colour, and what
    /// those tiles hold beside them.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn begin_page(&mut self, extent: Size) -> Result<(), RenderError> {
        self.close();
        let page = self.inputs.page;
        if extent.w == 0 || extent.h == 0 || !page.holds(extent) {
            return Err(BAD_STEP);
        }
        let framebuffer = page.image().drawn().ok_or(BAD_STEP)?;
        let covered = whole_tiles(whole(extent), page.size());
        let size = Size {
            w: covered.w,
            h: covered.h,
        };
        let area = Area::first(framebuffer, size, self.inputs.source.clear);
        // SAFETY: `cmd` is outside a pass (closed above); the framebuffer was made for the page's pass, of
        // the page's size, which holds `area`.
        unsafe { begin(self.d, self.cmd, self.inputs.passes.page, &area) };
        self.open = Some(Open::Page(size));
        Ok(())
    }

    /// Begins the pass that shrinks strips of `surface`'s page into level 0 of its layer's target, whose
    /// texels stay when `keep` says so: that pass covers the surface's place alone.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn begin_shrink(&mut self, surface: u16, keep: bool) -> Result<(), RenderError> {
        self.close();
        let surface = self.surface(surface)?;
        let target = self.target(surface.layer)?;
        let (passes, pipelines) = (self.inputs.passes, self.inputs.pipelines);
        let area = Area::first(target.framebuffer(0), target.size(), NOTHING);
        let (pass, area) = if keep {
            let covered = whole_tiles(surface.region, target.size());
            (passes.keep, Area { covered, ..area })
        } else {
            (passes.level, area)
        };
        // SAFETY: `cmd` is outside a pass (closed above); the set names the page, which this pass does not
        // write.
        unsafe {
            self.begin_reading((pass, pipelines.shrink()), &area, self.inputs.page.set());
        }
        self.open = Some(Open::Shrink);
        Ok(())
    }

    /// Begins a blur pass of layer `layer` from level `source`: down to the level below it, or up to the rung
    /// of its number. A pass up to rung 1 of a target with no image for it is refused.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn begin_blur(&mut self, layer: u8, pass: Pass, source: u8) -> Result<(), RenderError> {
        self.close();
        let target = self.target(layer)?;
        let framebuffer = match pass {
            Pass::Down => target.framebuffer(source + 1),
            Pass::Up => target.rung_framebuffer(source).ok_or(BAD_STEP)?,
        };
        let size = target.level_size(written_level(pass, source));
        let area = Area::first(framebuffer, size, NOTHING);
        let pipeline = self.inputs.pipelines.blur(pass);
        // SAFETY: `cmd` is outside a pass (closed above); the set names level `source`, and the pass writes
        // another level or another image.
        unsafe {
            self.begin_reading(
                (self.inputs.passes.level, pipeline),
                &area,
                target.level_set(source),
            );
        }
        self.open = Some(Open::Blur(layer, pass, source));
        Ok(())
    }

    /// Begins `pass` over `area` and binds `pipeline` with the set of the image it samples.
    ///
    /// # Safety
    /// As [`begin`], and the set's image is not the one the pass writes.
    unsafe fn begin_reading(
        &self,
        (pass, pipeline): (vk::RenderPass, vk::Pipeline),
        area: &Area,
        set: vk::DescriptorSet,
    ) {
        let layout = self.inputs.pipelines.blur_layout();
        // SAFETY: the caller's duties; the pipeline was made with this layout, for a pass compatible with
        // `pass`, and the set with the layout's own set layout.
        unsafe {
            begin(self.d, self.cmd, pass, area);
            self.d
                .cmd_bind_pipeline(self.cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            self.d.cmd_bind_descriptor_sets(
                self.cmd,
                vk::PipelineBindPoint::GRAPHICS,
                layout,
                0,
                &[set],
                &[],
            );
        }
    }

    /// Shrinks strip `strip` of `surface`'s page into its part of the surface's place, in the pass begun
    /// last.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn shrink(&self, surface: u16, strip: u16) -> Result<(), RenderError> {
        let strip = self.strip(surface, strip)?;
        if self.open != Some(Open::Shrink) {
            return Err(BAD_STEP);
        }
        let params = BlurParams::of_strip(&strip, self.inputs.page.size());
        // SAFETY: the shrink's pass is open with its pipeline and set bound.
        unsafe { self.draw_place(&params, strip.region) };
        Ok(())
    }

    /// Blurs `surface`'s place in the pass begun last, with taps that stay inside it.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn blur(&self, surface: u16) -> Result<(), RenderError> {
        let surface = self.surface(surface)?;
        let Some(Open::Blur(layer, pass, source)) = self.open else {
            return Err(BAD_STEP);
        };
        let half = self.target(layer)?.size();
        let params = BlurParams::of_region(surface.region, source, half);
        let place = level_region(surface.region, written_level(pass, source));
        // SAFETY: the blur's pass is open with its pipeline and set bound.
        unsafe { self.draw_place(&params, place) };
        Ok(())
    }

    /// Draws the blur shaders' one triangle over `place` alone, with `params`.
    ///
    /// # Safety
    /// A pass is open in `cmd` with a pipeline of the blur's layout and its set bound, and `place` lies on
    /// what it writes.
    unsafe fn draw_place(&self, params: &BlurParams, place: PixelRect) {
        let layout = self.inputs.pipelines.blur_layout();
        // SAFETY: the caller's duties; the parameters are the 32 bytes of the layout's one range, for the
        // stages it names, and the 3 vertices are the count `vs_main` reads by its index, with no buffer.
        unsafe {
            self.d.cmd_set_scissor(self.cmd, 0, &[rect2d(&place)]);
            self.d.cmd_push_constants(
                self.cmd,
                layout,
                super::pipelines::BOTH_STAGES,
                0,
                bytes_of(params),
            );
            self.d.cmd_draw(self.cmd, 3, 1, 0, 0);
        }
    }

    /// Draws `count` instances from `first` as `of` says: the ones the ring kept, no glyph while its atlas
    /// has no texture, and no picture while its slot has none, which the main pass does not draw either.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn draw_backdrop(
        &mut self,
        of: DrawOf,
        (first, count): (u32, u32),
    ) -> Result<(), RenderError> {
        // Where they lie in the array: a packer that writes a part of the scene's writes what the plan draws.
        let kept = self.inputs.instances(of.kind);
        let Some(first) = first.checked_sub(kept.first) else {
            return Err(BAD_STEP);
        };
        let end = (first + count).min(kept.count);
        let Some(sampled) = self.sampled(of).filter(|_| end > first) else {
            return Ok(());
        };
        if self.bound != Some(of) {
            let strip = self.strip(of.surface, of.strip)?;
            // From one slot to the next only the texture is another.
            let texture = of.texture;
            // SAFETY: this function's contract; the second call finds the pipeline of `of`'s kind bound.
            unsafe {
                if self.bound.map(|bound| DrawOf { texture, ..bound }) != Some(of) {
                    self.bind_backdrop(&strip, of.kind)?;
                }
                self.bind_sampled(&strip, of.kind, sampled)?;
            }
            self.bound = Some(of);
        }
        // SAFETY: the pass over the page is open with the pipeline, the set, the push block and the array of
        // `of` bound (above), and `first..end` lies inside the instances the ring kept of its kind.
        unsafe { self.d.cmd_draw(self.cmd, 4, end - first, 0, first) };
        Ok(())
    }

    /// What `of`'s draws sample; `None` when that has no texture.
    fn sampled(&self, of: DrawOf) -> Option<Sampled> {
        let source = self.inputs.source;
        let atlas = |which: Atlas| {
            let (set, side) = source.atlases[which as usize]?;
            Some(Sampled {
                set: Some(set),
                size: [side as f32; 2],
            })
        };
        match of.kind {
            Kind::Glyph => atlas(Atlas::Grey),
            Kind::ColorGlyph => atlas(Atlas::Color),
            Kind::Picture => {
                let (set, size) = source.pictures.texture(of.texture?)?;
                Some(Sampled {
                    set: Some(set),
                    size: size.map(|side| side as f32),
                })
            }
            Kind::Shadow | Kind::Glass | Kind::Quad | Kind::Line => Some(Sampled {
                set: None,
                size: [1.0; 2],
            }),
        }
    }

    /// Binds the pipeline and the instances of `kind`'s draws on `strip`, and scissors them to it: the strips
    /// beside it are other parts of the page.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn bind_backdrop(&self, strip: &PageStrip, kind: Kind) -> Result<(), RenderError> {
        if !matches!(self.open, Some(Open::Page(_))) {
            return Err(BAD_STEP);
        }
        let (pipeline, _) = self.inputs.pipelines.backdrop(kind).ok_or(BAD_STEP)?;
        let offset = self.inputs.instances(kind).start;
        let (d, cmd) = (self.d, self.cmd);
        // SAFETY: the pass over the page is open, which the pipeline was made for; the ring outlives the frame
        // and `offset` is where the packer put the array of `kind`.
        unsafe {
            d.cmd_set_scissor(cmd, 0, &[rect2d(&strip.place)]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            d.cmd_bind_vertex_buffers(cmd, 0, &[self.inputs.source.ring], &[offset]);
        }
        Ok(())
    }

    /// Binds what the draws of `kind` that follow on `strip` sample, and pushes its size with the strip's map.
    ///
    /// # Safety
    /// As [`Walk::carry_out`], with the pipeline of `kind` bound.
    unsafe fn bind_sampled(
        &self,
        strip: &PageStrip,
        kind: Kind,
        sampled: Sampled,
    ) -> Result<(), RenderError> {
        let Some(Open::Page(size)) = self.open else {
            return Err(BAD_STEP);
        };
        let push = PushBlock {
            surface_origin: strip.target_corner(),
            ..PushBlock::new(size, sampled.size)
        };
        let (_, layout) = self.inputs.pipelines.backdrop(kind).ok_or(BAD_STEP)?;
        let (d, cmd) = (self.d, self.cmd);
        // SAFETY: the push block is the 48 bytes of the layout's one range, for the stages it names. The set,
        // for the kinds whose layout has one, is an atlas's or a picture slot's, both of the layout's own set
        // layout; a slot's texture lives until the fence of a later frame, which releases it.
        unsafe {
            d.cmd_push_constants(
                cmd,
                layout,
                super::pipelines::BOTH_STAGES,
                0,
                bytes_of(&push),
            );
            if let Some(set) = sampled.set {
                let point = vk::PipelineBindPoint::GRAPHICS;
                d.cmd_bind_descriptor_sets(cmd, point, layout, 0, &[set], &[]);
            }
        }
        Ok(())
    }

    fn target(&self, layer: u8) -> Result<&LayerTarget, RenderError> {
        let held = self.inputs.targets.get(usize::from(layer));
        held.and_then(Option::as_ref).ok_or(BAD_STEP)
    }

    fn surface(&self, surface: u16) -> Result<&GlassSurface, RenderError> {
        let surfaces = self.inputs.plan.surfaces();
        surfaces.get(usize::from(surface)).ok_or(BAD_STEP)
    }

    fn strip(&self, surface: u16, strip: u16) -> Result<PageStrip, RenderError> {
        self.inputs.plan.strip(surface, strip).ok_or(BAD_STEP)
    }
}

/// The level whose size a pass from level `source` writes at.
fn written_level(pass: Pass, source: u8) -> u8 {
    match pass {
        Pass::Down => source + 1,
        Pass::Up => rung_level(source),
    }
}

/// `pixels` grown to whole tiles, on an image of `size` px, at whose far edges the last tiles may end.
pub(super) fn whole_tiles(pixels: PixelRect, size: Size) -> PixelRect {
    let first = |at: u32| at - at % TILE_PX;
    let end = |at: u32, side: u32| at.next_multiple_of(TILE_PX).min(side);
    let (x, y) = (first(pixels.x), first(pixels.y));
    PixelRect {
        x,
        y,
        w: end(pixels.x + pixels.w, size.w) - x,
        h: end(pixels.y + pixels.h, size.h) - y,
    }
}
