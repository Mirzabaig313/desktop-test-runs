//! Carrying out the glass plan's steps: for each layer that is not reused, two render passes for each
//! row of strips of a surface's page (one row, but for a page higher than the target and as wide), one that
//! draws the strips on the page and one that shrinks them into the surface's place; then one render pass
//! for each pass of the blur, over the places of the surfaces that need what it writes.
//!
//! A pass over the page is constrained to the pixels its strips take (`renderTargetWidth` and
//! `renderTargetHeight`), so a small surface on a page made for a larger one clears and stores its own
//! pixels alone. What lies past them holds an earlier pass's pixels, which no shrink reads: each is held to
//! its surface's reach inside its strip.
//!
//! A blur pass reads one level and writes another texture: the next smaller level going down; going up,
//! rung 1's texture or the next larger level, whose old pixels no later pass reads (the rungs go up in
//! order). So every blur pass clears what it writes, which a tile-based GPU does for nothing and which
//! leaves no earlier frame's pixels outside the places.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::NonNull;

use bytemuck::bytes_of;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLLoadAction, MTLPrimitiveType,
    MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLSamplerState, MTLScissorRect,
    MTLStoreAction, MTLTexture, MTLViewport,
};

use super::super::METAL_ALLOCATION_FAILED;
use super::super::atlas;
use super::super::encode::{
    EncodeFrame, PushBlock, set_array, set_push, set_samplers, set_texture,
};
use super::super::pipelines::slots::{ATLAS_TEXTURE, LINEAR_SAMPLER, PUSH_BUFFER};
use super::targets::PageTarget;
use super::{GlassPipelines, LayerTarget};
use crate::backend::{Atlas, RenderError, TextureSlot};
use crate::clip::PixelRect;
use crate::color::{Rgba, to_linear_premul};
use crate::draw_plan::glass::{
    BlurParams, GlassPlan, GlassStep, GlassSurface, MAX_GLASS_LAYERS, PageStrip,
};
use crate::geometry::Size;
use crate::glass::{Pass, level_region, rung_level};
use crate::scene::{Kind, kind_index};

/// The refusal of a step whose layer, surface, strip or order the plan never gives, and of steps with no
/// page to draw them on.
pub(super) const BAD_STEP: RenderError = RenderError::Unsupported("metal glass step");

/// What the passes read.
pub(super) struct Inputs<'a> {
    pub(super) plan: &'a GlassPlan,
    pub(super) pipelines: &'a GlassPipelines,
    pub(super) targets: &'a [Option<LayerTarget>; MAX_GLASS_LAYERS],
    /// What each surface's backdrop is drawn on.
    pub(super) page: &'a PageTarget,
    pub(super) frame: &'a EncodeFrame<'a>,
    /// What each pass over the page is cleared to: the frame's clear colour.
    pub(super) clear: Rgba,
    /// Tests: each pass over the page covers the whole texture, to time it.
    #[cfg(test)]
    pub(super) over_whole_page: bool,
}

/// A render pass on one texture. It ends when it is dropped, on an error too: an encoder must end
/// before its command buffer goes.
pub(crate) struct RenderPass(Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>);

impl RenderPass {
    /// A pass on `texture`, its old pixels replaced by `color`, or kept with none.
    fn begin(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        texture: &ProtocolObject<dyn MTLTexture>,
        color: Option<Rgba>,
    ) -> Result<RenderPass, RenderError> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        RenderPass::on(command_buffer, &pass, texture, color)
    }

    /// A pass on the first `extent` pixels of `texture`, from its corner, set to `color`. The others lie
    /// outside the pass's render target, and no later pass reads them before one draws on them. Neither
    /// side of `extent` is 0, which Metal takes for the whole texture, or past the texture's.
    fn begin_within(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        texture: &ProtocolObject<dyn MTLTexture>,
        color: Rgba,
        extent: Size,
    ) -> Result<RenderPass, RenderError> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        pass.setRenderTargetWidth(extent.w as usize);
        pass.setRenderTargetHeight(extent.h as usize);
        let begun = RenderPass::on(command_buffer, &pass, texture, Some(color))?;
        // Set, not left to Metal's own, so the draws' maps rest on no rule about what that is under a
        // constrained target.
        begun.0.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: f64::from(extent.w),
            height: f64::from(extent.h),
            znear: 0.0,
            zfar: 1.0,
        });
        Ok(begun)
    }

    /// The pass `pass` describes, with `texture` as its one attachment.
    fn on(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        pass: &MTLRenderPassDescriptor,
        texture: &ProtocolObject<dyn MTLTexture>,
        color: Option<Rgba>,
    ) -> Result<RenderPass, RenderError> {
        // SAFETY: attachment 0 is below Metal's 8 colour attachments, and the array belongs to the
        // descriptor, which the caller just made.
        let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(texture));
        attachment.setLoadAction(match color {
            Some(_) => MTLLoadAction::Clear,
            None => MTLLoadAction::Load,
        });
        let [red, green, blue, alpha] = to_linear_premul(color.unwrap_or(NOTHING)).map(f64::from);
        attachment.setClearColor(MTLClearColor {
            red,
            green,
            blue,
            alpha,
        });
        attachment.setStoreAction(MTLStoreAction::Store);
        command_buffer
            .renderCommandEncoderWithDescriptor(pass)
            .map(RenderPass)
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
    }

    /// Lets the draws that follow write `place` only, which lies on the pass's texture.
    fn scissor(&self, place: PixelRect) {
        self.0.setScissorRect(MTLScissorRect {
            x: place.x as usize,
            y: place.y as usize,
            width: place.w as usize,
            height: place.h as usize,
        });
    }
}

impl Drop for RenderPass {
    fn drop(&mut self) {
        self.0.endEncoding();
    }
}

/// No colour.
const NOTHING: Rgba = Rgba(0, 0, 0, 0);

/// Encodes every step of the plan into `command_buffer`.
pub(super) fn encode(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    inputs: &Inputs<'_>,
) -> Result<(), RenderError> {
    let mut walk = Walk {
        command_buffer,
        inputs,
        open: None,
        bound: None,
    };
    let mut result = Ok(());
    inputs.plan.steps(&mut |step| {
        if result.is_ok() {
            result = walk.carry_out(step);
        }
    });
    result
}

/// The pass that is open.
enum Open {
    /// Over the first pixels of the page, as many as the size says.
    Page(RenderPass, Size),
    Shrink(RenderPass),
    Blur(BlurPass),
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

/// What a kind's draws sample: a texture and its width and height in texels, or none and 1 by 1.
struct Sampled<'a> {
    texture: Option<&'a ProtocolObject<dyn MTLTexture>>,
    size: [f32; 2],
}

struct Walk<'a> {
    command_buffer: &'a ProtocolObject<dyn MTLCommandBuffer>,
    inputs: &'a Inputs<'a>,
    open: Option<Open>,
    /// The draw whose pipeline, place, instances and texture the backdrop pass has bound.
    bound: Option<DrawOf>,
}

impl Walk<'_> {
    fn carry_out(&mut self, step: GlassStep) -> Result<(), RenderError> {
        match step {
            GlassStep::BackdropBegin { .. } | GlassStep::BackdropEnd { .. } => {
                self.close();
                Ok(())
            }
            GlassStep::PageBegin { extent, .. } => self.begin_page(extent),
            GlassStep::ShrinkBegin { surface, keep } => self.begin_shrink(surface, keep),
            GlassStep::ShrinkStrip { surface, strip } => self.shrink(surface, strip),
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
            GlassStep::Blur {
                layer,
                pass,
                source,
            } => {
                self.close();
                let target = self.target(layer)?;
                let blur = BlurPass::begin(
                    self.command_buffer,
                    (self.inputs.pipelines, self.inputs.frame.pipelines.linear()),
                    target,
                    (pass, source),
                )?;
                self.open = Some(Open::Blur(blur));
                Ok(())
            }
            GlassStep::BlurRegion { surface } => {
                let surface = self.surface(surface)?;
                let Some(Open::Blur(blur)) = &self.open else {
                    return Err(BAD_STEP);
                };
                blur.draw(surface.region);
                Ok(())
            }
        }
    }

    /// Begins a pass over the first `extent` pixels of the page, cleared to the frame's colour.
    fn begin_page(&mut self, extent: Size) -> Result<(), RenderError> {
        self.close();
        let page = self.inputs.page;
        if extent.w == 0 || extent.h == 0 || !page.holds(extent) {
            return Err(BAD_STEP);
        }
        #[cfg(test)]
        let extent = match self.inputs.over_whole_page {
            true => page.size(),
            false => extent,
        };
        let clear = self.inputs.clear;
        let pass = RenderPass::begin_within(self.command_buffer, page.drawn(), clear, extent)?;
        self.open = Some(Open::Page(pass, extent));
        Ok(())
    }

    /// Begins the pass that shrinks strips of `surface`'s page into level 0 of its layer's target, whose
    /// texels stay when `keep` says so.
    fn begin_shrink(&mut self, surface: u16, keep: bool) -> Result<(), RenderError> {
        self.close();
        let level = self.target(self.surface(surface)?.layer)?.level(0);
        let start = (!keep).then_some(NOTHING);
        let pass = RenderPass::begin(self.command_buffer, level, start)?;
        pass.0
            .setRenderPipelineState(self.inputs.pipelines.shrink());
        // SAFETY: the texture and the sampler outlive the command buffer, which retains what it uses
        // until it completes; the indices are the slot table's, far below Metal's 31 textures and 16
        // samplers. The pass reads the page and writes level 0.
        unsafe {
            pass.0.setFragmentTexture_atIndex(
                Some(self.inputs.page.texture()),
                usize::from(ATLAS_TEXTURE),
            );
            pass.0.setFragmentSamplerState_atIndex(
                Some(self.inputs.frame.pipelines.linear()),
                usize::from(LINEAR_SAMPLER),
            );
        }
        self.open = Some(Open::Shrink(pass));
        Ok(())
    }

    /// Shrinks strip `strip` of `surface`'s page into its part of the surface's place, in the pass begun
    /// last.
    fn shrink(&self, surface: u16, strip: u16) -> Result<(), RenderError> {
        let strip = self.strip(surface, strip)?;
        let Some(Open::Shrink(pass)) = &self.open else {
            return Err(BAD_STEP);
        };
        let params = BlurParams::of_strip(&strip, self.inputs.page.size());
        pass.scissor(strip.region);
        draw_full_triangle(pass, &params);
        Ok(())
    }

    fn close(&mut self) {
        self.open = None;
        self.bound = None;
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

    /// Draws `count` instances from `first` as `of` says: the ones the ring kept, no glyph while its atlas
    /// has no texture, and no picture while its slot has none, which the main pass does not draw either.
    fn draw_backdrop(&mut self, of: DrawOf, (first, count): (u32, u32)) -> Result<(), RenderError> {
        let (_, kept) = self.inputs.frame.arrays[kind_index(of.kind)];
        let end = (first + count).min(kept);
        let Some(sampled) = self.sampled(of).filter(|_| end > first) else {
            return Ok(());
        };
        if self.bound != Some(of) {
            let strip = self.strip(of.surface, of.strip)?;
            // From one slot to the next only the texture is another.
            let texture = of.texture;
            if self.bound.map(|bound| DrawOf { texture, ..bound }) != Some(of) {
                self.bind_backdrop(&strip, of.kind)?;
            }
            self.bind_sampled(&strip, &sampled)?;
            self.bound = Some(of);
        }
        let Some(Open::Page(pass, _)) = &self.open else {
            return Err(BAD_STEP);
        };
        // SAFETY: the pipeline, the instance array, the push block and the texture of `of` are bound
        // (above), `first..end` lies inside the instances the ring kept of its kind, and the strip has 4
        // vertices, the count the vertex stage's `[[vertex_id]]` reads.
        unsafe {
            pass.0
                .drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    (end - first) as usize,
                    first as usize,
                );
        }
        Ok(())
    }

    /// What `of`'s draws sample; `None` when that has no texture.
    fn sampled(&self, of: DrawOf) -> Option<Sampled<'_>> {
        let frame = self.inputs.frame;
        let atlas = |which| {
            let view = frame.atlases[atlas::index(which)].as_ref()?;
            Some(Sampled {
                texture: Some(view.texture),
                size: [view.side as f32; 2],
            })
        };
        match of.kind {
            Kind::Glyph => atlas(Atlas::Grey),
            Kind::ColorGlyph => atlas(Atlas::Color),
            Kind::Picture => {
                let texture = frame.picture_slots.texture(of.texture?)?;
                Some(Sampled {
                    texture: Some(texture),
                    size: [texture.width() as f32, texture.height() as f32],
                })
            }
            Kind::Shadow | Kind::Glass | Kind::Quad | Kind::Line => Some(Sampled {
                texture: None,
                size: [1.0; 2],
            }),
        }
    }

    /// Binds the pipeline, the instances and the samplers of `kind`'s draws on `strip`, and scissors them to
    /// it: the strips beside it are other parts of the page.
    fn bind_backdrop(&self, strip: &PageStrip, kind: Kind) -> Result<(), RenderError> {
        let Some(Open::Page(pass, _)) = &self.open else {
            return Err(BAD_STEP);
        };
        let pipeline = self.inputs.pipelines.backdrop(kind).ok_or(BAD_STEP)?;
        pass.scissor(strip.place);
        pass.0.setRenderPipelineState(pipeline);
        set_array(&pass.0, self.inputs.frame, kind_index(kind));
        if matches!(kind, Kind::Glyph | Kind::ColorGlyph | Kind::Picture) {
            set_samplers(&pass.0, self.inputs.frame.pipelines);
        }
        Ok(())
    }

    /// Binds what the draws that follow on `strip` sample, and pushes its size with the strip's map.
    fn bind_sampled(&self, strip: &PageStrip, sampled: &Sampled<'_>) -> Result<(), RenderError> {
        let Some(Open::Page(pass, extent)) = &self.open else {
            return Err(BAD_STEP);
        };
        let push = PushBlock {
            surface_origin: strip.target_corner(),
            ..PushBlock::new(*extent, sampled.size)
        };
        set_push(&pass.0, &push);
        // SAFETY: the push block is 48 bytes, far below the 4 KiB `setFragmentBytes` takes, copied by
        // Metal before this returns, at `PUSH_BUFFER`, below Metal's 31 buffer slots. The backdrop
        // variants' fragment stages read the map from it.
        unsafe {
            pass.0.setFragmentBytes_length_atIndex(
                NonNull::from(bytes_of(&push)).cast::<c_void>(),
                size_of::<PushBlock>(),
                usize::from(PUSH_BUFFER),
            );
        }
        if let Some(texture) = sampled.texture {
            set_texture(&pass.0, texture);
        }
        Ok(())
    }
}

/// One pass of the blur over a layer's target: from level `source` to the one below it, or up to the
/// rung of its number.
pub(crate) struct BlurPass {
    pass: RenderPass,
    source: u8,
    /// The level whose size the pass writes at.
    to: u8,
    /// The size of the target's level 0.
    half: Size,
}

impl BlurPass {
    /// Begins the pass `pass` from level `source` on `target`, read through `sampler` (linear, clamped to
    /// the edge: the renderer's `Pipelines::linear`). A pass up to rung 1 of a target with no texture for
    /// it is refused.
    pub(crate) fn begin(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        (pipelines, sampler): (&GlassPipelines, &ProtocolObject<dyn MTLSamplerState>),
        target: &LayerTarget,
        (pass, source): (Pass, u8),
    ) -> Result<BlurPass, RenderError> {
        let (texture, to) = match pass {
            Pass::Down => (target.level(source + 1), source + 1),
            Pass::Up => (target.rung(source).ok_or(BAD_STEP)?, rung_level(source)),
        };
        let render = RenderPass::begin(command_buffer, texture, Some(NOTHING))?;
        render.0.setRenderPipelineState(pipelines.blur(pass));
        // SAFETY: the texture and the sampler outlive the command buffer, which retains what it uses
        // until it completes; the indices are the slot table's, far below Metal's 31 textures and 16
        // samplers. The pass reads level `source` and writes another texture.
        unsafe {
            render
                .0
                .setFragmentTexture_atIndex(Some(target.level(source)), usize::from(ATLAS_TEXTURE));
            render
                .0
                .setFragmentSamplerState_atIndex(Some(sampler), usize::from(LINEAR_SAMPLER));
        }
        Ok(BlurPass {
            pass: render,
            source,
            to,
            half: target.size(),
        })
    }

    /// Blurs `region` (of level 0), with taps that stay inside it.
    pub(crate) fn draw(&self, region: PixelRect) {
        let params = BlurParams::of_region(region, self.source, self.half);
        self.pass.scissor(level_region(region, self.to));
        draw_full_triangle(&self.pass, &params);
    }
}

/// Draws the blur shaders' one triangle over `pass`'s scissor, with `params`.
fn draw_full_triangle(pass: &RenderPass, params: &BlurParams) {
    // SAFETY: the parameters are 32 bytes, far below the 4 KiB `setFragmentBytes` takes, copied by
    // Metal before it returns, at `PUSH_BUFFER`, below 31. The draw's 3 vertices are the count
    // `vs_main` reads by `[[vertex_id]]`, with no buffer.
    unsafe {
        pass.0.setFragmentBytes_length_atIndex(
            NonNull::from(bytes_of(params)).cast::<c_void>(),
            size_of::<BlurParams>(),
            usize::from(PUSH_BUFFER),
        );
        pass.0
            .drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
    }
}
