//! Pass B's six pipelines (stage 2): the depth-writing variants of the quad, shadow, grey glyph,
//! colour glyph and the two lines, made for the colour-plus-depth pass. Pass A draws the opaque
//! interiors front to back with depth test and write; pass B draws everything else in the
//! scene's order with the depth test and no write, so a blended primitive under a later opaque
//! interior fails the test and is never shaded.
//!
//! Each variant is its base shader with a vertex stage that also writes the depth of the
//! primitive's paint-order number (`shaders/*_depth.wgsl`, composed by `build.rs`). The quad,
//! shadow, colour glyph and the two lines read the number from a vertex attribute after the
//! base's, at the instance's `sequence` offset ([`crate::instances::sequence_offset`]); the
//! instance layouts here are the bases' with that attribute added and the same stride. The
//! colour glyph's number is listed last too, at location 5, though its place in the instance,
//! byte 52, is before its darken factor's, at 56, which is location 4. The grey
//! glyph has no spare bytes in its instance: it reads `sequence_base` from the push constants.
//!
//! The quad, shadow, glyph and colour-glyph variants are built on the clamped shaders, so they
//! clamp each corner to the snapped clip in the vertex stage. The two lines are the clamped line
//! (a line inside its clip, no clip test) and today's line (a line that crosses its clip, with
//! its clip test and `discard`), which is what the clamped routing chooses between
//! ([`crate::lines::LineRoute`]).
//!
//! [`DEPTH_GROUP_PLANS`] is the table of what the depth pass holds, pass A's flat pipeline and
//! pass B's six, and `create_depth_groups` makes each entry with the pass and state of its row.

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

/// The shadow's attributes and its paint-order number at byte 56.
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

/// The quad's attributes and its paint-order number at byte 84.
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

/// The line's attributes and its paint-order number at byte 52, for both line variants.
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

/// The colour glyph's attributes, its darken factor among them at location 4, and its
/// paint-order number at byte 52 as the last, at location 5.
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

/// The six pipelines of pass B: the kinds in the order of the clamped set, then the clip-tested
/// line. The first line is the clamped one; [`PASS_B_CLAMPED_LINE`] and
/// [`PASS_B_CLIP_TESTED_LINE`] name the two slots.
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
        // A grey glyph's number is a push constant: its instance is the base's.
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

/// The slot of [`PASS_B_VARIANTS`] that draws a line inside its clip, with no clip test.
pub(super) const PASS_B_CLAMPED_LINE: usize = 4;

/// The slot of [`PASS_B_VARIANTS`] that draws a line crossing its clip, with the clip test.
pub(super) const PASS_B_CLIP_TESTED_LINE: usize = 5;

/// What a group of the depth pass makes.
pub(super) enum DepthGroupPipelines {
    /// One pipeline from one shader and its instance layout.
    One {
        words: ShaderModuleWords,
        layout: &'static InstanceLayout,
    },
    /// One pipeline from each variant.
    Variants(&'static [SetVariant]),
}

/// A group of the colour-plus-depth pass and what it makes. `Pipelines::create_depth_groups`
/// makes each entry with the pass and the state of the entry's row in the group table
/// (`group_plan(entry.group)`), so the table is what the pipelines are made from.
pub(super) struct DepthGroupPlan {
    pub(super) group: PipelineGroup,
    pub(super) pipelines: DepthGroupPipelines,
}

/// The groups of the depth pass: pass A's flat pipeline (blend off, LESS with write) and pass B's
/// six (blend over, LESS, no write).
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
