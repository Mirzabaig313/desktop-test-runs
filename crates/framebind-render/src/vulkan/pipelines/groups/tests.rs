use super::*;

/// The six groups in table order.
const EVERY_GROUP: [PipelineGroup; 6] = [
    PipelineGroup::Today,
    PipelineGroup::Position,
    PipelineGroup::Clamped,
    PipelineGroup::OpaqueRuns,
    PipelineGroup::OpaqueDepth,
    PipelineGroup::PassB,
];

fn less_and_write(write: bool) -> Option<DepthState> {
    Some(DepthState {
        compare: vk::CompareOp::LESS,
        write,
    })
}

#[test]
fn each_pipeline_matches_its_pass() {
    // The plan's table, one row for each group: the pass, whether it blends, its depth state.
    use PipelineGroup::*;
    use RenderPassUse::*;
    let table = [
        (Today, "today", ColourOnly, true, None),
        (Position, "position", ColourOnly, true, None),
        (Clamped, "clamped", ColourOnly, true, None),
        (OpaqueRuns, "opaque_runs", ColourOnly, false, None),
        (
            OpaqueDepth,
            "opaque_depth",
            ColourDepth,
            false,
            less_and_write(true),
        ),
        (PassB, "pass_b", ColourDepth, true, less_and_write(false)),
    ];
    assert_eq!(table.len(), GROUP_PLANS.len());
    for (group, name, pass, blend, depth) in table {
        let plan = group_plan(group);
        assert_eq!(plan.group, group, "{name}: the table row is out of order");
        assert_eq!(plan.name, name);
        assert_eq!(plan.pass, pass, "{name}: pass");
        assert_eq!(plan.state, FixedState { blend, depth }, "{name}: state");
    }
    // Only the colour-plus-depth pass has a depth attachment to test against, so a group has
    // depth state exactly when it is made for that pass.
    for group in EVERY_GROUP {
        let plan = group_plan(group);
        assert_eq!(
            plan.state.depth.is_some(),
            plan.pass == ColourDepth,
            "{}",
            plan.name
        );
    }
}

#[test]
fn opaque_pipelines_do_not_blend() {
    for group in [PipelineGroup::OpaqueRuns, PipelineGroup::OpaqueDepth] {
        let plan = group_plan(group);
        assert!(!plan.state.blend, "{}: blend in the plan", plan.name);
        let [attachment] = blend_attachments(plan.state.blend);
        assert_eq!(attachment.blend_enable, vk::FALSE, "{}", plan.name);
        // An interior writes every channel of its pixels.
        assert_eq!(
            attachment.color_write_mask,
            vk::ColorComponentFlags::RGBA,
            "{}",
            plan.name
        );
    }
    // Every other group blends premultiplied over, as today's pipelines do.
    for group in [
        PipelineGroup::Today,
        PipelineGroup::Position,
        PipelineGroup::Clamped,
        PipelineGroup::PassB,
    ] {
        let plan = group_plan(group);
        let [attachment] = blend_attachments(plan.state.blend);
        assert_same_blend(&attachment, &premultiplied_over()[0], plan.name);
    }
}

/// Fails unless all eight fields of the two blend states are equal.
fn assert_same_blend(
    got: &vk::PipelineColorBlendAttachmentState,
    want: &vk::PipelineColorBlendAttachmentState,
    name: &str,
) {
    assert_eq!(got.blend_enable, want.blend_enable, "{name}: enable");
    assert_eq!(
        got.src_color_blend_factor, want.src_color_blend_factor,
        "{name}: source colour factor"
    );
    assert_eq!(
        got.dst_color_blend_factor, want.dst_color_blend_factor,
        "{name}: destination colour factor"
    );
    assert_eq!(got.color_blend_op, want.color_blend_op, "{name}: colour op");
    assert_eq!(
        got.src_alpha_blend_factor, want.src_alpha_blend_factor,
        "{name}: source alpha factor"
    );
    assert_eq!(
        got.dst_alpha_blend_factor, want.dst_alpha_blend_factor,
        "{name}: destination alpha factor"
    );
    assert_eq!(got.alpha_blend_op, want.alpha_blend_op, "{name}: alpha op");
    assert_eq!(
        got.color_write_mask, want.color_write_mask,
        "{name}: write mask"
    );
}

#[test]
fn existing_sets_keep_their_pipeline_state() {
    // What `create_pipeline` puts in its create info for today's, the position and the clamped
    // sets is what it did before the groups: premultiplied over in all eight fields, no depth.
    let [over] = premultiplied_over();
    for group in [
        PipelineGroup::Today,
        PipelineGroup::Position,
        PipelineGroup::Clamped,
    ] {
        let plan = group_plan(group);
        let ([blend], depth) = fixed_state_parts(plan.state);
        assert_same_blend(&blend, &over, plan.name);
        assert!(depth.is_none(), "{}: depth state", plan.name);
    }
    // The state of the opaque groups reaches the create info too.
    let ([flat], none) = fixed_state_parts(group_plan(PipelineGroup::OpaqueRuns).state);
    assert_eq!(flat.blend_enable, vk::FALSE);
    assert!(none.is_none());
    let (_, depth) = fixed_state_parts(group_plan(PipelineGroup::OpaqueDepth).state);
    assert_eq!(
        depth.expect("pass A tests depth").depth_write_enable,
        vk::TRUE
    );
}

#[test]
fn pass_b_tests_depth_without_writing() {
    let plan = group_plan(PipelineGroup::PassB);
    assert_eq!(plan.pass, RenderPassUse::ColourDepth);
    let depth = plan.state.depth.expect("pass B tests depth");
    assert_eq!(depth.compare, vk::CompareOp::LESS);
    assert!(!depth.write, "pass B writes no depth");
    let info = depth_stencil_info(depth);
    let (_, in_create_info) = fixed_state_parts(plan.state);
    assert_eq!(
        in_create_info
            .expect("pass B tests depth")
            .depth_write_enable,
        vk::FALSE
    );
    assert_eq!(info.depth_test_enable, vk::TRUE);
    assert_eq!(info.depth_write_enable, vk::FALSE);
    assert_eq!(info.depth_compare_op, vk::CompareOp::LESS);
    // No bounds test, no stencil: nothing else decides a pixel's fate.
    assert_eq!(info.depth_bounds_test_enable, vk::FALSE);
    assert_eq!(info.stencil_test_enable, vk::FALSE);
    // Pass B draws the clamped set: it blends, as the set does in the colour pass.
    assert!(plan.state.blend);
}

#[test]
fn the_opaque_depth_pipeline_tests_less_and_writes() {
    let plan = group_plan(PipelineGroup::OpaqueDepth);
    assert_eq!(plan.pass, RenderPassUse::ColourDepth);
    let depth = plan.state.depth.expect("pass A tests depth");
    // LESS, not LESS_OR_EQUAL: interiors of one quad's numbers never tie with a later one, and
    // an equal depth must lose so a number is never drawn over itself.
    assert_eq!(depth.compare, vk::CompareOp::LESS);
    assert!(depth.write);
    let info = depth_stencil_info(depth);
    assert_eq!(info.depth_test_enable, vk::TRUE);
    assert_eq!(info.depth_write_enable, vk::TRUE);
    assert_eq!(info.depth_compare_op, vk::CompareOp::LESS);
}

#[test]
fn opaque_runs_has_no_depth_state() {
    // `opaque_runs` is made in today's colour-only pass, which has no depth attachment, and is
    // the pipeline of runs mode, the overflow frame and `depth=0`.
    let plan = group_plan(PipelineGroup::OpaqueRuns);
    assert_eq!(plan.pass, RenderPassUse::ColourOnly);
    assert_eq!(plan.state.depth, None);
}

#[test]
fn no_depth_pipeline_without_depth_mode() {
    for opaque_path in [false, true] {
        for depth_mode in [false, true] {
            let made = opaque_make(opaque_path, depth_mode);
            let context = format!("path {opaque_path}, depth mode {depth_mode}");
            // `opaque_runs` exists whenever the path is on, in depth mode too: the overflow
            // frame draws it in the colour-only pass.
            assert_eq!(made.runs, opaque_path, "{context}");
            assert_eq!(made.depth, opaque_path && depth_mode, "{context}");
            for group in EVERY_GROUP {
                let plan = group_plan(group);
                let expected = match (plan.made, plan.pass) {
                    (Made::Existing, _) => true,
                    (Made::OpaquePath, RenderPassUse::ColourOnly) => made.runs,
                    (Made::OpaquePathInDepthMode, RenderPassUse::ColourDepth) => made.depth,
                    (made, pass) => panic!("{}: {made:?} in {pass:?}", plan.name),
                };
                assert_eq!(
                    plan.made.holds(opaque_path, depth_mode),
                    expected,
                    "{context}: {}",
                    plan.name
                );
                // A group with depth state exists only in depth mode with the path on.
                if plan.state.depth.is_some() {
                    assert_eq!(
                        plan.made.holds(opaque_path, depth_mode),
                        opaque_path && depth_mode,
                        "{context}: {}",
                        plan.name
                    );
                }
            }
        }
    }
}

#[test]
fn depth_groups_need_the_flat_runs_pipeline() {
    // The overflow frame draws in the colour-only pass with `opaque_runs`, so a depth frame
    // without it has no pipeline for that frame: the depth groups are not made.
    assert!(depth_groups_wanted(opaque_make(true, true), true));
    assert!(
        !depth_groups_wanted(opaque_make(true, true), false),
        "opaque_runs was not made"
    );
    assert!(
        !depth_groups_wanted(opaque_make(true, false), true),
        "runs mode"
    );
    assert!(!depth_groups_wanted(opaque_make(false, true), true));
    assert!(!depth_groups_wanted(opaque_make(false, false), false));
}

#[test]
fn with_the_path_off_nothing_new_is_made() {
    for depth_mode in [false, true] {
        assert_eq!(
            opaque_make(false, depth_mode),
            OpaqueMake {
                runs: false,
                depth: false
            }
        );
        for group in EVERY_GROUP {
            let plan = group_plan(group);
            if plan.made != Made::Existing {
                assert!(!plan.made.holds(false, depth_mode), "{}", plan.name);
            }
        }
    }
}
