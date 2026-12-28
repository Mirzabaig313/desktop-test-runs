use ash::vk;

use super::super::depth::{DepthMode, choose_depth_mode, depth_ignored};
use super::*;
use crate::cost::ClipRouting;
use crate::pack::opaque::opaque_path_choice;
use crate::renderer_config::StageChoice;

const POSITION: RendererStage = RendererStage::PositionCoordinates;
const CLAMPED: RendererStage = RendererStage::ClampedClip;
const TIMING: RendererStage = RendererStage::PresentTiming;

#[test]
fn a_new_config_makes_position_and_clamped_pipelines() {
    assert_eq!(
        BackendChoices::of(&RendererConfig::new()),
        BackendChoices {
            measure_gpu_time: false,
            position_pipelines: true,
            clamped_clip: ClampedClipChoice::On,
            frame_report: false,
            replay_passes: 0,
            identity: None,
            retain: None,
            glass_again: false,
            present_timing: true,
            picture_form: PictureForm::Unorm,
        }
    );
}

#[test]
fn present_timing_follows_its_stage_alone() {
    let timing = |choice: StageChoice| {
        BackendChoices::of(&RendererConfig::new().with_stage(TIMING, choice)).present_timing
    };
    assert!(timing(StageChoice::Default));
    assert!(timing(StageChoice::On));
    assert!(!timing(StageChoice::Off));
    let off_others = RendererConfig::new()
        .with_stage(POSITION, StageChoice::Off)
        .with_stage(CLAMPED, StageChoice::Off);
    assert!(BackendChoices::of(&off_others).present_timing);
    let off = BackendChoices::of(&RendererConfig::new().with_stage(TIMING, StageChoice::Off));
    assert!(off.position_pipelines);
    assert_eq!(off.clamped_clip, ClampedClipChoice::On);
}

#[test]
fn clamped_clip_needs_position_coordinates() {
    let clamped = |stage: StageChoice| RendererConfig::new().with_stage(CLAMPED, stage);
    let both = clamped(StageChoice::On).with_stage(POSITION, StageChoice::On);
    let choices = BackendChoices::of(&both);
    assert_eq!(choices.clamped_clip, ClampedClipChoice::On);
    assert!(choices.position_pipelines);
    let alone = BackendChoices::of(&clamped(StageChoice::On));
    assert_eq!(alone.clamped_clip, ClampedClipChoice::On);
    assert!(alone.position_pipelines);
    let off_position = clamped(StageChoice::On).with_stage(POSITION, StageChoice::Off);
    let without = BackendChoices::of(&off_position);
    assert_eq!(without.clamped_clip, ClampedClipChoice::WithoutPosition);
    assert!(!without.position_pipelines);
    assert_eq!(
        BackendChoices::of(&clamped(StageChoice::Default)),
        BackendChoices::of(&clamped(StageChoice::On))
    );
    assert_eq!(
        BackendChoices::of(&clamped(StageChoice::Default).with_stage(POSITION, StageChoice::Off))
            .clamped_clip,
        ClampedClipChoice::Off
    );
    for config in [
        clamped(StageChoice::Off),
        clamped(StageChoice::Off).with_stage(POSITION, StageChoice::On),
    ] {
        assert_eq!(
            BackendChoices::of(&config).clamped_clip,
            ClampedClipChoice::Off
        );
    }
}

#[test]
fn a_position_opt_out_turns_default_clamp_off() {
    let opted_out = RendererConfig::new().with_stage(POSITION, StageChoice::Off);
    let choices = BackendChoices::of(&opted_out);
    assert_eq!(choices.clamped_clip, ClampedClipChoice::Off);
    assert!(!choices.position_pipelines);
    let plan = clamped_plan(choices.clamped_clip, false, false);
    assert!(!plan.make && !plan.draw);
    assert!(!clamped_warning(choices.clamped_clip, plan, false));
    for choice in [StageChoice::Default, StageChoice::On] {
        let with_opaque = opted_out.with_stage(OPAQUE, choice);
        assert!(!opaque_path_choice(&with_opaque), "{choice:?}");
        assert!(opaque_stage_needs_clamped_clip(&with_opaque), "{choice:?}");
        assert_eq!(
            BackendChoices::of(&with_opaque).clamped_clip,
            ClampedClipChoice::Off
        );
    }
}

#[test]
fn default_opaque_path_warns_beside_clamp_opt_out() {
    let opted_out = RendererConfig::new().with_stage(CLAMPED, StageChoice::Off);
    assert!(!opaque_path_choice(&opted_out));
    assert!(opaque_stage_needs_clamped_clip(&opted_out));
    assert!(BackendChoices::of(&opted_out).position_pipelines);
    let asked = opted_out.with_stage(OPAQUE, StageChoice::On);
    assert!(!opaque_path_choice(&asked));
    assert!(opaque_stage_needs_clamped_clip(&asked));
    let both = opted_out.with_stage(OPAQUE, StageChoice::Off);
    assert!(!opaque_stage_needs_clamped_clip(&both));
}

#[test]
fn a_new_config_starts_the_opaque_path() {
    let config = RendererConfig::new();
    assert!(opaque_path_choice(&config));
    assert!(!opaque_stage_needs_clamped_clip(&config));
    let opted_out = config.with_stage(OPAQUE, StageChoice::Off);
    assert!(!opaque_path_choice(&opted_out));
    assert_eq!(
        BackendChoices::of(&opted_out).clamped_clip,
        ClampedClipChoice::On
    );
}

#[test]
fn an_explicit_clamp_without_position_still_warns() {
    let config = RendererConfig::new()
        .with_stage(POSITION, StageChoice::Off)
        .with_stage(CLAMPED, StageChoice::On);
    assert_eq!(
        BackendChoices::of(&config).clamped_clip,
        ClampedClipChoice::WithoutPosition
    );
}

#[test]
fn the_cost_model_clamps_when_the_backend_does() {
    // The cost model reads `RendererConfig::clamps_clip` and the backend `clamped_plan`. They must
    // agree.
    let every = [StageChoice::Default, StageChoice::On, StageChoice::Off];
    for clamped in every {
        for position in every {
            let config = RendererConfig::new()
                .with_stage(CLAMPED, clamped)
                .with_stage(POSITION, position);
            let choices = BackendChoices::of(&config);
            let plan = clamped_plan(choices.clamped_clip, false, choices.position_pipelines);
            let priced = ClipRouting::of(&config, 7) == ClipRouting::Clamped { kept_lines: 7 };
            assert_eq!(priced, plan.draw, "{clamped:?} with {position:?}");
        }
    }
}

#[test]
fn only_the_clamped_set_reports_clamped_costs() {
    let clamped = ClipRouting::Clamped { kept_lines: 3 };
    for set in [PipelineSet::Interpolated, PipelineSet::Position] {
        assert_eq!(report_routing(set, Some(3)), ClipRouting::FragmentTest);
        assert_eq!(report_routing(set, None), ClipRouting::FragmentTest);
    }
    assert_eq!(report_routing(PipelineSet::Clamped, Some(3)), clamped);
    assert_eq!(
        report_routing(PipelineSet::Clamped, None),
        ClipRouting::FragmentTest
    );
}

#[test]
fn the_clamped_set_exists_only_when_asked() {
    use crate::renderer_config::IdentityCheck;
    let makes = |config: &RendererConfig| {
        let choices = BackendChoices::of(config);
        clamped_plan(
            choices.clamped_clip,
            choices.compares_clamp(),
            choices.position_pipelines,
        )
        .make
    };
    assert!(makes(&RendererConfig::new()));
    assert!(makes(&RendererConfig::new().with_lab_override(true)));
    let opted_out = RendererConfig::new().with_stage(CLAMPED, StageChoice::Off);
    assert!(!makes(&opted_out));
    assert!(!makes(&opted_out.with_lab_override(true)));
    let both = RendererConfig::new()
        .with_stage(CLAMPED, StageChoice::On)
        .with_stage(POSITION, StageChoice::On);
    assert!(makes(&both));
    let alone = RendererConfig::new().with_stage(CLAMPED, StageChoice::On);
    assert!(makes(&alone));
    assert!(!makes(&alone.with_stage(POSITION, StageChoice::Off)));
    assert!(!makes(
        &RendererConfig::new().with_stage(POSITION, StageChoice::Off)
    ));
    assert!(!makes(&both.with_stage(CLAMPED, StageChoice::Off)));
    let check = |c: IdentityCheck| opted_out.with_identity_check(c);
    assert!(!makes(&check(IdentityCheck::Clamp)));
    assert!(makes(&check(IdentityCheck::Clamp).with_lab_override(true)));
    for other in [IdentityCheck::Coordinates, IdentityCheck::SelfCheck] {
        assert!(!makes(&check(other).with_lab_override(true)), "{other:?}");
    }
    let on = ClampedClipChoice::On;
    assert_eq!(
        clamped_plan(on, false, false),
        ClampedPlan {
            make: false,
            draw: false
        }
    );
    let clamp_check = true;
    assert_eq!(
        clamped_plan(on, clamp_check, false),
        ClampedPlan {
            make: true,
            draw: false
        }
    );
    assert_eq!(
        clamped_plan(ClampedClipChoice::Off, clamp_check, true),
        ClampedPlan {
            make: true,
            draw: false
        }
    );
}

#[test]
fn the_clamped_warning_is_counted_once() {
    use ClampedClipChoice::{Off, On, WithoutPosition};
    // Every combination of the choice, the position pipelines being in use and the clamped ones
    // being made.
    for choice in [Off, WithoutPosition, On] {
        for position_in_use in [false, true] {
            for compares_clamp in [false, true] {
                let plan = clamped_plan(choice, compares_clamp, position_in_use);
                for made in [false, true] {
                    let draws = plan.draw && made;
                    assert_eq!(
                        clamped_warning(choice, plan, made),
                        choice == On && !draws,
                        "{choice:?} position={position_in_use} compares_clamp={compares_clamp} made={made}"
                    );
                }
            }
        }
    }
    let plan = clamped_plan(On, false, true);
    assert!(!clamped_warning(On, plan, true));
    assert!(clamped_warning(On, plan, false));
    assert!(clamped_warning(On, clamped_plan(On, false, false), true));
}

#[test]
fn a_retention_check_needs_the_lab_override() {
    use crate::renderer_config::RetentionCheck;
    for check in [RetentionCheck::Bytes, RetentionCheck::Look] {
        let asked = RendererConfig::new().with_retention_check(check);
        assert_eq!(BackendChoices::of(&asked).retain, None, "{check:?}");
        let allowed = asked.with_lab_override(true);
        let choices = BackendChoices::of(&allowed);
        assert_eq!(choices.retain, Some(check));
        assert!(choices.position_pipelines);
        assert!(!choices.measure_gpu_time);
        assert_eq!(choices.replay_passes, 0);
        assert_eq!(choices.identity, None);
    }
}

#[test]
fn an_identity_check_needs_the_lab_override() {
    use crate::renderer_config::IdentityCheck;
    for check in [
        IdentityCheck::Coordinates,
        IdentityCheck::SelfCheck,
        IdentityCheck::Clamp,
    ] {
        let asked = RendererConfig::new().with_identity_check(check);
        assert_eq!(BackendChoices::of(&asked).identity, None, "{check:?}");
        let allowed = asked.with_lab_override(true);
        let choices = BackendChoices::of(&allowed);
        assert_eq!(choices.identity, Some(check));
        assert!(choices.position_pipelines);
        assert!(!choices.measure_gpu_time);
        assert_eq!(choices.replay_passes, 0);
    }
    let denied = RendererConfig::new()
        .with_lab_override(true)
        .with_identity_check(IdentityCheck::SelfCheck)
        .with_lab_override(false);
    assert_eq!(BackendChoices::of(&denied).identity, None);
}

#[test]
fn the_frame_report_turns_on_timing_and_report() {
    let choices = BackendChoices::of(&RendererConfig::new().with_frame_report(true));
    assert!(choices.measure_gpu_time);
    assert!(choices.frame_report);
    assert!(choices.position_pipelines);
}

#[test]
fn the_position_stage_turns_on_its_pipelines_only() {
    let on = RendererConfig::new().with_stage(POSITION, StageChoice::On);
    let choices = BackendChoices::of(&on);
    assert!(choices.position_pipelines);
    assert!(!choices.measure_gpu_time);
    assert!(!choices.frame_report);
    let off = on.with_stage(POSITION, StageChoice::Off);
    assert!(!BackendChoices::of(&off).position_pipelines);
}

#[test]
fn the_lab_override_alone_turns_nothing_on() {
    let config = RendererConfig::new().with_lab_override(true);
    assert_eq!(
        BackendChoices::of(&config),
        BackendChoices::of(&RendererConfig::new())
    );
}

#[test]
fn replay_passes_reach_the_backend_with_the_override() {
    let config = RendererConfig::new()
        .with_lab_override(true)
        .with_replay_passes(32);
    let choices = BackendChoices::of(&config);
    assert_eq!(choices.replay_passes, 32);
    assert!(!choices.measure_gpu_time);
    assert!(!choices.frame_report);
    assert!(choices.position_pipelines);
}

#[test]
fn glass_is_drawn_again_only_with_the_override() {
    let asked = RendererConfig::new().with_glass_drawn_again(true);
    assert!(!BackendChoices::of(&asked).glass_again);
    assert!(BackendChoices::of(&asked.with_lab_override(true)).glass_again);
    let not_asked = RendererConfig::new().with_lab_override(true);
    assert!(!BackendChoices::of(&not_asked).glass_again);
}

#[test]
fn replay_passes_are_ignored_without_the_override() {
    let config = RendererConfig::new().with_replay_passes(32);
    assert_eq!(BackendChoices::of(&config).replay_passes, 0);
    let denied = config.with_lab_override(true).with_lab_override(false);
    assert_eq!(BackendChoices::of(&denied).replay_passes, 0);
}

#[test]
fn replay_passes_out_of_range_are_off() {
    let lab = RendererConfig::new().with_lab_override(true);
    for passes in [0, 65, u8::MAX] {
        let config = lab.with_replay_passes(passes);
        assert_eq!(BackendChoices::of(&config).replay_passes, 0, "{passes}");
    }
    assert_eq!(
        BackendChoices::of(&lab.with_replay_passes(64)).replay_passes,
        64
    );
    assert_eq!(
        BackendChoices::of(&lab.with_replay_passes(1)).replay_passes,
        1
    );
}

const OPAQUE: RendererStage = RendererStage::OpaquePath;
const EVERY_CHOICE: [StageChoice; 3] = [StageChoice::Default, StageChoice::On, StageChoice::Off];

/// Every combination of the three stages, with and without the lab override.
fn every_config() -> Vec<RendererConfig> {
    let mut configs = Vec::new();
    for opaque in EVERY_CHOICE {
        for clamped in EVERY_CHOICE {
            for position in EVERY_CHOICE {
                for lab in [false, true] {
                    configs.push(
                        RendererConfig::new()
                            .with_stage(OPAQUE, opaque)
                            .with_stage(CLAMPED, clamped)
                            .with_stage(POSITION, position)
                            .with_lab_override(lab),
                    );
                }
            }
        }
    }
    configs
}

#[test]
fn opaque_path_needs_clamped_clip() {
    for config in every_config() {
        let opaque = config.is_stage_on(OPAQUE);
        let stage_one = config.is_stage_on(CLAMPED) && config.is_stage_on(POSITION);
        assert_eq!(
            opaque_path_choice(&config),
            opaque && stage_one,
            "{config:?}"
        );
        assert_eq!(
            opaque_stage_needs_clamped_clip(&config),
            opaque && !stage_one,
            "{config:?}"
        );
    }
    // `ClampedPipelinesFailed` was counted for it already.
    assert!(opaque_path_started(true, true));
    assert!(!opaque_path_started(true, false));
    assert!(!opaque_path_started(false, true));
    assert!(!opaque_path_started(false, false));
    let alone = RendererConfig::new().with_stage(OPAQUE, StageChoice::On);
    let choices = BackendChoices::of(&alone);
    assert_eq!(choices.clamped_clip, ClampedClipChoice::On);
    assert!(choices.position_pipelines);
    let opted_out = alone.with_stage(CLAMPED, StageChoice::Off);
    assert_eq!(
        BackendChoices::of(&opted_out).clamped_clip,
        ClampedClipChoice::Off
    );
}

#[test]
fn the_path_is_chosen_by_some_configs_only() {
    let configs = every_config();
    assert!(configs.iter().any(opaque_path_choice));
    assert!(configs.iter().any(|config| !opaque_path_choice(config)));
}

/// The last is lazily allocated.
fn lazy_types() -> [u32; 2] {
    [
        vk::MemoryPropertyFlags::DEVICE_LOCAL.as_raw(),
        (vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::LAZILY_ALLOCATED)
            .as_raw(),
    ]
}

#[test]
fn depth_zero_forces_runs() {
    let types = lazy_types();
    let lab = RendererConfig::new().with_lab_override(true);
    assert_eq!(depth_request(&lab), DepthRequest::Device);
    assert_eq!(
        choose_depth_mode(depth_request(&lab), &types, 0b11, true),
        DepthMode::Depth { memory_type: 1 }
    );
    let forced = lab.with_depth(false);
    assert_eq!(depth_request(&forced), DepthRequest::ForceRuns);
    assert_eq!(
        choose_depth_mode(depth_request(&forced), &types, 0b11, true),
        DepthMode::Runs
    );
    let denied = RendererConfig::new().with_depth(false);
    assert_eq!(depth_request(&denied), DepthRequest::Device);
}

#[test]
fn depth_one_without_depth_is_counted() {
    let lab = RendererConfig::new().with_lab_override(true);
    let asked = lab.with_depth(true);
    assert_eq!(depth_request(&asked), DepthRequest::Depth);
    let no_lazy = [vk::MemoryPropertyFlags::DEVICE_LOCAL.as_raw()];
    let mode = choose_depth_mode(depth_request(&asked), &no_lazy, 0b1, true);
    assert_eq!(mode, DepthMode::Runs);
    assert!(depth_ignored(depth_request(&asked), mode));
    let mode = choose_depth_mode(depth_request(&asked), &lazy_types(), 0b11, false);
    assert_eq!(mode, DepthMode::Runs);
    assert!(depth_ignored(depth_request(&asked), mode));
    let mode = choose_depth_mode(depth_request(&asked), &lazy_types(), 0b11, true);
    assert_eq!(mode, DepthMode::Depth { memory_type: 1 });
    assert!(!depth_ignored(depth_request(&asked), mode));
    assert!(!depth_ignored(depth_request(&lab), DepthMode::Runs));
    let forced = lab.with_depth(false);
    assert!(!depth_ignored(depth_request(&forced), DepthMode::Runs));
}
