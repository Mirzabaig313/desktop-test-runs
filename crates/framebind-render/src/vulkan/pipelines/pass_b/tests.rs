use ash::vk::{self, Handle};

use super::super::Pipelines;
use super::super::groups::{PipelineGroup, fixed_state_parts, group_plan};
use super::*;
use crate::instances::sequence_offset;
use crate::lines::LineRoute;
use crate::pipelines::{
    COLOR_GLYPH_LAYOUT, LINE_LAYOUT, OPAQUE_LAYOUT, QUAD_LAYOUT, RenderPassUse, SHADOW_LAYOUT,
};
use crate::shaders::{
    COLOR_GLYPH_DEPTH, GLYPH_DEPTH, LINE_CLAMPED_DEPTH, LINE_DEPTH, OPAQUE, QUAD_DEPTH,
    SHADOW_DEPTH,
};
use crate::vulkan::pictures::PictureVariant;

/// The layout each kind has under today's pipelines.
fn base_layout(kind: Kind) -> &'static InstanceLayout {
    match kind {
        Kind::Shadow => &SHADOW_LAYOUT,
        Kind::Quad => &QUAD_LAYOUT,
        Kind::Picture | Kind::Glass => unreachable!("no picture or glass pipeline"),
        Kind::Line => &LINE_LAYOUT,
        Kind::Glyph => &GLYPH_LAYOUT,
        Kind::ColorGlyph => &COLOR_GLYPH_LAYOUT,
    }
}

#[test]
fn pass_b_has_the_six_depth_variants() {
    let expected = [
        (Kind::Shadow, SHADOW_DEPTH.vertex, false),
        (Kind::Quad, QUAD_DEPTH.vertex, false),
        (Kind::Glyph, GLYPH_DEPTH.vertex, true),
        (Kind::ColorGlyph, COLOR_GLYPH_DEPTH.vertex, true),
        (Kind::Line, LINE_CLAMPED_DEPTH.vertex, false),
        (Kind::Line, LINE_DEPTH.vertex, false),
    ];
    assert_eq!(PASS_B_VARIANTS.len(), expected.len());
    for (variant, (kind, vertex, samples_atlas)) in PASS_B_VARIANTS.iter().zip(expected) {
        assert_eq!(variant.kind, kind);
        assert_eq!(variant.words.vertex, vertex, "{kind:?}");
        assert_eq!(variant.samples_atlas, samples_atlas, "{kind:?}");
    }
    // The two lines are the clamped one and the clip-tested one, in the slots the pass B line
    // lookup reads.
    assert_eq!(
        PASS_B_VARIANTS[PASS_B_CLAMPED_LINE].words.vertex,
        LINE_CLAMPED_DEPTH.vertex
    );
    assert_eq!(
        PASS_B_VARIANTS[PASS_B_CLIP_TESTED_LINE].words.vertex,
        LINE_DEPTH.vertex
    );
}

#[test]
fn a_variant_layout_adds_only_the_sequence() {
    for variant in &PASS_B_VARIANTS {
        let base = base_layout(variant.kind);
        assert_eq!(
            variant.layout.stride, base.stride,
            "{:?}: stride",
            variant.kind
        );
        match sequence_offset(variant.kind) {
            Some(offset) => {
                // The base's attributes in their places, then the number as one `u32` at the
                // instance's `sequence` offset: inside the padding, so inside the stride.
                let (last, rest) = variant.layout.attrs.split_last().expect("attributes");
                assert_eq!(rest, base.attrs, "{:?}", variant.kind);
                assert_eq!(*last, (U1, offset), "{:?}", variant.kind);
                assert!(offset + 4 <= base.stride, "{:?}", variant.kind);
                // No base attribute overlaps the number's four bytes. It is not "every base
                // attribute ends at or before the number", because the colour glyph's darken
                // factor sits after its number, at byte 56, and the number's place is fixed by
                // `sequence_offset` and by `color_glyph_depth.wgsl`'s comment.
                for &(format, at) in base.attrs {
                    let bytes = if format == F4 { 16 } else { 4 };
                    assert!(
                        at + bytes <= offset || at >= offset + 4,
                        "{:?}: the number overlaps the attribute at {at}",
                        variant.kind
                    );
                }
            }
            None => assert_eq!(
                variant.layout, base,
                "{:?}: the grey glyph has none",
                variant.kind
            ),
        }
    }
}

#[test]
fn colour_glyph_factor_is_four_and_number_five() {
    use crate::instances::ColorGlyphInstance;
    use std::mem::offset_of;
    // Attribute `i` is location `i`: the base shaders read the darken factor at 4, so the depth
    // variant's number moves to 5, after it, though the number sits first in the instance.
    assert_eq!(COLOR_GLYPH_LAYOUT.attrs.len(), 5);
    assert_eq!(
        COLOR_GLYPH_LAYOUT.attrs[4],
        (F1, offset_of!(ColorGlyphInstance, color_factor))
    );
    assert_eq!(COLOR_GLYPH_LAYOUT.attrs[4].1, 56);
    let depth = COLOR_GLYPH_DEPTH_LAYOUT.attrs;
    assert_eq!(depth.len(), 6);
    assert_eq!(depth[..5], *COLOR_GLYPH_LAYOUT.attrs);
    assert_eq!(depth[5], (U1, offset_of!(ColorGlyphInstance, sequence)));
    assert_eq!(depth[5].1, 52);
}

#[test]
fn each_pass_b_pipeline_tests_less_without_writing() {
    // `create_depth_groups` makes the six pipelines of the table entry with the state of the
    // entry's row, so the row read through the entry is the state of each.
    let entry = depth_group(PipelineGroup::PassB);
    let DepthGroupPipelines::Variants(variants) = entry.pipelines else {
        panic!("pass B is a set of variants");
    };
    assert_eq!(variants.len(), 6);
    let (blend, depth) = fixed_state_parts(group_plan(entry.group).state);
    let depth = depth.expect("pass B has a depth test");
    assert_eq!(depth.depth_test_enable, vk::TRUE);
    assert_eq!(depth.depth_compare_op, vk::CompareOp::LESS);
    assert_eq!(
        depth.depth_write_enable,
        vk::FALSE,
        "pass B writes no depth"
    );
    assert_eq!(depth.stencil_test_enable, vk::FALSE);
    // Blended work: pass B draws everything that is not an interior, premultiplied over.
    assert_eq!(blend[0].blend_enable, vk::TRUE);
}

/// The table entry of `group`.
fn depth_group(group: PipelineGroup) -> &'static DepthGroupPlan {
    DEPTH_GROUP_PLANS
        .iter()
        .find(|entry| entry.group == group)
        .expect("the group is in the table")
}

#[test]
fn the_depth_table_reads_the_right_rows() {
    // Two groups, each made for the colour-plus-depth pass: pass A's flat pipeline writes depth,
    // pass B's six do not.
    assert_eq!(DEPTH_GROUP_PLANS.len(), 2);
    for entry in &DEPTH_GROUP_PLANS {
        assert_eq!(group_plan(entry.group).pass, RenderPassUse::ColourDepth);
    }
    let writes = |group| {
        group_plan(group)
            .state
            .depth
            .expect("the depth pass tests depth")
            .write
    };
    assert!(writes(PipelineGroup::OpaqueDepth));
    assert!(!writes(PipelineGroup::PassB));
    // Pass A is the flat shader with its 32-byte layout, pass B the six variants.
    let DepthGroupPipelines::One { words, layout } =
        depth_group(PipelineGroup::OpaqueDepth).pipelines
    else {
        panic!("pass A is one pipeline");
    };
    assert_eq!(words.vertex, OPAQUE.vertex);
    assert_eq!(words.fragment, OPAQUE.fragment);
    assert_eq!(layout, &OPAQUE_LAYOUT);
    let DepthGroupPipelines::Variants(variants) = depth_group(PipelineGroup::PassB).pipelines
    else {
        panic!("pass B is a set of variants");
    };
    assert_eq!(variants.as_ptr(), PASS_B_VARIANTS.as_ptr());
}

#[test]
fn the_line_pipeline_takes_the_pass() {
    let handle = |n: u64| vk::Pipeline::from_raw(n);
    let mut p = Pipelines::null();
    p.line = handle(3);
    for (i, slot) in p.clamped.iter_mut().enumerate() {
        *slot = handle(20 + i as u64);
    }
    for (i, slot) in p.pass_b.iter_mut().enumerate() {
        *slot = handle(30 + i as u64);
    }
    use RenderPassUse::{ColourDepth, ColourOnly};
    // The colour-only pass: today's line and the clamped set's.
    assert_eq!(
        p.line_pipeline(LineRoute::WithClipTest, ColourOnly),
        handle(3)
    );
    assert_eq!(
        p.line_pipeline(LineRoute::WithoutClipTest, ColourOnly),
        handle(24)
    );
    // The colour-plus-depth pass: pass B's two depth-writing lines, never the colour-only ones.
    assert_eq!(
        p.line_pipeline(LineRoute::WithClipTest, ColourDepth),
        handle(35)
    );
    assert_eq!(
        p.line_pipeline(LineRoute::WithoutClipTest, ColourDepth),
        handle(34)
    );
}

#[test]
fn depth_groups_exist_only_when_all_exist() {
    let handle = |n: u64| vk::Pipeline::from_raw(n);
    let mut p = Pipelines::null();
    assert!(!p.has_depth_groups());
    p.depth_pass = vk::RenderPass::from_raw(1);
    p.opaque_depth = handle(2);
    assert!(!p.has_depth_groups(), "pass B is missing");
    for (i, slot) in p.pass_b.iter_mut().enumerate() {
        *slot = handle(10 + i as u64);
    }
    assert!(
        !p.has_depth_groups(),
        "pass B's picture pipeline is missing"
    );
    p.pictures.put(PictureVariant::Depth, handle(19));
    assert!(p.has_depth_groups());
    p.pass_b[3] = vk::Pipeline::null();
    assert!(!p.has_depth_groups(), "one pass B pipeline is missing");
    p.pass_b[3] = handle(13);
    p.opaque_depth = vk::Pipeline::null();
    assert!(!p.has_depth_groups(), "opaque_depth is missing");
    p.opaque_depth = handle(2);
    p.depth_pass = vk::RenderPass::null();
    assert!(!p.has_depth_groups(), "the pass is missing");
}
