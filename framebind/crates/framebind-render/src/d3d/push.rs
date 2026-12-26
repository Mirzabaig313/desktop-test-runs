//! The push block of `common.wgsl` as the Direct3D 11 shaders read it: a constant buffer at `b0`,
//! which naga declares as `cbuffer pc { PushConstants pc; }` from the composition's `var<uniform>`.
//! Its members fall on the same offsets as the push constants of the other backends: no `float2`
//! crosses a 16-byte row, so HLSL's packing adds no padding. Pure, so it is tested anywhere.

use std::mem::size_of;

use bytemuck::{Pod, Zeroable};

use crate::geometry::Size;
use crate::pipelines::PUSH_CONSTANT_BYTES;

/// The block: the viewport and the size of the texture the pipeline reads as `f32` pairs, the
/// batch's sequence base, 12 reserved bytes, the surface position of a backdrop target's corner and
/// 8 reserved bytes. Metal's `PushBlock` is its twin; the main pass of both writes only the first two
/// pairs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct PushBlock {
    pub(crate) viewport: [f32; 2],
    pub(crate) atlas_size: [f32; 2],
    pub(crate) sequence_base: u32,
    pub(crate) reserved: [u32; 3],
    pub(crate) surface_origin: [f32; 2],
    pub(crate) reserved_end: [u32; 2],
}

const _: () = assert!(size_of::<PushBlock>() == PUSH_CONSTANT_BYTES as usize);
// A constant buffer's size is a multiple of 16 bytes.
const _: () = assert!(size_of::<PushBlock>().is_multiple_of(16));

impl PushBlock {
    /// The block of a bind: `viewport` and the width and height of the texture the pipeline reads, in
    /// pixels. The sequence base, the backdrop corner and the reserved words are 0: this backend draws
    /// no depth pass and no glass pass.
    pub(crate) fn new(viewport: Size, atlas_size: [f32; 2]) -> PushBlock {
        PushBlock {
            viewport: [viewport.w as f32, viewport.h as f32],
            atlas_size,
            sequence_base: 0,
            reserved: [0; 3],
            surface_origin: [0.0; 2],
            reserved_end: [0; 2],
        }
    }

    /// The block of a pipeline's bind: the side of the atlas it samples in both lanes, 1.0 without one
    /// (a picture's own size comes with its texture step).
    pub(crate) fn of_bind(viewport: Size, atlas_side: Option<u32>) -> PushBlock {
        PushBlock::new(viewport, [atlas_side.map_or(1.0, |side| side as f32); 2])
    }
}
