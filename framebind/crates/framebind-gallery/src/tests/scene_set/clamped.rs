//! The scene set under stage 1 (clamped clip): the reference's clamped routing draws every frame
//! byte for byte as the position-coordinate routing does, which is the one the golden hashes
//! hold, so stage 1 adds no golden hash of its own; and the cost model never prices a frame
//! higher with the clamped pipelines than with the clip test.

use std::sync::OnceLock;

use framebind_render::cost::FrameCost;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{compare_rgba, render_clamped};

use super::weights::{
    CLAMPED, COORDINATES, POCO_WEIGHTS, RISE_TOLERANCE, modelled_ns, percent_saved, sum_per_scene,
};
use super::{Shown, THEMES, each_scene_job, theme_name};
use crate::scene_set::{Config, SceneId};

/// What one frame came to under both routings.
struct ClampedFrame {
    /// Scene, frame, configuration and theme, for a failure message.
    key: String,
    scene: SceneId,
    config: Config,
    dark: bool,
    /// Pixels where the clamped image differs from the position-coordinate image.
    differing_pixels: u64,
    /// The cost under stage 0b with stage 1 opted out.
    off: FrameCost,
    /// The cost under [`CLAMPED`].
    on: FrameCost,
}

/// Every frame of `id` at `config` in one theme, drawn by both routings.
fn measure_scene(id: SceneId, config: Config, dark: bool) -> Vec<ClampedFrame> {
    let size = Size {
        w: config.width_px,
        h: config.height_px,
    };
    let theme = theme_name(dark);
    let mut shown = Shown::new(id, config, dark);
    let mut frames = Vec::new();
    for frame in id.frames() {
        let scene = shown.draw(frame);
        // `render` applies the app's atlas uploads first, so the clamped render sees the same
        // atlases.
        let coordinates = shown.render(&scene).image;
        let clamped = render_clamped(&scene, shown.clear, shown.surface, &shown.atlases).image;
        let difference = compare_rgba(&coordinates.pixels, &clamped.pixels, size.w);
        frames.push(ClampedFrame {
            key: format!("{} | {} | {} | {theme}", id.name(), frame.name, config.name),
            scene: id,
            config,
            dark,
            differing_pixels: difference.differing_pixels,
            off: scene.cost_for(size, &COORDINATES),
            on: scene.cost_for(size, &CLAMPED),
        });
    }
    frames
}

/// Every frame of the set, drawn once for both tests. A scene that panics leaves one stored
/// error, and both tests fail with its message without drawing again.
fn frames() -> &'static [ClampedFrame] {
    static ALL: OnceLock<Result<Vec<ClampedFrame>, String>> = OnceLock::new();
    let drawn = ALL.get_or_init(|| {
        let jobs = each_scene_job(measure_scene)?;
        Ok(jobs.into_iter().flatten().collect())
    });
    match drawn {
        Ok(all) => all,
        Err(message) => panic!("a scene of the set failed to draw: {message}"),
    }
}

/// The area the rasteriser covers: every class's shaded area and what it covers outside the clip.
fn rasterised(cost: &FrameCost) -> f64 {
    let shaded = [
        cost.opaque_flat,
        cost.blended_plain,
        cost.rounded,
        cost.shadow,
        cost.glyph,
        cost.color_glyph,
        cost.line,
    ];
    shaded.iter().map(|class| class.area_px).sum::<f64>() + cost.outside_clip.area_px
}

#[test]
fn every_scene_clamps_byte_equal_to_coordinates() {
    let all = frames();
    // Every frame is compared: a frame left out would leave nothing to fail.
    let frame_count: usize = SceneId::ALL.iter().map(|id| id.frames().len()).sum();
    assert_eq!(all.len(), frame_count * Config::ALL.len() * THEMES.len());
    let differing: Vec<String> = all
        .iter()
        .filter(|f| f.differing_pixels > 0)
        .map(|f| format!("{}: {} pixels differ", f.key, f.differing_pixels))
        .collect();
    assert!(
        differing.is_empty(),
        "{} frames differ:\n{}",
        differing.len(),
        differing.join("\n")
    );
}

/// One scene's modelled costs at one configuration, summed over its frames.
struct SceneSaving {
    name: &'static str,
    before_ns: f64,
    after_ns: f64,
    /// What removing the whole outside-clip area saves at the `outside_clip` weight; the snapped
    /// clip moves the real saving by a little either way.
    predicted_ns: f64,
}

impl SceneSaving {
    fn saved_ns(&self) -> f64 {
        self.before_ns - self.after_ns
    }
}

/// A prediction at or under this many ns is none: the scene has no outside-clip area to remove
/// (the area of a hundredth of a pixel costs less).
const NO_PREDICTION_NS: f64 = 1e-3;

/// Every scene's modelled saving at `config`, in the order of the set.
fn scene_savings(config: Config) -> Vec<SceneSaving> {
    let sums = sum_per_scene(
        frames(),
        config,
        |f| (f.scene.name(), f.config, f.dark),
        |f| {
            [
                modelled_ns(&f.off),
                modelled_ns(&f.on),
                f.off.outside_clip.area_px * POCO_WEIGHTS.outside_clip,
            ]
        },
    );
    let to_saving =
        |(name, [before_ns, after_ns, predicted_ns]): (&'static str, [f64; 3])| SceneSaving {
            name,
            before_ns,
            after_ns,
            predicted_ns,
        };
    sums.into_iter().map(to_saving).collect()
}

#[test]
fn clamping_lowers_cost_where_area_was_clipped_out() {
    for f in frames() {
        let (before, after) = (modelled_ns(&f.off), modelled_ns(&f.on));
        assert!(
            after <= before * (1.0 + RISE_TOLERANCE),
            "{}: {before:.1} ns before, {after:.1} after",
            f.key
        );
    }
    let mut problems = Vec::new();
    for config in Config::ALL {
        for s in scene_savings(config) {
            println!(
                "{} at {}: {:.1} ns saved of {:.1} ({:.2}%), predicted {:.1}",
                s.name,
                config.name,
                s.saved_ns(),
                s.before_ns,
                percent_saved(s.before_ns, s.after_ns),
                s.predicted_ns
            );
            let problem = saving_problem(&s);
            problems.extend(problem.map(|p| format!("{} at {}: {p}", s.name, config.name)));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// What is wrong with `s`'s saving, if anything. A scene with a prediction saves at least half of
/// it. A scene with none stays level: its cost may move by the snapped clip's half pixel per
/// edge, within the rise tolerance, either way.
fn saving_problem(s: &SceneSaving) -> Option<String> {
    let saved = s.saved_ns();
    if s.predicted_ns <= NO_PREDICTION_NS {
        let off_level = saved.abs() > RISE_TOLERANCE * s.before_ns;
        return off_level.then(|| format!("saves {saved:.1} ns of {:.1}, not level", s.before_ns));
    }
    let half = 0.5 * s.predicted_ns;
    (saved < half).then(|| format!("saves {saved:.1} ns, half the prediction is {half:.1}"))
}

fn saving(before_ns: f64, after_ns: f64, predicted_ns: f64) -> SceneSaving {
    SceneSaving {
        name: "a scene",
        before_ns,
        after_ns,
        predicted_ns,
    }
}

#[test]
fn a_small_rise_with_no_prediction_is_level() {
    // 0.1% more than before, under the tolerance of 0.5%.
    assert_eq!(saving_problem(&saving(100_000.0, 100_100.0, 0.0)), None);
    assert_eq!(saving_problem(&saving(0.0, 0.0, 0.0)), None);
}

#[test]
fn a_rise_past_tolerance_without_prediction_is_refused() {
    assert!(saving_problem(&saving(100_000.0, 100_600.0, 0.0)).is_some());
    // A saving from nothing to save is not level either.
    assert!(saving_problem(&saving(100_000.0, 99_000.0, 0.0)).is_some());
}

#[test]
fn a_saving_under_half_the_prediction_is_refused() {
    assert!(saving_problem(&saving(100_000.0, 95_000.0, 12_000.0)).is_some());
    assert_eq!(saving_problem(&saving(100_000.0, 94_000.0, 12_000.0)), None);
}

#[test]
fn no_scene_costs_more_when_clamped() {
    let mut saved = 0.0;
    for f in frames() {
        let (off, on) = (&f.off, &f.on);
        let key = &f.key;
        // The areas are sums of f64 products of f32 edges; a polygon cut differently could
        // differ in the last digits, so allow a thousandth of a pixel.
        assert!(
            rasterised(on) <= rasterised(off) + 1e-3,
            "{key}: area {off:?} {on:?}"
        );
        assert!(
            on.outside_clip.area_px <= off.outside_clip.area_px + 1e-3,
            "{key}"
        );
        assert_eq!(
            (on.instances, on.instance_bytes, on.batches, on.clip_runs),
            (
                off.instances,
                off.instance_bytes,
                off.batches,
                off.clip_runs
            ),
            "{key}"
        );
        // Only a line batch that routes both ways draws more, one draw for each run beyond the
        // first, and no more than the frame has lines.
        let extra = on.draws.checked_sub(off.draws);
        assert!(
            extra.is_some_and(|e| e <= off.line.instances),
            "{key}: draws {off:?} {on:?}"
        );
        saved += rasterised(off) - rasterised(on);
    }
    // The model is not hollow: some frame rasterises less with the clamp.
    assert!(saved > 0.0, "no frame of the set saves area");
}
