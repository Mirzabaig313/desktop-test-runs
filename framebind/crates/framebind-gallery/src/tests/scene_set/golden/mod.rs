//! The reference renderer's images of the scene set, kept as numbers in
//! `screenshots/reference/scene-set.txt`: a hash and a hidden count per image, an exact cost
//! and its modelled time in ns (the Poco's weights) under each renderer stage per frame. No
//! image is stored; a frame that no longer matches is written as a PPM under the target folder
//! for a person to look at. `UPDATE_SCENE_SET=1` rewrites the lines of this target, and the
//! diff of the file is read before it is accepted.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use framebind_core::{Rgba, Scene};
use framebind_render::cost::{ClassCost, FrameCost};
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{ReferenceAtlases, render};

mod anchors;
mod codegen;
mod failures;
mod lines;
mod measured;
mod ppm;

use failures::{MAX_FAILURE_IMAGES, write_failure_images};
use lines::{Golden, Kind, Line, host_triple};
use measured::{AREA_TOLERANCE_PX, Measured, cost_fields, images_of, is_area, measure_all};
#[cfg(unix)]
use ppm::write_ppm_in;
use ppm::{image_dir, write_ppm};

use super::weights::{MODELLED_STAGES, POCO_WEIGHTS, modelled_ns};
use super::{blank_image, drawn_once};
use crate::scene_set::{Config, SceneId};

/// The golden file, from the framework's root.
const GOLDEN_FILE: &str = "../../screenshots/reference/scene-set.txt";

fn golden_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_FILE)
}

/// The frame loop the other files of the set share.
pub(super) use measured::render_scene;

/// Every frame, drawn once for all the tests of this file. With `UPDATE_SCENE_SET` set, the
/// lines of this target in the golden file are rewritten from it before it is returned, so
/// the tests that read the file next see what was just made. A scene that panics fails each
/// test with its message, and nothing is drawn again.
fn measured() -> &'static [Measured] {
    static ALL: OnceLock<Result<Vec<Measured>, String>> = OnceLock::new();
    drawn_once(&ALL, || {
        let all = measure_all()?;
        if std::env::var_os("UPDATE_SCENE_SET").is_some() {
            rewrite_golden(&all);
        }
        Ok(all)
    })
}

/// The golden file as it is on disk; an absent file holds no line. The Mac's lines and Linux's
/// differ in the hashes of 16 images, by the last digit of the system's `sin`, `cos` and `acos` in
/// icon arcs: drawn with the Mac's results, Linux's images equal the Mac's (testing guide,
/// section 11, "Why there are two sets").
fn read_golden() -> Golden {
    match std::fs::read_to_string(golden_path()) {
        Ok(text) => Golden::parse(&text).unwrap_or_else(|e| panic!("scene-set.txt: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Golden::default(),
        Err(e) => panic!("scene-set.txt cannot be read: {e}"),
    }
}

/// Replaces this target's lines of the file with the lines of `all`. The new text is made
/// whole before the file is opened, so a file that does not read is left as it is.
fn rewrite_golden(all: &[Measured]) {
    let triple = host_triple();
    let images = all.iter().map(|m| m.image_line(&triple));
    // The cost does not depend on the theme, but for a shadow's drawn area, which the alpha of
    // its colour caps: one line for the light theme.
    let light = || all.iter().filter(|m| !m.dark);
    let costs = light().map(|m| m.cost_line(&triple));
    let modelled = light().flat_map(|m| m.modelled_lines(&triple));
    let lines = images.chain(costs).chain(modelled).collect();
    let text = read_golden().merged(&triple, lines);
    let path = golden_path();
    std::fs::create_dir_all(path.parent().expect("the file has a folder")).expect("the folder");
    std::fs::write(&path, text).expect("scene-set.txt is written");
}

/// The golden lines of `kind` for this target, by key, or the message that says to run the
/// update.
fn host_lines(golden: &Golden, kind: Kind) -> std::collections::BTreeMap<&str, &Line> {
    golden
        .for_triple(kind, &host_triple())
        .unwrap_or_else(|message| panic!("{message}"))
}

/// Joins `problems` and then `notes` (not counted) into the failure message; `hint` says what to
/// do about them.
fn assert_no_problems(problems: &[String], notes: &[String], hint: &str) {
    assert!(
        problems.is_empty(),
        "{} differ from scene-set.txt:\n{}\n{}\n{hint}",
        problems.len(),
        problems.join("\n"),
        notes.join("\n")
    );
}

const UPDATE_HINT: &str = "If the change is meant, run `UPDATE_SCENE_SET=1 cargo test -p \
                           framebind-gallery scene_set` and read the diff of the file.";

/// Golden lines of `kind` whose key no frame of the set has: a frame was renamed or removed.
fn stale_keys(lines: &std::collections::BTreeMap<&str, &Line>, keys: &[String]) -> Vec<String> {
    let stale = lines.keys().filter(|k| !keys.iter().any(|key| key == **k));
    stale
        .map(|k| format!("{k}: a golden line for no frame"))
        .collect()
}

#[test]
fn every_scene_frame_matches_its_golden_hash() {
    let all = measured();
    let golden = read_golden();
    let images = host_lines(&golden, Kind::Image);
    let mut problems = Vec::new();
    let mut failing = Vec::new();
    for m in all {
        let key = m.image_key().join(" | ");
        let Some(line) = images.get(key.as_str()) else {
            problems.push(format!("{key}: no golden line"));
            continue;
        };
        let size = format!("{}x{}", m.size[0], m.size[1]);
        let hash = format!("{:016x}", m.hash);
        let hash = codegen::as_recorded(&key, hash);
        let glass = m.glass_hash.map(|hash| format!("{hash:016x}"));
        let drawn = (Some(size.as_str()), Some(hash.as_str()), glass.as_deref());
        let golden = (
            line.field("size"),
            line.field("hash"),
            line.field("glass_hash"),
        );
        if drawn == golden {
            continue;
        }
        problems.push(format!(
            "{key}: size, hash and glass hash {drawn:?}, golden {golden:?}"
        ));
        failing.push(m);
    }
    let written = write_failure_images(&failing, MAX_FAILURE_IMAGES, images_of, write_ppm);
    let keys: Vec<String> = all.iter().map(|m| m.image_key().join(" | ")).collect();
    problems.extend(stale_keys(&images, &keys));
    assert_no_problems(&problems, &written.report(), UPDATE_HINT);
}

#[test]
fn every_scene_frame_has_its_exact_hidden_count() {
    let all = measured();
    let golden = read_golden();
    let images = host_lines(&golden, Kind::Image);
    let mut problems = Vec::new();
    for m in all {
        let key = m.image_key().join(" | ");
        let want = images
            .get(key.as_str())
            .and_then(|l| l.field("hidden_writes"));
        if want != Some(m.hidden_writes.to_string().as_str()) {
            problems.push(format!(
                "{key}: {} hidden writes, golden {want:?}",
                m.hidden_writes
            ));
        }
    }
    assert_no_problems(&problems, &[], UPDATE_HINT);
}

#[test]
fn every_scene_frame_has_its_exact_cost() {
    let all = measured();
    let golden = read_golden();
    let costs = host_lines(&golden, Kind::Cost);
    let mut problems = Vec::new();
    for m in all.iter().filter(|m| !m.dark) {
        let key = m.cost_key().join(" | ");
        let Some(line) = costs.get(key.as_str()) else {
            problems.push(format!("{key}: no golden line"));
            continue;
        };
        problems.extend(
            cost_differences(m, line)
                .into_iter()
                .map(|d| format!("{key}: {d}")),
        );
    }
    let keys: Vec<String> = all.iter().map(|m| m.cost_key().join(" | ")).collect();
    problems.extend(stale_keys(&costs, &keys));
    assert_no_problems(&problems, &[], UPDATE_HINT);
}

#[test]
fn every_scene_has_a_modelled_cost() {
    let all = measured();
    let golden = read_golden();
    let modelled = host_lines(&golden, Kind::Modelled);
    let tolerance = modelled_tolerance_ns();
    let mut problems = Vec::new();
    let mut keys = Vec::new();
    for m in all {
        for (&(stage, _), cost) in MODELLED_STAGES.iter().zip(&m.staged) {
            let key = m.modelled_key(stage).join(" | ");
            keys.push(key.clone());
            if m.dark {
                continue;
            }
            let Some(line) = modelled.get(key.as_str()) else {
                problems.push(format!("{key}: no golden line"));
                continue;
            };
            let have = modelled_ns(cost);
            let want = line.field("ns").and_then(|v| v.parse::<f64>().ok());
            // A frame with glass says so while the pass has no weight; no other frame has the field.
            let glass = m.glass_mark();
            let fields = 1 + usize::from(glass.is_some());
            let marked = line.fields.len() == fields && line.field("glass") == glass;
            if !marked || want.is_none_or(|w| (w - have).abs() > tolerance) {
                let mark = line.field("glass");
                problems.push(format!(
                    "{key}: {have:.1} ns {glass:?}, golden {want:?} {mark:?}"
                ));
            }
        }
    }
    problems.extend(stale_keys(&modelled, &keys));
    assert_no_problems(&problems, &[], UPDATE_HINT);
}

/// How far a modelled cost may differ from its golden line, in ns: each area of the classes and of the
/// glass pass is within [`AREA_TOLERANCE_PX`], and the file keeps one decimal.
fn modelled_tolerance_ns() -> f64 {
    let weights = POCO_WEIGHTS.area_weight_sum() + POCO_WEIGHTS.glass_weight_sum();
    AREA_TOLERANCE_PX * weights + 0.05
}

/// What differs between the cost of `m` and the golden `line`: a count by any amount, an area
/// by more than [`AREA_TOLERANCE_PX`]. Fields are matched by name, not by place or count: a
/// field on one side only is a difference that names it.
fn cost_differences(m: &Measured, line: &Line) -> Vec<String> {
    let got = cost_fields(&m.cost);
    let mut differences = Vec::new();
    for (name, value) in &got {
        let want = line.field(name).and_then(|v| v.parse::<f64>().ok());
        let have: f64 = value.parse().expect("a number");
        let tolerance = if is_area(name) {
            AREA_TOLERANCE_PX
        } else {
            0.0
        };
        if want.is_none_or(|w| (w - have).abs() > tolerance) {
            differences.push(format!("{name} {value}, golden {want:?}"));
        }
    }
    let only_golden = line
        .fields
        .iter()
        .filter(|(n, _)| !got.iter().any(|(g, _)| g == n));
    differences
        .extend(only_golden.map(|(n, _)| format!("{n}: in the golden line, not in the frame")));
    differences
}

#[test]
fn themes_change_the_image_not_the_geometry() {
    let all = measured();
    for light in all.iter().filter(|m| !m.dark) {
        let key = light.image_key().join(" | ");
        let dark = all
            .iter()
            .find(|d| {
                d.dark
                    && d.scene == light.scene
                    && d.frame == light.frame
                    && d.config == light.config
            })
            .expect("each frame is drawn in both themes");
        // A shadow stops where its colour's alpha times its tail is faint, and the themes'
        // shadow colours differ in alpha, so only the shadow's area and the area the clip test
        // discards (a shadow's, past its cap) may differ: the dark theme's alpha is the larger,
        // and its shadow reaches at least as far.
        let (mut same, mut other) = (light.cost, dark.cost);
        assert!(
            other.shadow.area_px >= same.shadow.area_px,
            "{key}: the dark shadow reaches at least as far"
        );
        assert!(
            other.outside_clip.area_px <= same.outside_clip.area_px,
            "{key}: the dark shadow is cut no sooner"
        );
        for cost in [&mut same, &mut other] {
            cost.shadow.area_px = 0.0;
            cost.outside_clip.area_px = 0.0;
            // The fitted glass blurs by another sigma in each theme, so its reach differs, and with
            // it what the backdrop holds and how much is blurred. The surfaces and their areas stay.
            cost.glass.backdrop_instances = 0;
            cost.glass.backdrop_area_px = 0.0;
            cost.glass.blur_area_px = 0.0;
        }
        assert_eq!(same, other, "{key}: the same geometry in both themes");
        assert_eq!(light.size, dark.size, "{key}");
        assert_ne!(
            light.hash, dark.hash,
            "{key}: the themes draw different pixels"
        );
    }
}

#[test]
fn a_missing_triple_fails_with_the_update_message() {
    let text = "image other-triple | S1 List | top | Pixel 6 | light | size=1x1 hash=0000000000000000 hidden_writes=0\n";
    let golden = Golden::parse(text).expect("the line reads");
    let message = golden
        .for_triple(Kind::Image, "this-triple")
        .expect_err("a triple with no line fails");
    assert!(message.contains("UPDATE_SCENE_SET=1"), "{message}");
    assert!(message.contains("this-triple"), "{message}");
    // Another target's lines are not this target's, and an empty file has none.
    assert!(golden.for_triple(Kind::Image, "other-triple").is_ok());
    assert!(golden.for_triple(Kind::Cost, "other-triple").is_err());
    assert!(
        Golden::default()
            .for_triple(Kind::Image, "this-triple")
            .is_err()
    );
}

#[test]
fn a_malformed_golden_line_is_refused() {
    let image = "image t | S1 List | top | Pixel 6 | light | size=1x1 hash=00 hidden_writes=0";
    assert!(Golden::parse(image).is_ok());
    let bad = [
        ("a kind that is no kind", "other t | a | b | c | x=1"),
        ("a missing triple", "image | a | b | c | d | x=1"),
        ("too few key parts", "image t | a | b | c | x=1"),
        ("an empty key part", "image t | a |  | c | d | x=1"),
        ("a field with no value", "cost t | a | b | c | x="),
        ("a field with no name", "cost t | a | b | c | =1"),
        ("a field that is no pair", "cost t | a | b | c | x"),
        (
            "a key twice",
            "cost t | a | b | c | x=1\ncost t | a | b | c | x=2",
        ),
    ];
    for (what, text) in bad {
        assert!(Golden::parse(text).is_err(), "{what}: {text:?}");
    }
    // The same key for another target or another kind is not a repeat.
    let twice = "cost t | a | b | c | x=1\ncost u | a | b | c | x=1\nimage t | a | b | c | d | x=1";
    assert!(Golden::parse(twice).is_ok());
}

#[test]
fn an_update_keeps_the_other_targets_lines() {
    let old = "# comment\n\
               image a-target | S | f | c | light | size=1x1 hash=aa hidden_writes=0\n\
               cost a-target | S | f | c | instances=1\n\
               image z-target | S | f | c | light | size=1x1 hash=bb hidden_writes=0\n";
    let golden = Golden::parse(old).expect("the file reads");
    let new = vec![
        Line::new(
            Kind::Image,
            "m-target",
            &["S", "f", "c", "light"],
            vec![("hash".into(), "cc".into())],
        ),
        Line::new(
            Kind::Cost,
            "m-target",
            &["S", "f", "c"],
            vec![("instances".into(), "2".into())],
        ),
    ];
    let text = golden.merged("m-target", new);
    let body: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        body,
        [
            "image a-target | S | f | c | light | size=1x1 hash=aa hidden_writes=0",
            "cost a-target | S | f | c | instances=1",
            "image m-target | S | f | c | light | hash=cc",
            "cost m-target | S | f | c | instances=2",
            "image z-target | S | f | c | light | size=1x1 hash=bb hidden_writes=0",
        ]
    );
    // A second update of the same target replaces its lines, whatever they were.
    let again = Golden::parse(&text).expect("the new text reads");
    let replaced = again.merged("m-target", Vec::new());
    assert!(!replaced.contains("m-target"), "{replaced}");
    assert!(replaced.contains("a-target") && replaced.contains("z-target"));
}

/// A failing frame of the spinner scene: `step` 1 to 10, at `config` in the light theme.
fn failing_step(step: usize, config: Config) -> Measured {
    let frame = SceneId::SmallChange.frames()[step];
    Measured {
        scene: SceneId::SmallChange,
        frame: frame.name,
        config,
        dark: false,
        size: [1, 1],
        hash: 0,
        glass_hash: None,
        hidden_writes: 0,
        cost: FrameCost::new(),
        staged: [FrameCost::new(); MODELLED_STAGES.len()],
    }
}

/// The golden cost line of `fields`, each `name=value`, for a frame with an empty cost.
fn golden_cost(fields: &str) -> Line {
    let text = format!("cost t | S | f | c | {fields}");
    let golden = Golden::parse(&text).expect("the line reads");
    let lines = golden.for_triple(Kind::Cost, "t").expect("a line for t");
    (*lines.values().next().expect("one line")).clone()
}

/// The six fields every cost line prints, for an empty cost.
const EMPTY_COST: &str =
    "instances=0 batches=0 draws=0 clip_runs=0 instance_bytes=0 surface_px=0.0";

/// The fields of `cost` as one `name=value` text, in their printed order.
fn printed(cost: &FrameCost) -> String {
    let fields = cost_fields(cost)
        .into_iter()
        .map(|(n, v)| format!("{n}={v}"));
    fields.collect::<Vec<_>>().join(" ")
}

#[test]
fn a_class_with_no_instances_is_not_printed() {
    assert_eq!(printed(&FrameCost::new()), EMPTY_COST);
    // One class with instances prints its pair after the six fields; every other class is left
    // out, though its area could be read as 0.0.
    let mut cost = FrameCost::new();
    cost.glyph = ClassCost::new(3, 12.5);
    let glyph = format!("{EMPTY_COST} glyph.instances=3 glyph.area_px=12.5");
    assert_eq!(printed(&cost), glyph);
    // Two classes print in the fixed class order, whatever order they were set in.
    cost.blended_plain = ClassCost::new(1, 2.0);
    let both = format!(
        "{EMPTY_COST} blended_plain.instances=1 blended_plain.area_px=2.0 \
         glyph.instances=3 glyph.area_px=12.5"
    );
    assert_eq!(printed(&cost), both);
}

#[test]
fn a_missing_named_field_is_a_difference() {
    let mut frame = failing_step(1, Config::POCO);
    // The golden line holds a class the frame has none of: named, and the only difference.
    let stale = golden_cost(&format!(
        "{EMPTY_COST} shadow.instances=0 shadow.area_px=0.0"
    ));
    assert_eq!(
        cost_differences(&frame, &stale),
        [
            "shadow.instances: in the golden line, not in the frame",
            "shadow.area_px: in the golden line, not in the frame",
        ]
    );
    // The frame has a class the golden line lacks: named, and the only difference.
    frame.cost.line = ClassCost::new(2, 4.0);
    assert_eq!(
        cost_differences(&frame, &golden_cost(EMPTY_COST)),
        [
            "line.instances 2, golden None",
            "line.area_px 4.0, golden None"
        ]
    );
}

#[test]
fn fields_compare_by_name_not_position() {
    let mut frame = failing_step(1, Config::POCO);
    frame.cost.rounded = ClassCost::new(1, 9.0);
    let reordered = "rounded.area_px=9.0 surface_px=0.0 draws=0 rounded.instances=1 \
                     instances=0 batches=0 clip_runs=0 instance_bytes=0";
    assert!(cost_differences(&frame, &golden_cost(reordered)).is_empty());
    // Two values that swapped names are two differences, though the names and count match.
    let swapped = format!("{EMPTY_COST} rounded.instances=9 rounded.area_px=1.0");
    assert_eq!(
        cost_differences(&frame, &golden_cost(&swapped)),
        [
            "rounded.instances 1, golden Some(9.0)",
            "rounded.area_px 9.0, golden Some(1.0)"
        ]
    );
}

#[test]
fn twenty_failing_frames_write_eight_images() {
    // Twenty frames of two runs (two configurations of one scene), alternating.
    let failing: Vec<Measured> = (1..=10)
        .flat_map(|step| [Config::POCO, Config::PIXEL_6].map(|c| failing_step(step, c)))
        .collect();
    let failing: Vec<&Measured> = failing.iter().collect();
    let (mut runs, mut written) = (Vec::new(), Vec::new());
    let drawn = write_failure_images(
        &failing,
        MAX_FAILURE_IMAGES,
        |first, names| {
            runs.push((first.config.name, names.len()));
            names.iter().map(|_| blank_image(1, 1)).collect()
        },
        |key, _| {
            written.push(key.to_owned());
            Ok(PathBuf::from(key))
        },
    );
    assert_eq!(written.len(), MAX_FAILURE_IMAGES);
    assert_eq!(drawn.skipped, 20 - MAX_FAILURE_IMAGES);
    assert_eq!(drawn.lines.len(), MAX_FAILURE_IMAGES);
    // Each scene run is drawn once, for the 4 frames of it among the first 8.
    assert_eq!(runs, [("Poco X8 Pro", 4), ("Pixel 6", 4)]);
    let report = drawn.report();
    assert_eq!(report.len(), MAX_FAILURE_IMAGES + 1);
    let last = report.last().expect("a line of the skipped");
    assert!(last.starts_with("12 more failing frames"), "{last}");
    // Within the cap nothing is skipped and the report is the lines.
    let few = write_failure_images(
        &failing[..3],
        MAX_FAILURE_IMAGES,
        |_, names| names.iter().map(|_| blank_image(1, 1)).collect(),
        |key, _| Ok(PathBuf::from(key)),
    );
    assert_eq!(few.skipped, 0);
    assert_eq!(few.report(), few.lines);
}

#[cfg(unix)]
#[test]
fn a_ppm_is_not_written_through_a_symlink() {
    let dir = image_dir().with_file_name("framebind-ppm-links");
    let image = blank_image(1, 1);
    let first = write_ppm_in(&dir, "frame", &image).expect("a fresh folder takes the file");
    // The file's place holds a link to another file: the write is refused, the target stays.
    let target = dir.join("elsewhere.txt");
    std::fs::write(&target, b"kept").expect("the target is written");
    std::fs::remove_file(&first).expect("the first file goes");
    std::os::unix::fs::symlink(&target, &first).expect("the link is made");
    let refused = write_ppm_in(&dir, "frame", &image);
    let kept = std::fs::read(&target).expect("the target reads back");
    // A link in the folder's place is refused too.
    let linked = dir.with_file_name("framebind-ppm-links-to");
    std::os::unix::fs::symlink(&dir, &linked).expect("the folder link is made");
    let through_folder = write_ppm_in(&linked, "frame", &image);
    std::fs::remove_file(&linked).expect("the folder link goes");
    std::fs::remove_dir_all(&dir).expect("the test's folder goes");
    assert!(refused.is_err(), "a link in the file's place is refused");
    assert_eq!(kept, b"kept");
    assert!(
        through_folder.is_err(),
        "a link in the folder's place is refused"
    );
}

#[test]
fn a_failing_frame_is_written_as_a_ppm() {
    // Two pixels, each the opaque colour (1, 2, 3).
    let cleared = Rgba(1, 2, 3, 255);
    let size = Size { w: 2, h: 1 };
    let image = render(&Scene::default(), cleared, size, &ReferenceAtlases::new()).image;
    assert_eq!(image.pixels, [1, 2, 3, 255, 1, 2, 3, 255]);
    let path = write_ppm("S1 List | top | Pixel 6", &image).expect("the file is written");
    let bytes = std::fs::read(&path).expect("the file reads back");
    std::fs::remove_file(&path).expect("the test's file is removed");
    assert_eq!(bytes, b"P6\n2 1\n255\n\x01\x02\x03\x01\x02\x03");
    assert_eq!(
        path.file_name().and_then(|n| n.to_str()),
        Some("s1-list-top-pixel-6.ppm")
    );
    // In the target folder: nothing the reference draws is written where the sources are.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().expect("the framework's root");
    assert!(path.starts_with(image_dir()), "{path:?}");
    for tracked in ["crates", "screenshots", "docs"] {
        assert!(!path.starts_with(root.join(tracked)), "{path:?}");
    }
}

/// Every forge variant names a frame of the golden file and the hash it records there, so a
/// re-recorded frame cannot leave a stale variant behind.
#[test]
fn forge_variants_name_the_recorded_hashes() {
    if host_triple() != "aarch64-apple-darwin" {
        return;
    }
    let golden = read_golden();
    let images = host_lines(&golden, Kind::Image);
    for (frame, recorded, forge) in codegen::FORGE_VARIANTS {
        let line = images
            .get(frame)
            .unwrap_or_else(|| panic!("{frame}: no golden line"));
        assert_eq!(line.field("hash"), Some(recorded), "{frame}");
        assert_ne!(recorded, forge, "{frame}");
    }
}

/// A forge hash maps to the recorded one only for its own frame.
#[test]
fn a_forge_variant_maps_only_its_own_frame() {
    let (frame, recorded, forge) = codegen::FORGE_VARIANTS[0];
    let other = codegen::FORGE_VARIANTS[1].0;
    if host_triple() == "aarch64-apple-darwin" {
        assert_eq!(codegen::as_recorded(frame, forge.to_owned()), recorded);
    }
    assert_eq!(codegen::as_recorded(other, forge.to_owned()), forge);
    assert_eq!(codegen::as_recorded(frame, "0".repeat(16)), "0".repeat(16));
}
