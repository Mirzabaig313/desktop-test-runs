//! The pipelines of the depth pass.
//!
//! Pass A draws the opaque interiors front to back and writes their depth. Pass B draws everything
//! else in paint order and only tests, so what lies under a later interior is never shaded.
//!
//! A pass B shader is its base with a vertex stage that also writes the depth of the paint-order
//! number (`shaders/*_depth.wgsl`, composed by `build.rs`). It reads the number from the instance,
//! as the last vertex attribute. A grey glyph has no spare bytes for one and takes `sequence_base`
//! from the push constants.

use super::SetVariant;
use super::groups::PipelineGroup;
pub(crate) use crate::pipelines::{
    COLOR_GLYPH_DEPTH_LAYOUT, LINE_DEPTH_LAYOUT, QUAD_DEPTH_LAYOUT, SHADOW_DEPTH_LAYOUT,
};
use crate::pipelines::{GLYPH_LAYOUT, InstanceLayout, OPAQUE_LAYOUT};
use crate::scene::Kind;
use crate::shaders::{
    COLOR_GLYPH_DEPTH, GLYPH_DEPTH, LINE_CLAMPED_DEPTH, LINE_DEPTH, OPAQUE, QUAD_DEPTH,
    SHADOW_DEPTH, ShaderModuleWords,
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
