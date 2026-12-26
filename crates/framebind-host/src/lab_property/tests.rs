use framebind_render::renderer_config::{
    RendererConfig, RendererStage, RetentionCheck, StageChoice,
};

use super::*;
use crate::testing::heap;

const POSITION: RendererStage = RendererStage::PositionCoordinates;
const CLAMPED: RendererStage = RendererStage::ClampedClip;
const PARTIAL: RendererStage = RendererStage::PartialRedraw;
const OPAQUE: RendererStage = RendererStage::OpaquePath;
const TIMING: RendererStage = RendererStage::PresentTiming;

fn lab() -> RendererConfig {
    RendererConfig::new().with_lab_override(true)
}

/// The renderer half of [`super::merge`]: its config and its count. It shadows the glob import
/// so the tests of the renderer keys stay as they are; the `open` tests call `merge_screen`.
fn merge(config: RendererConfig, value: &[u8]) -> (RendererConfig, u32) {
    let merged = super::merge(config, value);
    (merged.renderer, merged.ignored)
}

/// [`super::merge`] as the `open` tests read it: the config, the screen and the count.
fn merge_screen(config: RendererConfig, value: &[u8]) -> (RendererConfig, Option<LabScreen>, u32) {
    let merged = super::merge(config, value);
    (merged.renderer, merged.screen, merged.ignored)
}

#[test]
fn an_empty_property_changes_nothing() {
    let parsed = parse(b"");
    assert_eq!(parsed, LabProperty::default());
    assert_eq!(parsed.ignored, 0);
    assert_eq!(merge(lab(), b""), (lab(), 0));
}

#[test]
fn known_keys_set_their_values() {
    let parsed = parse(b"coordinates=1,report=0,replay=32,identity=self");
    assert_eq!(parsed.coordinates, Some(true));
    assert_eq!(parsed.report, Some(false));
    assert_eq!(parsed.replay, Some(32));
    assert_eq!(parsed.identity, Some(IdentityCheck::SelfCheck));
    assert_eq!(parsed.ignored, 0);
    assert_eq!(
        parse(b"identity=coordinates").identity,
        Some(IdentityCheck::Coordinates)
    );
    assert_eq!(parse(b"replay=1").replay, Some(1));
    assert_eq!(parse(b"replay=64").replay, Some(MAX_REPLAY_PASSES));
    let (config, ignored) = merge(lab().with_frame_report(true), b"coordinates=1,report=0");
    assert!(config.is_stage_on(POSITION));
    assert!(!config.wants_frame_report());
    assert!(config.allows_lab_override());
    assert_eq!(ignored, 0);
    let (config, _) = merge(
        lab().with_stage(POSITION, StageChoice::On),
        b"coordinates=0",
    );
    assert_eq!(config.stage_choice(POSITION), StageChoice::Off);
}

#[test]
fn an_unknown_key_is_ignored_and_counted() {
    let parsed = parse(b"bogus=1,coordinates=1,Report=1,=1,coordinates");
    assert_eq!(parsed.coordinates, Some(true));
    assert_eq!(parsed.report, None);
    // `bogus`, `Report` (keys are case sensitive), the empty key and the pair with no `=`.
    assert_eq!(parsed.ignored, 4);
    let (config, ignored) = merge(lab(), b"bogus=1");
    assert_eq!(config, lab());
    assert_eq!(ignored, 1);
}

#[test]
fn a_bad_value_is_ignored_and_counted() {
    for bad in [
        &b"coordinates=2"[..],
        b"coordinates=",
        b"coordinates=01",
        b"report=true",
        b"replay=0",
        b"replay=65",
        b"replay=x",
        b"replay=",
        b"replay=-1",
        b"replay=032",
        b"identity=other",
        b"identity=",
        b"retain=0",
        b"retain=2",
        b"retain=Look",
        b"retain=",
        b"partial=2",
        b"identity=Partial",
    ] {
        let parsed = parse(bad);
        assert_eq!(
            LabProperty {
                ignored: 0,
                ..parsed
            },
            LabProperty::default(),
            "{}",
            bad.escape_ascii()
        );
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
    // A bad pair does not hold the key: a later good one sets it.
    let parsed = parse(b"coordinates=2,coordinates=1");
    assert_eq!(parsed.coordinates, Some(true));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn a_repeated_key_is_ignored_and_counted() {
    let parsed = parse(b"report=1,report=0,replay=3,replay=4");
    // The first value of a key stays.
    assert_eq!(parsed.report, Some(true));
    assert_eq!(parsed.replay, Some(3));
    assert_eq!(parsed.ignored, 2);
}

#[test]
fn an_empty_pair_is_ignored_and_counted() {
    let parsed = parse(b"report=1,,coordinates=1,");
    assert_eq!(parsed.report, Some(true));
    assert_eq!(parsed.coordinates, Some(true));
    assert_eq!(parsed.ignored, 2);
}

#[test]
fn a_value_past_the_maximum_is_refused() {
    // Bionic's longest value is `MAX_PROP_VALUE_BYTES - 1` bytes before its NUL.
    let longest = MAX_PROP_VALUE_BYTES - 1;
    let mut value = b"coordinates=1,report=1".to_vec();
    value.resize(longest, b',');
    let parsed = parse(&value);
    assert_eq!(parsed.coordinates, Some(true));
    // The padding is empty pairs, each counted; the point is that the value was read.
    assert!(parsed.ignored > 0);
    value.push(b',');
    let parsed = parse(&value);
    // Past the maximum, the whole value is refused as one: nothing in it is read.
    assert_eq!(
        parsed,
        LabProperty {
            ignored: 1,
            ..LabProperty::default()
        }
    );
    let mut huge = b"coordinates=1".to_vec();
    huge.resize(10_000, b'x');
    assert_eq!(parse(&huge).ignored, 1);
    assert_eq!(parse(&huge).coordinates, None);
}

#[test]
fn bytes_outside_ascii_are_refused() {
    for bad in [
        &b"coordinates=1,report=\xc3\xa9"[..],
        b"coordinates=1\x00",
        b"coordinates=1\n",
        b"coordinates=1,\x7f",
        b"coordinates=1,\xff",
    ] {
        let parsed = parse(bad);
        // The whole value is refused as one, even the valid pair before the bad byte.
        assert_eq!(
            parsed,
            LabProperty {
                ignored: 1,
                ..LabProperty::default()
            },
            "{}",
            bad.escape_ascii()
        );
    }
    // A space is printable ASCII, and a key with one is just unknown.
    assert_eq!(parse(b"coordinates=1, report=1").ignored, 1);
}

#[test]
fn the_property_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert!(!config.allows_lab_override());
    for value in [
        &b"coordinates=1,report=1"[..],
        b"bogus=1",
        b"\xff",
        b"report=1,report=1",
    ] {
        // Nothing changes and nothing is counted: the value is not read at all.
        assert_eq!(merge(config, value), (config, 0));
    }
    let off = RendererConfig::new().with_lab_override(false);
    assert_eq!(merge(off, b"coordinates=1"), (off, 0));
}

#[test]
fn replay_reaches_the_config() {
    assert_eq!(
        merge(lab(), b"replay=32"),
        (lab().with_replay_passes(32), 0)
    );
    // A later `replay` of an earlier merge is replaced; the other keys stay.
    let (config, ignored) = merge(
        lab().with_replay_passes(8).with_frame_report(true),
        b"replay=64,coordinates=1",
    );
    let want = lab()
        .with_replay_passes(MAX_REPLAY_PASSES)
        .with_frame_report(true)
        .with_stage(POSITION, StageChoice::On);
    assert_eq!((config, ignored), (want, 0));
    // A bad count is ignored, counted, and leaves the config's own count.
    for bad in [&b"replay=0"[..], b"replay=65", b"replay=x"] {
        let start = lab().with_replay_passes(8);
        assert_eq!(merge(start, bad), (start, 1));
    }
}

#[test]
fn identity_reaches_the_config() {
    let coordinates = lab().with_identity_check(IdentityCheck::Coordinates);
    assert_eq!(merge(lab(), b"identity=coordinates"), (coordinates, 0));
    // The other keys are applied as before.
    let want = lab()
        .with_identity_check(IdentityCheck::SelfCheck)
        .with_replay_passes(4);
    assert_eq!(merge(lab(), b"identity=self,replay=4"), (want, 0));
    // A later `identity` replaces an earlier merge's; a key that is not given leaves it.
    let start = lab().with_identity_check(IdentityCheck::SelfCheck);
    assert_eq!(merge(start, b"identity=coordinates"), (coordinates, 0));
    assert_eq!(
        merge(start, b"report=1"),
        (start.with_frame_report(true), 0)
    );
    // A bad value is ignored, counted, and leaves the config's own check.
    assert_eq!(merge(start, b"identity=other"), (start, 1));
}

#[test]
fn retain_reaches_the_config() {
    let bytes = lab().with_retention_check(RetentionCheck::Bytes);
    assert_eq!(merge(lab(), b"retain=1"), (bytes, 0));
    let look = lab().with_retention_check(RetentionCheck::Look);
    assert_eq!(merge(lab(), b"retain=look"), (look, 0));
    // The other keys are applied as before, and a key not given leaves the check.
    let want = bytes.with_replay_passes(4);
    assert_eq!(merge(lab(), b"retain=1,replay=4"), (want, 0));
    assert_eq!(
        merge(bytes, b"report=1"),
        (bytes.with_frame_report(true), 0)
    );
    // A bad value is ignored, counted, and leaves the config's own check.
    assert_eq!(merge(bytes, b"retain=other"), (bytes, 1));
    // A repeated key is ignored and counted.
    assert_eq!(merge(lab(), b"retain=1,retain=look"), (bytes, 1));
}

#[test]
fn the_clamp_key_sets_the_stage() {
    assert_eq!(parse(b"clamp=1").clamp, Some(true));
    assert_eq!(parse(b"clamp=0").clamp, Some(false));
    assert_eq!(parse(b"clamp=1").ignored, 0);
    // The key sets its own stage and leaves 0b's alone.
    let (config, ignored) = merge(lab(), b"clamp=1");
    assert_eq!(config.stage_choice(CLAMPED), StageChoice::On);
    assert!(config.is_stage_on(CLAMPED));
    assert_eq!(config.stage_choice(POSITION), StageChoice::Default);
    assert_eq!(ignored, 0);
    // The property replaces the app's own choice, and a key not given leaves it.
    let (config, _) = merge(lab().with_stage(CLAMPED, StageChoice::On), b"clamp=0");
    assert_eq!(config.stage_choice(CLAMPED), StageChoice::Off);
    let start = lab().with_stage(CLAMPED, StageChoice::On);
    let (kept, _) = merge(start, b"coordinates=1");
    assert_eq!(kept.stage_choice(CLAMPED), StageChoice::On);
    assert_eq!(kept.stage_choice(POSITION), StageChoice::On);
}

#[test]
fn identity_clamp_names_the_clamped_set() {
    assert_eq!(
        parse(b"identity=clamp").identity,
        Some(IdentityCheck::Clamp)
    );
    assert_eq!(parse(b"identity=clamp").ignored, 0);
    let want = lab().with_identity_check(IdentityCheck::Clamp);
    assert_eq!(merge(lab(), b"identity=clamp"), (want, 0));
    // The check is its own key: it records no stage choice.
    assert_eq!(want.stage_choice(CLAMPED), StageChoice::Default);
    // The name is exact, and the key keeps one value.
    for bad in [
        &b"identity=Clamp"[..],
        b"identity=clamped",
        b"identity=clamp=1",
    ] {
        assert_eq!(parse(bad).identity, None, "{}", bad.escape_ascii());
        assert_eq!(parse(bad).ignored, 1, "{}", bad.escape_ascii());
    }
    assert_eq!(parse(b"identity=clamp,identity=self").ignored, 1);
}

#[test]
fn a_bad_clamp_value_is_counted() {
    for bad in [
        &b"clamp=2"[..],
        b"clamp=",
        b"clamp=01",
        b"clamp=true",
        b"clamp=-1",
        b"clamp=Clamp",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.clamp, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
        // Nothing changes: the config keeps its own choice.
        let start = lab().with_stage(CLAMPED, StageChoice::Off);
        assert_eq!(merge(start, bad), (start, 1), "{}", bad.escape_ascii());
    }
    // A bad pair does not hold the key, and a repeated one is counted.
    assert_eq!(parse(b"clamp=2,clamp=1").clamp, Some(true));
    assert_eq!(parse(b"clamp=2,clamp=1").ignored, 1);
    assert_eq!(parse(b"clamp=1,clamp=0").clamp, Some(true));
    assert_eq!(parse(b"clamp=1,clamp=0").ignored, 1);
}

#[test]
fn clamp_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"clamp=1"), (config, 0));
    assert_eq!(merge(config, b"identity=clamp"), (config, 0));
}

#[test]
fn the_partial_key_sets_the_stage() {
    assert_eq!(parse(b"partial=1").partial, Some(true));
    assert_eq!(parse(b"partial=0").partial, Some(false));
    assert_eq!(parse(b"partial=1").ignored, 0);
    // The key sets its own stage and leaves the other two alone.
    let (config, ignored) = merge(lab(), b"partial=1");
    assert_eq!(config.stage_choice(PARTIAL), StageChoice::On);
    assert!(config.is_stage_on(PARTIAL));
    assert_eq!(config.stage_choice(POSITION), StageChoice::Default);
    assert_eq!(config.stage_choice(CLAMPED), StageChoice::Default);
    assert_eq!(ignored, 0);
    // The property replaces the app's own choice, and a key not given leaves it.
    let start = lab().with_stage(PARTIAL, StageChoice::On);
    let (config, _) = merge(start, b"partial=0");
    assert_eq!(config.stage_choice(PARTIAL), StageChoice::Off);
    let (kept, _) = merge(start, b"clamp=1");
    assert_eq!(kept.stage_choice(PARTIAL), StageChoice::On);
    assert_eq!(kept.stage_choice(CLAMPED), StageChoice::On);
}

#[test]
fn a_bad_partial_value_is_counted() {
    for bad in [
        &b"partial=2"[..],
        b"partial=",
        b"partial=01",
        b"partial=true",
        b"partial=-1",
        b"Partial=1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.partial, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
        // Nothing changes: the config keeps its own choice.
        let start = lab().with_stage(PARTIAL, StageChoice::Off);
        assert_eq!(merge(start, bad), (start, 1), "{}", bad.escape_ascii());
    }
    // A bad pair does not hold the key, and a repeated one is counted.
    assert_eq!(parse(b"partial=2,partial=1").partial, Some(true));
    assert_eq!(parse(b"partial=1,partial=0").partial, Some(true));
    assert_eq!(parse(b"partial=1,partial=0").ignored, 1);
}

#[test]
fn identity_partial_names_the_partial_check() {
    assert_eq!(
        parse(b"identity=partial").identity,
        Some(IdentityCheck::Partial)
    );
    assert_eq!(parse(b"identity=partial").ignored, 0);
    let want = lab().with_identity_check(IdentityCheck::Partial);
    assert_eq!(merge(lab(), b"identity=partial"), (want, 0));
    // The check is its own key: it turns no stage on.
    assert!(!want.is_stage_on(PARTIAL));
    // The name is exact.
    for bad in [&b"identity=Partial"[..], b"identity=partial=1"] {
        assert_eq!(parse(bad).identity, None, "{}", bad.escape_ascii());
        assert_eq!(parse(bad).ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn the_opaque_key_sets_the_stage() {
    assert_eq!(parse(b"opaque=1").opaque, Some(true));
    assert_eq!(parse(b"opaque=0").opaque, Some(false));
    assert_eq!(parse(b"opaque=1").ignored, 0);
    // The key sets its own stage and leaves the other stages alone.
    let (config, ignored) = merge(lab(), b"opaque=1");
    assert_eq!(config.stage_choice(OPAQUE), StageChoice::On);
    assert!(config.is_stage_on(OPAQUE));
    for other in [POSITION, CLAMPED, PARTIAL] {
        assert_eq!(
            config.stage_choice(other),
            StageChoice::Default,
            "{other:?}"
        );
    }
    assert_eq!(ignored, 0);
    // The property replaces the app's own choice, and a key not given leaves it.
    let start = lab().with_stage(OPAQUE, StageChoice::On);
    let (config, _) = merge(start, b"opaque=0");
    assert_eq!(config.stage_choice(OPAQUE), StageChoice::Off);
    let (kept, _) = merge(start, b"clamp=1");
    assert_eq!(kept.stage_choice(OPAQUE), StageChoice::On);
    assert_eq!(kept.stage_choice(CLAMPED), StageChoice::On);
}

#[test]
fn a_bad_opaque_value_is_counted() {
    for bad in [
        &b"opaque=2"[..],
        b"opaque=",
        b"opaque=01",
        b"opaque=true",
        b"opaque=-1",
        b"Opaque=1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.opaque, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
        let start = lab().with_stage(OPAQUE, StageChoice::Off);
        assert_eq!(merge(start, bad), (start, 1), "{}", bad.escape_ascii());
    }
    assert_eq!(parse(b"opaque=2,opaque=1").opaque, Some(true));
    assert_eq!(parse(b"opaque=1,opaque=0").opaque, Some(true));
    assert_eq!(parse(b"opaque=1,opaque=0").ignored, 1);
}

#[test]
fn the_depth_key_reaches_the_config() {
    assert_eq!(parse(b"depth=0").depth, Some(false));
    assert_eq!(parse(b"depth=1").depth, Some(true));
    assert_eq!(parse(b"depth=1").ignored, 0);
    assert_eq!(merge(lab(), b"depth=0"), (lab().with_depth(false), 0));
    assert_eq!(merge(lab(), b"depth=1"), (lab().with_depth(true), 0));
    // The key is its own: it records no stage choice, and `opaque` turns no depth choice on.
    let (config, _) = merge(lab(), b"depth=0");
    assert_eq!(config.stage_choice(OPAQUE), StageChoice::Default);
    let (config, _) = merge(lab(), b"opaque=1");
    assert_eq!(config, lab().with_stage(OPAQUE, StageChoice::On));
    // The property replaces the app's own choice, and a key not given leaves it.
    let start = lab().with_depth(true);
    assert_eq!(merge(start, b"depth=0").0, lab().with_depth(false));
    assert_eq!(
        merge(start, b"opaque=1")
            .0
            .with_stage(OPAQUE, StageChoice::Default),
        start
    );
}

#[test]
fn depth_two_is_ignored_and_counted() {
    for bad in [
        &b"depth=2"[..],
        b"depth=",
        b"depth=01",
        b"depth=true",
        b"depth=-1",
        b"Depth=1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.depth, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
        assert_eq!(merge(lab(), bad), (lab(), 1), "{}", bad.escape_ascii());
    }
    assert_eq!(parse(b"depth=2,depth=0").depth, Some(false));
    assert_eq!(parse(b"depth=0,depth=1").depth, Some(false));
    assert_eq!(parse(b"depth=0,depth=1").ignored, 1);
}

#[test]
fn the_present_key_reaches_the_config() {
    assert_eq!(parse(b"present=1").present, Some(true));
    assert_eq!(parse(b"present=0").present, Some(false));
    assert_eq!(parse(b"present=1").ignored, 0);
    assert_eq!(
        merge(lab(), b"present=1"),
        (lab().with_incremental_present(true), 0)
    );
    assert!(merge(lab(), b"present=1").0.allows_lab_override());
    // `present=0` clears what the app asked, and a key not given leaves it.
    let start = lab().with_incremental_present(true);
    assert_eq!(
        merge(start, b"present=0"),
        (lab().with_incremental_present(false), 0)
    );
    assert_eq!(merge(start, b"report=1").0.with_frame_report(false), start);
    // The key is its own: it turns no stage on, and `partial` turns no present on.
    let (config, _) = merge(lab(), b"present=1");
    assert!(!config.is_stage_on(PARTIAL));
    let (config, _) = merge(lab(), b"partial=1");
    assert_eq!(config, lab().with_stage(PARTIAL, StageChoice::On));
}

#[test]
fn a_bad_present_value_is_ignored_and_counted() {
    for bad in [
        &b"present=2"[..],
        b"present=",
        b"present=01",
        b"present=true",
        b"present=-1",
        b"Present=1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.present, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
        assert_eq!(merge(lab(), bad), (lab(), 1), "{}", bad.escape_ascii());
    }
    // A bad value does not use the key up, and the key is known: a good value after it is read.
    // Without the key's arm this reads `None`, as an unknown key would.
    let parsed = parse(b"present=2,present=1");
    assert_eq!(parsed.present, Some(true));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn a_repeated_present_key_is_ignored_and_counted() {
    assert_eq!(parse(b"present=2,present=1").present, Some(true));
    assert_eq!(parse(b"present=1,present=0").present, Some(true));
    assert_eq!(parse(b"present=1,present=0").ignored, 1);
    assert_eq!(parse(b"present=0,present=1").present, Some(false));
    assert_eq!(parse(b"present=0,present=1").ignored, 1);
}

#[test]
fn present_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"present=1"), (config, 0));
    assert_eq!(merge(config, b"present=0"), (config, 0));
}

#[test]
fn identity_opaque_is_parsed_and_carried() {
    assert_eq!(
        parse(b"identity=opaque").identity,
        Some(IdentityCheck::Opaque)
    );
    assert_eq!(parse(b"identity=opaque").ignored, 0);
    let want = lab().with_identity_check(IdentityCheck::Opaque);
    assert_eq!(merge(lab(), b"identity=opaque"), (want, 0));
    // The check is its own key: it records no stage choice.
    assert_eq!(want.stage_choice(OPAQUE), StageChoice::Default);
    // The name is exact.
    for bad in [
        &b"identity=Opaque"[..],
        b"identity=opaque=1",
        b"identity=opaq",
    ] {
        assert_eq!(parse(bad).identity, None, "{}", bad.escape_ascii());
        assert_eq!(parse(bad).ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn opaque_keys_are_ignored_without_lab_override() {
    let config = RendererConfig::new();
    for value in [&b"opaque=1"[..], b"depth=0", b"depth=1", b"identity=opaque"] {
        assert_eq!(
            merge(config, value),
            (config, 0),
            "{}",
            value.escape_ascii()
        );
    }
}

#[test]
fn partial_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"partial=1"), (config, 0));
    assert_eq!(merge(config, b"identity=partial"), (config, 0));
}

#[test]
fn retain_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"retain=1"), (config, 0));
    assert_eq!(merge(config, b"retain=look"), (config, 0));
}

#[test]
fn identity_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"identity=self"), (config, 0));
}

#[test]
fn replay_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"replay=32"), (config, 0));
}

#[test]
fn parsing_the_opaque_keys_allocates_nothing() {
    let value = b"opaque=1,depth=0,identity=opaque,bogus=1,depth=1";
    assert!(value.len() < MAX_PROP_VALUE_BYTES);
    let ops = heap::ops_here(|| {
        std::hint::black_box(parse(std::hint::black_box(value)));
        std::hint::black_box(merge(lab(), std::hint::black_box(value)));
    });
    assert_eq!(ops, 0);
}

#[test]
fn parsing_allocates_nothing() {
    let value = b"coordinates=1,clamp=1,partial=1,report=0,replay=32,identity=partial,retain=look,bogus=1,report=1";
    let ops = heap::ops_here(|| {
        std::hint::black_box(parse(std::hint::black_box(value)));
        std::hint::black_box(merge(lab(), std::hint::black_box(value)));
    });
    assert_eq!(ops, 0);
}

#[test]
fn open_s6_sets_the_screen() {
    let parsed = parse(b"open=s6");
    assert_eq!(parsed.open, Some(LabScreen::SmallChangeAtRest));
    assert_eq!(parsed.ignored, 0);
}

#[test]
fn open_s2_sets_the_card_feed() {
    let parsed = parse(b"open=s2");
    assert_eq!(parsed.open, Some(LabScreen::CardFeed));
    assert_eq!(parsed.ignored, 0);
    // The other screen keeps its own value.
    assert_eq!(parse(b"open=s6").open, Some(LabScreen::SmallChangeAtRest));
}

#[test]
fn open_s3_sets_the_stacked_sheets() {
    let parsed = parse(b"open=s3");
    assert_eq!(parsed.open, Some(LabScreen::StackedSheets));
    assert_eq!(parsed.ignored, 0);
}

#[test]
fn open_s7_sets_the_transition() {
    let parsed = parse(b"open=s7");
    assert_eq!(parsed.open, Some(LabScreen::Transition));
    assert_eq!(parsed.ignored, 0);
}

#[test]
fn open_s9_sets_the_island_dialog() {
    let parsed = parse(b"open=s9");
    assert_eq!(parsed.open, Some(LabScreen::IslandDialog));
    assert_eq!(parsed.ignored, 0);
    // Its neighbours keep their own screens.
    assert_eq!(parse(b"open=s3").open, Some(LabScreen::StackedSheets));
    assert_eq!(parse(b"open=s7").open, Some(LabScreen::Transition));
}

#[test]
fn another_s9_spelling_is_counted() {
    for bad in [
        &b"open=S9"[..],
        b"open=s9x",
        b"open=s90",
        b"open=s09",
        b"open=9",
        b"open=s10",
        b"open=s8",
        b"open=",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.open, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn open_s9_combines_with_other_keys() {
    let parsed = parse(b"report=0,open=s9");
    assert_eq!(parsed.open, Some(LabScreen::IslandDialog));
    assert_eq!(parsed.report, Some(false));
    assert_eq!(parsed.ignored, 0);
    let parsed = parse(b"open=s9,open=s3");
    assert_eq!(parsed.open, Some(LabScreen::IslandDialog), "the first wins");
    assert_eq!(parsed.ignored, 1, "the repeated key is counted");
}

#[test]
fn open_s9_keeps_the_config() {
    assert_eq!(
        merge_screen(lab(), b"open=s9"),
        (lab(), Some(LabScreen::IslandDialog), 0)
    );
    // Without the lab override the value is not read.
    let config = RendererConfig::new();
    assert_eq!(merge_screen(config, b"open=s9"), (config, None, 0));
}

#[test]
fn open_https_sets_the_https_screen() {
    let parsed = parse(b"report=0,open=https");
    assert_eq!(parsed.open, Some(LabScreen::Https));
    assert_eq!(parsed.ignored, 0);
    assert_eq!(
        merge_screen(lab(), b"open=https"),
        (lab(), Some(LabScreen::Https), 0)
    );
}

#[test]
fn another_https_spelling_is_counted() {
    for bad in [
        &b"open=HTTPS"[..],
        b"open=http",
        b"open=https:",
        b"open=https1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.open, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn open_images_parses() {
    let parsed = parse(b"report=0,open=images");
    assert_eq!(parsed.open, Some(LabScreen::Images));
    assert_eq!(parsed.ignored, 0);
    assert_eq!(
        merge_screen(lab(), b"open=images"),
        (lab(), Some(LabScreen::Images), 0)
    );
    // Another spelling is not the screen, and is counted.
    for bad in [&b"open=Images"[..], b"open=image", b"open=images1"] {
        let parsed = parse(bad);
        assert_eq!(parsed.open, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn every_screen_name_has_its_screen() {
    let names: [(&[u8], LabScreen); 13] = [
        (b"open=s2", LabScreen::CardFeed),
        (b"open=s3", LabScreen::StackedSheets),
        (b"open=s6", LabScreen::SmallChangeAtRest),
        (b"open=s7", LabScreen::Transition),
        (b"open=s9", LabScreen::IslandDialog),
        (b"open=glass_weight", LabScreen::GlassWeight),
        (b"open=https", LabScreen::Https),
        (b"open=images", LabScreen::Images),
        (b"open=list", LabScreen::List),
        (b"open=list_flings", LabScreen::ListFlings),
        (b"open=text", LabScreen::Text),
        (b"open=fields", LabScreen::Fields),
        (b"open=s7,open=s3", LabScreen::Transition),
    ];
    for (value, screen) in names {
        assert_eq!(parse(value).open, Some(screen), "{}", value.escape_ascii());
    }
}

#[test]
fn another_page_spelling_is_counted() {
    for bad in [
        &b"open=List"[..],
        b"open=lists",
        b"open=list-flings",
        b"open=texts",
        b"open=field",
        b"open=home",
    ] {
        let parsed = parse(bad);
        assert_eq!(
            (parsed.open, parsed.ignored),
            (None, 1),
            "{}",
            bad.escape_ascii()
        );
    }
}

#[test]
fn another_s3_or_s7_spelling_is_counted() {
    for bad in [
        &b"open=S3"[..],
        b"open=s3x",
        b"open=s30",
        b"open=3",
        b"open=S7",
        b"open=s7x",
        b"open=s70",
        b"open=7",
        b"open=s4",
        b"open=s5",
        b"open=s1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.open, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn open_s3_and_s7_combine_with_other_keys() {
    let parsed = parse(b"open=s3,partial=1,report=0");
    assert_eq!(parsed.open, Some(LabScreen::StackedSheets));
    assert_eq!((parsed.partial, parsed.report), (Some(true), Some(false)));
    assert_eq!(parsed.ignored, 0);
    let parsed = parse(b"opaque=0,open=s7,bogus=1");
    assert_eq!(parsed.open, Some(LabScreen::Transition));
    assert_eq!(parsed.opaque, Some(false));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn open_s3_and_s7_keep_the_config() {
    for (value, screen) in [
        (&b"open=s3"[..], LabScreen::StackedSheets),
        (b"open=s7", LabScreen::Transition),
    ] {
        assert_eq!(
            merge_screen(lab(), value),
            (lab(), Some(screen), 0),
            "{}",
            value.escape_ascii()
        );
        // Without the lab override the value is not read.
        let config = RendererConfig::new();
        assert_eq!(merge_screen(config, value), (config, None, 0));
    }
}

#[test]
fn another_s2_spelling_is_ignored_and_counted() {
    for bad in [
        &b"open=S2"[..],
        b"open=s2x",
        b"open=s20",
        b"open=s8",
        b"open=2",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.open, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn two_screens_in_one_value_keep_the_first() {
    let parsed = parse(b"open=s2,open=s6");
    assert_eq!(parsed.open, Some(LabScreen::CardFeed));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn open_s2_leaves_the_renderer_config_alone() {
    let (config, screen, ignored) = merge_screen(lab(), b"open=s2");
    assert_eq!(
        (config, screen, ignored),
        (lab(), Some(LabScreen::CardFeed), 0)
    );
    let config = RendererConfig::new();
    assert_eq!(merge_screen(config, b"open=s2"), (config, None, 0));
}

#[test]
fn another_open_value_is_ignored_and_counted() {
    for bad in [
        &b"open=s8"[..],
        b"open=",
        b"open=S6",
        b"open=s6x",
        b"open=s6=1",
        b"open= s6",
        b"Open=s6",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.open, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn a_repeated_open_key_is_ignored_and_counted() {
    let parsed = parse(b"open=s6,open=s6");
    assert_eq!(parsed.open, Some(LabScreen::SmallChangeAtRest));
    assert_eq!(parsed.ignored, 1);
    // A bad pair does not hold the key: a later good one sets it.
    let parsed = parse(b"open=s8,open=s6");
    assert_eq!(parsed.open, Some(LabScreen::SmallChangeAtRest));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn open_and_partial_set_both() {
    let parsed = parse(b"open=s6,partial=1");
    assert_eq!(parsed.open, Some(LabScreen::SmallChangeAtRest));
    assert_eq!(parsed.partial, Some(true));
    assert_eq!(parsed.ignored, 0);
}

#[test]
fn open_leaves_the_renderer_config_alone() {
    let parsed = parse(b"open=s6");
    assert_eq!(parsed.apply(lab()), lab());
    let with_partial = merge(lab(), b"partial=1").0;
    assert_eq!(merge(lab(), b"open=s6,partial=1"), (with_partial, 0));
    let (config, screen, ignored) = merge_screen(lab(), b"open=s6");
    assert_eq!((config, screen, ignored), (lab(), parsed.open, 0));
}

#[test]
fn open_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    for value in [&b"open=s6"[..], b"open=s8", b"open=s6,open=s6"] {
        // No screen and no count: the value is not read at all.
        assert_eq!(merge_screen(config, value), (config, None, 0));
    }
}

#[test]
fn parsing_open_allocates_nothing() {
    let value = b"open=s6,open=s8,partial=1";
    let ops = heap::ops_here(|| {
        std::hint::black_box(parse(std::hint::black_box(value)));
        std::hint::black_box(merge_screen(lab(), std::hint::black_box(value)));
    });
    assert_eq!(ops, 0);
}

#[test]
fn the_warning_line_names_the_count_only() {
    assert_eq!(warning_line(3), "warning=RendererProp count=3");
}

#[test]
fn fling_spline_sets_the_curve() {
    let parsed = parse(b"fling=spline");
    assert_eq!(parsed.fling, Some(FlingCurve::Spline));
    assert_eq!(parsed.ignored, 0);
    assert_eq!(parse(b"open=s2").fling, None);
    let merged = super::merge(lab(), b"fling=spline");
    assert_eq!(merged.fling, Some(FlingCurve::Spline));
    assert_eq!(merged.ignored, 0);
    // The key changes no renderer setting.
    assert_eq!(merged.renderer, lab());
}

#[test]
fn fling_combines_with_other_keys() {
    let parsed = parse(b"open=s2,fling=spline,report=0");
    assert_eq!(parsed.fling, Some(FlingCurve::Spline));
    assert_eq!(parsed.open, Some(LabScreen::CardFeed));
    assert_eq!(parsed.report, Some(false));
    assert_eq!(parsed.ignored, 0);
    let merged = super::merge(lab(), b"fling=spline,bogus=1");
    assert_eq!(merged.fling, Some(FlingCurve::Spline));
    assert_eq!(merged.ignored, 1);
}

#[test]
fn another_fling_value_is_ignored_and_counted() {
    for bad in [
        &b"fling="[..],
        b"fling=host",
        b"fling=Spline",
        b"fling=spline ",
        b"fling=splines",
        b"fling=1",
        b"fling",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.fling, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
        let merged = super::merge(lab(), bad);
        assert_eq!((merged.fling, merged.ignored), (None, 1));
    }
    // A repeated key is counted once, as the other keys are.
    let parsed = parse(b"fling=spline,fling=spline");
    assert_eq!(parsed.fling, Some(FlingCurve::Spline));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn fling_is_ignored_without_lab_override() {
    let off = RendererConfig::new();
    let merged = super::merge(off, b"fling=spline,fling=host");
    assert_eq!(merged.fling, None);
    assert_eq!(merged.ignored, 0);
    assert_eq!(merged.renderer, off);
}

#[test]
fn parsing_the_fling_key_allocates_nothing() {
    let value = b"fling=spline,fling=host,open=s2";
    assert!(value.len() < MAX_PROP_VALUE_BYTES);
    let ops = heap::ops_here(|| {
        std::hint::black_box(parse(std::hint::black_box(value)));
        std::hint::black_box(super::merge(lab(), std::hint::black_box(value)));
    });
    assert_eq!(ops, 0);
}

#[test]
fn dim_blend_is_parsed() {
    let parsed = parse(b"dim=blend");
    assert_eq!(parsed.dim, Some(DimDraw::Blend));
    assert_eq!(parsed.ignored, 0);
    assert_eq!(parse(b"open=s7").dim, None);
}

#[test]
fn another_dim_value_is_ignored_and_counted() {
    for bad in [
        &b"dim="[..],
        b"dim=Blend",
        b"dim=darken",
        b"dim=blend ",
        b"dim=blends",
        b"dim=1",
        b"dim",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.dim, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
    // A repeated key is counted once, as the other keys are.
    let parsed = parse(b"dim=blend,dim=blend");
    assert_eq!(parsed.dim, Some(DimDraw::Blend));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn dim_blend_on_s7_opens_the_blended_transition() {
    for value in [
        &b"open=s7,dim=blend"[..],
        b"dim=blend,open=s7",
        b"report=0,dim=blend,fling=spline,open=s7",
    ] {
        let merged = super::merge(lab(), value);
        assert_eq!(
            merged.screen,
            Some(LabScreen::TransitionBlendedDim),
            "{}",
            value.escape_ascii()
        );
        assert_eq!(merged.ignored, 0, "{}", value.escape_ascii());
    }
    // The key changes no renderer setting.
    assert_eq!(super::merge(lab(), b"open=s7,dim=blend").renderer, lab());
}

#[test]
fn dim_blend_off_s7_is_ignored_and_counted() {
    for value in [
        &b"dim=blend"[..],
        b"open=s2,dim=blend",
        b"open=s3,dim=blend",
        b"dim=blend,open=s6",
        b"open=s9,dim=blend",
    ] {
        let alone = parse(value).open;
        let merged = super::merge(lab(), value);
        assert_eq!(merged.screen, alone, "{}", value.escape_ascii());
        assert_ne!(merged.screen, Some(LabScreen::TransitionBlendedDim));
        assert_eq!(merged.ignored, 1, "{}", value.escape_ascii());
    }
}

#[test]
fn bad_open_with_dim_blend_counts_both() {
    for value in [
        &b"open=s8,dim=blend"[..],
        b"dim=blend,open=S7",
        b"open=,dim=blend",
    ] {
        let merged = super::merge(lab(), value);
        assert_eq!(merged.screen, None, "{}", value.escape_ascii());
        assert_eq!(merged.ignored, 2, "{}", value.escape_ascii());
    }
}

#[test]
fn open_s7_alone_stays_the_plain_transition() {
    let merged = super::merge(lab(), b"open=s7");
    assert_eq!(merged.screen, Some(LabScreen::Transition));
    assert_eq!(merged.ignored, 0);
}

#[test]
fn dim_is_ignored_without_lab_override() {
    let off = RendererConfig::new();
    let merged = super::merge(off, b"open=s7,dim=blend");
    assert_eq!(merged.screen, None);
    assert_eq!(merged.ignored, 0);
    assert_eq!(merged.renderer, off);
}

#[test]
fn parsing_the_dim_key_allocates_nothing() {
    let value = b"dim=blend,dim=darken,open=s7";
    assert!(value.len() < MAX_PROP_VALUE_BYTES);
    let ops = heap::ops_here(|| {
        std::hint::black_box(parse(std::hint::black_box(value)));
        std::hint::black_box(super::merge(lab(), std::hint::black_box(value)));
    });
    assert_eq!(ops, 0);
}

#[test]
fn the_timing_key_sets_the_stage() {
    assert_eq!(parse(b"timing=1").timing, Some(true));
    assert_eq!(parse(b"timing=0").timing, Some(false));
    assert_eq!(parse(b"timing=0").ignored, 0);
    // `timing=0` turns the stage off, which is the switch that matters: it is on by default.
    let (config, ignored) = merge(lab(), b"timing=0");
    assert_eq!(config.stage_choice(TIMING), StageChoice::Off);
    assert!(!config.is_stage_on(TIMING));
    assert_eq!(ignored, 0);
    let (config, _) = merge(lab(), b"timing=1");
    assert_eq!(config.stage_choice(TIMING), StageChoice::On);
    // The key sets its own stage and leaves the others alone.
    for other in [POSITION, CLAMPED, PARTIAL, OPAQUE] {
        assert_eq!(
            merge(lab(), b"timing=0").0.stage_choice(other),
            StageChoice::Default,
            "{other:?}"
        );
    }
    // The property replaces the app's own choice, and a key not given leaves it.
    let start = lab().with_stage(TIMING, StageChoice::Off);
    assert_eq!(
        merge(start, b"timing=1").0.stage_choice(TIMING),
        StageChoice::On
    );
    assert_eq!(
        merge(start, b"opaque=0").0.stage_choice(TIMING),
        StageChoice::Off
    );
}

#[test]
fn a_bad_timing_value_is_counted() {
    for bad in [
        &b"timing=2"[..],
        b"timing=",
        b"timing=01",
        b"timing=true",
        b"Timing=0",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.timing, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
    assert_eq!(parse(b"timing=0,timing=1").timing, Some(false));
    assert_eq!(parse(b"timing=0,timing=1").ignored, 1);
}

#[test]
fn timing_is_ignored_without_lab_override() {
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"timing=0"), (config, 0));
    assert!(merge(config, b"timing=0").0.is_stage_on(TIMING));
}

#[test]
fn picture_srgb_parses_and_bad_values_are_ignored() {
    const SRGB: RendererStage = RendererStage::PictureSrgbTexture;
    assert_eq!(parse(b"picture_srgb=1").picture_srgb, Some(true));
    assert_eq!(parse(b"picture_srgb=0").picture_srgb, Some(false));
    assert_eq!(parse(b"picture_srgb=1").ignored, 0);
    // `picture_srgb=1` turns the stage on, which is the switch that matters: it is off by default.
    let (config, ignored) = merge(lab(), b"picture_srgb=1");
    assert_eq!(config.stage_choice(SRGB), StageChoice::On);
    assert!(config.is_stage_on(SRGB));
    assert_eq!(ignored, 0);
    assert_eq!(
        merge(lab(), b"picture_srgb=0").0.stage_choice(SRGB),
        StageChoice::Off
    );
    // The key sets its own stage and leaves the others alone.
    for other in [POSITION, CLAMPED, PARTIAL, OPAQUE, TIMING] {
        assert_eq!(
            merge(lab(), b"picture_srgb=1").0.stage_choice(other),
            StageChoice::Default,
            "{other:?}"
        );
    }
    for bad in [
        &b"picture_srgb=2"[..],
        b"picture_srgb=",
        b"picture_srgb=01",
        b"picture_srgb=true",
        b"Picture_srgb=1",
        b"picture-srgb=1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.picture_srgb, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
    assert_eq!(
        parse(b"picture_srgb=1,picture_srgb=0").picture_srgb,
        Some(true)
    );
    assert_eq!(parse(b"picture_srgb=1,picture_srgb=0").ignored, 1);
    // Without the lab override the property changes nothing.
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"picture_srgb=1"), (config, 0));
    assert!(!merge(config, b"picture_srgb=1").0.is_stage_on(SRGB));
}

#[test]
fn glass_again_parses_and_bad_values_are_ignored() {
    // The value the glass weight is measured with fits a property and is taken whole.
    let value = b"clamp=0,opaque=0,replay=32,glass=again,open=glass_weight";
    let (config, screen, ignored) = merge_screen(lab(), value);
    assert_eq!((screen, ignored), (Some(LabScreen::GlassWeight), 0));
    assert_eq!(
        config,
        lab()
            .with_stage(CLAMPED, StageChoice::Off)
            .with_stage(OPAQUE, StageChoice::Off)
            .with_replay_passes(32)
            .with_glass_drawn_again(true)
    );
    for bad in [&b"glass=1"[..], b"glass=0", b"glass=", b"glass=Again"] {
        let parsed = parse(bad);
        assert_eq!(parsed.glass_again, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
    assert_eq!(parse(b"glass=again,glass=again").ignored, 1);
    // Without the lab override the property changes nothing.
    let config = RendererConfig::new();
    assert_eq!(merge(config, b"glass=again"), (config, 0));
}

#[test]
fn the_backend_key_parses() {
    for (value, backend) in [
        (&b"backend=d3d11"[..], BackendChoice::Direct3D11),
        (b"backend=vulkan", BackendChoice::Vulkan),
        (b"backend=warp", BackendChoice::Warp),
    ] {
        let parsed = parse(value);
        assert_eq!(parsed.backend, Some(backend), "{}", value.escape_ascii());
        assert_eq!(parsed.ignored, 0, "{}", value.escape_ascii());
        let merged = super::merge(lab(), value);
        assert_eq!(merged.backend, Some(backend));
        // Not a renderer setting: the config stays as it was.
        assert_eq!((merged.renderer, merged.ignored), (lab(), 0));
    }
    // The first value of the key stays.
    let parsed = parse(b"backend=warp,backend=vulkan");
    assert_eq!(parsed.backend, Some(BackendChoice::Warp));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn an_unknown_backend_value_counts_as_ignored() {
    for bad in [
        &b"backend="[..],
        b"backend=D3D11",
        b"backend=d3d12",
        b"backend=d3d11x",
        b"backend=opengl",
        b"backend=metal",
        b"backend=Vulkan",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.backend, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
    // A bad value does not hold the key: a later good one sets it.
    let parsed = parse(b"backend=gl,backend=vulkan");
    assert_eq!(parsed.backend, Some(BackendChoice::Vulkan));
    assert_eq!(parsed.ignored, 1);
}

#[test]
fn the_display_key_parses() {
    assert_eq!(
        parse(b"display=wayland").display,
        Some(DisplayChoice::Wayland)
    );
    assert_eq!(parse(b"display=x11").display, Some(DisplayChoice::X11));
    let merged = super::merge(lab(), b"display=x11,backend=vulkan,report=1");
    assert_eq!(merged.display, Some(DisplayChoice::X11));
    assert_eq!(merged.backend, Some(BackendChoice::Vulkan));
    assert_eq!(merged.ignored, 0);
    for bad in [
        &b"display="[..],
        b"display=X11",
        b"display=xorg",
        b"display=wayland1",
    ] {
        let parsed = parse(bad);
        assert_eq!(parsed.display, None, "{}", bad.escape_ascii());
        assert_eq!(parsed.ignored, 1, "{}", bad.escape_ascii());
    }
}

#[test]
fn the_desktop_keys_are_ignored_without_lab_override() {
    let merged = super::merge(RendererConfig::new(), b"backend=vulkan,display=x11");
    assert_eq!(merged.backend, None);
    assert_eq!(merged.display, None);
    assert_eq!(merged.ignored, 0);
}

#[test]
fn parsing_the_desktop_keys_allocates_nothing() {
    let value = b"backend=d3d11,display=wayland,backend=gl,display=x";
    let ops = heap::ops_here(|| {
        std::hint::black_box(parse(std::hint::black_box(value)));
        std::hint::black_box(super::merge(lab(), std::hint::black_box(value)));
    });
    assert_eq!(ops, 0);
}
