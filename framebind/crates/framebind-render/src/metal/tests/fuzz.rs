//! How far Metal's images differ from the reference renderer's on the fuzzer's scenes, by what
//! kind of input a scene holds. Counts and seeds only: no pixel, no position, no image (rule 7).

use std::time::{Duration, Instant};

use super::super::Renderer;
use super::{
    LevelCounts, bias_colours, draw_image, has_edge_tie, has_non_finite, level_counts,
    metal_excess, metal_or_skip, plain_quad, quad_is_non_finite, quad_off_surface, surface,
    whole_pixel_quad,
};
use crate::backend::{Atlas, TextureUpload};
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::identity::{ImageDifference, compare_rgba, meets_coordinates_bound};
use crate::scene::{ColorGlyph, Glyph, Quad, Scene, Shadow};
use crate::testing::instances;
use crate::testing::reference::ReferenceAtlases;
use crate::testing::reference::fuzz::{Case, Darkening, SURFACE, generate_with};

/// Which kinds of input a scene holds. A scene is in every class it holds.
pub(super) struct InputClasses {
    /// A quad with a NaN or infinite value.
    pub(super) non_finite_quad: bool,
    /// A shadow of negative height, where WGSL leaves `clamp` undefined.
    pub(super) negative_shadow: bool,
    /// A colour glyph, whose texel the sampler decodes from sRGB.
    pub(super) color_glyph: bool,
    /// A glyph or colour glyph whose bounds differ in size from its source, which the vertex
    /// stage flags and the fragment stage reads with the linear sampler.
    pub(super) scaled_glyph: bool,
}

impl InputClasses {
    /// Whether the scene holds none of the four.
    pub(super) fn plain(&self) -> bool {
        !(self.non_finite_quad || self.negative_shadow || self.color_glyph || self.scaled_glyph)
    }
}

/// The vertex stage's flag: the bounds and the source differ in width or height.
fn is_scaled(bounds: [f32; 4], uv: [f32; 4]) -> bool {
    bounds[2..4] != uv[2..4]
}

/// The classes of `scene`, read from its instances.
pub(super) fn input_classes(scene: &Scene) -> InputClasses {
    let data = instances(scene);
    InputClasses {
        non_finite_quad: data.quads.iter().any(quad_is_non_finite),
        negative_shadow: data.shadows.iter().any(|shadow| shadow.bounds[3] < 0.0),
        color_glyph: !data.color_glyphs.is_empty(),
        scaled_glyph: data.glyphs.iter().any(|g| is_scaled(g.bounds, g.uv))
            || data.color_glyphs.iter().any(|g| is_scaled(g.bounds, g.uv)),
    }
}

/// The uploads that give a renderer the atlases the fuzzer fed the reference: for each atlas
/// with a texture, its resize and one region of every texel.
pub(super) fn fuzz_uploads(case: &Case) -> Vec<TextureUpload> {
    let mut uploads = Vec::new();
    let atlases = [
        (Atlas::Grey, &case.atlases.grey),
        (Atlas::Color, &case.atlases.color),
    ];
    for (atlas, copy) in atlases {
        let Some(side) = copy.side() else {
            continue;
        };
        uploads.push(match atlas {
            Atlas::Grey => TextureUpload::Resize(side),
            Atlas::Color => TextureUpload::ColorResize(side),
        });
        let mut data = Vec::new();
        for y in 0..side {
            for x in 0..side {
                data.extend_from_slice(copy.texel(x, y));
            }
        }
        uploads.push(TextureUpload::region(atlas, 0, 0, side, side, data));
    }
    uploads
}

fn rect(w: f32, h: f32) -> Rect {
    Rect {
        x: 4.0,
        y: 4.0,
        w,
        h,
    }
}

fn red_quad(w: f32) -> Quad {
    plain_quad(rect(w, 8.0), Rgba(255, 0, 0, 255))
}

fn glyph(w: f32) -> Glyph {
    Glyph {
        bounds: rect(w, w),
        uv: rect(8.0, 8.0),
        color: Rgba(255, 255, 255, 255),
    }
}

/// The four flags of `scene`, in the order of the struct's fields.
fn flags(scene: &Scene) -> [bool; 4] {
    let classes = input_classes(scene);
    [
        classes.non_finite_quad,
        classes.negative_shadow,
        classes.color_glyph,
        classes.scaled_glyph,
    ]
}

#[test]
fn input_classes_read_the_instances() {
    let mut scene = Scene::default();
    scene.push_quad(red_quad(8.0));
    assert!(input_classes(&scene).plain());
    assert_eq!(flags(&scene), [false; 4]);

    let mut scene = Scene::default();
    scene.push_quad(red_quad(f32::INFINITY));
    assert_eq!(flags(&scene), [true, false, false, false]);

    let mut scene = Scene::default();
    scene.push_shadow(Shadow {
        bounds: rect(8.0, -4.0),
        radius: 0.0,
        blur: 0.0,
        color: Rgba(0, 0, 0, 255),
    });
    assert_eq!(flags(&scene), [false, true, false, false]);

    let mut scene = Scene::default();
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(8.0, 8.0),
        uv: rect(8.0, 8.0),
        opacity: 255,
    });
    assert_eq!(flags(&scene), [false, false, true, false]);

    let mut scene = Scene::default();
    scene.push_glyph(glyph(16.0));
    assert_eq!(flags(&scene), [false, false, false, true]);
    assert!(!input_classes(&scene).plain());

    let mut scene = Scene::default();
    scene.push_glyph(glyph(8.0));
    assert_eq!(flags(&scene), [false; 4]);
}

#[test]
fn fuzz_uploads_rebuild_the_reference_atlases() {
    for darkening in [Darkening::Off, Darkening::Mixed] {
        for seed in 0..50 {
            let case = generate_with(seed, true, darkening);
            let uploads = fuzz_uploads(&case);
            let mut rebuilt = ReferenceAtlases::new();
            rebuilt.apply(&uploads);
            for (made, fed) in [
                (&rebuilt.grey, &case.atlases.grey),
                (&rebuilt.color, &case.atlases.color),
            ] {
                assert_eq!(made.side(), fed.side(), "the side");
                let side = fed.side().unwrap_or(0);
                for y in 0..side {
                    for x in 0..side {
                        assert!(made.texel(x, y) == fed.texel(x, y), "the texels");
                    }
                }
            }
            let has_color_resize = uploads
                .iter()
                .any(|upload| matches!(upload, TextureUpload::ColorResize(_)));
            assert_eq!(has_color_resize, darkening == Darkening::Mixed);
        }
    }
}

/// The seeds of each darkening the measurement draws.
const MEASURED_SEEDS: u64 = 10_000;

/// How many of the lowest seeds beyond the bound a class keeps.
const KEPT_BEYOND: usize = 5;

/// The names of the five classes, in the order [`class_flags`] gives them.
const CLASS_NAMES: [&str; 5] = [
    "plain",
    "non_finite_quad",
    "negative_shadow",
    "color_glyph",
    "scaled_glyph",
];

/// Whether a scene is in each class of [`CLASS_NAMES`].
fn class_flags(scene: &Scene) -> [bool; 5] {
    let classes = input_classes(scene);
    [
        classes.plain(),
        classes.non_finite_quad,
        classes.negative_shadow,
        classes.color_glyph,
        classes.scaled_glyph,
    ]
}

/// The spread of one class: counts only.
#[derive(Default)]
struct Spread {
    scenes: u64,
    beyond: u64,
    /// Scenes with 0, 1, 2 to 6, 7 to 40 and more than 40 differing pixels.
    pixel_buckets: [u64; 5],
    most_pixels: u64,
    /// Scenes with a largest channel difference of 0, 1, 2, 3, 4 and above 4.
    delta_buckets: [u64; 6],
    most_delta: u8,
    /// The lowest seeds beyond the bound with their pixel count and channel difference.
    lowest_beyond: Vec<(u64, u64, u8)>,
}

impl Spread {
    fn add(&mut self, seed: u64, difference: &ImageDifference, within: bool) {
        let (pixels, delta) = (difference.differing_pixels, difference.max_channel_delta);
        self.scenes += 1;
        self.pixel_buckets[match pixels {
            0 => 0,
            1 => 1,
            2..=6 => 2,
            7..=40 => 3,
            _ => 4,
        }] += 1;
        self.delta_buckets[usize::from(delta).min(5)] += 1;
        self.most_pixels = self.most_pixels.max(pixels);
        self.most_delta = self.most_delta.max(delta);
        if !within {
            self.beyond += 1;
            if self.lowest_beyond.len() < KEPT_BEYOND {
                self.lowest_beyond.push((seed, pixels, delta));
            }
        }
    }

    fn print(&self, darkening: Darkening, name: &str) {
        println!(
            "{darkening:?} {name}: scenes {}, within {}, beyond {}",
            self.scenes,
            self.scenes - self.beyond,
            self.beyond
        );
        println!(
            "  differing pixels: 0:{} 1:{} 2-6:{} 7-40:{} >40:{}, largest {}",
            self.pixel_buckets[0],
            self.pixel_buckets[1],
            self.pixel_buckets[2],
            self.pixel_buckets[3],
            self.pixel_buckets[4],
            self.most_pixels
        );
        println!(
            "  max channel delta: 0:{} 1:{} 2:{} 3:{} 4:{} >4:{}, largest {}",
            self.delta_buckets[0],
            self.delta_buckets[1],
            self.delta_buckets[2],
            self.delta_buckets[3],
            self.delta_buckets[4],
            self.delta_buckets[5],
            self.most_delta
        );
        let lowest: Vec<String> = self
            .lowest_beyond
            .iter()
            .map(|(seed, pixels, delta)| format!("seed {seed} ({pixels} pixels, delta {delta})"))
            .collect();
        println!("  lowest beyond: {}", lowest.join(", "));
    }
}

/// Draws seeds `0..seeds` of `darkening` on one renderer and returns each class's spread, the
/// time spent in the draw and readback, and the time of the whole loop.
fn measure(
    renderer: &mut Renderer,
    darkening: Darkening,
    seeds: u64,
) -> ([Spread; 5], Duration, Duration) {
    let mut spreads: [Spread; 5] = Default::default();
    let (mut drawing, start) = (Duration::ZERO, Instant::now());
    for seed in 0..seeds {
        let case = generate_with(seed, true, darkening);
        let reference = case.render();
        let uploads = fuzz_uploads(&case);
        let drawn_at = Instant::now();
        let image = draw_image(renderer, &case.scene, uploads, case.clear);
        drawing += drawn_at.elapsed();
        let difference = compare_rgba(&reference.pixels, &image.pixels, SURFACE.w);
        let within = meets_coordinates_bound(&difference, SURFACE_PIXELS);
        for (spread, held) in spreads.iter_mut().zip(class_flags(&case.scene)) {
            if held {
                spread.add(seed, &difference, within);
            }
        }
        renderer.take_warnings();
    }
    (spreads, drawing, start.elapsed())
}

/// A measurement to run by hand: `cargo test -p framebind-render fuzz_spread_by_input_class --
/// --ignored --nocapture`. It asserts nothing: the maintainer reads the spread and decides the
/// population and the seed count the bound tests use.
#[test]
#[ignore = "a measurement, run by hand"]
fn fuzz_spread_by_input_class() {
    for darkening in [Darkening::Off, Darkening::Mixed] {
        // One renderer per darkening: an `Off` scene feeds no colour atlas, so a colour atlas
        // left by a `Mixed` scene would draw where the reference draws nothing.
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(SURFACE.w))) else {
            return;
        };
        let (spreads, drawing, total) = measure(&mut renderer, darkening, MEASURED_SEEDS);
        for (name, spread) in CLASS_NAMES.iter().zip(&spreads) {
            spread.print(darkening, name);
        }
        let per_thousand = |time: Duration| time.as_secs_f64() * 1_000.0 / MEASURED_SEEDS as f64;
        println!(
            "{darkening:?} time per 1,000 seeds: {:.3} s in all, {:.3} s drawing and reading back",
            per_thousand(total),
            per_thousand(drawing)
        );
    }
}

/// The pixels of the fuzzer's surface.
const SURFACE_PIXELS: u64 = SURFACE.w as u64 * SURFACE.h as u64;

/// The most differing pixels the device bound allows on the fuzzer's surface.
const MOST_PIXELS: u64 =
    SURFACE_PIXELS * crate::identity::MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND / 10_000;

/// The names of the candidate rules, in the order [`LevelCounts::passes`] gives them.
const RULE_NAMES: [&str; 4] = ["R0", "R1", "R2", "R3"];

impl LevelCounts {
    /// R0: the device bound as it stands (at most 6 differing pixels, none above 4 levels).
    /// R1: any number of pixels at 1 level, at most 6 at 2 to 4, none above 4.
    /// R2: any number of pixels at 1 level, none at 2 or more.
    /// R3: none above 4, any count.
    fn passes(&self) -> [bool; 4] {
        [
            self.at_least_1 <= MOST_PIXELS && self.above_bound == 0,
            self.at_least_2 <= MOST_PIXELS && self.above_bound == 0,
            self.at_least_2 == 0,
            self.above_bound == 0,
        ]
    }
}

#[test]
fn edge_ties_follow_the_drawn_edges() {
    let shadow = |x: f32, blur: f32| {
        let mut scene = Scene::default();
        scene.push_shadow(Shadow {
            bounds: Rect {
                x,
                y: x,
                w: 8.0,
                h: 8.0,
            },
            radius: 0.0,
            blur,
            color: Rgba(0, 0, 0, 255),
        });
        scene
    };
    // The rectangle's edges (10.5 and 18.5) are on centre lines; the drawn edges, 1.5 further
    // out (9 and 20), are not.
    assert!(!has_edge_tie(&shadow(10.5, 0.5)));
    // The rectangle's edges (10 and 18) are not; the drawn edges (8.5 and 19.5) are.
    assert!(has_edge_tie(&shadow(10.0, 0.5)));
    // With no blur the drawn quad is the rectangle.
    assert!(has_edge_tie(&shadow(10.5, 0.0)));
    assert!(!has_edge_tie(&shadow(10.0, 0.0)));

    let bounds = |x: f32| Rect {
        x,
        y: 10.0,
        w: 8.0,
        h: 8.0,
    };
    let quad_at = |x: f32| {
        let mut scene = Scene::default();
        scene.push_quad(plain_quad(bounds(x), Rgba(255, 0, 0, 255)));
        scene
    };
    assert!(has_edge_tie(&quad_at(10.5)));
    assert!(!has_edge_tie(&quad_at(10.0)));
    let glyph_at = |x: f32| {
        let mut scene = Scene::default();
        scene.push_glyph(Glyph {
            bounds: bounds(x),
            uv: rect(8.0, 8.0),
            color: Rgba(255, 255, 255, 255),
        });
        scene
    };
    assert!(has_edge_tie(&glyph_at(10.5)));
    assert!(!has_edge_tie(&glyph_at(10.0)));
}

/// The rows of the report: all scenes, the five classes, and E1 read as a class.
const ROW_NAMES: [&str; 7] = [
    "all scenes",
    "plain",
    "non_finite_quad",
    "negative_shadow",
    "color_glyph",
    "scaled_glyph",
    "non_finite_any",
];

/// The exclusion sets, applied cumulatively, and E3 alone.
const SET_NAMES: [&str; 5] = ["no exclusion", "E1", "E1+E2", "E1+E2+E3", "E3 alone"];

/// What the extended measurement keeps of one scene.
struct Record {
    counts: LevelCounts,
    /// E1, E2 and E3.
    excluded_by: [bool; 3],
    rows: [bool; 7],
}

impl Record {
    fn kept_by(&self, set: usize) -> bool {
        let [e1, e2, e3] = self.excluded_by;
        match set {
            0 => true,
            1 => !e1,
            2 => !(e1 || e2),
            3 => !(e1 || e2 || e3),
            _ => !e3,
        }
    }
}

fn record_of(case: &Case, counts: LevelCounts) -> Record {
    let classes = class_flags(&case.scene);
    let non_finite = has_non_finite(&case.scene);
    let mut rows = [true; 7];
    rows[1..6].copy_from_slice(&classes);
    rows[6] = non_finite;
    Record {
        counts,
        excluded_by: [non_finite, has_edge_tie(&case.scene), case.clear.3 < 255],
        rows,
    }
}

/// Draws seeds `0..seeds` of `darkening` on one renderer and keeps a [`Record`] of each.
fn measure_records(renderer: &mut Renderer, darkening: Darkening, seeds: u64) -> Vec<Record> {
    let mut records = Vec::new();
    for seed in 0..seeds {
        let case = generate_with(seed, true, darkening);
        let reference = case.render();
        let image = draw_image(renderer, &case.scene, fuzz_uploads(&case), case.clear);
        let counts = level_counts(&reference.pixels, &image.pixels);
        let difference = compare_rgba(&reference.pixels, &image.pixels, SURFACE.w);
        assert_eq!(
            counts.passes()[0],
            meets_coordinates_bound(&difference, SURFACE_PIXELS),
            "R0 is the device bound"
        );
        records.push(record_of(&case, counts));
        renderer.take_warnings();
    }
    records
}

/// Scenes with 0, 1 to 6, 7 to 40 and more than 40 pixels, and the most.
fn bucket_line(counts: &[u64]) -> String {
    let mut buckets = [0u64; 4];
    for &n in counts {
        buckets[match n {
            0 => 0,
            1..=6 => 1,
            7..=40 => 2,
            _ => 3,
        }] += 1;
    }
    let most = counts.iter().max().copied().unwrap_or(0);
    format!(
        "0:{} 1-6:{} 7-40:{} >40:{}, largest {most}",
        buckets[0], buckets[1], buckets[2], buckets[3]
    )
}

fn print_row(darkening: Darkening, row: usize, records: &[Record]) {
    let held: Vec<&Record> = records.iter().filter(|r| r.rows[row]).collect();
    let name = ROW_NAMES[row];
    println!("{darkening:?} {name}: scenes {}", held.len());
    let by = |pick: fn(&LevelCounts) -> u64| -> Vec<u64> {
        held.iter().map(|r| pick(&r.counts)).collect()
    };
    println!(
        "  pixels off by 1 or more: {}",
        bucket_line(&by(|c| c.at_least_1))
    );
    println!(
        "  pixels off by 2 or more: {}",
        bucket_line(&by(|c| c.at_least_2))
    );
    println!(
        "  pixels off by above 4: {}",
        bucket_line(&by(|c| c.above_bound))
    );
    let holding = |i: usize| held.iter().filter(|r| r.excluded_by[i]).count();
    println!(
        "  scenes holding E1 {}, E2 {}, E3 {}",
        holding(0),
        holding(1),
        holding(2)
    );
    for (set, set_name) in SET_NAMES.iter().enumerate() {
        let kept: Vec<&&Record> = held.iter().filter(|r| r.kept_by(set)).collect();
        let mut within = [0u64; 4];
        for record in &kept {
            for (n, passed) in within.iter_mut().zip(record.counts.passes()) {
                *n += u64::from(passed);
            }
        }
        let rules: Vec<String> = RULE_NAMES
            .iter()
            .zip(within)
            .map(|(rule, n)| format!("{rule} {n}/{}", kept.len() as u64 - n))
            .collect();
        println!(
            "  {set_name}: removes {}, keeps {}; within/beyond {}",
            held.len() - kept.len(),
            kept.len(),
            rules.join(", ")
        );
    }
}

/// The reference's image of `scene` over `clear`, with no atlas.
fn reference_of(scene: &Scene, clear: Rgba) -> crate::testing::reference::Image {
    crate::testing::reference::render(scene, clear, SURFACE, &ReferenceAtlases::new()).image
}

/// A tally of images that differ from the reference: how many, how many pixels, the largest.
#[derive(Default)]
struct BiasTally {
    images: u64,
    differing_images: u64,
    differing_pixels: u64,
    largest: u8,
}

impl BiasTally {
    fn add(&mut self, reference: &[u8], image: &[u8]) {
        let counts = level_counts(reference, image);
        let difference = compare_rgba(reference, image, SURFACE.w);
        self.images += 1;
        self.differing_images += u64::from(difference.differing_pixels > 0);
        self.differing_pixels += counts.at_least_1;
        self.largest = self.largest.max(difference.max_channel_delta);
    }

    fn print(&self, label: &str) {
        println!(
            "{label}: {} images, {} differ from the reference, {} differing pixels in all, largest difference {}",
            self.images, self.differing_images, self.differing_pixels, self.largest
        );
    }
}

/// Whether Metal is exact where nothing blends: an opaque whole-pixel quad over an opaque clear,
/// and an opaque clear alone, with and without a draw.
fn print_uniform_bias(renderer: &mut Renderer) {
    let fixed_clear = Rgba(40, 80, 120, 255);
    let (greys, mid_tones) = bias_colours();
    for (name, colours) in [("grey levels", &greys), ("mid-tone colours", &mid_tones)] {
        let (mut quads, mut clears, mut clears_with_draw) = (
            BiasTally::default(),
            BiasTally::default(),
            BiasTally::default(),
        );
        for &colour in colours {
            let scene = whole_pixel_quad(colour);
            let drawn = draw_image(renderer, &scene, Vec::new(), fixed_clear);
            quads.add(&reference_of(&scene, fixed_clear).pixels, &drawn.pixels);
            let empty = Scene::default();
            let drawn = draw_image(renderer, &empty, Vec::new(), colour);
            clears.add(&reference_of(&empty, colour).pixels, &drawn.pixels);
            let off = quad_off_surface();
            let drawn = draw_image(renderer, &off, Vec::new(), colour);
            clears_with_draw.add(&reference_of(&off, colour).pixels, &drawn.pixels);
        }
        quads.print(&format!(
            "opaque whole-pixel quad over an opaque clear, {name}"
        ));
        clears.print(&format!("opaque clear alone, no draw, {name}"));
        clears_with_draw.print(&format!(
            "opaque clear with a draw that covers nothing, {name}"
        ));
    }
}

/// A measurement to run by hand: `cargo test -p framebind-render --release fuzz_spread_by_rule --
/// --ignored --nocapture`. It asserts nothing about the spread: it prints, per darkening and per
/// row, the pixel counts by size of difference and each candidate rule's scenes within and beyond,
/// with the exclusions applied cumulatively, and then the check for a uniform bias.
#[test]
#[ignore = "a measurement, run by hand"]
fn fuzz_spread_by_rule() {
    println!(
        "R0: at most {MOST_PIXELS} differing pixels, none above 4 levels. R1: any pixels at 1 level, at most {MOST_PIXELS} at 2 to 4, none above 4. R2: any pixels at 1 level, none at 2 or more. R3: none above 4, any count."
    );
    println!(
        "E2 tests the drawn quad of quads, shadows (grown by 3 sigma), glyphs and colour glyphs; it does not cover lines, so the rows with lines are a lower bound."
    );
    for darkening in [Darkening::Off, Darkening::Mixed] {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(SURFACE.w))) else {
            return;
        };
        let records = measure_records(&mut renderer, darkening, MEASURED_SEEDS);
        for row in 0..ROW_NAMES.len() {
            print_row(darkening, row, &records);
        }
    }
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(SURFACE.w))) else {
        return;
    };
    print_uniform_bias(&mut renderer);
}

/// The seeds of each darkening the bound test draws: 10,000 are measured by hand above, and 2,000
/// keep the default run short.
const METAL_FUZZ_SEEDS: u64 = 2_000;

/// The names of the classes a scene is in, joined: the names of [`CLASS_NAMES`] it holds.
fn class_list(scene: &Scene) -> String {
    let held = class_flags(scene);
    let names: Vec<&str> = CLASS_NAMES
        .iter()
        .zip(held)
        .filter_map(|(name, held)| held.then_some(*name))
        .collect();
    names.join(", ")
}

/// The lowest seed of a run that went beyond the bound, with what it held and how far.
struct Failure {
    seed: u64,
    darkening: Darkening,
    classes: String,
    pixels_above: u64,
    largest: u8,
}

/// What one darkening's seeds gave.
struct FuzzRun {
    compared: u64,
    skipped: u64,
    failed: u64,
    lowest: Option<Failure>,
    drawing: Duration,
}

/// Draws seeds `0..seeds` of `darkening` on one renderer, as `fuzzed_scenes_stay_within_the_metal_bound`
/// does, or `None` when the machine has no Metal device and the run is told to skip.
fn run_metal_fuzz(darkening: Darkening, seeds: u64) -> Option<FuzzRun> {
    // One renderer per darkening: an `Off` scene feeds no colour atlas, so a colour atlas left by
    // a `Mixed` scene would draw where the reference draws nothing.
    let mut renderer = metal_or_skip(|| Renderer::new(surface(SURFACE.w)))?;
    let mut run = FuzzRun {
        compared: 0,
        skipped: 0,
        failed: 0,
        lowest: None,
        drawing: Duration::ZERO,
    };
    let start = Instant::now();
    for seed in 0..seeds {
        let case = generate_with(seed, true, darkening);
        if has_non_finite(&case.scene) || has_edge_tie(&case.scene) {
            run.skipped += 1;
            continue;
        }
        run.compared += 1;
        let reference = case.render();
        let image = draw_image(&mut renderer, &case.scene, fuzz_uploads(&case), case.clear);
        renderer.take_warnings();
        let (pixels_above, largest) = metal_excess(&reference, &image);
        if pixels_above > 0 {
            run.failed += 1;
            run.lowest.get_or_insert_with(|| Failure {
                seed,
                darkening,
                classes: class_list(&case.scene),
                pixels_above,
                largest,
            });
        }
    }
    run.drawing = start.elapsed();
    Some(run)
}

/// The fewest seeds a darkening compares, as a share of its seeds: half. The reader of an
/// excluded class that always answered "yes" would leave every seed out and pass the run with
/// nothing compared.
fn require_compared_floor(darkening: Darkening, compared: u64, seeds: u64) {
    assert!(
        compared * 2 >= seeds,
        "{darkening:?}: compared {compared} of {seeds} seeds, below the floor of half"
    );
}

#[test]
fn a_run_that_compares_few_seeds_fails() {
    require_compared_floor(Darkening::Off, 1_000, 2_000);
    require_compared_floor(Darkening::Mixed, 1_209, 2_000);
    let refused = std::panic::catch_unwind(|| require_compared_floor(Darkening::Mixed, 999, 2_000));
    let payload = refused.expect_err("a run below the floor fails");
    let message = payload
        .downcast_ref::<String>()
        .expect("the panic holds the counts");
    assert_eq!(
        message,
        "Mixed: compared 999 of 2000 seeds, below the floor of half"
    );
}

/// Every seed of `Darkening::Off` and `Darkening::Mixed` that has neither a non-finite value nor
/// an edge tie draws within `MAX_METAL_CHANNEL_DELTA` of the reference. Two classes of scene are
/// left out, as the maintainer decided on 2026-12-06 from the measurement above: a scene with a
/// NaN or infinite value in any instance (the "Non-finite values" row of the reference's table),
/// and a scene with a quad, shadow or glyph whose drawn edge lies within 1/256 px of a
/// pixel-centre line (the "Coverage" row). A left-out scene is not drawn. The test runs every
/// seed and then fails with the lowest failing seed, its darkening and classes, its pixel count
/// above the bound and its largest difference, how many seeds failed and how many were compared.
#[test]
fn fuzzed_scenes_stay_within_the_metal_bound() {
    let mut runs = Vec::new();
    for darkening in [Darkening::Off, Darkening::Mixed] {
        let Some(run) = run_metal_fuzz(darkening, METAL_FUZZ_SEEDS) else {
            return;
        };
        println!(
            "{darkening:?}: compared {}, skipped {}, failed {}, {:.3} s",
            run.compared,
            run.skipped,
            run.failed,
            run.drawing.as_secs_f64()
        );
        require_compared_floor(darkening, run.compared, METAL_FUZZ_SEEDS);
        runs.push(run);
    }
    let failed: u64 = runs.iter().map(|run| run.failed).sum();
    let compared: u64 = runs.iter().map(|run| run.compared).sum();
    let lowest = runs
        .into_iter()
        .filter_map(|run| run.lowest)
        .min_by_key(|failure| failure.seed);
    if let Some(failure) = lowest {
        panic!(
            "seed {} of {:?} ({}) has {} pixels above the bound and a largest difference of {}; {failed} of {compared} compared seeds failed",
            failure.seed, failure.darkening, failure.classes, failure.pixels_above, failure.largest
        );
    }
}
