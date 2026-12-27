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
    // The other stages do not decide it, and it decides none of them.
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
    // With both on, the clamp is honoured, and 0b's pipelines are chosen too.
    let choices = BackendChoices::of(&both);
    assert_eq!(choices.clamped_clip, ClampedClipChoice::On);
    assert!(choices.position_pipelines);
    // 0b is on by default, so the clamp alone is honoured.
    let alone = BackendChoices::of(&clamped(StageChoice::On));
    assert_eq!(alone.clamped_clip, ClampedClipChoice::On);
    assert!(alone.position_pipelines);
    // With 0b opted out the clamp is ignored: it reads as its own case, which the backend counts
    // as one warning, and it turns nothing else on.
    let off_position = clamped(StageChoice::On).with_stage(POSITION, StageChoice::Off);
    let without = BackendChoices::of(&off_position);
    assert_eq!(without.clamped_clip, ClampedClipChoice::WithoutPosition);
    assert!(!without.position_pipelines);
    // `Default` is on, so it reads as `On` in every case above.
    assert_eq!(
        BackendChoices::of(&clamped(StageChoice::Default)),
        BackendChoices::of(&clamped(StageChoice::On))
    );
    // At its default, stage 1 follows an opt-out of 0b without a warning.
    assert_eq!(
        BackendChoices::of(&clamped(StageChoice::Default).with_stage(POSITION, StageChoice::Off))
            .clamped_clip,
        ClampedClipChoice::Off
    );
    // A stage opted out asks for nothing, with or without 0b.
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
    // Stage 1 at its default follows stage 0b out: it is off, counts no warning, and the
    // backend makes no clamped set.
    let opted_out = RendererConfig::new().with_stage(POSITION, StageChoice::Off);
    let choices = BackendChoices::of(&opted_out);
    assert_eq!(choices.clamped_clip, ClampedClipChoice::Off);
    assert!(!choices.position_pipelines);
    let plan = clamped_plan(choices.clamped_clip, false, false);
    assert!(!plan.make && !plan.draw);
    assert!(!clamped_warning(choices.clamped_clip, plan, false));
    // Stage 1 follows stage 0b out silently, but stage 2 does not: at its default it is off and
    // counts its own warning once (the maintainer, 2026-11-30), and so when chosen `On`.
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
    // Stage 2 at its default beside an opt-out of stage 1 alone: no pipelines, no numbering, no
    // splitting, one warning, and stage 0b keeps drawing.
    let opted_out = RendererConfig::new().with_stage(CLAMPED, StageChoice::Off);
    assert!(!opaque_path_choice(&opted_out));
    assert!(opaque_stage_needs_clamped_clip(&opted_out));
    assert!(BackendChoices::of(&opted_out).position_pipelines);
    // Chosen `On`, the stage is still not used, and counted once.
    let asked = opted_out.with_stage(OPAQUE, StageChoice::On);
    assert!(!opaque_path_choice(&asked));
    assert!(opaque_stage_needs_clamped_clip(&asked));
    // Opting out of stage 2 as well asks for no warning.
    let both = opted_out.with_stage(OPAQUE, StageChoice::Off);
    assert!(!opaque_stage_needs_clamped_clip(&both));
}

#[test]
fn a_new_config_starts_the_opaque_path() {
    let config = RendererConfig::new();
    assert!(opaque_path_choice(&config));
    assert!(!opaque_stage_needs_clamped_clip(&config));
    // Opting out of stage 2 alone leaves the clamped set drawing, and the three choices off.
    let opted_out = config.with_stage(OPAQUE, StageChoice::Off);
    assert!(!opaque_path_choice(&opted_out));
    assert_eq!(
        BackendChoices::of(&opted_out).clamped_clip,
        ClampedClipChoice::On
    );
}

#[test]
fn an_explicit_clamp_without_position_still_warns() {
    // The app asked for stage 1 and for no stage 0b: the ask is ignored and counted once.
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
    // The cost model reads `RendererConfig::clamps_clip`; the backend draws with the clamped
    // set when `clamped_plan` says so, given that stage 0b's pipelines were made. For every pair
    // of choices the two agree on whether the clamped set draws.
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
    // No kept scene, nothing to route.
    assert_eq!(
        report_routing(PipelineSet::Clamped, None),
        ClipRouting::FragmentTest
    );
}

#[test]
fn the_clamped_set_exists_only_when_asked() {
    use crate::renderer_config::IdentityCheck;
    // The plan for a config when 0b's pipelines were made, as they are when 0b is on.
    let makes = |config: &RendererConfig| {
        let choices = BackendChoices::of(config);
        clamped_plan(
            choices.clamped_clip,
            choices.compares_clamp(),
            choices.position_pipelines,
        )
        .make
    };
    // Stages 0b and 1 are on by default, so a new config makes the set, with or without the lab
    // override.
    assert!(makes(&RendererConfig::new()));
    assert!(makes(&RendererConfig::new().with_lab_override(true)));
    let opted_out = RendererConfig::new().with_stage(CLAMPED, StageChoice::Off);
    assert!(!makes(&opted_out));
    assert!(!makes(&opted_out.with_lab_override(true)));
    // The stage with 0b: the set is made and drawn with.
    let both = RendererConfig::new()
        .with_stage(CLAMPED, StageChoice::On)
        .with_stage(POSITION, StageChoice::On);
    assert!(makes(&both));
    // 0b is on by default, so the stage alone makes the set.
    let alone = RendererConfig::new().with_stage(CLAMPED, StageChoice::On);
    assert!(makes(&alone));
    // The stage with 0b opted out is ignored, and a stage opted out asks for nothing.
    assert!(!makes(&alone.with_stage(POSITION, StageChoice::Off)));
    assert!(!makes(
        &RendererConfig::new().with_stage(POSITION, StageChoice::Off)
    ));
    assert!(!makes(&both.with_stage(CLAMPED, StageChoice::Off)));
    // With stage 1 opted out, the readback check asks for the set, but only with the lab
    // override, and only the clamp check does.
    let check = |c: IdentityCheck| opted_out.with_identity_check(c);
    assert!(!makes(&check(IdentityCheck::Clamp)));
    assert!(makes(&check(IdentityCheck::Clamp).with_lab_override(true)));
    for other in [IdentityCheck::Coordinates, IdentityCheck::SelfCheck] {
        assert!(!makes(&check(other).with_lab_override(true)), "{other:?}");
    }
    // Stage 1 on with 0b on, but 0b's pipelines failed (not in use): nothing draws with the set
    // and, with no readback check, it is not made.
    let on = ClampedClipChoice::On;
    assert_eq!(
        clamped_plan(on, false, false),
        ClampedPlan {
            make: false,
            draw: false
        }
    );
    // The readback check still makes it, without drawing.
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
    // Every case of (stage choice, 0b in use, set made): the warning is counted exactly when
    // the stage is on with 0b and the backend does not draw with the set.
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
    // A set that was made and 0b in use: no warning; made but 0b not in use: the warning.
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
        // The check turns nothing else on: it makes its own frames and buffer, and stage 0b
        // stays as its state says.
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
        // The check turns nothing else on: it builds the position set itself, and stage 0b
        // stays as its state says.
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
    // Stage 0b stays as its state says.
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
    // Replay turns nothing else on: it times its own passes.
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

/// Every combination of the three stages' choices, with and without the lab override.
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
        // The path turns on only with the stage and stage 1 (which needs 0b).
        assert_eq!(
            opaque_path_choice(&config),
            opaque && stage_one,
            "{config:?}"
        );
        // The stage without them is not used and counted once, at its default and chosen `On`
        // alike (the maintainer, 2026-11-30).
        assert_eq!(
            opaque_stage_needs_clamped_clip(&config),
            opaque && !stage_one,
            "{config:?}"
        );
    }
    // Stage 1 on in the config, but the device could not make the clamped set: stage 1 does
    // not draw, so the path does not start (`ClampedPipelinesFailed` is the warning counted).
    assert!(opaque_path_started(true, true));
    assert!(!opaque_path_started(true, false));
    assert!(!opaque_path_started(false, true));
    assert!(!opaque_path_started(false, false));
    // The stage alone turns on no other stage's choice.
    let alone = RendererConfig::new().with_stage(OPAQUE, StageChoice::On);
    let choices = BackendChoices::of(&alone);
    assert_eq!(choices.clamped_clip, ClampedClipChoice::On);
    // Stages 0b and 1 are on by default; the opaque stage does not change them.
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

/// The memory types of a phone with a tile-based GPU: the last is lazily allocated.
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
    // No key: the device decides, and this device has depth.
    assert_eq!(depth_request(&lab), DepthRequest::Device);
    assert_eq!(
        choose_depth_mode(depth_request(&lab), &types, 0b11, true),
        DepthMode::Depth { memory_type: 1 }
    );
    // `depth=0`: runs, on the same device.
    let forced = lab.with_depth(false);
    assert_eq!(depth_request(&forced), DepthRequest::ForceRuns);
    assert_eq!(
        choose_depth_mode(depth_request(&forced), &types, 0b11, true),
        DepthMode::Runs
    );
    // A property the lab override does not allow is never read, so the key counts for nothing
    // without it, and the choice is the device's.
    let denied = RendererConfig::new().with_depth(false);
    assert_eq!(depth_request(&denied), DepthRequest::Device);
}

#[test]
fn depth_one_without_depth_is_counted() {
    let lab = RendererConfig::new().with_lab_override(true);
    let asked = lab.with_depth(true);
    assert_eq!(depth_request(&asked), DepthRequest::Depth);
    // A device with no lazily allocated type, or with no D16 attachment, has no depth: the
    // key is ignored (runs) and counted once.
    let no_lazy = [vk::MemoryPropertyFlags::DEVICE_LOCAL.as_raw()];
    let mode = choose_depth_mode(depth_request(&asked), &no_lazy, 0b1, true);
    assert_eq!(mode, DepthMode::Runs);
    assert!(depth_ignored(depth_request(&asked), mode));
    let mode = choose_depth_mode(depth_request(&asked), &lazy_types(), 0b11, false);
    assert_eq!(mode, DepthMode::Runs);
    assert!(depth_ignored(depth_request(&asked), mode));
    // On a device that has depth the key is honoured and counts nothing.
    let mode = choose_depth_mode(depth_request(&asked), &lazy_types(), 0b11, true);
    assert_eq!(mode, DepthMode::Depth { memory_type: 1 });
    assert!(!depth_ignored(depth_request(&asked), mode));
    // Without the key, runs on a device without depth count nothing; nor does `depth=0`.
    assert!(!depth_ignored(depth_request(&lab), DepthMode::Runs));
    let forced = lab.with_depth(false);
    assert!(!depth_ignored(depth_request(&forced), DepthMode::Runs));
}
