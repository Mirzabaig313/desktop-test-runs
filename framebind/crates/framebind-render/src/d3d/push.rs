//! The push block of `common.wgsl` as a constant buffer at `b0`. Its members have the same offsets
//! as in the other backends: no `float2` crosses a 16-byte row, so HLSL's packing adds no padding.

use std::mem::size_of;

use bytemuck::{Pod, Zeroable};

use crate::geometry::Size;
use crate::pipelines::PUSH_CONSTANT_BYTES;

/// The twin of Metal's `PushBlock`. This backend writes the first two members, and pass B's grey
/// glyphs `sequence_base`.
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
    /// `sequence_base` is set by a glyph batch of pass B, and this backend has no glass pass, so
    /// the other members are 0.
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

    /// The atlas size is 1.0 without an atlas.
    pub(crate) fn of_bind(viewport: Size, atlas_side: Option<u32>) -> PushBlock {
        PushBlock::new(viewport, [atlas_side.map_or(1.0, |side| side as f32); 2])
    }
}
