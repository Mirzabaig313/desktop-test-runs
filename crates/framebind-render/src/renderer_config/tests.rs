use super::*;

const POSITION: RendererStage = RendererStage::PositionCoordinates;
const CLAMPED: RendererStage = RendererStage::ClampedClip;
const PARTIAL: RendererStage = RendererStage::PartialRedraw;
const OPAQUE: RendererStage = RendererStage::OpaquePath;
const TIMING: RendererStage = RendererStage::PresentTiming;

#[test]
fn a_new_config_turns_on_default_stages_only() {
    let config = RendererConfig::new();
    assert_eq!(config.stage_choice(POSITION), StageChoice::Default);
    for default_stage in [POSITION, CLAMPED, OPAQUE, TIMING] {
        assert!(config.is_stage_on(default_stage), "{default_stage:?}");
    }
    assert!(!config.is_stage_on(PARTIAL));
    assert!(!config.wants_frame_report());
    assert!(!config.allows_lab_override());
    assert_eq!(config, RendererConfig::default());
}

#[test]
fn the_retention_check_is_set_by_its_builder() {
    assert_eq!(RendererConfig::new().retention_check(), None);
    let config = RendererConfig::new().with_retention_check(RetentionCheck::Look);
    assert_eq!(config.retention_check(), Some(RetentionCheck::Look));
    // A later call replaces it; the other builders leave it alone.
    let later = config
        .with_retention_check(RetentionCheck::Bytes)
        .with_frame_report(true);
    assert_eq!(later.retention_check(), Some(RetentionCheck::Bytes));
    // The check is not a stage: a new config with it still turns on the default stages only.
    assert!(config.is_stage_on(POSITION));
    assert!(config.is_stage_on(CLAMPED));
    assert!(config.is_stage_on(OPAQUE));
    assert!(!config.is_stage_on(PARTIAL));
}

#[test]
fn with_stage_sets_one_stage_only() {
    let config = RendererConfig::new().with_stage(POSITION, StageChoice::On);
    assert_eq!(config.stage_choice(POSITION), StageChoice::On);
    assert!(config.is_stage_on(POSITION));
    // Nothing else changed: the report and the lab override keep their values.
    assert!(!config.wants_frame_report());
    assert!(!config.allows_lab_override());
}

#[test]
fn the_other_builders_leave_the_stages_alone() {
    let config = RendererConfig::new()
        .with_stage(POSITION, StageChoice::Off)
        .with_frame_report(true)
        .with_lab_override(true);
    assert_eq!(config.stage_choice(POSITION), StageChoice::Off);
    assert!(config.wants_frame_report());
    assert!(config.allows_lab_override());
    let cleared = config.with_frame_report(false).with_lab_override(false);
    assert!(!cleared.wants_frame_report());
    assert!(!cleared.allows_lab_override());
}

#[test]
fn a_later_with_stage_wins() {
    let on_then_off = RendererConfig::new()
        .with_stage(POSITION, StageChoice::On)
        .with_stage(POSITION, StageChoice::Off);
    assert_eq!(on_then_off.stage_choice(POSITION), StageChoice::Off);
    assert!(!on_then_off.is_stage_on(POSITION));
    let off_then_on = RendererConfig::new()
        .with_stage(POSITION, StageChoice::Off)
        .with_stage(POSITION, StageChoice::On);
    assert!(off_then_on.is_stage_on(POSITION));
}

#[test]
fn default_follows_the_stage_state() {
    // Position coordinates, the clamped clip and the opaque path are in the Default state:
    // `Default` reads on, `Off` opts out.
    let chosen = RendererConfig::new().with_stage(POSITION, StageChoice::Default);
    assert!(chosen.is_stage_on(POSITION));
    assert!(
        RendererConfig::new()
            .with_stage(POSITION, StageChoice::On)
            .is_stage_on(POSITION)
    );
    assert!(
        !RendererConfig::new()
            .with_stage(POSITION, StageChoice::Off)
            .is_stage_on(POSITION)
    );
    let clamped = RendererConfig::new().with_stage(CLAMPED, StageChoice::Default);
    assert!(clamped.is_stage_on(CLAMPED));
    assert!(
        !RendererConfig::new()
            .with_stage(CLAMPED, StageChoice::Off)
            .is_stage_on(CLAMPED)
    );
    let opaque = RendererConfig::new().with_stage(OPAQUE, StageChoice::Default);
    assert!(opaque.is_stage_on(OPAQUE));
    assert!(
        !RendererConfig::new()
            .with_stage(OPAQUE, StageChoice::Off)
            .is_stage_on(OPAQUE)
    );
    // The stage in the Lab state reads off under `Default`.
    let lab = RendererConfig::new().with_stage(PARTIAL, StageChoice::Default);
    assert!(!lab.is_stage_on(PARTIAL));
}

#[test]
fn opting_out_keeps_the_interpolating_set() {
    // `Off` turns stage 0b off, and with it the stages that need it, so the backend keeps
    // today's interpolating pipelines whatever the others ask for.
    let opted_out = RendererConfig::new()
        .with_stage(POSITION, StageChoice::Off)
        .with_stage(CLAMPED, StageChoice::On)
        .with_stage(OPAQUE, StageChoice::On);
    assert!(!opted_out.is_stage_on(POSITION));
    assert!(!opted_out.clamps_clip());
    assert_eq!(
        opted_out.opaque_path_plan(),
        OpaquePathPlan::NeedsClampedClip
    );
    // Clamped clip alone reads on with stage 0b on by default.
    let clamp_only = RendererConfig::new().with_stage(CLAMPED, StageChoice::On);
    assert!(clamp_only.clamps_clip());
}

#[test]
fn clamped_clip_is_on_by_default() {
    let config = RendererConfig::new();
    assert_eq!(config.stage_choice(CLAMPED), StageChoice::Default);
    assert!(config.is_stage_on(CLAMPED));
    assert!(config.clamps_clip());
    assert!(
        RendererConfig::new()
            .with_stage(CLAMPED, StageChoice::Default)
            .is_stage_on(CLAMPED)
    );
    assert!(
        RendererConfig::new()
            .with_stage(CLAMPED, StageChoice::On)
            .is_stage_on(CLAMPED)
    );
}

#[test]
fn opting_out_keeps_the_coordinates_set() {
    // A new config clamps, and its opaque path has what it needs.
    assert!(RendererConfig::new().clamps_clip());
    let plain = RendererConfig::new().with_stage(OPAQUE, StageChoice::On);
    assert_eq!(plain.opaque_path_plan(), OpaquePathPlan::On);
    // `Off` turns stage 1 off and leaves stage 0b on: the backend draws the position-coordinate
    // pipelines without the clamped ones, and a stage chosen `On` that needs stage 1 is not
    // used.
    let opted_out = plain.with_stage(CLAMPED, StageChoice::Off);
    assert!(!opted_out.is_stage_on(CLAMPED));
    assert!(opted_out.is_stage_on(POSITION));
    assert!(!opted_out.clamps_clip());
    assert_eq!(
        opted_out.opaque_path_plan(),
        OpaquePathPlan::NeedsClampedClip
    );
}

#[test]
fn opaque_path_is_on_by_default() {
    let config = RendererConfig::new();
    assert_eq!(config.stage_choice(OPAQUE), StageChoice::Default);
    assert!(config.is_stage_on(OPAQUE));
    assert_eq!(config.opaque_path_plan(), OpaquePathPlan::On);
    assert!(
        RendererConfig::new()
            .with_stage(OPAQUE, StageChoice::Default)
            .is_stage_on(OPAQUE)
    );
    assert!(
        RendererConfig::new()
            .with_stage(OPAQUE, StageChoice::On)
            .is_stage_on(OPAQUE)
    );
    // Only partial redraw stays in the Lab state.
    assert!(!config.is_stage_on(PARTIAL));
}

#[test]
fn opting_out_keeps_the_clamped_path() {
    // A new config draws the opaque path on top of stages 0b and 1.
    let plain = RendererConfig::new();
    assert_eq!(plain.opaque_path_plan(), OpaquePathPlan::On);
    // `Off` turns stage 2 off and leaves stages 0b and 1 on: the backend draws the clamped
    // pipelines whole, as before this stage was the default.
    let opted_out = plain.with_stage(OPAQUE, StageChoice::Off);
    assert!(!opted_out.is_stage_on(OPAQUE));
    assert!(opted_out.is_stage_on(CLAMPED));
    assert!(opted_out.is_stage_on(POSITION));
    assert!(opted_out.clamps_clip());
    assert_eq!(opted_out.opaque_path_plan(), OpaquePathPlan::Off);
    // A later `On` or `Default` turns it back on.
    for choice in [StageChoice::On, StageChoice::Default] {
        assert_eq!(
            opted_out.with_stage(OPAQUE, choice).opaque_path_plan(),
            OpaquePathPlan::On,
            "{choice:?}"
        );
    }
}

#[test]
fn a_default_opaque_path_warns_under_opt_outs() {
    // Stage 2 is off beside an opt-out of stage 1 or of stage 0b, at its default and chosen `On`
    // alike, and it asks for a warning (the maintainer, 2026-11-30). Stage 1's own rule, to follow
    // a stage 0b opt-out silently, is not stage 2's.
    for opted_out in [
        RendererConfig::new().with_stage(CLAMPED, StageChoice::Off),
        RendererConfig::new().with_stage(POSITION, StageChoice::Off),
        RendererConfig::new()
            .with_stage(CLAMPED, StageChoice::Off)
            .with_stage(POSITION, StageChoice::Off),
    ] {
        for choice in [StageChoice::Default, StageChoice::On] {
            assert_eq!(
                opted_out.with_stage(OPAQUE, choice).opaque_path_plan(),
                OpaquePathPlan::NeedsClampedClip,
                "{choice:?}"
            );
        }
        // Opting out of stage 2 itself asks for nothing.
        assert_eq!(
            opted_out
                .with_stage(OPAQUE, StageChoice::Off)
                .opaque_path_plan(),
            OpaquePathPlan::Off
        );
    }
}

#[test]
fn replay_is_off_in_a_new_config() {
    assert_eq!(RendererConfig::new().replay_passes(), 0);
}

#[test]
fn with_replay_passes_sets_the_count_only() {
    let config = RendererConfig::new()
        .with_stage(POSITION, StageChoice::On)
        .with_frame_report(true)
        .with_lab_override(true)
        .with_replay_passes(32);
    assert_eq!(config.replay_passes(), 32);
    assert!(config.is_stage_on(POSITION));
    assert!(config.wants_frame_report());
    assert!(config.allows_lab_override());
    // A later call replaces the count; 0 turns it off.
    assert_eq!(config.with_replay_passes(0).replay_passes(), 0);
    assert_eq!(config.with_replay_passes(2).replay_passes(), 2);
}

#[test]
fn the_other_builders_leave_the_replay_count() {
    let config = RendererConfig::new()
        .with_replay_passes(8)
        .with_frame_report(true)
        .with_lab_override(true)
        .with_stage(POSITION, StageChoice::On);
    assert_eq!(config.replay_passes(), 8);
}

#[test]
fn the_config_is_copy_and_const() {
    const CONFIG: RendererConfig = RendererConfig::new()
        .with_stage(POSITION, StageChoice::On)
        .with_frame_report(true)
        .with_lab_override(true)
        .with_replay_passes(4);
    let copy = CONFIG;
    assert_eq!(copy, CONFIG);
    assert!(CONFIG.is_stage_on(POSITION));
    assert_eq!(CONFIG.replay_passes(), 4);
}

#[test]
fn no_identity_check_runs_in_a_new_config() {
    assert_eq!(RendererConfig::new().identity_check(), None);
}

#[test]
fn with_identity_check_sets_the_check_only() {
    let config = RendererConfig::new()
        .with_replay_passes(8)
        .with_lab_override(true)
        .with_identity_check(IdentityCheck::SelfCheck);
    assert_eq!(config.identity_check(), Some(IdentityCheck::SelfCheck));
    assert_eq!(config.replay_passes(), 8);
    assert!(config.allows_lab_override());
    // A later call replaces the check, and the other builders leave it.
    let later = config.with_identity_check(IdentityCheck::Coordinates);
    assert_eq!(later.identity_check(), Some(IdentityCheck::Coordinates));
    let kept = later.with_frame_report(true).with_replay_passes(0);
    assert_eq!(kept.identity_check(), Some(IdentityCheck::Coordinates));
}

#[test]
fn clamped_clip_choices_are_kept_apart() {
    // `Off` opts out, and a later `On` or `Default` turns it back on.
    let off = RendererConfig::new().with_stage(CLAMPED, StageChoice::Off);
    assert!(!off.is_stage_on(CLAMPED));
    assert!(
        off.with_stage(CLAMPED, StageChoice::On)
            .is_stage_on(CLAMPED)
    );
    assert!(
        off.with_stage(CLAMPED, StageChoice::Default)
            .is_stage_on(CLAMPED)
    );
    // The two stages are chosen apart: neither choice touches the other. Stage 0b opted out
    // leaves stage 1's own choice on `Default`, which reads on; the pair clamps nothing.
    assert_eq!(off.stage_choice(POSITION), StageChoice::Default);
    let position = RendererConfig::new().with_stage(POSITION, StageChoice::Off);
    assert!(position.is_stage_on(CLAMPED));
    assert_eq!(position.stage_choice(CLAMPED), StageChoice::Default);
    assert!(!position.clamps_clip());
}

#[test]
fn partial_redraw_starts_in_the_lab_state() {
    // `Default` reads off, in a new config and when chosen; only `On` turns the stage on.
    assert_eq!(
        RendererConfig::new().stage_choice(PARTIAL),
        StageChoice::Default
    );
    assert!(!RendererConfig::new().is_stage_on(PARTIAL));
    let chosen = RendererConfig::new().with_stage(PARTIAL, StageChoice::Default);
    assert!(!chosen.is_stage_on(PARTIAL));
    let on = RendererConfig::new().with_stage(PARTIAL, StageChoice::On);
    assert!(on.is_stage_on(PARTIAL));
    assert!(
        !on.with_stage(PARTIAL, StageChoice::Off)
            .is_stage_on(PARTIAL)
    );
    // It needs no other stage, and the other stages are chosen apart from it.
    assert_eq!(on.stage_choice(POSITION), StageChoice::Default);
    // Stage 1 reads on by default and stays so: turning this stage on changes nothing there.
    assert!(on.is_stage_on(CLAMPED));
    let others = RendererConfig::new()
        .with_stage(POSITION, StageChoice::On)
        .with_stage(CLAMPED, StageChoice::On);
    assert!(!others.is_stage_on(PARTIAL));
    assert_eq!(others.stage_choice(PARTIAL), StageChoice::Default);
}

#[test]
fn opaque_path_choices_are_kept_apart() {
    // `Off` opts out, and a later `On` or `Default` turns the stage back on.
    let off = RendererConfig::new().with_stage(OPAQUE, StageChoice::Off);
    assert!(!off.is_stage_on(OPAQUE));
    assert!(off.with_stage(OPAQUE, StageChoice::On).is_stage_on(OPAQUE));
    assert!(
        off.with_stage(OPAQUE, StageChoice::Default)
            .is_stage_on(OPAQUE)
    );
    // The other stages are chosen apart: opting out of stage 2 leaves their choices alone, and
    // turning the stage on turns no other stage on.
    assert_eq!(off.stage_choice(CLAMPED), StageChoice::Default);
    assert_eq!(off.stage_choice(POSITION), StageChoice::Default);
    let on = RendererConfig::new().with_stage(OPAQUE, StageChoice::On);
    assert!(!on.is_stage_on(PARTIAL));
    assert_eq!(on.stage_choice(POSITION), StageChoice::Default);
    let others = RendererConfig::new()
        .with_stage(POSITION, StageChoice::On)
        .with_stage(CLAMPED, StageChoice::On)
        .with_stage(PARTIAL, StageChoice::On);
    assert!(others.is_stage_on(OPAQUE));
    assert_eq!(others.stage_choice(OPAQUE), StageChoice::Default);
}

#[test]
fn the_opaque_plan_reads_stage_one() {
    let on = RendererConfig::new().with_stage(OPAQUE, StageChoice::On);
    let both = on
        .with_stage(CLAMPED, StageChoice::On)
        .with_stage(POSITION, StageChoice::On);
    assert_eq!(both.opaque_path_plan(), OpaquePathPlan::On);
    // Stages 0b and 1 are on by default, so the stage alone is enough.
    assert_eq!(on.opaque_path_plan(), OpaquePathPlan::On);
    // The stage with stage 1 opted out, or with stage 0b opted out, is not used.
    let no_clamp = on.with_stage(CLAMPED, StageChoice::Off);
    assert_eq!(
        no_clamp.opaque_path_plan(),
        OpaquePathPlan::NeedsClampedClip
    );
    let no_position = on.with_stage(POSITION, StageChoice::Off);
    assert_eq!(
        no_position.opaque_path_plan(),
        OpaquePathPlan::NeedsClampedClip
    );
    let position_only = on
        .with_stage(POSITION, StageChoice::On)
        .with_stage(CLAMPED, StageChoice::Off);
    assert_eq!(
        position_only.opaque_path_plan(),
        OpaquePathPlan::NeedsClampedClip
    );
    // A stage opted out asks for nothing, with or without stage 1.
    for config in [both, no_clamp, no_position, position_only] {
        let off = config.with_stage(OPAQUE, StageChoice::Off);
        assert_eq!(off.opaque_path_plan(), OpaquePathPlan::Off);
    }
    // A stage left at its default is used with stages 0b and 1, and is not used, with a warning,
    // beside an opt-out of either.
    assert_eq!(RendererConfig::new().opaque_path_plan(), OpaquePathPlan::On);
    for config in [no_clamp, no_position, position_only] {
        let left = config.with_stage(OPAQUE, StageChoice::Default);
        assert_eq!(left.opaque_path_plan(), OpaquePathPlan::NeedsClampedClip);
    }
    // The lab override is not a condition: the stage is used with and without it.
    assert_eq!(
        both.with_lab_override(true).opaque_path_plan(),
        OpaquePathPlan::On
    );
}

#[test]
fn incremental_present_is_off_in_a_new_config() {
    assert!(!RendererConfig::new().incremental_present_asked());
    assert!(!RendererConfig::default().incremental_present_asked());
}

#[test]
fn incremental_present_is_set_by_its_builder() {
    let on = RendererConfig::new().with_incremental_present(true);
    assert!(on.incremental_present_asked());
    // A later call replaces it, and the other builders leave it alone.
    let kept = on
        .with_frame_report(true)
        .with_lab_override(true)
        .with_depth(true)
        .with_replay_passes(4);
    assert!(kept.incremental_present_asked());
    assert!(
        !on.with_incremental_present(false)
            .incremental_present_asked()
    );
    // It is not a stage: a config with it turns on the default stages only.
    for stage in [POSITION, CLAMPED, OPAQUE] {
        assert!(on.is_stage_on(stage), "{stage:?}");
    }
    assert!(!on.is_stage_on(PARTIAL));
    // And it is not the lab override: the accessor reads what was asked, the backend's choice
    // reads it against the override.
    assert!(!on.allows_lab_override());
}

#[test]
fn the_depth_choice_is_set_by_its_builder() {
    assert_eq!(RendererConfig::new().depth_choice(), None);
    let off = RendererConfig::new().with_depth(false);
    assert_eq!(off.depth_choice(), Some(false));
    // A later call replaces it, and the other builders leave it alone.
    let on = off.with_depth(true).with_frame_report(true);
    assert_eq!(on.depth_choice(), Some(true));
    // The choice is not a stage: a config with it turns on the default stages only.
    for stage in [POSITION, CLAMPED, OPAQUE] {
        assert!(on.is_stage_on(stage), "{stage:?}");
    }
    assert!(!on.is_stage_on(PARTIAL));
}

#[test]
fn present_timing_is_on_by_default() {
    let config = RendererConfig::new();
    assert_eq!(config.stage_choice(TIMING), StageChoice::Default);
    assert!(config.is_stage_on(TIMING));
    assert!(
        config
            .with_stage(TIMING, StageChoice::On)
            .is_stage_on(TIMING)
    );
}

#[test]
fn opting_out_turns_present_timing_off_alone() {
    let config = RendererConfig::new().with_stage(TIMING, StageChoice::Off);
    assert!(!config.is_stage_on(TIMING));
    assert_eq!(config.stage_choice(TIMING), StageChoice::Off);
    // No other stage follows it, and a later choice replaces it.
    for stage in [POSITION, CLAMPED, OPAQUE] {
        assert!(config.is_stage_on(stage), "{stage:?}");
    }
    assert!(!config.is_stage_on(PARTIAL));
    assert!(
        config
            .with_stage(TIMING, StageChoice::On)
            .is_stage_on(TIMING)
    );
}

#[test]
fn the_other_stages_leave_present_timing_alone() {
    let config = RendererConfig::new()
        .with_stage(POSITION, StageChoice::Off)
        .with_stage(CLAMPED, StageChoice::Off)
        .with_stage(OPAQUE, StageChoice::Off);
    assert!(config.is_stage_on(TIMING));
    assert_eq!(config.stage_choice(TIMING), StageChoice::Default);
}

#[test]
fn a_new_config_prefers_the_default_backend() {
    assert_eq!(
        RendererConfig::new().backend_preference(),
        BackendPreference::Default
    );
    assert_eq!(
        RendererConfig::default().backend_preference(),
        BackendPreference::default()
    );
}

#[test]
fn the_backend_preference_is_set_by_its_builder() {
    let config = RendererConfig::new().with_backend_preference(BackendPreference::Vulkan);
    assert_eq!(config.backend_preference(), BackendPreference::Vulkan);
    // A later call replaces it; the other builders leave it alone, and it changes no stage.
    let later = config
        .with_backend_preference(BackendPreference::Direct3D)
        .with_frame_report(true)
        .with_lab_override(true);
    assert_eq!(later.backend_preference(), BackendPreference::Direct3D);
    for stage in [POSITION, CLAMPED, OPAQUE, TIMING] {
        assert!(config.is_stage_on(stage), "{stage:?}");
    }
    assert!(!config.is_stage_on(PARTIAL));
    assert!(!config.wants_frame_report());
}

#[test]
fn glass_is_drawn_again_only_when_asked() {
    let config = RendererConfig::new();
    assert!(!config.glass_drawn_again());
    let on = config.with_glass_drawn_again(true);
    assert!(on.glass_drawn_again());
    // It allows nothing by itself, and a later call replaces it.
    assert!(!on.allows_lab_override());
    assert_eq!(on.with_glass_drawn_again(false), config);
}
