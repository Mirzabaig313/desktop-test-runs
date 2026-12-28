//! Turns the steps of the draw plan, which the Vulkan backend shares, into Metal render commands.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::NonNull;

use bytemuck::bytes_of;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLBuffer, MTLPrimitiveType, MTLRenderCommandEncoder, MTLTexture};

use super::atlas;
use super::glass::GlassPass;
use super::pictures::Pictures;
use super::pipelines::Pipelines;
use super::pipelines::slots::{
    ATLAS_TEXTURE, INSTANCE_BUFFER, LIGHT_BLUR_TEXTURE, LINEAR_SAMPLER, NEAREST_SAMPLER,
    PUSH_BUFFER, WIDE_BLURS_TEXTURE,
};
use crate::backend::{Atlas, RenderError, TextureSlot};
use crate::draw_plan::PictureTextures;
use crate::draw_plan::{DrawPlan, FrameLayout, PipelineRef, PlannedFrame, Step, plan_draws};
use crate::frame::AtlasUse;
use crate::geometry::Size;
use crate::lines::LineRoutes;
use crate::pack::ARRAYS;
use crate::pipelines::PipelineSet;
pub(crate) use crate::pipelines::PushBlock;
use crate::scene::Batch;
use crate::scene::{Clipped, Kind, Picture};

/// The atlas size is 1.0 without an atlas.
pub(crate) fn push_block(viewport: Size, atlas_side: Option<u32>) -> PushBlock {
    PushBlock::new(viewport, [atlas_side.map_or(1.0, |side| side as f32); 2])
}

pub(crate) struct AtlasView<'a> {
    pub(crate) texture: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) side: u32,
}

/// What a frame's draws read.
pub(crate) struct EncodeFrame<'a> {
    pub(crate) pipelines: &'a Pipelines,
    pub(crate) ring: &'a ProtocolObject<dyn MTLBuffer>,
    pub(crate) arrays: [(u64, u32); ARRAYS],
    pub(crate) batches: &'a [Batch],
    pub(crate) viewport: Size,
    pub(crate) atlases: [Option<AtlasView<'a>>; 2],
    pub(crate) glass: &'a GlassPass,
    /// The scene's pictures, whose slots the plan reads.
    pub(crate) pictures: &'a [Clipped<Picture>],
    pub(super) picture_slots: &'a Pictures,
}

/// Encodes every draw of the frame. Returns what the plan found of the pictures: the slots it drew
/// nothing for.
///
/// No command buffer may write the ring while this one reads it.
pub(crate) fn encode_draws(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
) -> Result<PlannedFrame, RenderError> {
    let routes = LineRoutes::new();
    let plan = DrawPlan {
        layout: FrameLayout::Plain,
        set: PipelineSet::Position,
        atlases: AtlasUse {
            grey: frame.atlases[atlas::index(Atlas::Grey)].is_some(),
            color: frame.atlases[atlas::index(Atlas::Color)].is_some(),
        },
        glass: frame.glass.form(),
        counts: frame.arrays.map(|(_, count)| count),
        runs: &[],
        routes: &routes,
        textures: PictureTextures {
            pictures: frame.pictures,
            held: frame.picture_slots.held(),
        },
    };
    let mut result = Ok(());
    let planned = plan_draws(&plan, frame.batches, &mut |step| {
        if result.is_ok() {
            result = carry_out(encoder, frame, step);
        }
    });
    result.map(|()| planned)
}

/// The plan of a plain frame has no such step.
fn refuse_step() -> Result<(), RenderError> {
    debug_assert!(false, "the plain position plan has no such step");
    Err(RenderError::Unsupported("metal step"))
}

fn carry_out(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    step: Step,
) -> Result<(), RenderError> {
    match step {
        Step::Bind { pipeline, array } => bind(encoder, frame, pipeline, array),
        Step::Draw { first, count } => {
            // SAFETY: `plan_draws` gives the `Bind` for the pipeline and the instances before the
            // draw, and `first + count` is at most the number of instances the ring kept. The
            // vertex stage makes the strip's 4 vertices from `[[vertex_id]]`.
            unsafe {
                encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    count as usize,
                    first as usize,
                );
            }
            Ok(())
        }
        Step::GlyphBase(_) | Step::GlassBase(_) => refuse_step(),
        Step::Texture(slot) => bind_picture(encoder, frame, slot),
    }
}

/// Binds what a kind draws with. A picture's texture and its push block come with the
/// [`Step::Texture`] that follows.
fn bind(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    pipeline: PipelineRef,
    array: usize,
) -> Result<(), RenderError> {
    if let PipelineRef::Glass { layer } = pipeline {
        return bind_glass(encoder, frame, usize::from(layer), array);
    }
    let PipelineRef::Kind(PipelineSet::Position, kind) = pipeline else {
        return refuse_step();
    };
    if array >= ARRAYS {
        return refuse_step();
    }
    let binding = pipeline.binding();
    let side = frame.atlases[atlas::index(binding.push)]
        .as_ref()
        .map(|atlas| atlas.side);
    let push = push_block(frame.viewport, side);
    let Some(state) = frame.pipelines.state(kind) else {
        return refuse_step();
    };
    encoder.setRenderPipelineState(state);
    set_instances(encoder, frame, array, &push);
    match binding.set {
        Some(sampled) => set_atlas(encoder, frame, sampled),
        None => {
            if kind == Kind::Picture {
                set_samplers(encoder, frame.pipelines);
            }
            Ok(())
        }
    }
}

/// Binds the texture of `slot` and pushes its size, for the picture pipeline bound before it.
fn bind_picture(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    slot: TextureSlot,
) -> Result<(), RenderError> {
    // The plan gives the step only for a slot that has a texture.
    let Some(texture) = frame.picture_slots.texture(slot) else {
        return refuse_step();
    };
    let size = [texture.width() as f32, texture.height() as f32];
    set_push(encoder, &PushBlock::new(frame.viewport, size));
    set_texture(encoder, texture);
    Ok(())
}

fn bind_glass(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    layer: usize,
    array: usize,
) -> Result<(), RenderError> {
    let Some(draw) = frame.glass.surface_draw(layer).filter(|_| array < ARRAYS) else {
        return refuse_step();
    };
    let push = PushBlock::new(frame.viewport, [draw.size.w as f32, draw.size.h as f32]);
    encoder.setRenderPipelineState(draw.pipeline);
    set_instances(encoder, frame, array, &push);
    // SAFETY: the command buffer retains what it uses, and the slot table's indices are below
    // Metal's 31 textures and 16 samplers.
    unsafe {
        encoder.setFragmentTexture_atIndex(Some(draw.backdrop), usize::from(ATLAS_TEXTURE));
        encoder.setFragmentTexture_atIndex(Some(draw.light_blur), usize::from(LIGHT_BLUR_TEXTURE));
        encoder.setFragmentTexture_atIndex(Some(draw.wide_blurs), usize::from(WIDE_BLURS_TEXTURE));
        encoder.setFragmentSamplerState_atIndex(Some(draw.sampler), usize::from(LINEAR_SAMPLER));
    }
    Ok(())
}

fn set_instances(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    array: usize,
    push: &PushBlock,
) {
    set_array(encoder, frame, array);
    set_push(encoder, push);
}

pub(super) fn set_array(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    array: usize,
) {
    let (offset, _) = frame.arrays[array];
    // SAFETY: `offset` is where the packer put the array inside the ring, and `INSTANCE_BUFFER` is
    // below Metal's 31 buffer slots.
    unsafe {
        encoder.setVertexBuffer_offset_atIndex(
            Some(frame.ring),
            offset as usize,
            usize::from(INSTANCE_BUFFER),
        );
    }
}

pub(super) fn set_push(encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, push: &PushBlock) {
    // SAFETY: the push block is 48 bytes, below the 4 KiB limit of `setVertexBytes`. Metal copies
    // it before this returns. `PUSH_BUFFER` is below Metal's 31 buffer slots.
    unsafe {
        encoder.setVertexBytes_length_atIndex(
            NonNull::from(bytes_of(push)).cast::<c_void>(),
            size_of::<PushBlock>(),
            usize::from(PUSH_BUFFER),
        );
    }
}

fn set_atlas(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    sampled: Atlas,
) -> Result<(), RenderError> {
    let view = frame.atlases[atlas::index(sampled)]
        .as_ref()
        .ok_or(RenderError::Unsupported("metal atlas"))?;
    set_texture(encoder, view.texture);
    set_samplers(encoder, frame.pipelines);
    Ok(())
}

pub(super) fn set_texture(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    texture: &ProtocolObject<dyn MTLTexture>,
) {
    // SAFETY: the command buffer retains the texture, also one that a resize or a release lets go
    // of, and the index is below Metal's 31 textures.
    unsafe { encoder.setFragmentTexture_atIndex(Some(texture), usize::from(ATLAS_TEXTURE)) };
}

pub(super) fn set_samplers(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    pipelines: &Pipelines,
) {
    let samplers = [
        (pipelines.nearest(), NEAREST_SAMPLER),
        (pipelines.linear(), LINEAR_SAMPLER),
    ];
    for (sampler, slot) in samplers {
        // SAFETY: the command buffer retains the samplers, and both indices are below Metal's 16.
        unsafe { encoder.setFragmentSamplerState_atIndex(Some(sampler), usize::from(slot)) };
    }
}
