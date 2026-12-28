//! The scene set with opaque interiors drawn first, front to back, with a depth test or in runs.
//! Every image has to equal the clamped one byte for byte, and the cost model has to find the
//! expected gain.

use std::sync::OnceLock;

use framebind_render::cost::FrameCost;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{
    OpaqueOrdering, compare_rgba, render_clamped, render_ordered,
};

use self::dialog_shadow::{DialogShadows, dialog_shadows};
use super::golden::render_scene;
use super::weights::{
    CLAMPED, OPAQUE, POCO_WEIGHTS, RISE_TOLERANCE, RUNS, modelled_ns, percent_saved, sum_per_scene,
};
use super::{THEMES, drawn_once, every_frame, frame_key};
use crate::scene_set::{Config, SceneId};

mod dialog_shadow;
mod edge_error;

/// A frame's share of the instance ring. A frame that would need more is not split.
/// `the_ring_slice_equals_the_gallery_copy` in `framebind-render` keeps this copy equal.
const FRAME_RING_BYTES: u64 = 2 << 20;

/// A frame drawn three ways.
struct OpaqueFrame {
    /// Scene, frame, configuration and theme, for a failure message.
    key: String,
    scene: &'static str,
    config: Config,
    dark: bool,
    /// Pixels where the image with depth differs from the clamped one.
    depth_differing: u64,
    /// Pixels where the image in runs differs from the clamped one.
    runs_differing: u64,
    /// The fragments that the reference's depth test rejects. The model's `hidden` is the same as
    /// an area.
    reference_hidden: u64,
    /// The cost with whole quads.
    before: FrameCost,
    depth: FrameCost,
    runs: FrameCost,
    /// For the frames with a dialog: its card priced alone with its shadow.
    dialog_shadows: DialogShadows,
}

fn measure_scene(id: SceneId, config: Config, dark: bool) -> Vec<OpaqueFrame> {
    let size = Size {
        w: config.width_px,
        h: config.height_px,
    };
    let mut frames = Vec::new();
    render_scene(id, config, dark, |frame, shown, scene| {
        shown.apply_uploads();
        let drawn =
            |ordering| render_ordered(scene, shown.clear, shown.surface, &shown.atlases, ordering);
        let before = render_clamped(scene, shown.clear, shown.surface, &shown.atlases).image;
        let differing = |image: &framebind_render::testing::reference::Image| {
            compare_rgba(&before.pixels, &image.pixels, size.w).differing_pixels
        };
        let depth = drawn(OpaqueOrdering::Depth);
        let shows_the_dialog = matches!(
            (id, frame.name),
            (SceneId::StackedSheets, "dialog") | (SceneId::IslandDialog, "settled")
        );
        frames.push(OpaqueFrame {
            key: frame_key(id, frame.name, config, dark),
            scene: id.name(),
            config,
            dark,
            depth_differing: differing(&depth.image),
            runs_differing: differing(&drawn(OpaqueOrdering::Runs).image),
            reference_hidden: depth.hidden_under_interiors,
            before: scene.cost_for(size, &CLAMPED),
            depth: scene.cost_for(size, &OPAQUE),
            runs: scene.cost_for(size, &RUNS),
            dialog_shadows: if shows_the_dialog {
                dialog_shadows(scene, shown, config, dark)
            } else {
                DialogShadows::default()
            },
        });
    });
    frames
}

/// Every frame of the set, drawn once for all tests here.
fn frames() -> &'static [OpaqueFrame] {
    static ALL: OnceLock<Result<Vec<OpaqueFrame>, String>> = OnceLock::new();
    drawn_once(&ALL, || every_frame(measure_scene))
}

/// The frames with `differing` pixels.
fn unequal(differing: impl Fn(&OpaqueFrame) -> u64) -> Vec<String> {
    let all = frames();
    // A frame left out would leave nothing to fail.
    let frame_count: usize = SceneId::ALL.iter().map(|id| id.frames().len()).sum();
    assert_eq!(all.len(), frame_count * Config::ALL.len() * THEMES.len());
    all.iter()
        .filter(|f| differing(f) > 0)
        .map(|f| format!("{}: {} pixels differ", f.key, differing(f)))
        .collect()
}

#[test]
fn every_scene_is_equal_with_depth() {
    let differing = unequal(|f| f.depth_differing);
    assert!(
        differing.is_empty(),
        "{} frames differ:\n{}",
        differing.len(),
        differing.join("\n")
    );
}

#[test]
fn every_scene_is_equal_in_runs() {
    let differing = unequal(|f| f.runs_differing);
    assert!(
        differing.is_empty(),
        "{} frames differ:\n{}",
        differing.len(),
        differing.join("\n")
    );
}

#[test]
fn no_scene_packs_unsplit() {
    // The most instance bytes per scene, whole and split, and the frames that are too large to
    // split.
    let mut unsplit = Vec::new();
    for id in SceneId::ALL {
        let mine = || frames().iter().filter(move |f| f.scene == id.name());
        let most = |bytes: fn(&OpaqueFrame) -> u64| mine().map(bytes).max().unwrap_or(0);
        println!(
            "{}: instance bytes {} before stage 2, {} after (a frame's ring slice holds {})",
            id.name(),
            most(|f| f.before.instance_bytes),
            most(|f| f.depth.instance_bytes),
            FRAME_RING_BYTES
        );
        unsplit.extend(
            mine()
                .filter(|f| f.depth.instance_bytes > FRAME_RING_BYTES)
                .map(|f| f.key.clone()),
        );
    }
    assert!(
        unsplit.is_empty(),
        "packed unsplit:\n{}",
        unsplit.join("\n")
    );
}

#[test]
fn depth_and_runs_cut_a_frame_alike() {
    for f in frames() {
        // Both make the same interiors and strips, but only depth hides anything.
        assert_eq!(f.depth.opaque_flat, f.runs.opaque_flat, "{}", f.key);
        assert_eq!(f.depth.instance_bytes, f.runs.instance_bytes, "{}", f.key);
        assert_eq!(f.runs.hidden.instances, 0, "{}", f.key);
    }
}

/// The share by which the hidden area may differ from the fragment count. Only a rotated line
/// differs: it is priced by its area and drawn by pixel centres.
const HIDDEN_TOLERANCE: f64 = 0.002;

#[test]
fn hidden_area_tracks_the_reference() {
    let mut worst = 0.0_f64;
    for f in frames() {
        let model = f.depth.hidden.area_px;
        let reference = f.reference_hidden as f64;
        let off = (model - reference).abs();
        assert!(
            off <= HIDDEN_TOLERANCE * reference,
            "{}: the model hides {model:.1} px², the reference {reference}",
            f.key
        );
        assert_eq!(
            f.depth.hidden.instances > 0,
            f.reference_hidden > 0,
            "{}",
            f.key
        );
        if reference > 0.0 {
            worst = worst.max(off / reference);
        }
    }
    println!(
        "the model's hidden area is within {:.3}% of the reference's",
        worst * 100.0
    );
}

/// The two count the same pixels, except at edges between pixels.
const SHADOW_SHARE_TOLERANCE: f64 = 0.005;

#[test]
fn a_dialogs_shadow_is_priced_as_the_reference_draws_it() {
    let mut measured = 0;
    for f in frames().iter().filter(|f| {
        f.scene == SceneId::StackedSheets.name() || f.scene == SceneId::IslandDialog.name()
    }) {
        let shadows = &f.dialog_shadows;
        assert_eq!(shadows.without_shadow, 0, "{}: a card has no shadow", f.key);
        for (i, card) in shadows.priced.iter().enumerate() {
            println!(
                "{} dialog {i}: shadow {:.2}% hidden by the model, {:.2}% by the reference",
                f.key,
                card.share * 100.0,
                card.reference_share * 100.0
            );
            assert!(
                card.share > 0.0,
                "{} dialog {i}: nothing of the shadow is hidden",
                f.key
            );
            assert!(
                (card.share - card.reference_share).abs() <= SHADOW_SHARE_TOLERANCE,
                "{} dialog {i}: the model hides {:.2}% of the shadow, the reference {:.2}%",
                f.key,
                card.share * 100.0,
                card.reference_share * 100.0
            );
            measured += 1;
        }
    }
    // S3's dialog frame and S9's settled frame, at two configurations in two themes.
    assert_eq!(
        measured, 8,
        "the dialog frames each draw one card with a shadow"
    );
}

/// The share of the shaded area that is drawn flat, as interiors.
fn flat_share(cost: &FrameCost) -> f64 {
    let shaded = cost.surface_px * cost.overdraw();
    cost.opaque_flat.area_px / shaded
}

/// The List leaves most of the surface to the clear colour, so its rounded quads are a large part
/// of what is shaded.
const LIST_MIN_FLAT_SHARE: f64 = 0.5;

#[test]
fn the_list_is_mostly_opaque_flat() {
    let mut measured = 0;
    for f in frames().iter().filter(|f| f.scene == SceneId::List.name()) {
        let share = flat_share(&f.depth);
        println!(
            "{}: {:.1}% of the shaded area is flat; draws {} before stage 2, {} with depth, {} in runs",
            f.key,
            share * 100.0,
            f.before.draws,
            f.depth.draws,
            f.runs.draws
        );
        assert!(
            share >= LIST_MIN_FLAT_SHARE,
            "{}: {:.1}% is flat",
            f.key,
            share * 100.0
        );
        measured += 1;
    }
    assert!(measured > 0, "the List has frames");
}

#[test]
fn the_target_scenes_save_modelled_area() {
    // With depth, S1, S2, S3 and S7 shade less by the area under later interiors. In runs they
    // shade no more.
    for f in frames() {
        let (before, depth, runs) = (&f.before, &f.depth, &f.runs);
        let shaded = |c: &FrameCost| c.surface_px * c.overdraw();
        assert!(
            shaded(depth) <= shaded(before) + 1e-3,
            "{}: {} px² after, {} before",
            f.key,
            shaded(depth),
            shaded(before)
        );
        assert!(
            (shaded(runs) - shaded(before)).abs() < 1e-3,
            "{}: runs {} px², before {}",
            f.key,
            shaded(runs),
            shaded(before)
        );
        assert!(
            (shaded(depth) + depth.hidden.area_px - shaded(before)).abs() < 1e-3,
            "{}",
            f.key
        );
    }
    for id in [
        SceneId::List,
        SceneId::CardFeed,
        SceneId::StackedSheets,
        SceneId::Transition,
    ] {
        let mine = frames().iter().filter(|f| f.scene == id.name());
        let (mut before, mut hidden, mut flat) = (0.0, 0.0, 0.0);
        for f in mine {
            before += f.before.surface_px * f.before.overdraw();
            hidden += f.depth.hidden.area_px;
            flat += f.depth.opaque_flat.area_px;
        }
        println!(
            "{}: {:.1}% of the shaded area is hidden and {:.1}% is drawn flat",
            id.name(),
            100.0 * hidden / before,
            100.0 * flat / before
        );
        assert!(hidden + flat > 0.0, "{} moves some area", id.name());
    }
}

/// The saving to expect in ns: interiors cost less as flat pixels, and what they hide is not
/// shaded. Hidden pixels count as plain blended ones, since `FrameCost` does not keep their class.
fn predicted_ns(cost: &FrameCost) -> f64 {
    let (plain, flat) = (POCO_WEIGHTS.blended_plain, POCO_WEIGHTS.opaque_flat);
    cost.opaque_flat.area_px * (plain - flat) + cost.hidden.area_px * plain
}

/// A scene's costs in ns, summed over its frames, with the prediction for each way.
struct SceneCosts {
    name: &'static str,
    before_ns: f64,
    depth_ns: f64,
    runs_ns: f64,
    depth_predicted_ns: f64,
    runs_predicted_ns: f64,
}

fn scene_costs(config: Config) -> Vec<SceneCosts> {
    let sums = sum_per_scene(
        frames(),
        config,
        |f| (f.scene, f.config, f.dark),
        |f| {
            [
                modelled_ns(&f.before),
                modelled_ns(&f.depth),
                modelled_ns(&f.runs),
                predicted_ns(&f.depth),
                predicted_ns(&f.runs),
            ]
        },
    );
    let to_costs = |(name, sum): (&'static str, [f64; 5])| SceneCosts {
        name,
        before_ns: sum[0],
        depth_ns: sum[1],
        runs_ns: sum[2],
        depth_predicted_ns: sum[3],
        runs_predicted_ns: sum[4],
    };
    sums.into_iter().map(to_costs).collect()
}

#[test]
fn stage_two_lowers_its_targets_modelled_cost() {
    for f in frames() {
        let before = modelled_ns(&f.before);
        for (mode, after) in [("depth", &f.depth), ("runs", &f.runs)] {
            let after = modelled_ns(after);
            assert!(
                after <= before * (1.0 + RISE_TOLERANCE),
                "{}: {before:.1} ns under stage 1, {after:.1} in {mode}",
                f.key
            );
        }
    }
    let targets = [
        SceneId::List,
        SceneId::CardFeed,
        SceneId::StackedSheets,
        SceneId::Transition,
    ];
    for config in Config::ALL {
        for c in scene_costs(config) {
            let is_target = targets.iter().any(|id| id.name() == c.name);
            let modes = [
                ("depth", c.depth_ns, c.depth_predicted_ns),
                ("runs", c.runs_ns, c.runs_predicted_ns),
            ];
            for (mode, after_ns, predicted_ns) in modes {
                let saved = c.before_ns - after_ns;
                println!(
                    "{} at {}{} in {mode}: saves {saved:.1} ns of {:.1} ({:.2}%), predicted {predicted_ns:.1}",
                    c.name,
                    config.name,
                    if is_target { " (target)" } else { "" },
                    c.before_ns,
                    percent_saved(c.before_ns, after_ns)
                );
                assert!(
                    !is_target || (saved > 0.0 && saved >= 0.5 * predicted_ns),
                    "{} at {}: saves {saved:.1} ns in {mode}, half the prediction is {:.1}",
                    c.name,
                    config.name,
                    0.5 * predicted_ns
                );
            }
        }
    }
}
