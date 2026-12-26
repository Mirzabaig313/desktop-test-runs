//! Seeded random scenes through the reference: the clear-colour rule keeps the image, the
//! generator is a function of its seed, and the seeds kept from failures still pass.

use std::num::NonZero;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::available_parallelism;

use crate::clip::snap_clip;
use crate::cost::line_quad;
use crate::geometry::{Rect, Size};
use crate::lines::line_inside_clip;
use crate::pack::opaque::FrameOrdering;
use crate::testing::reference::coordinates::Coordinates;
use crate::testing::reference::fuzz::{
    Count, Darkening, KeptSeed, SURFACE, SplitMix64, generate, generate_with, kept_seeds,
    run_seeds, survey,
};
use crate::testing::reference::raster::intersect;
use crate::testing::reference::shaders::shadow_vs_main;
use crate::testing::reference::{Routing, render, render_routed};
use crate::testing::reference::{covered_pixels, rect_of};

/// The scenes one run draws, seeds `0..SCENES_PER_RUN`.
const SCENES_PER_RUN: u64 = 10_000;

/// The fewest scenes of the first 1,000 whose image the darken changes: half of the scenes darken
/// and most of those hold a primitive under a darken that moves a pixel; the first 1,000 hold 317.
const MIN_DARKENED_SCENES_CHANGED: usize = 150;

/// The fewest scenes of the first 1,000 in which a colour glyph changes a pixel; they hold 185.
const MIN_SCENES_WITH_COLOUR_GLYPH_DRAWN: usize = 90;

/// The failed seeds, one per line with the date, the signature and what it found.
const SEEDS: &str = include_str!("seeds.txt");

#[test]
fn splitmix64_matches_published_vectors() {
    // The first five outputs for the seed 1234567, computed from the published algorithm
    // (Steele, Lea and Flood, 2014; the constants are in `SplitMix64`).
    let mut rng = SplitMix64::new(1_234_567);
    let got: Vec<u64> = (0..5).map(|_| rng.next_u64()).collect();
    assert_eq!(
        got,
        [
            6_457_827_717_110_365_317,
            3_203_168_211_198_807_973,
            9_817_491_932_198_370_423,
            4_593_380_528_125_082_431,
            16_408_922_859_458_223_821,
        ]
    );
}

#[test]
fn the_generator_is_deterministic_for_a_seed() {
    for seed in [0, 1, 7, 12_345, u64::MAX] {
        let (a, b) = (generate(seed, true), generate(seed, true));
        assert_eq!(a.fingerprint(), b.fingerprint(), "seed {seed}");
        assert_eq!(a.clear, b.clear, "seed {seed}");
    }
}

#[test]
fn a_darkened_scene_is_deterministic_for_a_seed() {
    for seed in [0, 1, 7, 12_345, u64::MAX] {
        let a = generate_with(seed, true, Darkening::Mixed);
        let b = generate_with(seed, true, Darkening::Mixed);
        assert_eq!(a.fingerprint(), b.fingerprint(), "seed {seed}");
        assert_eq!(a.signature(), b.signature(), "seed {seed}");
    }
}

#[test]
fn a_darkened_scene_keeps_the_plain_primitives() {
    // The darken has a generator of its own: the primitives, clips and layers of a seed are the
    // same with and without it, so the plain scene's kept seeds still name the same scene.
    let mut darkened = 0;
    for seed in 0..500 {
        let plain = generate(seed, false);
        let mixed = generate_with(seed, false, Darkening::Mixed);
        assert_eq!(
            plain.scene.instance_counts(),
            mixed.scene.instance_counts(),
            "seed {seed}"
        );
        assert_eq!(
            format!("{:?}", plain.scene.batches()),
            format!("{:?}", mixed.scene.batches()),
            "seed {seed}"
        );
        assert_eq!(plain.clear, mixed.clear, "seed {seed}");
        darkened += u64::from(plain.signature() != mixed.signature());
    }
    // About half of the scenes darken (some of those keep every darken at 0).
    assert!(
        (150..350).contains(&darkened),
        "{darkened} of 500 scenes differ in their darken"
    );
}

#[test]
fn darkening_changes_the_image_of_many_scenes() {
    // The darken must move pixels in the run, or the routings' agreement on darkened scenes
    // says nothing about the darken.
    let changed = (0..1_000)
        .filter(|&seed| {
            let plain = generate(seed, true).render();
            plain != generate_with(seed, true, Darkening::Mixed).render()
        })
        .count();
    assert!(
        changed >= MIN_DARKENED_SCENES_CHANGED,
        "the darken changed the image in only {changed} of 1,000 scenes"
    );
}

#[test]
fn darkened_runs_draw_their_colour_glyphs() {
    // The same scene drawn with the plain run's colour atlas, which has no texture: only the
    // colour glyphs differ. Without them in the run, a darken of a colour glyph shows nowhere.
    let drawn = (0..1_000)
        .filter(|&seed| {
            let case = generate_with(seed, true, Darkening::Mixed);
            let bare = generate(seed, true).atlases;
            let without = render(&case.scene, case.clear, SURFACE, &bare).image;
            case.render() != without
        })
        .count();
    assert!(
        drawn >= MIN_SCENES_WITH_COLOUR_GLYPH_DRAWN,
        "a colour glyph draws in only {drawn} of 1,000 scenes"
    );
}

#[test]
fn different_seeds_make_different_scenes() {
    let prints: Vec<u64> = (0..64).map(|s| generate(s, true).fingerprint()).collect();
    for (i, a) in prints.iter().enumerate() {
        assert!(!prints[i + 1..].contains(a), "seed {i} repeats a later one");
    }
}

#[test]
fn a_scene_renders_the_same_twice() {
    for seed in 0..200 {
        let case = generate(seed, true);
        let (first, second) = (case.render(), case.render());
        assert!(first == second, "seed {seed} renders two ways");
        // A second build of the seed draws the same bytes too.
        assert!(first == generate(seed, true).render(), "seed {seed}");
    }
}

/// Draws the scene of `seed` with and without the clear-colour rule; whether the rule dropped
/// a quad, or the message of the failure.
fn rule_keeps_the_image(seed: u64, darkening: Darkening) -> Result<bool, String> {
    let with = generate_with(seed, true, darkening);
    let without = generate_with(seed, false, darkening);
    let diff =
        crate::identity::compare_rgba(&with.render().pixels, &without.render().pixels, SURFACE.w);
    if diff.differing_pixels != 0 {
        return Err(format!(
            "seed {seed}: the rule changed {} pixels (largest channel difference {}, first at \
             {:?}); darkening {darkening:?}; add `{seed} <date> <signature> <what it found>` to \
             testing/reference/tests/seeds.txt",
            diff.differing_pixels, diff.max_channel_delta, diff.first_differing_px
        ));
    }
    Ok(with.scene.instance_counts() != without.scene.instance_counts())
}

#[test]
fn ten_thousand_scenes_keep_clear_colour_rule_identical() {
    let threads = available_parallelism().map_or(1, NonZero::get);
    let dropped_something = run_seeds(SCENES_PER_RUN, threads, &|seed| {
        rule_keeps_the_image(seed, Darkening::Mixed)
    })
    .unwrap_or_else(|message| panic!("{message}"));
    // The rule must act in the run, or equal images prove nothing.
    assert!(
        dropped_something >= SCENES_PER_RUN / 20,
        "the rule dropped a quad in only {dropped_something} of {SCENES_PER_RUN} scenes"
    );
}

/// The fewest scenes of a run in which a clip must remove pixels, for the clamp's agreement
/// with the clip test to mean something: 5% of the run. A clip push is two of the generator's 24
/// steps, over 2 to 10 steps a scene, so about 39% of scenes push one; a clip removes pixels from
/// a quad, shadow or glyph in 550 of the first 10,000 scenes. The floor is a share of that
/// count; below it the generator no longer exercises the clamp and the test fails rather than
/// pass on images that no clip touched.
const MIN_SCENES_WITH_CUT: u64 = 500;

/// The fewest lines of a run that must take each route, for the clamp's agreement to mean
/// something about the line router: the first 10,000 scenes hold 3,287 lines inside their clip
/// and 92 that cross it. Most clips of the generator reach the surface's edges, so most lines
/// are inside and few cross. The floor is 50 and not 100 on purpose: the 92 crossing lines do not
/// allow 100, and the crossing lines of the closed sides are the tight-clip pass's
/// ([`MIN_TIGHT_CROSSING_LINES`]).
const MIN_LINES_PER_ROUTE: u64 = 50;

/// The fewest lines of the larger-surface pass, under tight clips, that must take each route and
/// that must lie near a closed bound: about half of what the first 10,000 scenes hold (1,013
/// inside, 2,366 crossing, 666 near a closed bound; 784 of the inside lines overhang).
const MIN_TIGHT_INSIDE_LINES: u64 = 500;
const MIN_TIGHT_CROSSING_LINES: u64 = 1_000;
const MIN_NEAR_CLOSED_LINES: u64 = 300;

/// The fewest inside lines of a run whose quad reaches past the surface, which are routed
/// through an open side: the first 10,000 scenes hold 2,921.
const MIN_OVERHANGING_LINES: u64 = 500;

/// Whether the clip removes a pixel from some quad, shadow or glyph of the scene: a pixel the
/// primitive covers and its snapped clip does not hold. Lines are not counted: a line inside its
/// clip loses no pixel, and one that crosses it keeps the clip test.
fn a_clip_removes_pixels(scene: &crate::scene::Scene) -> bool {
    let data = crate::testing::instances(scene);
    let drawn = data
        .shadows
        .iter()
        .map(|i| (shadow_vs_main(i), i.clip))
        .chain(data.quads.iter().map(|i| (rect_of(i.bounds), i.clip)))
        .chain(data.glyphs.iter().map(|i| (rect_of(i.bounds), i.clip)))
        .chain(
            data.color_glyphs
                .iter()
                .map(|i| (rect_of(i.bounds), i.clip)),
        );
    drawn.into_iter().any(|(bounds, clip)| {
        let (columns, rows) = covered_pixels(bounds, SURFACE);
        let held = snap_clip(clip, SURFACE);
        intersect(columns.clone(), held.columns()).len() < columns.len()
            || intersect(rows.clone(), held.rows()).len() < rows.len()
    })
}

/// Draws the scene of `seed` through the clip test and through the clamp; whether a clip
/// removed pixels in it, or the message of the failure.
fn clamp_keeps_the_image(seed: u64, darkening: Darkening) -> Result<bool, String> {
    let case = generate_with(seed, true, darkening);
    let diff = crate::identity::compare_rgba(
        &case.render().pixels,
        &case.render_clamped().pixels,
        SURFACE.w,
    );
    if diff.differing_pixels != 0 {
        return Err(format!(
            "seed {seed}: the clamp changed {} pixels (largest channel difference {}, first at \
             {:?}); darkening {darkening:?}; add `{seed} <date> <signature> <what it found>` to \
             testing/reference/tests/seeds.txt",
            diff.differing_pixels, diff.max_channel_delta, diff.first_differing_px
        ));
    }
    Ok(a_clip_removes_pixels(&case.scene))
}

#[test]
fn fuzzed_scenes_clamp_like_the_clip_test() {
    let threads = available_parallelism().map_or(1, NonZero::get);
    let cut = run_seeds(SCENES_PER_RUN, threads, &|seed| {
        clamp_keeps_the_image(seed, Darkening::Mixed)
    })
    .unwrap_or_else(|message| panic!("{message}"));
    assert!(
        cut >= MIN_SCENES_WITH_CUT,
        "a clip removed pixels in only {cut} of {SCENES_PER_RUN} scenes"
    );
}

/// How the lines of the scenes `0..SCENES_PER_RUN` route.
struct RouteCounts {
    /// Lines that lie inside their clip, and so draw with no test.
    inside: u64,
    /// Lines that cross it.
    crossing: u64,
    /// The lines of `inside` whose quad reaches past the surface: routed through an open side.
    overhanging: u64,
    /// The lines of `inside` with a corner within 1 px of a closed bound of the snapped clip: a
    /// widened closed bound would route their neighbours wrongly.
    near_closed: u64,
}

/// Whether a corner of the line's quad lies off `surface`.
fn reaches_past_the_surface(line: &crate::scene::Line, surface: Size) -> bool {
    let (w, h) = (f64::from(surface.w), f64::from(surface.h));
    line_quad(line)
        .points()
        .iter()
        .any(|&[x, y]| x < 0.0 || y < 0.0 || x > w || y > h)
}

/// Whether a corner of the line's quad lies within 1 px of a closed bound of `clip` snapped to
/// `surface`: a bound that is not on the surface's edge.
fn near_a_closed_bound(line: &crate::scene::Line, clip: Rect, surface: Size) -> bool {
    let s = snap_clip(clip.to_array(), surface);
    let closed = |start: u32, end: u32, limit: u32| {
        [(start > 0).then_some(start), (end < limit).then_some(end)].map(|b| b.map(f64::from))
    };
    let xs = closed(s.x, s.x + s.w, surface.w);
    let ys = closed(s.y, s.y + s.h, surface.h);
    line_quad(line).points().iter().any(|&[x, y]| {
        let near = |bounds: [Option<f64>; 2], v: f64| {
            bounds.iter().flatten().any(|b| (v - b).abs() <= 1.0)
        };
        near(xs, x) || near(ys, y)
    })
}

/// Adds the routes of `scene`'s lines on `surface` to `counts`.
fn count_routes(counts: &mut RouteCounts, scene: &crate::scene::Scene, surface: Size) {
    for c in &scene.lines {
        if !line_inside_clip(&c.item, c.clip, surface) {
            counts.crossing += 1;
            continue;
        }
        counts.inside += 1;
        counts.overhanging += u64::from(reaches_past_the_surface(&c.item, surface));
        counts.near_closed += u64::from(near_a_closed_bound(&c.item, c.clip, surface));
    }
}

fn line_routes_in_the_run() -> RouteCounts {
    let mut counts = RouteCounts {
        inside: 0,
        crossing: 0,
        overhanging: 0,
        near_closed: 0,
    };
    for seed in 0..SCENES_PER_RUN {
        count_routes(&mut counts, &generate(seed, true).scene, SURFACE);
    }
    counts
}

/// A surface larger than the one the generator draws for, so that the clips that reach its 64 px
/// have closed high sides.
const LARGER: Size = Size { w: 80, h: 80 };

/// `scene`'s lines pushed again, each under a clip around its quad with every side moved by -1.5
/// to 3 px (from `seed`): the generator's clips reach the surface's edges or cut a line deeply, so
/// almost no line of its scenes lies near a closed bound, and these do.
fn lines_under_tight_clips(scene: &crate::scene::Scene, seed: u64) -> crate::scene::Scene {
    let mut rng = SplitMix64::new(seed ^ 0x7165_6874);
    let mut margin = || (rng.next_u64() >> 40) as f32 / (1u32 << 24) as f32 * 4.5 - 1.5;
    let mut out = crate::scene::Scene::default();
    for c in &scene.lines {
        let corners = line_quad(&c.item);
        let spread = |axis: usize| {
            let values = corners.points().iter().map(|p| p[axis] as f32);
            let low = values.clone().fold(f32::INFINITY, f32::min);
            (low, values.fold(f32::NEG_INFINITY, f32::max) - low)
        };
        let ((x, w), (y, h)) = (spread(0), spread(1));
        let [left, top, right, bottom] = [margin(), margin(), margin(), margin()];
        out.push_clip(Rect {
            x: x - left,
            y: y - top,
            w: w + left + right,
            h: h + top + bottom,
        });
        out.set_darken(f32::from(c.darken) / 255.0);
        out.push_line(c.item);
        out.pop_clip();
    }
    out
}

/// The routes of the lines under tight clips on [`LARGER`], over the run's scenes.
fn tight_line_routes_in_the_run() -> RouteCounts {
    let mut counts = RouteCounts {
        inside: 0,
        crossing: 0,
        overhanging: 0,
        near_closed: 0,
    };
    for seed in 0..SCENES_PER_RUN {
        let scene = lines_under_tight_clips(&generate(seed, true).scene, seed);
        count_routes(&mut counts, &scene, LARGER);
    }
    counts
}

/// Draws `scene` on [`LARGER`] through the clip test and through the clamp, and returns the number
/// of pixels that differ with the largest channel difference and the first one, if any.
fn larger_surface_difference(
    scene: &crate::scene::Scene,
    case: &crate::testing::reference::fuzz::Case,
) -> crate::identity::ImageDifference {
    let draw = |routing| render_routed(scene, case.clear, LARGER, &case.atlases, routing);
    let tested = draw(Routing::FragmentClip(Coordinates::Position)).image;
    let clamped = draw(Routing::Clamped).image;
    crate::identity::compare_rgba(&tested.pixels, &clamped.pixels, LARGER.w)
}

/// Draws the scene of `seed`, and its lines under tight clips, on [`LARGER`] through both
/// routings; whether the scene has a line, or the message of the failure.
fn larger_surface_keeps_the_image(seed: u64, darkening: Darkening) -> Result<bool, String> {
    let case = generate_with(seed, true, darkening);
    let tight = lines_under_tight_clips(&case.scene, seed);
    for (name, scene) in [("scene", &case.scene), ("tight lines", &tight)] {
        let diff = larger_surface_difference(scene, &case);
        if diff.differing_pixels != 0 {
            return Err(format!(
                "seed {seed}: the clamp changed {} pixels of the {name} on the larger surface \
                 (largest channel difference {}, first at {:?}); darkening {darkening:?}; add \
                 `{seed} <date> <signature> <what it found>` to testing/reference/tests/seeds.txt",
                diff.differing_pixels, diff.max_channel_delta, diff.first_differing_px
            ));
        }
    }
    Ok(!case.scene.lines.is_empty())
}

#[test]
fn fuzzed_lines_clamp_on_a_larger_surface() {
    let threads = available_parallelism().map_or(1, NonZero::get);
    let with_lines = run_seeds(SCENES_PER_RUN, threads, &|seed| {
        larger_surface_keeps_the_image(seed, Darkening::Mixed)
    })
    .unwrap_or_else(|message| panic!("{message}"));
    assert!(with_lines > 0, "no scene had a line");
    // Both routes, and lines close to a closed bound, must be in the run, or equal images prove
    // nothing about the closed sides.
    let counts = tight_line_routes_in_the_run();
    assert!(
        counts.inside >= MIN_TIGHT_INSIDE_LINES,
        "{} inside",
        counts.inside
    );
    assert!(
        counts.crossing >= MIN_TIGHT_CROSSING_LINES,
        "{} crossing",
        counts.crossing
    );
    assert!(
        counts.near_closed >= MIN_NEAR_CLOSED_LINES,
        "{} near a closed bound",
        counts.near_closed
    );
}

#[test]
fn fuzzed_lines_take_both_routes() {
    let counts = line_routes_in_the_run();
    // Both routes must be in the run, or the clamp's agreement says nothing about the router.
    assert!(
        counts.inside >= MIN_LINES_PER_ROUTE,
        "{} inside",
        counts.inside
    );
    assert!(
        counts.crossing >= MIN_LINES_PER_ROUTE,
        "{} crossing",
        counts.crossing
    );
    // So must lines routed through an open side, which `fuzzed_scenes_clamp_like_the_clip_test`
    // then draws without the test.
    assert!(
        counts.overhanging >= MIN_OVERHANGING_LINES,
        "{} lines overhang",
        counts.overhanging
    );
}

/// What the three-ordering run saw besides equal images, so that equal images mean something.
#[derive(Default)]
struct OrderingsSeen {
    /// Scenes in which pass A's interiors hid at least one write.
    hidden: AtomicU64,
    /// Scenes in which the runs outnumber the quad batches: a run ended inside a quad batch, on an
    /// overlap or a full list. A lower bound of such scenes, since a run that reaches into the
    /// next quad batch takes a batch's place and hides a split elsewhere in the scene.
    overlap_splits: AtomicU64,
    /// Scenes with a run that reaches from one quad batch into the next.
    spanning: AtomicU64,
}

/// The fewest scenes of a run with an interior (a quad of 256 px or more that is opaque and
/// clear of fractional edges), for the three orderings to differ in what they draw: the first
/// 10,000 scenes hold 2,184.
const MIN_SCENES_WITH_INTERIOR: u64 = 1_000;

/// The fewest scenes of a run in which depth hid at least one write (the first 10,000 hold 575),
/// in which the runs outnumber the quad batches (294), and in which a run reaches into the next
/// quad batch (397).
const MIN_SCENES_WITH_HIDDEN: u64 = 250;
const MIN_SCENES_WITH_OVERLAP_SPLIT: u64 = 150;
const MIN_SCENES_WITH_SPANNING_RUN: u64 = 200;

/// The scenes the clear-colour rule is on for: production always tells the scene its clear
/// colour, and the rule drops the page backgrounds, so these scenes have fewer interiors (the
/// first 10,000 hold 927: the rule keeps a background under a darken).
const CLEAR_RULE_SCENES: u64 = SCENES_PER_RUN;
const MIN_CLEAR_RULE_SCENES_WITH_INTERIOR: u64 = 300;

/// Draws the scene of `seed` in painter's order (stage 1), with depth and in runs; whether it had
/// an interior, or the message of the failure. The scene is built with the clear-colour rule on
/// when `tell_clear`. The hidden count of depth must not pass stage 0's count of every write a
/// later quad covers, which is an upper bound of what interiors hide.
fn orderings_agree(
    seed: u64,
    tell_clear: bool,
    darkening: Darkening,
    seen: &OrderingsSeen,
) -> Result<bool, String> {
    let case = generate_with(seed, tell_clear, darkening);
    let painter = render_routed(
        &case.scene,
        case.clear,
        SURFACE,
        &case.atlases,
        Routing::Clamped,
    );
    let signature = generate_with(seed, false, darkening).signature();
    let mut had_interior = false;
    for (name, ordering) in [
        ("depth", FrameOrdering::Depth),
        ("runs", FrameOrdering::Runs),
    ] {
        let ordered = case.render_ordered(ordering);
        let diff =
            crate::identity::compare_rgba(&painter.image.pixels, &ordered.image.pixels, SURFACE.w);
        if diff.differing_pixels != 0 {
            return Err(format!(
                "seed {seed} (clear-colour rule {tell_clear}, darkening {darkening:?}): {name} \
                 differs from painter's order in {} pixels (largest channel difference {}, first at {:?}); add `{seed} \
                 <date> {signature:016x} <what it found>` to testing/reference/tests/seeds.txt",
                diff.differing_pixels, diff.max_channel_delta, diff.first_differing_px
            ));
        }
        had_interior |= ordered.interiors > 0;
        if ordering == FrameOrdering::Runs {
            seen.spanning
                .fetch_add(u64::from(ordered.spanning_runs > 0), Ordering::Relaxed);
            // More runs than quad batches: an overlap or the full list ended a run inside one.
            let quad_batches = case
                .scene
                .batches()
                .iter()
                .filter(|batch| batch.kind == crate::scene::Kind::Quad)
                .count();
            seen.overlap_splits
                .fetch_add(u64::from(ordered.runs > quad_batches), Ordering::Relaxed);
            continue;
        }
        if ordered.pass_a_overwrites != 0 || ordered.hidden_under_interiors > painter.hidden_writes
        {
            return Err(format!(
                "seed {seed}: pass A wrote a pixel again {} times, or depth hid {} writes against \
                 stage 0's {}; signature {signature:016x}",
                ordered.pass_a_overwrites, ordered.hidden_under_interiors, painter.hidden_writes
            ));
        }
        seen.hidden.fetch_add(
            u64::from(ordered.hidden_under_interiors > 0),
            Ordering::Relaxed,
        );
    }
    Ok(had_interior)
}

#[test]
fn fuzzed_scenes_agree_in_three_orderings() {
    let threads = available_parallelism().map_or(1, NonZero::get);
    let seen = OrderingsSeen::default();
    // Without the clear-colour rule, so the page backgrounds the rule would drop (large opaque
    // quads, the likeliest to have interiors) are drawn.
    let with_interior = run_seeds(SCENES_PER_RUN, threads, &|seed| {
        orderings_agree(seed, false, Darkening::Mixed, &seen)
    })
    .unwrap_or_else(|message| panic!("{message}"));
    let seen_rule = OrderingsSeen::default();
    let with_rule = run_seeds(CLEAR_RULE_SCENES, threads, &|seed| {
        orderings_agree(seed, true, Darkening::Mixed, &seen_rule)
    })
    .unwrap_or_else(|message| panic!("{message}"));
    assert!(
        with_rule >= MIN_CLEAR_RULE_SCENES_WITH_INTERIOR,
        "an interior in only {with_rule} of {CLEAR_RULE_SCENES} scenes with the clear-colour rule"
    );
    assert!(
        with_interior >= MIN_SCENES_WITH_INTERIOR,
        "an interior in only {with_interior} of {SCENES_PER_RUN} scenes"
    );
    let (hidden, splits) = (
        seen.hidden.load(Ordering::Relaxed),
        seen.overlap_splits.load(Ordering::Relaxed),
    );
    assert!(
        hidden >= MIN_SCENES_WITH_HIDDEN,
        "hidden work in only {hidden} scenes"
    );
    assert!(
        splits >= MIN_SCENES_WITH_OVERLAP_SPLIT,
        "the runs outnumber the quad batches in only {splits} scenes (a lower bound of the scenes \
         with a run that ended inside a batch)"
    );
    let spanning = seen.spanning.load(Ordering::Relaxed);
    assert!(
        spanning >= MIN_SCENES_WITH_SPANNING_RUN,
        "a run reaches into the next quad batch in only {spanning} scenes"
    );
}

#[test]
fn the_lowest_failing_seed_is_reported() {
    let failing = |seed: u64| match seed {
        7 | 3_000 | 9_000 => Err(format!("seed {seed}")),
        _ => Ok(seed.is_multiple_of(2)),
    };
    for threads in [1, 2, 3, 8] {
        assert_eq!(
            run_seeds(SCENES_PER_RUN, threads, &failing),
            Err("seed 7".to_string()),
            "{threads} threads"
        );
    }
    let passing = |seed: u64| -> Result<bool, String> { Ok(seed.is_multiple_of(4)) };
    for threads in [1, 3, 8] {
        assert_eq!(run_seeds(SCENES_PER_RUN, threads, &passing), Ok(2_500));
    }
}

#[test]
fn every_kept_seed_still_passes() {
    let seeds = kept_seeds(SEEDS).expect("seeds.txt is well formed");
    assert!(!seeds.is_empty(), "seeds.txt keeps no seed");
    for KeptSeed { seed, signature } in seeds {
        // A changed generator draws another scene for the seed: the failure it was kept for
        // may be gone, so the seed is recorded again after a check. A seed kept for a failure
        // of a darkened scene names that scene's signature, any other the plain scene's.
        let now = generate(seed, false).signature();
        let now_darkened = generate_with(seed, false, Darkening::Mixed).signature();
        assert!(
            signature == now || signature == now_darkened,
            "the generator changed: seed {seed} now has signature {now:016x} (darkened \
             {now_darkened:016x})"
        );
        for darkening in [Darkening::Off, Darkening::Mixed] {
            if let Err(message) = rule_keeps_the_image(seed, darkening) {
                panic!("{message}");
            }
            for tell_clear in [false, true] {
                if let Err(message) =
                    orderings_agree(seed, tell_clear, darkening, &OrderingsSeen::default())
                {
                    panic!("{message}");
                }
            }
        }
    }
}

#[test]
fn kept_seeds_are_read_and_bad_lines_refused() {
    let text = "# a comment\n\n42 2026-11-24 00000000000000ff a note\n7\t2026-11-25 0000000000000001 tab\n";
    assert_eq!(
        kept_seeds(text),
        Ok(vec![
            KeptSeed {
                seed: 42,
                signature: 0xff
            },
            KeptSeed {
                seed: 7,
                signature: 1
            },
        ])
    );
    for bad in [
        "x 2026-11-24 00000000000000ff no number",
        "-1 2026-11-24 00000000000000ff negative",
        "+7 2026-11-24 00000000000000ff plus sign",
        "7 2026-1-24 00000000000000ff short month",
        "7 2026-11-24x 00000000000000ff trailing text",
        "7 2026/11/24 00000000000000ff wrong separators",
        "7 yesterday 00000000000000ff not a date",
        "7 2026-11-24 ff short signature",
        "7 2026-11-24 000000000000000g not hex",
        "42",
        "1 2026-11-24 00000000000000ff",
    ] {
        assert!(kept_seeds(bad).is_err(), "{bad:?} is accepted");
    }
    assert!(kept_seeds("99999999999999999999999 2026-11-24 00000000000000ff too big").is_err());
}

#[test]
fn the_generator_reaches_every_kind_and_odd_value() {
    let seen = survey(0..2_000);
    for count in Count::ALL {
        let n = seen.get(*count);
        assert!(n >= 20, "only {n} of {count:?} in 2,000 scenes");
    }
    // Low rates: the odd values are rare, not the rule.
    assert!(seen.get(Count::NonFinite) < seen.get(Count::Quads) / 2);
}
