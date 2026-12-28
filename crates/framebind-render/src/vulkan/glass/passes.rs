//! Records the steps of the glass plan. A row of strips of a surface's page takes two render
//! passes, one to draw the strips and one to shrink them into the layer's target. Then each step of
//! the blur takes one.
//!
//! Every pass stores its image, since the next one samples it at other pixels than its own. A pass
//! that replaces a level starts from `UNDEFINED`. The others keep what is there, and their render
//! area is only the tiles they draw on ([`TILE_PX`]), so that no other part is loaded or stored.
//!
//! The external dependencies ([`dependencies`]) put each pass after every earlier use of its image.
//! All images rest in one layout between passes (`image.rs`), so no other barrier is needed.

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

/// A step that does not fit the plan.
pub(super) const BAD_STEP: RenderError = RenderError::Unsupported("vulkan glass step");

/// The largest tile of a phone's GPU. The render area of a pass that keeps the rest of its image
/// has edges on whole tiles.
const TILE_PX: u32 = 64;

const _: () = assert!(crate::draw_plan::glass::TARGET_STEP_PX.is_multiple_of(TILE_PX));

/// What a pass does with the content of its image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Start {
    /// Clears all of it, without loading.
    Replace,
    /// Clears its render area and keeps the rest.
    ClearArea,
    /// Keeps all of it.
    Keep,
}

/// The attachment ends in the layout in which the next pass samples it.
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

/// The same for every pass, as compatible render passes need. Before the pass: every earlier write
/// of the image and every fragment shader that samples it, also in the frame in flight before.
/// After it: every fragment shader that reads what it wrote.
pub(super) fn dependencies() -> [vk::SubpassDependency; 2] {
    let written = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
    let sampled = vk::PipelineStageFlags::FRAGMENT_SHADER;
    [
        vk::SubpassDependency {
            src_subpass: vk::SUBPASS_EXTERNAL,
            dst_subpass: 0,
            src_stage_mask: written,
            dst_stage_mask: written,
            // A write after a read needs only the order, no access mask.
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

pub(super) struct RenderPasses {
    /// Draws on the page, blending in linear light ([`Start::ClearArea`]).
    page: vk::RenderPass,
    /// Writes a whole mip level ([`Start::Replace`]).
    level: vk::RenderPass,
    /// Adds to what earlier shrinks wrote ([`Start::Keep`]).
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

    pub(super) fn page(&self) -> vk::RenderPass {
        self.page
    }

    /// The pass over a mip level. `keep` is compatible with it.
    pub(super) fn level(&self) -> vk::RenderPass {
        self.level
    }

    /// # Safety
    /// `d` made the passes, and no submission that uses one is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        for pass in [&mut self.page, &mut self.level, &mut self.keep] {
            // SAFETY: this function's contract. Null handles are ignored.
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
    // SAFETY: valid device (caller).
    unsafe { d.create_render_pass(&info, None) }.map_err(vk_err)
}

/// Where a pass draws. `viewport` is measured from the corner of the framebuffer, and `covered` is
/// the render area.
struct Area {
    framebuffer: vk::Framebuffer,
    viewport: Size,
    covered: PixelRect,
    clear: Rgba,
}

impl Area {
    /// The first `size` pixels of `framebuffer`.
    fn first(framebuffer: vk::Framebuffer, size: Size, clear: Rgba) -> Area {
        Area {
            framebuffer,
            viewport: size,
            covered: whole(size),
            clear,
        }
    }
}

fn whole(size: Size) -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        w: size.w,
        h: size.h,
    }
}

/// Begins `pass` and sets the viewport, and the scissor to what the pass covers.
///
/// # Safety
/// `cmd` is recording outside a render pass. The framebuffer is of a pass compatible with `pass`
/// and holds `area`. Its image is in [`REST_LAYOUT`] when `cmd` gets there, or in any layout for a
/// pass that replaces it.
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
    // SAFETY: this function's contract.
    unsafe {
        d.cmd_begin_render_pass(cmd, &info, vk::SubpassContents::INLINE);
        d.cmd_set_viewport(cmd, 0, &[full_viewport(extent)]);
        d.cmd_set_scissor(cmd, 0, &covered);
    }
}

/// Zeroes every mip level of `image`, before its first read or before its memory is freed.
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
        // SAFETY: this function's contract. The framebuffer was made for the level pass, which
        // starts from `UNDEFINED`, so the image can be in any layout.
        unsafe {
            begin(d, cmd, passes.level, &area);
            d.cmd_end_render_pass(cmd);
        }
    }
}

const NOTHING: Rgba = Rgba(0, 0, 0, 0);

/// What the backdrops are drawn from.
pub(in crate::vulkan) struct BackdropSource<'a> {
    pub(in crate::vulkan) ring: vk::Buffer,
    /// The set and the side of the grey and of the colour atlas. `None` without a texture.
    pub(in crate::vulkan) atlases: [Option<(vk::DescriptorSet, u32)>; 2],
    /// After the frame's picture steps.
    pub(in crate::vulkan) pictures: &'a PictureSlots<SlotTexture>,
    /// The frame's clear colour, for the page.
    pub(in crate::vulkan) clear: Rgba,
}

pub(super) struct Inputs<'a> {
    pub(super) plan: &'a GlassPlan,
    pub(super) passes: &'a RenderPasses,
    pub(super) pipelines: &'a GlassPipelines,
    pub(super) targets: &'a [Option<LayerTarget>; MAX_GLASS_LAYERS],
    pub(super) page: &'a PageTarget,
    pub(super) packed: &'a Packed,
    pub(super) source: &'a BackdropSource<'a>,
}

impl Inputs<'_> {
    /// The instances of `kind` in the scene's order. The opaque path cuts the main pass's quads, so
    /// the packer keeps whole ones for the backdrops.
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

/// Records every step of the plan.
///
/// # Safety
/// `cmd` is recording outside a render pass. Until the submission has completed, the ring holds the
/// arrays that `inputs` names. When `cmd` gets here, every image of `inputs` is in [`REST_LAYOUT`]
/// and every texture it samples in `SHADER_READ_ONLY_OPTIMAL`.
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
            // SAFETY: this function's contract.
            result = unsafe { walk.carry_out(step) };
        }
    });
    walk.close();
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// Over the first pixels of the page.
    Page(Size),
    Shrink,
    /// Of a layer, from a level.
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

/// What a draw samples. `size` is in texels, 1 by 1 when there is nothing to sample.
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
    /// The draw for which everything is bound.
    bound: Option<DrawOf>,
}

impl Walk<'_> {
    /// # Safety
    /// As [`record`], and this walk began the open pass, if there is one.
    unsafe fn carry_out(&mut self, step: GlassStep) -> Result<(), RenderError> {
        // SAFETY: this function's contract.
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

    fn close(&mut self) {
        if self.open.take().is_some() {
            // SAFETY: `open` says that this walk began a render pass in `cmd`.
            unsafe { self.d.cmd_end_render_pass(self.cmd) };
        }
        self.bound = None;
    }

    /// Begins a pass over the first `extent` pixels of the page, rounded up to whole tiles.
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
        // SAFETY: no render pass is open. The framebuffer was made for the page's pass and holds
        // `area`.
        unsafe { begin(self.d, self.cmd, self.inputs.passes.page, &area) };
        self.open = Some(Open::Page(size));
        Ok(())
    }

    /// Begins the pass that shrinks strips of `surface` into level 0 of its layer's target. With
    /// `keep` the pass covers only the surface's place, and the rest of the level stays.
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
        // SAFETY: no render pass is open. The set names the page, which this pass does not write.
        unsafe {
            self.begin_reading((pass, pipelines.shrink()), &area, self.inputs.page.set());
        }
        self.open = Some(Open::Shrink);
        Ok(())
    }

    /// Begins a pass of the blur of `layer` that reads level `source`. It writes the level below,
    /// or the rung with the same number.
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
        // SAFETY: no render pass is open. The set names level `source`, and the pass writes another
        // level or image.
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

    /// Begins `pass` and binds `pipeline` with the set of the image it samples.
    ///
    /// # Safety
    /// As [`begin`], and the pass does not write the set's image.
    unsafe fn begin_reading(
        &self,
        (pass, pipeline): (vk::RenderPass, vk::Pipeline),
        area: &Area,
        set: vk::DescriptorSet,
    ) {
        let layout = self.inputs.pipelines.blur_layout();
        // SAFETY: this function's contract. The pipeline and the set were made with this layout,
        // the pipeline for a pass compatible with `pass`.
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

    /// Shrinks one strip of the page into its part of the surface's place.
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

    /// Blurs the place of `surface`. The taps stay inside it.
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

    /// Draws one triangle, cut to `place`.
    ///
    /// # Safety
    /// A render pass is open in `cmd` with a pipeline of the blur's layout and its set bound, and
    /// `place` lies on its image.
    unsafe fn draw_place(&self, params: &BlurParams, place: PixelRect) {
        let layout = self.inputs.pipelines.blur_layout();
        // SAFETY: this function's contract. The parameters are the 32 bytes of the layout's one
        // range, and `vs_main` makes its 3 vertices without a buffer.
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

    /// Draws `count` instances from `first`. Like the main pass, it leaves out what the ring
    /// dropped and what has no texture.
    ///
    /// # Safety
    /// As [`Walk::carry_out`].
    unsafe fn draw_backdrop(
        &mut self,
        of: DrawOf,
        (first, count): (u32, u32),
    ) -> Result<(), RenderError> {
        // `first` counts from the scene's first instance, and the ring may hold only a part of
        // them.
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
            // A draw that differs only in its picture needs only another texture.
            let texture = of.texture;
            // SAFETY: this function's contract. The pipeline is bound before what it samples.
            unsafe {
                if self.bound.map(|bound| DrawOf { texture, ..bound }) != Some(of) {
                    self.bind_backdrop(&strip, of.kind)?;
                }
                self.bind_sampled(&strip, of.kind, sampled)?;
            }
            self.bound = Some(of);
        }
        // SAFETY: the pass over the page is open with everything for `of` bound, and `first..end`
        // lies inside the instances in the ring.
        unsafe { self.d.cmd_draw(self.cmd, 4, end - first, 0, first) };
        Ok(())
    }

    /// `None` when the texture does not exist.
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

    /// Binds the pipeline and the instances, and cuts the draws to `strip`, since the page holds
    /// other strips beside it.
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
        // SAFETY: the pass over the page is open, for which the pipeline was made. The packer put
        // the instances of `kind` at `offset` of the ring.
        unsafe {
            d.cmd_set_scissor(cmd, 0, &[rect2d(&strip.place)]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            d.cmd_bind_vertex_buffers(cmd, 0, &[self.inputs.source.ring], &[offset]);
        }
        Ok(())
    }

    /// Binds what the next draws sample and pushes its size and the strip's map.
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
        // SAFETY: the push block is the layout's one range, for the stages it names. The set is
        // that of an atlas or a picture slot, both of the layout's own set layout, and outlives
        // this frame.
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

/// The level that has the size of what the pass writes.
fn written_level(pass: Pass, source: u8) -> u8 {
    match pass {
        Pass::Down => source + 1,
        Pass::Up => rung_level(source),
    }
}

/// Grows `pixels` to whole tiles, or to the edge of the image of `size`.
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
