//! What the backends share about their pipelines, with no pipeline object in it: the push
//! constant block's size, the instance layouts that feed each shader, which set of pipelines a
//! frame draws with, and which render pass a draw is recorded in. Vulkan builds its pipelines
//! from the layouts, and the Metal backend its vertex descriptors.

use std::mem::{offset_of, size_of};

use bytemuck::{Pod, Zeroable};

use crate::geometry::Size;
use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, OpaqueInstance,
    PictureInstance, QuadInstance, ShadowInstance,
};
use crate::vertex_format::VertexFormat;

/// The size of the push constant block of `common.wgsl`:
///
/// - `viewport.xy, atlas_size.xy` as `f32`, 16 bytes, which every pipeline bind pushes;
/// - the batch's sequence base as `u32`, 4 bytes, pushed once for each grey glyph batch and each run of
///   glass surfaces of a depth frame's pass B, whose two shaders alone read it;
/// - 12 reserved bytes;
/// - the backdrop map, `surface_origin.xy` as `f32`, 8 bytes, which only the
///   glass pass's backdrop variants read;
/// - 8 reserved bytes.
///
/// The vertex stage alone reads it, but for the backdrop variants, whose fragment stages read the
/// map too.
pub(crate) const PUSH_CONSTANT_BYTES: u32 = 48;

/// The push block, as `common.wgsl` declares it.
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

#[cfg_attr(
    not(any(test, feature = "glass", target_vendor = "apple")),
    expect(
        dead_code,
        reason = "Vulkan pushes the whole block for the glass pass's backdrops alone"
    )
)]
impl PushBlock {
    /// The block of a main-pass bind: `viewport` and the size of the texture the pipeline samples,
    /// in pixels. The sequence base, the backdrop map and the reserved words are 0: the main pass's shaders
    /// read no map, and pass B's number has a push of its own.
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
}

pub(crate) const F4: VertexFormat = VertexFormat::F32x4;
pub(crate) const F1: VertexFormat = VertexFormat::F32;
/// Four `u16`, read by the shader as `vec4<u32>`.
#[cfg_attr(
    target_os = "ios",
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const U16X4: VertexFormat = VertexFormat::U16x4;
/// One `u32`.
pub(crate) const U1: VertexFormat = VertexFormat::U32;

/// How one instance struct feeds a pipeline: its stride, and per shader
/// `@location` (attribute `i` is location `i`) the format and byte offset.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InstanceLayout {
    pub stride: usize,
    pub attrs: &'static [(VertexFormat, usize)],
}

pub(crate) const SHADOW_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<ShadowInstance>(),
    attrs: &[
        (F4, offset_of!(ShadowInstance, bounds)),
        (F4, offset_of!(ShadowInstance, color)),
        (F4, offset_of!(ShadowInstance, clip)),
        (F1, offset_of!(ShadowInstance, radius)),
        (F1, offset_of!(ShadowInstance, blur)),
    ],
};

pub(crate) const QUAD_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<QuadInstance>(),
    attrs: &[
        (F4, offset_of!(QuadInstance, bounds)),
        (F4, offset_of!(QuadInstance, radii)),
        (F4, offset_of!(QuadInstance, fill)),
        (F4, offset_of!(QuadInstance, border)),
        (F4, offset_of!(QuadInstance, clip)),
        (F1, offset_of!(QuadInstance, border_width)),
    ],
};

pub(crate) const LINE_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<LineInstance>(),
    attrs: &[
        (F4, offset_of!(LineInstance, points)),
        (F4, offset_of!(LineInstance, color)),
        (F4, offset_of!(LineInstance, clip)),
        (F1, offset_of!(LineInstance, half_width)),
    ],
};

pub(crate) const GLYPH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<GlyphInstance>(),
    attrs: &[
        (F4, offset_of!(GlyphInstance, bounds)),
        (F4, offset_of!(GlyphInstance, uv)),
        (F4, offset_of!(GlyphInstance, color)),
        (F4, offset_of!(GlyphInstance, clip)),
    ],
};

pub(crate) const COLOR_GLYPH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<ColorGlyphInstance>(),
    attrs: &[
        (F4, offset_of!(ColorGlyphInstance, bounds)),
        (F4, offset_of!(ColorGlyphInstance, uv)),
        (F4, offset_of!(ColorGlyphInstance, clip)),
        (F1, offset_of!(ColorGlyphInstance, opacity)),
        // The darken factor, at byte 56, after the paint-order number's four bytes at 52.
        (F1, offset_of!(ColorGlyphInstance, color_factor)),
    ],
};

/// The picture: the colour glyph's inputs with the corner radii before the clip. The paint-order
/// number, at byte 68, and the generation, at byte 76, are no attribute.
pub(crate) const PICTURE_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<PictureInstance>(),
    attrs: &[
        (F4, offset_of!(PictureInstance, bounds)),
        (F4, offset_of!(PictureInstance, uv)),
        (F4, offset_of!(PictureInstance, radii)),
        (F4, offset_of!(PictureInstance, clip)),
        (F1, offset_of!(PictureInstance, opacity)),
        // The darken factor, at byte 72, after the paint-order number's four bytes at 68.
        (F1, offset_of!(PictureInstance, color_factor)),
    ],
};

/// The glass surface: nine vectors, the border's width, the darken factor, the place's origin, the
/// opacity, and the two reads' places on the blur ladder with the blurred one's share of the bend: 16
/// attributes, as many as every Vulkan device takes. The fallback, the paint-order number and the
/// flags, from byte 172, are no attribute.
pub(crate) const GLASS_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<GlassInstance>(),
    attrs: &[
        (F4, offset_of!(GlassInstance, bounds)),
        (F4, offset_of!(GlassInstance, radii)),
        (F4, offset_of!(GlassInstance, border)),
        (F4, offset_of!(GlassInstance, clip)),
        (F4, offset_of!(GlassInstance, tone)),
        (F4, offset_of!(GlassInstance, lens_rim)),
        (F4, offset_of!(GlassInstance, rim_c)),
        (F4, offset_of!(GlassInstance, rim_mix)),
        (F4, offset_of!(GlassInstance, backdrop)),
        (F1, offset_of!(GlassInstance, border_width)),
        (F1, offset_of!(GlassInstance, color_factor)),
        (U1, offset_of!(GlassInstance, backdrop_origin)),
        (F1, offset_of!(GlassInstance, opacity)),
        (F1, offset_of!(GlassInstance, sharp_read)),
        (F1, offset_of!(GlassInstance, blurred_read)),
        (F1, offset_of!(GlassInstance, blurred_bend)),
    ],
};

/// The flat opaque rectangle (`opaque.wgsl`): 28 bytes read of the 32 of an `OpaqueInstance`,
/// the last 4 are padding.
#[cfg_attr(
    target_os = "ios",
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const OPAQUE_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<OpaqueInstance>(),
    attrs: &[
        (U16X4, offset_of!(OpaqueInstance, rect)),
        (F4, offset_of!(OpaqueInstance, fill)),
        (U1, offset_of!(OpaqueInstance, sequence)),
    ],
};

/// Which pipelines draw the kinds that have variants: today's, with the coordinates
/// interpolated from the vertices; the position variants of the four kinds with interpolated
/// coordinates, which compute them from the fragment's position (`shaders/*_position.wgsl`);
/// or the clamped variants, which also apply the clip in the vertex stage
/// (`shaders/*_clamped.wgsl`). Lines have today's pipeline in the first two sets. The clamped
/// set has a line pipeline with no clip test beside it, for the lines that lie inside their
/// clip (`Pipelines::line_pipeline`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PipelineSet {
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    Interpolated,
    Position,
    Clamped,
}

/// The render pass a group's pipelines are made for, and a draw is recorded in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenderPassUse {
    /// Today's pass: one colour attachment, and the framebuffers made with the swapchain.
    ColourOnly,
    /// One colour attachment and a lazily allocated D16 depth attachment.
    ColourDepth,
}
