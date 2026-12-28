//! Carries out the glass plan's steps. Each row of strips of a surface's page takes two render
//! passes: one draws the strips on the page, one shrinks them into the layer's target. Then comes
//! one render pass for each pass of the blur.
//!
//! A pass over the page is constrained to the pixels its strips take, so a small surface on a large
//! page does not clear and store the whole texture. What lies past them is of an earlier pass, and
//! no shrink reads it.
//!
//! A blur pass clears what it writes. On a tile-based GPU that costs nothing, and it leaves no
//! pixels of an earlier frame outside the surfaces' places.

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

/// A step the plan never gives.
pub(super) const BAD_STEP: RenderError = RenderError::Unsupported("metal glass step");

pub(super) struct Inputs<'a> {
    pub(super) plan: &'a GlassPlan,
    pub(super) pipelines: &'a GlassPipelines,
    pub(super) targets: &'a [Option<LayerTarget>; MAX_GLASS_LAYERS],
    pub(super) page: &'a PageTarget,
    pub(super) frame: &'a EncodeFrame<'a>,
    /// The frame's clear colour.
    pub(super) clear: Rgba,
    /// Each pass over the page covers the whole texture, to time it.
    #[cfg(test)]
    pub(super) over_whole_page: bool,
}

/// A render pass on one texture. It ends when it is dropped, since an encoder must end before its
/// command buffer goes, on an error too.
pub(crate) struct RenderPass(Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>);

impl RenderPass {
    /// A pass on `texture`, cleared to `color`, or with its old pixels when there is none.
    fn begin(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        texture: &ProtocolObject<dyn MTLTexture>,
        color: Option<Rgba>,
    ) -> Result<RenderPass, RenderError> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        RenderPass::on(command_buffer, &pass, texture, color)
    }

    /// A pass on the first `extent` pixels of `texture`. Neither side may be 0, which Metal takes
    /// for the whole texture.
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
        // Set here so that the draws do not depend on Metal's default viewport for a constrained
        // target.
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

    fn on(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        pass: &MTLRenderPassDescriptor,
        texture: &ProtocolObject<dyn MTLTexture>,
        color: Option<Rgba>,
    ) -> Result<RenderPass, RenderError> {
        // SAFETY: index 0 is one of the 8 colour attachments Metal has.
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

    /// `place` lies on the pass's texture.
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

const NOTHING: Rgba = Rgba(0, 0, 0, 0);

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

enum Open {
    /// The size is the part of the page the pass covers.
    Page(RenderPass, Size),
    Shrink(RenderPass),
    Blur(BlurPass),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DrawOf {
    surface: u16,
    strip: u16,
    kind: Kind,
    /// The slot of a run of pictures.
    texture: Option<TextureSlot>,
}

/// A texture and its size in texels, or no texture and 1 by 1.
struct Sampled<'a> {
    texture: Option<&'a ProtocolObject<dyn MTLTexture>>,
    size: [f32; 2],
}

struct Walk<'a> {
    command_buffer: &'a ProtocolObject<dyn MTLCommandBuffer>,
    inputs: &'a Inputs<'a>,
    open: Option<Open>,
    /// The draw whose state is bound in the open pass.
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

    /// `keep` keeps the target's texels.
    fn begin_shrink(&mut self, surface: u16, keep: bool) -> Result<(), RenderError> {
        self.close();
        let level = self.target(self.surface(surface)?.layer)?.level(0);
        let start = (!keep).then_some(NOTHING);
        let pass = RenderPass::begin(self.command_buffer, level, start)?;
        pass.0
            .setRenderPipelineState(self.inputs.pipelines.shrink());
        // SAFETY: the command buffer retains the texture and the sampler, and the slot table's
        // indices are below Metal's 31 textures and 16 samplers. The pass reads the page and writes
        // level 0.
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

    /// Draws the instances the ring kept. As in the main pass, glyphs without an atlas and pictures
    /// without a texture are left out.
    fn draw_backdrop(&mut self, of: DrawOf, (first, count): (u32, u32)) -> Result<(), RenderError> {
        let (_, kept) = self.inputs.frame.arrays[kind_index(of.kind)];
        let end = (first + count).min(kept);
        let Some(sampled) = self.sampled(of).filter(|_| end > first) else {
            return Ok(());
        };
        if self.bound != Some(of) {
            let strip = self.strip(of.surface, of.strip)?;
            // From one picture slot to the next only the texture changes.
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
        // SAFETY: everything `of` needs is bound above, and `first..end` lies inside the instances
        // the ring kept. The vertex stage makes the strip's 4 vertices from `[[vertex_id]]`.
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

    /// `None` when the texture `of` samples does not exist.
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

    /// The scissor keeps the draws off the strips beside this one.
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

    fn bind_sampled(&self, strip: &PageStrip, sampled: &Sampled<'_>) -> Result<(), RenderError> {
        let Some(Open::Page(pass, extent)) = &self.open else {
            return Err(BAD_STEP);
        };
        let push = PushBlock {
            surface_origin: strip.target_corner(),
            ..PushBlock::new(*extent, sampled.size)
        };
        set_push(&pass.0, &push);
        // SAFETY: the push block is 48 bytes, below the 4 KiB limit of `setFragmentBytes`. Metal
        // copies it before this returns. `PUSH_BUFFER` is below Metal's 31 buffer slots.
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

/// One pass of the blur over a layer's target, down to the next level or up to a rung.
pub(crate) struct BlurPass {
    pass: RenderPass,
    source: u8,
    /// The level whose size the pass writes at.
    to: u8,
    /// The size of the target's level 0.
    half: Size,
}

impl BlurPass {
    /// `sampler` is linear and clamped to the edge. A pass up to rung 1 is refused when the target
    /// has no texture for it.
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
        // SAFETY: the command buffer retains the texture and the sampler, and the slot table's
        // indices are below Metal's 31 textures and 16 samplers. The pass reads level `source` and
        // writes another texture.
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

    /// Blurs `region`, in texels of level 0, with taps that stay inside it.
    pub(crate) fn draw(&self, region: PixelRect) {
        let params = BlurParams::of_region(region, self.source, self.half);
        self.pass.scissor(level_region(region, self.to));
        draw_full_triangle(&self.pass, &params);
    }
}

/// The scissor cuts the shaders' one triangle to the place that is drawn.
fn draw_full_triangle(pass: &RenderPass, params: &BlurParams) {
    // SAFETY: the parameters are 32 bytes, below the 4 KiB limit of `setFragmentBytes`. Metal
    // copies them before this returns. `PUSH_BUFFER` is below 31. `vs_main` makes the 3 vertices
    // from `[[vertex_id]]`, with no buffer.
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
