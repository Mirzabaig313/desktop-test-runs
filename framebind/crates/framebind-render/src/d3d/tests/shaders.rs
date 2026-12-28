//! Which shader and state draw each pipeline the draw plan names.

use super::super::layout::layout_of;
use super::super::shaders::hlsl::HLSL_SHADERS;
use super::super::shaders::{DrawState, ShaderGroup, group_of, shader_of, slot_of};
use crate::draw_plan::PipelineRef;
use crate::lines::LineRoute;
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::Kind;

const KINDS: [Kind; 7] = [
    Kind::Shadow,
    Kind::Quad,
    Kind::Picture,
    Kind::Line,
    Kind::Glyph,
    Kind::ColorGlyph,
    Kind::Glass,
];

const ROUTES: [LineRoute; 2] = [LineRoute::WithClipTest, LineRoute::WithoutClipTest];

/// Every pipeline the plan may name for this backend, with the stage groups whose pipelines are
/// made whenever the plan names it.
fn named() -> Vec<(PipelineRef, &'static [ShaderGroup])> {
    use ShaderGroup::{Clamped, Opaque, Position};
    let mut named: Vec<(PipelineRef, &'static [ShaderGroup])> = Vec::new();
    for kind in KINDS.into_iter().filter(|kind| *kind != Kind::Glass) {
        named.push((PipelineRef::Kind(PipelineSet::Position, kind), &[Position]));
        named.push((
            PipelineRef::Kind(PipelineSet::Clamped, kind),
            &[Position, Clamped],
        ));
        named.push((PipelineRef::PassB(kind), &[Position, Clamped, Opaque]));
    }
    for route in ROUTES {
        let colour = PipelineRef::Line(route, RenderPassUse::ColourOnly);
        named.push((colour, &[Position, Clamped]));
        let depth = PipelineRef::Line(route, RenderPassUse::ColourDepth);
        named.push((depth, &[Position, Clamped, Opaque]));
    }
    for pass in [RenderPassUse::ColourOnly, RenderPassUse::ColourDepth] {
        named.push((PipelineRef::Opaque(pass), &[Position, Clamped, Opaque]));
    }
    named
}

#[test]
fn every_pipeline_the_plan_names_has_a_shader_that_is_made() {
    for (pipeline, made) in named() {
        let (name, _) = shader_of(pipeline).unwrap_or_else(|| panic!("{pipeline:?}: no shader"));
        let slot = slot_of(name).unwrap_or_else(|| panic!("{name}: not in the HLSL list"));
        assert!(made.contains(&group_of(slot)), "{pipeline:?}: {name}");
        assert!(layout_of(name).is_some(), "{name}: no layout");
    }
}

#[test]
fn every_shader_draws_a_pipeline() {
    let named = named();
    for name in HLSL_SHADERS {
        let drawn = named
            .iter()
            .any(|(pipeline, _)| shader_of(*pipeline).is_some_and(|(shader, _)| shader == name));
        assert!(drawn, "{name}: no pipeline draws with it");
    }
}

#[test]
fn the_groups_follow_the_list() {
    let groups: Vec<ShaderGroup> = (0..HLSL_SHADERS.len()).map(group_of).collect();
    assert!(groups.is_sorted_by_key(|group| *group as u8));
    let count = |group| groups.iter().filter(|g| **g == group).count();
    assert_eq!(count(ShaderGroup::Position), 6);
    assert_eq!(count(ShaderGroup::Clamped), 6);
    assert_eq!(count(ShaderGroup::Opaque), 8);
    for (slot, name) in HLSL_SHADERS.iter().enumerate() {
        let clamped = name.ends_with("_clamped");
        assert_eq!(group_of(slot) == ShaderGroup::Clamped, clamped, "{name}");
    }
}

/// As the Vulkan backend's pipeline groups.
#[test]
fn each_pass_blends_and_tests_depth_as_on_vulkan() {
    let state = |pipeline| shader_of(pipeline).expect("a shader").1;
    for set in [PipelineSet::Position, PipelineSet::Clamped] {
        assert_eq!(
            state(PipelineRef::Kind(set, Kind::Quad)),
            DrawState::Blended
        );
    }
    for route in ROUTES {
        let colour = PipelineRef::Line(route, RenderPassUse::ColourOnly);
        assert_eq!(state(colour), DrawState::Blended);
        let depth = PipelineRef::Line(route, RenderPassUse::ColourDepth);
        assert_eq!(state(depth), DrawState::BlendedDepthTest);
    }
    assert_eq!(
        state(PipelineRef::PassB(Kind::Glyph)),
        DrawState::BlendedDepthTest
    );
    let opaque = |pass| state(PipelineRef::Opaque(pass));
    assert_eq!(opaque(RenderPassUse::ColourOnly), DrawState::Flat);
    assert_eq!(
        opaque(RenderPassUse::ColourDepth),
        DrawState::FlatDepthWrite
    );
}

#[test]
fn a_line_draws_without_its_clip_test_only_when_routed_so() {
    let shader = |pipeline| shader_of(pipeline).expect("a shader").0;
    let colour = RenderPassUse::ColourOnly;
    let depth = RenderPassUse::ColourDepth;
    assert_eq!(
        shader(PipelineRef::Line(LineRoute::WithClipTest, colour)),
        "line"
    );
    assert_eq!(
        shader(PipelineRef::Line(LineRoute::WithoutClipTest, colour)),
        "line_clamped"
    );
    assert_eq!(
        shader(PipelineRef::Line(LineRoute::WithClipTest, depth)),
        "line_depth"
    );
    assert_eq!(
        shader(PipelineRef::Line(LineRoute::WithoutClipTest, depth)),
        "line_clamped_depth"
    );
    // A line named by its kind may cross its clip.
    let kind = PipelineRef::Kind(PipelineSet::Clamped, Kind::Line);
    assert_eq!(shader(kind), "line");
    assert_eq!(shader(PipelineRef::PassB(Kind::Line)), "line_depth");
}

#[test]
fn glass_and_the_interpolated_set_have_no_shader() {
    assert!(shader_of(PipelineRef::Glass { layer: 0 }).is_none());
    assert!(shader_of(PipelineRef::GlassPassB { layer: 0 }).is_none());
    for kind in KINDS {
        let interpolated = PipelineRef::Kind(PipelineSet::Interpolated, kind);
        assert!(shader_of(interpolated).is_none(), "{kind:?}");
        for set in [PipelineSet::Position, PipelineSet::Clamped] {
            let has = shader_of(PipelineRef::Kind(set, kind)).is_some();
            assert_eq!(has, kind != Kind::Glass, "{set:?} {kind:?}");
        }
        assert_eq!(
            shader_of(PipelineRef::PassB(kind)).is_some(),
            kind != Kind::Glass
        );
    }
}
