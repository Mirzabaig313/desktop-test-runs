//! Encoding one frame's draws: the push block, and the walk over the Vulkan backend's draw plan
//! that turns each step into Metal render commands.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::NonNull;

use bytemuck::{Pod, Zeroable, bytes_of};
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLBuffer, MTLPrimitiveType, MTLRenderCommandEncoder, MTLTexture};

use super::atlas;
use super::pipelines::Pipelines;
use super::pipelines::slots::{
    ATLAS_TEXTURE, INSTANCE_BUFFER, LINEAR_SAMPLER, NEAREST_SAMPLER, PUSH_BUFFER,
};
use crate::backend::{Atlas, RenderError};
use crate::draw_plan::{DrawPlan, FrameLayout, PipelineRef, Step, plan_draws};
use crate::frame::AtlasUse;
use crate::geometry::Size;
use crate::lines::LineRoutes;
use crate::pack::ARRAYS;
use crate::pipelines::{PUSH_CONSTANT_BYTES, PipelineSet};
use crate::scene::Batch;

/// The push block of `common.wgsl`, as naga's MSL declares it: the viewport and the atlas size
/// as `f32` pairs, the batch's sequence base, and 12 reserved bytes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PushBlock {
    pub(super) viewport: [f32; 2],
    pub(super) atlas_size: [f32; 2],
    pub(super) sequence_base: u32,
    pub(super) reserved: [u32; 3],
}

const _: () = assert!(size_of::<PushBlock>() == PUSH_CONSTANT_BYTES as usize);

/// The push block of a bind: `viewport` in pixels and the side of the atlas the pipeline
/// samples as `f32` in both lanes, 1.0 without an atlas (as `draw_batches_with` pushes it). The
/// sequence base and the reserved words are 0: no pass B draws in this backend.
pub(crate) fn push_block(viewport: Size, atlas_side: Option<u32>) -> PushBlock {
    let side = atlas_side.map_or(1.0, |side| side as f32);
    PushBlock {
        viewport: [viewport.w as f32, viewport.h as f32],
        atlas_size: [side, side],
        sequence_base: 0,
        reserved: [0; 3],
    }
}

/// An atlas texture and its side in texels.
pub(crate) struct AtlasView<'a> {
    pub(crate) texture: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) side: u32,
}

/// What a frame's draws read: the pipelines, the ring holding the packed instances, where each
/// array lies in it and how many instances it kept, the scene's batches, the viewport and the
/// atlases (index 0 grey, 1 colour; `None` for one that has no texture).
pub(crate) struct EncodeFrame<'a> {
    pub(crate) pipelines: &'a Pipelines,
    pub(crate) ring: &'a ProtocolObject<dyn MTLBuffer>,
    pub(crate) arrays: [(u64, u32); ARRAYS],
    pub(crate) batches: &'a [Batch],
    pub(crate) viewport: Size,
    pub(crate) atlases: [Option<AtlasView<'a>>; 2],
}

/// Encodes every draw of the frame into `encoder`, in the order the Vulkan plan gives for a
/// plain frame drawn with the position shaders. A step that frame never has is refused.
///
/// The ring must hold the arrays `frame.arrays` names, with no command buffer writing them.
pub(crate) fn encode_draws(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
) -> Result<(), RenderError> {
    let routes = LineRoutes::new();
    let plan = DrawPlan {
        layout: FrameLayout::Plain,
        set: PipelineSet::Position,
        atlases: AtlasUse {
            grey: frame.atlases[atlas::index(Atlas::Grey)].is_some(),
            color: frame.atlases[atlas::index(Atlas::Color)].is_some(),
        },
        counts: frame.arrays.map(|(_, count)| count),
        runs: &[],
        routes: &routes,
    };
    let mut result = Ok(());
    plan_draws(&plan, frame.batches, &mut |step| {
        if result.is_ok() {
            result = carry_out(encoder, frame, step);
        }
    });
    result
}

/// The refusal of a step the plain position frame never has.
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
            // SAFETY: the pipeline and the instance buffer of this draw were bound by the `Bind`
            // before it (`plan_draws` keeps that order), the plan draws only instances the ring
            // kept (`first + count` is at most the array's count, from `frame.arrays`), and the
            // strip has 4 vertices, the count the vertex stage's `[[vertex_id]]` reads.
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
        Step::GlyphBase(_) => refuse_step(),
    }
}

/// Binds the pipeline of a kind, its ring array, the push block, and for a glyph kind the atlas
/// and both samplers.
fn bind(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    frame: &EncodeFrame<'_>,
    pipeline: PipelineRef,
    array: usize,
) -> Result<(), RenderError> {
    let PipelineRef::Kind(PipelineSet::Position, kind) = pipeline else {
        return refuse_step();
    };
    let Some(&(offset, _)) = frame.arrays.get(array) else {
        return refuse_step();
    };
    let binding = pipeline.binding();
    let side = frame.atlases[atlas::index(binding.push)]
        .as_ref()
        .map(|atlas| atlas.side);
    let push = push_block(frame.viewport, side);
    let Some(state) = frame.pipelines.state(kind) else {
        return refuse_step();
    };
    encoder.setRenderPipelineState(state);
    // SAFETY: `offset` lies inside the ring and starts the array the packer wrote there (from
    // `frame.arrays`); `INSTANCE_BUFFER` is below Metal's 31 buffer slots. The push block is 32
    // bytes, far below the 4 KiB `setVertexBytes` takes, copied by Metal before this returns,
    // at `PUSH_BUFFER`, also below 31.
    unsafe {
        encoder.setVertexBuffer_offset_atIndex(
            Some(frame.ring),
            offset as usize,
            usize::from(INSTANCE_BUFFER),
        );
        encoder.setVertexBytes_length_atIndex(
            NonNull::from(bytes_of(&push)).cast::<c_void>(),
            size_of::<PushBlock>(),
            usize::from(PUSH_BUFFER),
        );
    }
    let Some(sampled) = binding.set else {
        return Ok(());
    };
    let view = frame.atlases[atlas::index(sampled)]
        .as_ref()
        .ok_or(RenderError::Unsupported("metal atlas"))?;
    // SAFETY: the texture and the samplers outlive the command buffer (the renderer keeps the
    // pipelines, and an atlas texture a resize replaced stays alive because the command buffer
    // retains every resource it uses until it completes); the texture index and both sampler
    // indices are far below Metal's 31 textures and 16 samplers.
    unsafe {
        encoder.setFragmentTexture_atIndex(Some(view.texture), usize::from(ATLAS_TEXTURE));
        encoder.setFragmentSamplerState_atIndex(
            Some(frame.pipelines.nearest()),
            usize::from(NEAREST_SAMPLER),
        );
        encoder.setFragmentSamplerState_atIndex(
            Some(frame.pipelines.linear()),
            usize::from(LINEAR_SAMPLER),
        );
    }
    Ok(())
}
