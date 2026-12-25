//! Carrying out the glass plan's steps: for each layer that is not reused, one render pass that clears
//! its target and draws every surface's backdrop into its place, then one render pass for each blur
//! pass, over the places of the surfaces whose plan has its level.
//!
//! A blur pass reads one level and writes its neighbour in place. A level's old pixels are wanted
//! only where a surface's blur turns round on it (the deepest level of that surface): then the pass
//! loads them, and otherwise it clears the level, which a tile-based GPU does for nothing and which
//! leaves no earlier frame's pixels outside the places.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::NonNull;

use bytemuck::{Pod, Zeroable, bytes_of};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLLoadAction, MTLPrimitiveType,
    MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLSamplerState, MTLScissorRect,
    MTLStoreAction, MTLTexture,
};

use super::super::METAL_ALLOCATION_FAILED;
use super::super::atlas;
use super::super::encode::{EncodeFrame, PushBlock, set_atlas, set_instances};
use super::super::pipelines::slots::{ATLAS_TEXTURE, LINEAR_SAMPLER, PUSH_BUFFER};
use super::{GlassPipelines, LayerTarget};
use crate::backend::{Atlas, RenderError};
use crate::clip::PixelRect;
use crate::color::{Rgba, to_linear_premul};
use crate::draw_plan::glass::{GlassPlan, GlassStep, GlassSurface, MAX_GLASS_LAYERS};
use crate::geometry::Size;
use crate::glass::{Pass, level_region, level_size};
use crate::scene::{Kind, kind_index};

/// The refusal of a step whose layer, surface or order the plan never gives.
const BAD_STEP: RenderError = RenderError::Unsupported("metal glass step");

/// The parameters of `blur_common.wgsl`, as naga's MSL declares them: the source level's size,
/// the tap offset and a reserved word, then the region the taps stay in.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurParams {
    source_size: [f32; 2],
    offset: f32,
    reserved: f32,
    region: [f32; 4],
}

const _: () = assert!(size_of::<BlurParams>() == 32);

/// What the passes read.
pub(super) struct Inputs<'a> {
    pub(super) plan: &'a GlassPlan,
    pub(super) pipelines: &'a GlassPipelines,
    pub(super) targets: &'a [Option<LayerTarget>; MAX_GLASS_LAYERS],
    pub(super) frame: &'a EncodeFrame<'a>,
    /// What each target is cleared to: the frame's clear colour.
    pub(super) clear: Rgba,
}

/// A render pass on one texture. It ends when it is dropped, on an error too: an encoder must end
/// before its command buffer goes.
pub(crate) struct RenderPass(Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>);

impl RenderPass {
    /// A pass on `texture`, its old pixels kept or replaced by a colour.
    fn begin(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        texture: &ProtocolObject<dyn MTLTexture>,
        start: Start,
    ) -> Result<RenderPass, RenderError> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        // SAFETY: attachment 0 is below Metal's 8 colour attachments, and the array belongs to the
        // descriptor just made.
        let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(texture));
        match start {
            Start::Load => attachment.setLoadAction(MTLLoadAction::Load),
            Start::Clear(color) => {
                attachment.setLoadAction(MTLLoadAction::Clear);
                let [red, green, blue, alpha] = to_linear_premul(color).map(f64::from);
                attachment.setClearColor(MTLClearColor {
                    red,
                    green,
                    blue,
                    alpha,
                });
            }
        }
        attachment.setStoreAction(MTLStoreAction::Store);
        command_buffer
            .renderCommandEncoderWithDescriptor(&pass)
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

/// What a render pass finds in its texture.
#[derive(Clone, Copy)]
enum Start {
    Load,
    Clear(Rgba),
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
    Backdrop(RenderPass),
    Blur(BlurPass),
}

struct Walk<'a> {
    command_buffer: &'a ProtocolObject<dyn MTLCommandBuffer>,
    inputs: &'a Inputs<'a>,
    open: Option<Open>,
    /// The surface and kind whose pipeline, place and instances the backdrop pass has bound.
    bound: Option<(u16, Kind)>,
}

impl Walk<'_> {
    fn carry_out(&mut self, step: GlassStep) -> Result<(), RenderError> {
        match step {
            GlassStep::BackdropBegin { layer, .. } => {
                self.close();
                let target = self.target(layer)?;
                let start = Start::Clear(self.inputs.clear);
                let pass = RenderPass::begin(self.command_buffer, target.level(0), start)?;
                self.open = Some(Open::Backdrop(pass));
                Ok(())
            }
            GlassStep::BackdropDraw {
                surface,
                kind,
                first,
                count,
            } => self.draw_backdrop(surface, kind, (first, count)),
            GlassStep::Blur {
                layer,
                pass,
                source,
            } => {
                self.close();
                let keep = pass == Pass::Up && self.turns_round(layer, source);
                let target = self.target(layer)?;
                let blur = BlurPass::begin(
                    self.command_buffer,
                    (self.inputs.pipelines, self.inputs.frame.pipelines.linear()),
                    target,
                    (pass, source, keep),
                )?;
                self.open = Some(Open::Blur(blur));
                Ok(())
            }
            GlassStep::BlurRegion { surface } => {
                let surface = self.surface(surface)?;
                let Some(Open::Blur(blur)) = &self.open else {
                    return Err(BAD_STEP);
                };
                blur.draw(surface.region, surface.plan.offset_texels());
                Ok(())
            }
            GlassStep::BackdropEnd { .. } => {
                self.close();
                Ok(())
            }
        }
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

    /// Whether the deepest level of a surface of `layer` is the one the pass up from `source` writes:
    /// that surface's blur reads it in the next pass, as the passes down left it.
    fn turns_round(&self, layer: u8, source: u8) -> bool {
        let surfaces = self.inputs.plan.surfaces().iter();
        surfaces
            .filter(|s| s.layer == layer)
            .any(|s| s.plan.levels() == source)
    }

    /// Draws `count` instances of `kind` from `first` into `surface`'s place: the ones the ring kept,
    /// and no glyph while its atlas has no texture.
    fn draw_backdrop(
        &mut self,
        surface: u16,
        kind: Kind,
        (first, count): (u32, u32),
    ) -> Result<(), RenderError> {
        let frame = self.inputs.frame;
        let (_, kept) = frame.arrays[kind_index(kind)];
        let end = (first + count).min(kept);
        let sampled = match kind {
            Kind::Glyph => Some(Atlas::Grey),
            Kind::ColorGlyph => Some(Atlas::Color),
            _ => None,
        };
        let no_atlas = sampled.is_some_and(|which| frame.atlases[atlas::index(which)].is_none());
        if end <= first || no_atlas {
            return Ok(());
        }
        if self.bound != Some((surface, kind)) {
            self.bind_backdrop(surface, kind, sampled)?;
            self.bound = Some((surface, kind));
        }
        let Some(Open::Backdrop(pass)) = &self.open else {
            return Err(BAD_STEP);
        };
        // SAFETY: the pipeline, the instance array and the push block of `kind` are bound (above),
        // `first..end` lies inside the instances the ring kept of it, and the strip has 4 vertices,
        // the count the vertex stage's `[[vertex_id]]` reads.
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

    /// Binds what `kind`'s draws into `surface`'s place read, and scissors them to the place: an
    /// instance under two surfaces is drawn for each, and neither draw may write the other's place.
    fn bind_backdrop(
        &self,
        surface: u16,
        kind: Kind,
        sampled: Option<Atlas>,
    ) -> Result<(), RenderError> {
        let surface = self.surface(surface)?;
        let Some(Open::Backdrop(pass)) = &self.open else {
            return Err(BAD_STEP);
        };
        let frame = self.inputs.frame;
        let side = sampled
            .and_then(|which| frame.atlases[atlas::index(which)].as_ref())
            .map_or(1.0, |view| view.side as f32);
        let map = surface.surface_map();
        let push = PushBlock {
            surface_origin: map.origin,
            surface_scale: map.scale,
            ..PushBlock::new(self.target(surface.layer)?.size(), [side; 2])
        };
        let pipeline = self.inputs.pipelines.backdrop(kind).ok_or(BAD_STEP)?;
        pass.scissor(surface.region);
        pass.0.setRenderPipelineState(pipeline);
        set_instances(&pass.0, frame, kind_index(kind), &push);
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
        match sampled {
            Some(which) => set_atlas(&pass.0, frame, which),
            None => Ok(()),
        }
    }
}

/// One pass of the blur over a layer's target: from level `source` to the one below or above it.
pub(crate) struct BlurPass {
    pass: RenderPass,
    source: u8,
    to: u8,
    /// The size of the source level.
    source_size: Size,
}

impl BlurPass {
    /// Begins the pass `pass` from `source` on `target`, read through `sampler` (linear, clamped to the
    /// edge: the renderer's `Pipelines::linear`), with the old pixels of the level it writes
    /// kept when `keep` says so.
    pub(crate) fn begin(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        (pipelines, sampler): (&GlassPipelines, &ProtocolObject<dyn MTLSamplerState>),
        target: &LayerTarget,
        (pass, source, keep): (Pass, u8, bool),
    ) -> Result<BlurPass, RenderError> {
        let to = match pass {
            Pass::Down => source + 1,
            Pass::Up => source - 1,
        };
        let start = if keep {
            Start::Load
        } else {
            Start::Clear(NOTHING)
        };
        let render = RenderPass::begin(command_buffer, target.level(to), start)?;
        render.0.setRenderPipelineState(pipelines.blur(pass));
        // SAFETY: the texture and the sampler outlive the command buffer, which retains what it uses
        // until it completes; the indices are the slot table's, far below Metal's 31 textures and 16
        // samplers. The pass reads level `source` and writes level `to`, which are two textures.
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
            source_size: level_size(target.size(), source),
        })
    }

    /// Blurs `region` (of level 0), with taps `offset` texels apart that stay inside it.
    pub(crate) fn draw(&self, region: PixelRect, offset: f32) {
        let from = level_region(region, self.source);
        let edges = [from.x, from.y, from.x + from.w, from.y + from.h];
        let params = BlurParams {
            source_size: [self.source_size.w as f32, self.source_size.h as f32],
            offset,
            reserved: 0.0,
            region: edges.map(|edge| edge as f32),
        };
        self.pass.scissor(level_region(region, self.to));
        // SAFETY: the parameters are 32 bytes, far below the 4 KiB `setFragmentBytes` takes, copied by
        // Metal before it returns, at `PUSH_BUFFER`, below 31. The draw's 3 vertices are the count
        // `vs_main` reads by `[[vertex_id]]`, with no buffer.
        unsafe {
            self.pass.0.setFragmentBytes_length_atIndex(
                NonNull::from(bytes_of(&params)).cast::<c_void>(),
                size_of::<BlurParams>(),
                usize::from(PUSH_BUFFER),
            );
            self.pass
                .0
                .drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
        }
    }
}
