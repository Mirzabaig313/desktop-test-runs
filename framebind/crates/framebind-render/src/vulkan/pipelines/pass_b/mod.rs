//! The pipelines of the depth pass.
//!
//! Pass A draws the opaque interiors front to back and writes their depth. Pass B draws everything
//! else in paint order and only tests, so what lies under a later interior is never shaded.
//!
//! A pass B shader is its base with a vertex stage that also writes the depth of the paint-order
//! number (`shaders/*_depth.wgsl`, composed by `build.rs`). It reads the number from the instance,
//! as the last vertex attribute. A grey glyph has no spare bytes for one and takes `sequence_base`
//! from the push constants.

use std::mem::{offset_of, size_of};

use super::SetVariant;
use super::groups::PipelineGroup;
use crate::instances::{ColorGlyphInstance, LineInstance, QuadInstance, ShadowInstance};
use crate::pipelines::{F1, F4, GLYPH_LAYOUT, InstanceLayout, OPAQUE_LAYOUT, U1};
use crate::scene::Kind;
use crate::shaders::{
    COLOR_GLYPH_DEPTH, GLYPH_DEPTH, LINE_CLAMPED_DEPTH, LINE_DEPTH, OPAQUE, QUAD_DEPTH,
    SHADOW_DEPTH, ShaderModuleWords,
};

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

/// The order of the clamped set, then the line with a clip test.
pub(crate) const PASS_B_VARIANTS: [SetVariant; 6] = [
    SetVariant {
        kind: Kind::Shadow,
        words: SHADOW_DEPTH,
        layout: &SHADOW_DEPTH_LAYOUT,
        samples_atlas: false,
    },
    SetVariant {
        kind: Kind::Quad,
        words: QUAD_DEPTH,
        layout: &QUAD_DEPTH_LAYOUT,
        samples_atlas: false,
    },
    SetVariant {
        kind: Kind::Glyph,
        words: GLYPH_DEPTH,
        // The number is a push constant.
        layout: &GLYPH_LAYOUT,
        samples_atlas: true,
    },
    SetVariant {
        kind: Kind::ColorGlyph,
        words: COLOR_GLYPH_DEPTH,
        layout: &COLOR_GLYPH_DEPTH_LAYOUT,
        samples_atlas: true,
    },
    SetVariant {
        kind: Kind::Line,
        words: LINE_CLAMPED_DEPTH,
        layout: &LINE_DEPTH_LAYOUT,
        samples_atlas: false,
    },
    SetVariant {
        kind: Kind::Line,
        words: LINE_DEPTH,
        layout: &LINE_DEPTH_LAYOUT,
        samples_atlas: false,
    },
];

/// The slot in [`PASS_B_VARIANTS`] of the line without a clip test.
pub(super) const PASS_B_CLAMPED_LINE: usize = 4;

/// The slot in [`PASS_B_VARIANTS`] of the line with a clip test.
pub(super) const PASS_B_CLIP_TESTED_LINE: usize = 5;

pub(super) enum DepthGroupPipelines {
    One {
        words: ShaderModuleWords,
        layout: &'static InstanceLayout,
    },
    Variants(&'static [SetVariant]),
}

/// A group of the depth pass and its pipelines.
pub(super) struct DepthGroupPlan {
    pub(super) group: PipelineGroup,
    pub(super) pipelines: DepthGroupPipelines,
}

/// Pass A's pipeline and those of pass B.
pub(super) const DEPTH_GROUP_PLANS: [DepthGroupPlan; 2] = [
    DepthGroupPlan {
        group: PipelineGroup::OpaqueDepth,
        pipelines: DepthGroupPipelines::One {
            words: OPAQUE,
            layout: &OPAQUE_LAYOUT,
        },
    },
    DepthGroupPlan {
        group: PipelineGroup::PassB,
        pipelines: DepthGroupPipelines::Variants(&PASS_B_VARIANTS),
    },
];

#[cfg(test)]
mod tests;
