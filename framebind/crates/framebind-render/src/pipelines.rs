//! What the backends share about their pipelines: the push constants, the instance layouts, and the
//! names of the pipeline sets and render passes.

use std::mem::{offset_of, size_of};

use bytemuck::{Pod, Zeroable};

use crate::geometry::Size;
use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, OpaqueInstance,
    PictureInstance, QuadInstance, ShadowInstance,
};
use crate::vertex_format::VertexFormat;

/// The size of [`PushBlock`].
pub(crate) const PUSH_CONSTANT_BYTES: u32 = 48;

/// The push constants, laid out as in `common.wgsl`. `sequence_base` is only read by the depth
/// variants of grey glyphs and glass, and `surface_origin` only by the glass pass's backdrop
/// variants.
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
    /// The block for binding a pipeline. `atlas_size` is the size of the texture it samples.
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
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const U16X4: VertexFormat = VertexFormat::U16x4;
pub(crate) const U1: VertexFormat = VertexFormat::U32;

/// How an instance feeds a pipeline. Attribute `i` is `@location(i)`, given as format and offset.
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
        (F1, offset_of!(ColorGlyphInstance, color_factor)),
    ],
};

/// The paint-order number and the generation are not attributes.
pub(crate) const PICTURE_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<PictureInstance>(),
    attrs: &[
        (F4, offset_of!(PictureInstance, bounds)),
        (F4, offset_of!(PictureInstance, uv)),
        (F4, offset_of!(PictureInstance, radii)),
        (F4, offset_of!(PictureInstance, clip)),
        (F1, offset_of!(PictureInstance, opacity)),
        (F1, offset_of!(PictureInstance, color_factor)),
    ],
};

/// 16 attributes, the most that every Vulkan device supports. The fallback, the paint-order number
/// and the flags are therefore not attributes.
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

#[cfg_attr(
    all(not(test), target_os = "ios"),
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

// The layouts of the depth variants: the base's, then the paint-order number as the last
// attribute. A grey glyph has no spare bytes and keeps `GLYPH_LAYOUT`.

#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws with depth")
)]
pub(crate) const SHADOW_DEPTH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<ShadowInstance>(),
    attrs: &[
        (F4, offset_of!(ShadowInstance, bounds)),
        (F4, offset_of!(ShadowInstance, color)),
        (F4, offset_of!(ShadowInstance, clip)),
        (F1, offset_of!(ShadowInstance, radius)),
        (F1, offset_of!(ShadowInstance, blur)),
        (U1, offset_of!(ShadowInstance, sequence)),
    ],
};

#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws with depth")
)]
pub(crate) const QUAD_DEPTH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<QuadInstance>(),
    attrs: &[
        (F4, offset_of!(QuadInstance, bounds)),
        (F4, offset_of!(QuadInstance, radii)),
        (F4, offset_of!(QuadInstance, fill)),
        (F4, offset_of!(QuadInstance, border)),
        (F4, offset_of!(QuadInstance, clip)),
        (F1, offset_of!(QuadInstance, border_width)),
        (U1, offset_of!(QuadInstance, sequence)),
    ],
};

#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws with depth")
)]
pub(crate) const LINE_DEPTH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<LineInstance>(),
    attrs: &[
        (F4, offset_of!(LineInstance, points)),
        (F4, offset_of!(LineInstance, color)),
        (F4, offset_of!(LineInstance, clip)),
        (F1, offset_of!(LineInstance, half_width)),
        (U1, offset_of!(LineInstance, sequence)),
    ],
};

/// The number's location is after the darken factor's, although its bytes come before it.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws with depth")
)]
pub(crate) const COLOR_GLYPH_DEPTH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<ColorGlyphInstance>(),
    attrs: &[
        (F4, offset_of!(ColorGlyphInstance, bounds)),
        (F4, offset_of!(ColorGlyphInstance, uv)),
        (F4, offset_of!(ColorGlyphInstance, clip)),
        (F1, offset_of!(ColorGlyphInstance, opacity)),
        (F1, offset_of!(ColorGlyphInstance, color_factor)),
        (U1, offset_of!(ColorGlyphInstance, sequence)),
    ],
};

/// [`PICTURE_LAYOUT`] with the paint-order number, for `picture_depth.wgsl`.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws with depth")
)]
pub(crate) const PICTURE_DEPTH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<PictureInstance>(),
    attrs: &[
        (F4, offset_of!(PictureInstance, bounds)),
        (F4, offset_of!(PictureInstance, uv)),
        (F4, offset_of!(PictureInstance, radii)),
        (F4, offset_of!(PictureInstance, clip)),
        (F1, offset_of!(PictureInstance, opacity)),
        (F1, offset_of!(PictureInstance, color_factor)),
        (U1, offset_of!(PictureInstance, sequence)),
    ],
};

/// Which variant of the shaders draws. `Interpolated` interpolates coordinates from the vertices,
/// `Position` computes them from the pixel's position (`*_position.wgsl`), and `Clamped` also
/// applies the clip in the vertex shader (`*_clamped.wgsl`).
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

/// The render pass a pipeline is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenderPassUse {
    /// One colour attachment.
    ColourOnly,
    /// A colour attachment and a lazily allocated D16 depth attachment.
    ColourDepth,
}
