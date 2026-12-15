//! The scene set under stage 2 (the opaque path): the reference draws every frame from the
//! packer's own output, with depth and in runs, byte for byte as stage 1's clamped routing
//! does, so stage 2 adds no golden hash of its own; and the cost model finds the gain the design
//! predicts on the target scenes.

use std::sync::OnceLock;

use framebind_render::cost::FrameCost;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{
    OpaqueOrdering, compare_rgba, render_clamped, render_ordered,
};

use self::dialog_shadow::{DialogShadows, dialog_shadows};
use super::weights::{
    CLAMPED, OPAQUE, POCO_WEIGHTS, RISE_TOLERANCE, RUNS, modelled_ns, percent_saved, sum_per_scene,
};
use super::{Shown, THEMES, each_scene_job, theme_name};
use crate::scene_set::{Config, SceneId};

mod dialog_shadow;
mod edge_error;

/// The bytes of one frame's slice of the backend's instance ring: 4 MiB shared by two frames in
/// flight (`frame::RING_BYTES` and `FRAMES_IN_FLIGHT`). A split frame past it is packed unsplit.
/// This is a copy of that limit, and a test in the backend (`the_ring_slice_equals_the_gallery_copy`
/// in `frame/tests.rs`) holds the two equal.
const FRAME_RING_BYTES: u64 = 2 << 20;

/// What one frame came to under stage 2.
struct OpaqueFrame {
    /// Scene, frame, configuration and theme, for a failure message.
    key: String,
    scene: &'static str,
    config: Config,
    dark: bool,
    /// Pixels where the depth image differs from stage 1's.
    depth_differing: u64,
    /// Pixels where the runs image differs from stage 1's.
    runs_differing: u64,
    /// The fragments the reference's depth test rejects under a later interior
    /// (`OpaqueRendered::hidden_under_interiors`), which the model's `hidden` prices as area.
    reference_hidden: u64,
    /// The cost under stage 1.
    before: FrameCost,
    /// The cost with depth.
    depth: FrameCost,
    /// The cost in runs.
    runs: FrameCost,
    /// On the frames of S3 and S9 that show the dialog: its card priced alone with its shadow,
    /// by the model and the reference.
    dialog_shadows: DialogShadows,
}

/// Every frame of `id` at `config` in one theme, drawn three ways.
fn measure_scene(id: SceneId, config: Config, dark: bool) -> Vec<OpaqueFrame> {
    let size = Size {
        w: config.width_px,
        h: config.height_px,
    };
    let theme = theme_name(dark);
    let mut shown = Shown::new(id, config, dark);
    let mut frames = Vec::new();
    for frame in id.frames() {
        let scene = shown.draw(frame);
        shown.apply_uploads();
        let drawn =
            |ordering| render_ordered(&scene, shown.clear, shown.surface, &shown.atlases, ordering);
        let before = render_clamped(&scene, shown.clear, shown.surface, &shown.atlases).image;
        let differing = |image: &framebind_render::testing::reference::Image| {
            compare_rgba(&before.pixels, &image.pixels, size.w).differing_pixels
        };
        let depth = drawn(OpaqueOrdering::Depth);
        let shows_the_dialog = matches!(
            (id, frame.name),
            (SceneId::StackedSheets, "dialog") | (SceneId::IslandDialog, "settled")
        );
        frames.push(OpaqueFrame {
            key: format!("{} | {} | {} | {theme}", id.name(), frame.name, config.name),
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
                dialog_shadows(&scene, &shown, config, dark)
            } else {
                DialogShadows::default()
            },
        });
    }
    frames
}

/// Every frame of the set, drawn once for every test. A scene that panics leaves one stored
/// error, and every test fails with its message without drawing again.
fn frames() -> &'static [OpaqueFrame] {
    static ALL: OnceLock<Result<Vec<OpaqueFrame>, String>> = OnceLock::new();
    let drawn = ALL.get_or_init(|| {
        let jobs = each_scene_job(measure_scene)?;
        Ok(jobs.into_iter().flatten().collect())
    });
    match drawn {
        Ok(all) => all,
        Err(message) => panic!("a scene of the set failed to draw: {message}"),
    }
}

/// The frames that differ from stage 1's image, named, by `differing` pixels.
fn unequal(differing: impl Fn(&OpaqueFrame) -> u64) -> Vec<String> {
    let all = frames();
    // Every frame is compared: a frame left out would leave nothing to fail.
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
    // The most instance bytes of any frame of each scene, before and after the cut, and the
    // frames whose cut frame does not fit the ring's slice for a frame: they pack unsplit.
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
        // Both modes make the same interiors and strips; only depth takes area out as hidden.
        assert_eq!(f.depth.opaque_flat, f.runs.opaque_flat, "{}", f.key);
        assert_eq!(f.depth.instance_bytes, f.runs.instance_bytes, "{}", f.key);
        assert_eq!(f.runs.hidden.instances, 0, "{}", f.key);
    }
}

/// How far the model's hidden area may differ from the reference's fragment count, as a share of
/// the count. The two are equal on whole-pixel rectangles, and a rectangle with an edge between
/// pixels is counted by the pixel centres it holds, as the reference counts it. A rotated line
/// is the exception: its quad is priced by its continuous area and drawn on the pixels whose
/// centres it covers, which differ by at most half a pixel for each pixel of its edge.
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

/// How far the model's share of a shadow under its card may differ from the reference's, in
/// share (0.005 is half a percentage point). The two count the same pixels but for the shadow's
/// and the card's edges between pixels; on the scene set they differ by 0.01 points at most.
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

/// The share of a frame's shaded area that is drawn flat: the interiors over every class.
fn flat_share(cost: &FrameCost) -> f64 {
    let shaded = cost.surface_px * cost.overdraw();
    cost.opaque_flat.area_px / shaded
}

/// The least share of the List's shaded area that is drawn flat. It was 0.85 while the rows were
/// opaque fills that covered the page. The page with a search field, chips and avatar rows
/// leaves most of the surface to the clear colour and shades 29% of it, so its rounded quads (the
/// search field, the chips and an avatar per row) are a larger part of what is shaded: 56.1% to
/// 59.5% over the six frames of both phones and both themes, and the bound is half.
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
    // S1, S2, S3 and S7 are the stage's targets: the area shaded falls with depth, by the area
    // under later interiors, and does not rise in runs.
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

/// What stage 2 predicts a frame saves, in ns: each interior moves from blended plain to flat
/// pixels, and the area under a later interior is not shaded, priced at the blended plain weight
/// (`FrameCost` keeps no class for hidden area; a hidden shadow pixel weighs more than that and
/// a hidden glyph pixel less). `cost` is the frame priced with depth or in runs; in runs nothing
/// is hidden, so the flat term is all of it.
fn predicted_ns(cost: &FrameCost) -> f64 {
    let (plain, flat) = (POCO_WEIGHTS.blended_plain, POCO_WEIGHTS.opaque_flat);
    cost.opaque_flat.area_px * (plain - flat) + cost.hidden.area_px * plain
}

/// One scene's modelled cost at one configuration, in ns, summed over its frames, with each
/// mode's prediction.
struct SceneCosts {
    name: &'static str,
    before_ns: f64,
    depth_ns: f64,
    runs_ns: f64,
    depth_predicted_ns: f64,
    runs_predicted_ns: f64,
}

/// Every scene's modelled costs at `config`, in the order of the set.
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
