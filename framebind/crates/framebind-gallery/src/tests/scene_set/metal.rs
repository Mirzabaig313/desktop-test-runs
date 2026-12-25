//! The scene set drawn on Metal beside the reference renderer, and the counts that tell the two
//! images apart: the tie mask (the pixels a drawn edge within 1/256 px of a pixel centre
//! touches, where the rasteriser's coverage steps), the per-level pixel counts, and the
//! instance classes of a scene.

use std::ops::Range;
use std::time::{Duration, Instant};

use framebind_core::{Rgba, Scene, testing};
use framebind_render::backend::RenderError;
use framebind_render::geometry::{Rect, Size};
use framebind_render::instances::ShadowInstance;
use framebind_render::scene::{ColorGlyph, Glyph, Quad, Shadow, shadow_spread};
use framebind_render::testing::metal::Renderer;
use framebind_render::testing::reference::{Image, compare_rgba, render_glass};

use super::{Shown, blank_image, centre_span, scene_jobs, theme_name};
use crate::scene_set::{Config, Frame, SceneId};

/// The tie of a drawn edge with a pixel-centre line: the offset from the line is 0.
const EXACT: u8 = 1;
/// The tie of a drawn edge with a pixel-centre line: the offset is not 0 and at most
/// [`NEAR_TIE_PX`].
const NEAR: u8 = 2;

/// The distance from a pixel-centre line, in px, within which an edge counts as a near tie.
const NEAR_TIE_PX: f32 = 1.0 / 256.0;

/// The largest channel difference Metal may show against the CPU reference on any pixel, any
/// number of pixels at 1 to it. The maintainer set it in the amendment of the first Metal slice
/// (2026-12-06) and held it on the scene set with no exclusion in D-RENDER-24 (2026-12-07). It
/// is also the lower edge of the report's top bucket in [`FrameCounts`]. Its twin is
/// `MAX_METAL_CHANNEL_DELTA` in `framebind-render`'s `src/metal/tests/mod.rs`, which is crate-private
/// test code; the two change together.
const MAX_METAL_CHANNEL_DELTA: u8 = 4;

/// One job of the scene set: a scene at a configuration in the light or dark theme.
type Job = (SceneId, Config, bool);

/// How an edge sits against the pixel-centre lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tie {
    /// On a centre line.
    Exact,
    /// Within [`NEAR_TIE_PX`] of one, and not on it.
    Near,
}

impl Tie {
    fn bit(self) -> u8 {
        match self {
            Tie::Exact => EXACT,
            Tie::Near => NEAR,
        }
    }
}

/// How `edge`, an x or y in px, sits against the pixel-centre lines (the lines at `n + 0.5`).
/// A non-finite edge is no tie.
fn edge_tie(edge: f32) -> Option<Tie> {
    if !edge.is_finite() {
        return None;
    }
    let offset = (edge - 0.5) - (edge - 0.5).round();
    if offset == 0.0 {
        Some(Tie::Exact)
    } else if offset.abs() <= NEAR_TIE_PX {
        Some(Tie::Near)
    } else {
        None
    }
}

/// The rectangle a shadow draws to: its bounds grown by the blur's reach on each side. The
/// edges of the blurred rectangle itself are a smooth ramp, so the drawn quad's edges are the
/// ones where coverage steps.
fn drawn_shadow_rect(shadow: &ShadowInstance) -> [f32; 4] {
    let [x, y, w, h] = shadow.bounds;
    let spread = shadow_spread(shadow.blur);
    [x - spread, y - spread, w + 2.0 * spread, h + 2.0 * spread]
}

/// The pixels of one surface that a tied edge touches, one byte each in row order, holding
/// [`EXACT`] and [`NEAR`] as bits.
struct TieMask {
    width: u32,
    height: u32,
    marks: Vec<u8>,
    /// Every tied edge seen, on the surface or off it.
    tied_edges: u64,
}

impl TieMask {
    fn new(surface: Size) -> TieMask {
        TieMask {
            width: surface.w,
            height: surface.h,
            marks: vec![0; surface.w as usize * surface.h as usize],
            tied_edges: 0,
        }
    }

    /// Marks column `edge` rounds to over the rows whose centres lie in `[start, end)`.
    fn mark_column(&mut self, edge: f32, tie: Tie, rows: Range<f32>) {
        let Some(column) = line_index(edge, self.width) else {
            return;
        };
        for row in centre_span(rows.start, rows.end, self.height) {
            let row = row as usize;
            self.marks[row * self.width as usize + column] |= tie.bit();
        }
    }

    /// Marks the row `edge` rounds to over the columns whose centres lie in `[start, end)`.
    fn mark_row(&mut self, edge: f32, tie: Tie, columns: Range<f32>) {
        let Some(row) = line_index(edge, self.height) else {
            return;
        };
        for column in centre_span(columns.start, columns.end, self.width) {
            let column = column as usize;
            self.marks[row * self.width as usize + column] |= tie.bit();
        }
    }
}

/// The pixel column or row a tied edge lies on, if it is on the surface (`limit` pixels
/// across). The conversion goes through `i64`, which a finite `f32` fits by saturating, and is
/// checked against `limit` before it is an index.
fn line_index(edge: f32, limit: u32) -> Option<usize> {
    let index = (edge - 0.5).round() as i64;
    usize::try_from(index).ok().filter(|&i| i < limit as usize)
}

/// Marks the pixels the tied edges of `rect` (`[x, y, w, h]`) touch. A rectangle with a
/// non-finite value, sum included, marks nothing: a NaN edge has no pixel, and its span could
/// not be told.
fn mark_rect(mask: &mut TieMask, rect: [f32; 4]) {
    let [x, y, w, h] = rect;
    let (right, bottom) = (x + w, y + h);
    if ![x, y, w, h, right, bottom].iter().all(|v| v.is_finite()) {
        return;
    }
    for edge in [x, right] {
        if let Some(tie) = edge_tie(edge) {
            mask.tied_edges += 1;
            mask.mark_column(edge, tie, y..bottom);
        }
    }
    for edge in [y, bottom] {
        if let Some(tie) = edge_tie(edge) {
            mask.tied_edges += 1;
            mask.mark_row(edge, tie, x..right);
        }
    }
}

/// The mask of the pixels `scene`'s quads, shadows and glyphs draw tied edges on. The clip is
/// ignored. A span is the half-open `[start, end)` of pixel centres, so the pixel at the corner
/// of two tied edges can stay unmarked. The mask is diagnostic only: it splits the counts of the
/// measuring run, and the bound looks at every pixel. Lines are not masked.
fn tie_mask(scene: &Scene, surface: Size) -> TieMask {
    let data = testing::instances(scene);
    let mut mask = TieMask::new(surface);
    let bounds = data
        .quads
        .iter()
        .map(|i| i.bounds)
        .chain(data.shadows.iter().map(drawn_shadow_rect))
        .chain(data.glyphs.iter().map(|i| i.bounds))
        .chain(data.color_glyphs.iter().map(|i| i.bounds));
    for rect in bounds {
        mark_rect(&mut mask, rect);
    }
    mask
}

/// What two images of one frame differ by, counted by pixel.
#[derive(Default)]
struct FrameCounts {
    /// Pixels in the image.
    px: u64,
    /// Pixels whose largest channel difference is 1 or more.
    d1: u64,
    /// Pixels whose largest channel difference is 2 or more.
    d2: u64,
    /// Pixels whose largest channel difference is above [`MAX_METAL_CHANNEL_DELTA`].
    above: u64,
    /// Of those, the pixels the mask marks [`EXACT`].
    above_exact_tie: u64,
    /// Of those, the pixels the mask marks [`NEAR`]. A pixel with both bits counts in both.
    above_near_tie: u64,
    /// Of those, the pixels with no mark.
    above_off_tie: u64,
    /// The largest channel difference of any pixel.
    largest: u8,
    /// The largest channel difference of a pixel with no mark.
    largest_off_tie: u8,
    /// Pixels with any mark.
    tie_px: u64,
}

/// The counts of `metal` against `reference`, with the pixels `mask` marks told apart.
///
/// # Panics
/// When the images differ in size or in length, when a length is not whole pixels, or when the
/// mask is of another size: a part of an image would be compared and the rest left out.
fn frame_counts(reference: &Image, metal: &Image, mask: &TieMask) -> FrameCounts {
    assert_eq!(
        (reference.width, reference.height),
        (metal.width, metal.height),
        "the images are of different sizes"
    );
    assert_eq!(
        reference.pixels.len(),
        metal.pixels.len(),
        "the images are of different lengths"
    );
    assert_eq!(
        reference.pixels.len() % 4,
        0,
        "the images are not whole pixels"
    );
    assert_eq!(
        (mask.width, mask.height),
        (reference.width, reference.height),
        "the mask is of another size than the images"
    );
    assert_eq!(
        mask.marks.len(),
        reference.pixels.len() / 4,
        "the mask is of another size than the images"
    );
    let mut counts = FrameCounts::default();
    let pixels = reference.pixels.as_chunks::<4>().0.iter();
    for ((a, b), &marks) in pixels.zip(metal.pixels.as_chunks::<4>().0).zip(&mask.marks) {
        let delta = (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
        counts.px += 1;
        counts.d1 += u64::from(delta >= 1);
        counts.d2 += u64::from(delta >= 2);
        counts.largest = counts.largest.max(delta);
        counts.tie_px += u64::from(marks != 0);
        if marks == 0 {
            counts.largest_off_tie = counts.largest_off_tie.max(delta);
        }
        if delta > MAX_METAL_CHANNEL_DELTA {
            counts.above += 1;
            counts.above_exact_tie += u64::from(marks & EXACT != 0);
            counts.above_near_tie += u64::from(marks & NEAR != 0);
            counts.above_off_tie += u64::from(marks == 0);
        }
    }
    counts
}

/// The instances of a scene by the class the measuring reports them under.
#[derive(Default)]
struct Classes {
    lines: u64,
    /// Glyphs and colour glyphs drawn at another size than their source rectangle: the
    /// vertex stage's scaled flag, which reads them with a linear filter.
    scaled_glyphs: u64,
    color_glyphs: u64,
    /// Instances of any kind with a NaN or an infinite value.
    non_finite: u64,
}

/// Whether `values` holds a NaN or an infinite value.
fn any_non_finite(values: &[f32]) -> bool {
    values.iter().any(|v| !v.is_finite())
}

/// Whether any of `parts` holds a NaN or an infinite value.
fn any_part_non_finite(parts: &[&[f32]]) -> bool {
    parts.iter().any(|part| any_non_finite(part))
}

/// Whether a glyph drawn in `bounds` from `uv` (both `[x, y, w, h]`) is scaled.
fn is_scaled(bounds: [f32; 4], uv: [f32; 4]) -> bool {
    bounds[2..4] != uv[2..4]
}

fn classes(scene: &Scene) -> Classes {
    let data = testing::instances(scene);
    let bad = |is_bad: bool| u64::from(is_bad);
    let mut found = Classes {
        lines: data.lines.len() as u64,
        color_glyphs: data.color_glyphs.len() as u64,
        ..Classes::default()
    };
    for g in &data.glyphs {
        found.scaled_glyphs += u64::from(is_scaled(g.bounds, g.uv));
        found.non_finite += bad(any_part_non_finite(&[&g.bounds, &g.uv, &g.color, &g.clip]));
    }
    for g in &data.color_glyphs {
        found.scaled_glyphs += u64::from(is_scaled(g.bounds, g.uv));
        let own = [g.opacity];
        found.non_finite += bad(any_part_non_finite(&[&g.bounds, &g.uv, &g.clip, &own]));
    }
    for q in &data.quads {
        let own = [q.border_width];
        let parts: [&[f32]; 6] = [&q.bounds, &q.radii, &q.fill, &q.border, &q.clip, &own];
        found.non_finite += bad(any_part_non_finite(&parts));
    }
    for g in &data.glass {
        let colours: [&[f32]; 3] = [&g.tint, &g.fallback, &g.border];
        let light: [&[f32]; 4] = [&g.highlight_at, &g.highlight_alpha, &g.bands, &g.filter];
        let own = [g.highlight_width_px, g.border_width, g.opacity];
        let bad_part = any_part_non_finite(&colours)
            || any_part_non_finite(&light)
            || any_part_non_finite(&[&g.bounds, &g.radii, &g.clip, &own]);
        found.non_finite += bad(bad_part);
    }
    for s in &data.shadows {
        let own = [s.radius, s.blur];
        found.non_finite += bad(any_part_non_finite(&[&s.bounds, &s.color, &s.clip, &own]));
    }
    for l in &data.lines {
        let own = [l.half_width];
        found.non_finite += bad(any_part_non_finite(&[&l.points, &l.color, &l.clip, &own]));
    }
    found
}

/// One frame of a job: the scene the app drew, the reference's image of it and Metal's.
struct MetalFrame<'a> {
    frame: &'a Frame,
    scene: &'a Scene,
    reference: &'a Image,
    metal: &'a Image,
}

/// Where a job's time went.
#[derive(Default)]
struct JobTimes {
    /// Opening the Metal renderer (device, buffers, shader compiles).
    open: Duration,
    /// The reference renders.
    reference: Duration,
    /// The Metal draws with their readbacks.
    metal: Duration,
    /// What `each` did with the frames.
    compare: Duration,
}

/// The reference's image of `scene`, which `shown` drew last and whose uploads its atlases hold, as
/// Metal draws it: with the glass pass run.
fn reference_of(scene: &Scene, shown: &Shown) -> Image {
    render_glass(scene, shown.clear, shown.surface, &shown.atlases)
}

/// Draws every frame of `id` at `config` in the light or dark theme on the reference renderer
/// and on Metal from one upload stream, and hands each pair to `each`. `Ok(None)` when there is
/// no Metal device and the opt-out is set; the handle has printed its line.
///
/// # Errors
/// The first error of `Renderer::new` or `Renderer::draw`, a warning of a frame included.
fn draw_job(
    id: SceneId,
    config: Config,
    dark: bool,
    mut each: impl FnMut(MetalFrame<'_>),
) -> Result<Option<JobTimes>, RenderError> {
    let mut shown = Shown::new(id, config, dark);
    let mut times = JobTimes::default();
    let opened = Instant::now();
    let Some(mut metal) = Renderer::new(shown.surface)? else {
        return Ok(None);
    };
    times.open = opened.elapsed();
    for frame in id.frames() {
        let scene = shown.draw(frame);
        // `take_uploads` drains, so once per frame: both renderers read this one stream.
        let uploads = shown.app.text_painter_mut().take_uploads();
        shown.atlases.apply(&uploads);
        let started = Instant::now();
        let reference = reference_of(&scene, &shown);
        times.reference += started.elapsed();
        let started = Instant::now();
        let drawn = metal.draw(&scene, uploads, shown.clear)?;
        times.metal += started.elapsed();
        let started = Instant::now();
        each(MetalFrame {
            frame,
            scene: &scene,
            reference: &reference,
            metal: &drawn,
        });
        times.compare += started.elapsed();
    }
    Ok(Some(times))
}

/// Whether `metal` is within [`MAX_METAL_CHANNEL_DELTA`] of `reference` in every channel of
/// every pixel.
///
/// # Panics
/// When the images differ in width or height, or in length.
fn within_bound(reference: &Image, metal: &Image) -> bool {
    assert_eq!(
        (reference.width, reference.height),
        (metal.width, metal.height),
        "the images are of different sizes"
    );
    let difference = compare_rgba(&reference.pixels, &metal.pixels, reference.width);
    difference.max_channel_delta <= MAX_METAL_CHANNEL_DELTA
}

/// `None` when the frame holds the bound and its scene has no non-finite value; otherwise the
/// frame's line of counts per level, on and off a tie: names and counts, no pixel or position.
fn bound_failure(job: Job, frame: &MetalFrame<'_>) -> Option<String> {
    let found = classes(frame.scene);
    if within_bound(frame.reference, frame.metal) && found.non_finite == 0 {
        return None;
    }
    let surface = Size {
        w: frame.reference.width,
        h: frame.reference.height,
    };
    let mask = tie_mask(frame.scene, surface);
    let counts = frame_counts(frame.reference, frame.metal, &mask);
    Some(frame_line(
        job,
        frame.frame.name,
        &counts,
        &found,
        mask.tied_edges,
    ))
}

/// What a run of the bound check drew and found.
struct BoundRun {
    /// Frames compared.
    frames: u64,
    /// Frames the jobs hold.
    expected: u64,
    /// The lines of the frames outside the bound.
    failures: Vec<String>,
}

/// Draws `jobs` on both renderers and checks each frame against the bound. `Ok(None)` when
/// there is no Metal device and the opt-out is set.
///
/// # Errors
/// The first draw error, a warning of a frame included.
fn check_bound(jobs: impl IntoIterator<Item = Job>) -> Result<Option<BoundRun>, RenderError> {
    let mut run = BoundRun {
        frames: 0,
        expected: 0,
        failures: Vec::new(),
    };
    for job in jobs {
        let (id, config, dark) = job;
        run.expected += id.frames().len() as u64;
        let drawn = draw_job(id, config, dark, |frame| {
            run.frames += 1;
            run.failures.extend(bound_failure(job, &frame));
        })?;
        if drawn.is_none() {
            return Ok(None);
        }
    }
    Ok(Some(run))
}

/// # Panics
/// Unless the run compared every frame of its jobs, held at least one, and found none outside
/// the bound; the message counts the failing frames and lists their lines.
fn assert_bound_run(run: &BoundRun) {
    assert_eq!(run.frames, run.expected, "the run did not draw every frame");
    assert!(run.expected > 0, "the run holds no frame");
    assert!(
        run.failures.is_empty(),
        "{} frames are outside the bound:\n{}",
        run.failures.len(),
        run.failures.join("\n")
    );
}

/// The totals of a measuring run.
#[derive(Default)]
struct Spread {
    frames: u64,
    /// Frames with a pixel above [`MAX_METAL_CHANNEL_DELTA`].
    above: u64,
    /// Frames with such a pixel that no mask mark covers.
    above_off_tie: u64,
    /// Frames with a tied edge or a non-finite value anywhere in the scene: the two classes the
    /// first Metal slice's own tests leave out.
    with_tie_or_non_finite: u64,
}

/// The line of one frame: names and counts only.
fn frame_line(job: Job, name: &str, c: &FrameCounts, k: &Classes, ties: u64) -> String {
    let (id, config, dark) = job;
    format!(
        "metal | {} | {} | {} | {} | px={} d1={} d2={} above={} above_exact_tie={} \
         above_near_tie={} largest={} largest_off_tie={} tie_px={} tied_edges={} lines={} \
         scaled_glyphs={} color_glyphs={} non_finite={}",
        id.name(),
        name,
        config.name,
        theme_name(dark),
        c.px,
        c.d1,
        c.d2,
        c.above,
        c.above_exact_tie,
        c.above_near_tie,
        c.largest,
        c.largest_off_tie,
        c.tie_px,
        ties,
        k.lines,
        k.scaled_glyphs,
        k.color_glyphs,
        k.non_finite
    )
}

/// Compares one frame, prints its line and adds it to `spread`.
fn measure_frame(job: Job, frame: &MetalFrame<'_>, spread: &mut Spread) {
    let surface = Size {
        w: frame.reference.width,
        h: frame.reference.height,
    };
    let mask = tie_mask(frame.scene, surface);
    let counts = frame_counts(frame.reference, frame.metal, &mask);
    let found = classes(frame.scene);
    println!(
        "{}",
        frame_line(job, frame.frame.name, &counts, &found, mask.tied_edges)
    );
    spread.frames += 1;
    spread.above += u64::from(counts.above > 0);
    spread.above_off_tie += u64::from(counts.above_off_tie > 0);
    spread.with_tie_or_non_finite += u64::from(mask.tied_edges > 0 || found.non_finite > 0);
}

/// The line of one job: names and times only.
fn job_line(job: Job, t: &JobTimes) -> String {
    let (id, config, dark) = job;
    format!(
        "metal job | {} | {} | {} | open_ms={} reference_ms={} metal_ms={} compare_ms={}",
        id.name(),
        config.name,
        theme_name(dark),
        t.open.as_millis(),
        t.reference.as_millis(),
        t.metal.as_millis(),
        t.compare.as_millis()
    )
}

/// Draws the whole scene set on Metal and the reference, and prints what differs, by frame and
/// by job. It holds no frame to a bound: only a draw error fails it.
#[test]
#[ignore = "a measurement, run by hand"]
fn metal_spread_by_scene() -> Result<(), RenderError> {
    let started = Instant::now();
    let mut spread = Spread::default();
    for job in scene_jobs() {
        let (id, config, dark) = job;
        let Some(times) = draw_job(id, config, dark, |frame| {
            measure_frame(job, &frame, &mut spread);
        })?
        else {
            return Ok(());
        };
        println!("{}", job_line(job, &times));
    }
    println!(
        "metal total | frames={} frames_above={} frames_above_off_tie={} frames_with_a_tie_or_non_finite={} wall_ms={}",
        spread.frames,
        spread.above,
        spread.above_off_tie,
        spread.with_tie_or_non_finite,
        started.elapsed().as_millis()
    );
    Ok(())
}

/// The frames of one phone size in both themes hold the maintainer's bound (2026-12-07): no
/// pixel more than [`MAX_METAL_CHANNEL_DELTA`] levels from the CPU reference in any channel, on
/// every frame, with no exclusion. The Poco X8 Pro is the size because it holds the worst cases
/// the measurement found: a frame of every scene with a tied edge at some size (S2 "scrolled"
/// and "scrolled 1 px down" are tied on the Poco only, S8 "settled" on both sizes) and the one
/// frame with both a tie and a 2-level pixel. Both themes run because every 2-level frame is in
/// the dark theme.
#[test]
fn poco_frames_stay_within_the_metal_bound() -> Result<(), RenderError> {
    let poco: Vec<Job> = scene_jobs()
        .into_iter()
        .filter(|&(_, config, _)| config == Config::POCO)
        .collect();
    // Every scene in both themes: a filter that drops one must not pass as a smaller run.
    assert_eq!(poco.len(), SceneId::ALL.len() * 2);
    if let Some(run) = check_bound(poco)? {
        assert_bound_run(&run);
    }
    Ok(())
}

/// The whole scene set holds the same bound. Run by hand and when Metal code changes:
/// `CARGO_INCREMENTAL=0 cargo test -p framebind-gallery every_frame_stays_within_the_metal_bound -- --ignored`.
#[test]
#[ignore = "the whole scene set on Metal, about 30 s; run by hand and when Metal code changes"]
fn every_frame_stays_within_the_metal_bound() -> Result<(), RenderError> {
    if let Some(run) = check_bound(scene_jobs())? {
        assert_bound_run(&run);
    }
    Ok(())
}

const SURFACE: Size = Size { w: 16, h: 16 };

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn quad(bounds: Rect) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill: Rgba(255, 0, 0, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

fn shadow(bounds: Rect, blur: f32) -> Shadow {
    Shadow {
        bounds,
        radius: 0.0,
        blur,
        color: Rgba(0, 0, 0, 255),
    }
}

fn glyph(bounds: Rect, uv: Rect) -> Glyph {
    Glyph {
        bounds,
        uv,
        color: Rgba(255, 255, 255, 255),
    }
}

/// The marked pixels as `(column, row, bits)`, in row order.
fn marked(mask: &TieMask) -> Vec<(u32, u32, u8)> {
    let width = mask.width as usize;
    let at = |i: usize| {
        (
            u32::try_from(i % width).unwrap(),
            u32::try_from(i / width).unwrap(),
        )
    };
    let marks = mask.marks.iter().enumerate();
    marks
        .filter(|(_, bits)| **bits != 0)
        .map(|(i, bits)| (at(i).0, at(i).1, *bits))
        .collect()
}

/// `bits` on `column` over `rows`.
fn column(column: u32, rows: Range<u32>, bits: u8) -> Vec<(u32, u32, u8)> {
    rows.map(|row| (column, row, bits)).collect()
}

/// `bits` on `row` over `columns`.
fn row(row: u32, columns: Range<u32>, bits: u8) -> Vec<(u32, u32, u8)> {
    columns.map(|column| (column, row, bits)).collect()
}

#[test]
fn exact_and_near_ties_are_told_apart() {
    assert_eq!(edge_tie(10.5), Some(Tie::Exact));
    assert_eq!(edge_tie(10.5 + 1.0 / 512.0), Some(Tie::Near));
    assert_eq!(edge_tie(10.5 - 1.0 / 256.0), Some(Tie::Near));
    assert_eq!(edge_tie(10.5 + 1.0 / 128.0), None);
    assert_eq!(edge_tie(10.0), None);
}

#[test]
fn a_tied_edge_marks_a_column_span() {
    let mut scene = Scene::default();
    scene.push_quad(quad(rect(10.5, 4.0, 3.25, 4.0)));
    let mask = tie_mask(&scene, SURFACE);
    assert_eq!(marked(&mask), column(10, 4..8, EXACT));
    assert_eq!(mask.tied_edges, 1);
}

#[test]
fn a_tied_edge_marks_a_row_span() {
    let mut scene = Scene::default();
    scene.push_quad(quad(rect(2.0, 6.5, 5.0, 3.0)));
    let mask = tie_mask(&scene, SURFACE);
    let mut expected = row(6, 2..7, EXACT);
    expected.extend(row(9, 2..7, EXACT));
    assert_eq!(marked(&mask), expected);
    assert_eq!(mask.tied_edges, 2);
}

#[test]
fn shadows_are_masked_at_their_drawn_edges() {
    let surface = Size { w: 32, h: 32 };
    // Blur 2 reaches 6 px: the drawn left edge is 10.5. The other drawn edges (y 2, 17,
    // x 26.75) are no ties.
    let mut scene = Scene::default();
    scene.push_shadow(shadow(rect(16.5, 8.0, 4.25, 3.0), 2.0));
    let mask = tie_mask(&scene, surface);
    assert_eq!(marked(&mask), column(10, 2..17, EXACT));
    assert_eq!(mask.tied_edges, 1);
    // The bounds' own left edge, 10.5, is no tie once the reach of 3.75 px is added (6.75).
    let mut scene = Scene::default();
    scene.push_shadow(shadow(rect(10.5, 8.0, 4.0, 3.0), 1.25));
    let mask = tie_mask(&scene, surface);
    assert_eq!(marked(&mask), []);
    assert_eq!(mask.tied_edges, 0);
    // A negative blur grows nothing.
    let mut scene = Scene::default();
    scene.push_shadow(shadow(rect(10.5, 8.0, 4.25, 3.25), -2.0));
    let mask = tie_mask(&scene, surface);
    assert_eq!(marked(&mask), column(10, 8..11, EXACT));
}

#[test]
fn glyphs_are_masked_at_their_bounds() {
    let mut scene = Scene::default();
    let uv = rect(0.0, 0.0, 3.25, 4.0);
    scene.push_glyph(glyph(rect(10.5, 4.0, 3.25, 4.0), uv));
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(20.5, 4.0, 3.25, 4.0),
        uv,
        opacity: 255,
    });
    let mask = tie_mask(&scene, Size { w: 32, h: 32 });
    let mut expected = column(10, 4..8, EXACT);
    expected.extend(column(20, 4..8, EXACT));
    let mut found = marked(&mask);
    found.sort_by_key(|&(column, row, _)| (column, row));
    assert_eq!(found, expected);
    assert_eq!(mask.tied_edges, 2);
}

#[test]
fn a_near_tie_has_its_own_bit() {
    let mut scene = Scene::default();
    scene.push_quad(quad(rect(10.5 + 1.0 / 512.0, 4.0, 3.25, 4.0)));
    let mask = tie_mask(&scene, SURFACE);
    assert_eq!(marked(&mask), column(10, 4..8, NEAR));
}

#[test]
fn non_finite_edges_mark_nothing() {
    for edge in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(edge_tie(edge), None);
    }
    let rects = [
        [f32::NAN, 2.0, 4.0, 4.0],
        [0.5, f32::NAN, 4.0, 4.0],
        [0.5, 2.0, f32::INFINITY, 4.0],
        [0.5, 2.0, 4.0, f32::NAN],
        [f32::MAX, 2.0, f32::MAX, 4.0],
    ];
    for rect in rects {
        let mut mask = TieMask::new(SURFACE);
        mark_rect(&mut mask, rect);
        assert_eq!(marked(&mask), [], "a non-finite rectangle marks nothing");
        assert_eq!(mask.tied_edges, 0);
    }
}

#[test]
fn edges_off_the_surface_mark_nothing() {
    let off = [
        [-3.5, 4.0, 2.25, 3.0],
        [20.5, 4.0, 2.25, 3.0],
        [2.0, 40.5, 3.0, 2.25],
        [1.0e30, 1.0e30, 1.0, 1.0],
    ];
    for rect in off {
        let mut mask = TieMask::new(SURFACE);
        mark_rect(&mut mask, rect);
        assert_eq!(marked(&mask), [], "an edge off the surface marks nothing");
    }
    // The tied edge counts although it is off the surface.
    let mut mask = TieMask::new(SURFACE);
    mark_rect(&mut mask, [-3.5, 4.0, 2.25, 3.0]);
    assert_eq!(mask.tied_edges, 1);
    let mut mask = TieMask::new(SURFACE);
    mark_rect(&mut mask, [-4.0, -2.0, 14.5, 6.0]);
    assert_eq!(marked(&mask), column(10, 0..4, EXACT));
}

/// `image` with `by` levels added to the green channel of pixel `index`.
fn raise(image: &mut Image, index: usize, by: u8) {
    image.pixels[index * 4 + 1] += by;
}

#[test]
fn frame_counts_split_by_the_mask() {
    let reference = blank_image(4, 4);
    let mut metal = reference.clone();
    for (index, by) in [(0, 1), (1, 2), (2, 5), (3, 9), (4, 6)] {
        raise(&mut metal, index, by);
    }
    let mut mask = TieMask::new(Size { w: 4, h: 4 });
    mask.marks[2] = EXACT;
    mask.marks[3] = NEAR;
    mask.marks[5] = EXACT;
    let counts = frame_counts(&reference, &metal, &mask);
    assert_eq!(counts.px, 16);
    assert_eq!(counts.d1, 5);
    assert_eq!(counts.d2, 4);
    assert_eq!(counts.above, 3);
    assert_eq!(counts.above_exact_tie, 1);
    assert_eq!(counts.above_near_tie, 1);
    assert_eq!(counts.above_off_tie, 1);
    assert_eq!(counts.largest, 9);
    assert_eq!(counts.largest_off_tie, 6);
    assert_eq!(counts.tie_px, 3);
}

#[test]
fn a_pixel_with_both_kinds_counts_in_both() {
    let reference = blank_image(4, 4);
    let mut metal = reference.clone();
    raise(&mut metal, 6, 7);
    let mut mask = TieMask::new(Size { w: 4, h: 4 });
    mask.marks[6] = EXACT | NEAR;
    let counts = frame_counts(&reference, &metal, &mask);
    assert_eq!(
        (
            counts.above_exact_tie,
            counts.above_near_tie,
            counts.above_off_tie
        ),
        (1, 1, 0)
    );
    assert_eq!(
        (counts.largest, counts.largest_off_tie, counts.tie_px),
        (7, 0, 1)
    );
}

#[test]
#[should_panic(expected = "different sizes")]
fn frame_counts_refuse_another_shape_of_equal_bytes() {
    let mask = TieMask::new(Size { w: 4, h: 4 });
    frame_counts(&blank_image(4, 4), &blank_image(8, 2), &mask);
}

#[test]
#[should_panic(expected = "different lengths")]
fn frame_counts_refuse_another_pixel_count() {
    let reference = blank_image(4, 4);
    let mut metal = reference.clone();
    metal.pixels.truncate(32);
    frame_counts(&reference, &metal, &TieMask::new(Size { w: 4, h: 4 }));
}

#[test]
#[should_panic(expected = "not whole pixels")]
fn frame_counts_refuse_a_part_of_a_pixel() {
    let (mut reference, mut metal) = (blank_image(4, 4), blank_image(4, 4));
    reference.pixels.truncate(6);
    metal.pixels.truncate(6);
    frame_counts(&reference, &metal, &TieMask::new(Size { w: 4, h: 4 }));
}

#[test]
#[should_panic(expected = "the mask")]
fn frame_counts_refuse_a_mask_of_another_shape() {
    let mask = TieMask::new(Size { w: 8, h: 2 });
    frame_counts(&blank_image(4, 4), &blank_image(4, 4), &mask);
}

#[test]
fn classes_count_lines_and_glyph_kinds() {
    let mut scene = Scene::default();
    scene.push_line(framebind_render::scene::Line {
        from: [1.0, 1.0],
        to: [9.0, 1.0],
        width: 2.0,
        color: Rgba(255, 255, 255, 255),
    });
    let source = rect(0.0, 0.0, 6.0, 8.0);
    scene.push_glyph(glyph(rect(2.0, 3.0, 6.0, 8.0), source));
    scene.push_glyph(glyph(rect(2.0, 13.0, 12.0, 16.0), source));
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(20.0, 3.0, 6.0, 8.0),
        uv: source,
        opacity: 255,
    });
    let found = classes(&scene);
    assert_eq!(found.lines, 1);
    assert_eq!(found.scaled_glyphs, 1);
    assert_eq!(found.color_glyphs, 1);
    assert_eq!(found.non_finite, 0);
}

#[test]
fn a_scaled_colour_glyph_is_counted_as_scaled() {
    let mut scene = Scene::default();
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(20.0, 3.0, 12.0, 8.0),
        uv: rect(0.0, 0.0, 6.0, 8.0),
        opacity: 255,
    });
    let found = classes(&scene);
    assert_eq!((found.scaled_glyphs, found.color_glyphs), (1, 1));
}

#[test]
fn classes_count_non_finite_instances() {
    // `push_glyph` and `push_color_glyph` look at the bounds only, so a NaN in the source
    // rectangle reaches the instance, and so does an infinite border width.
    let mut scene = Scene::default();
    let uv = rect(f32::NAN, 0.0, 6.0, 8.0);
    scene.push_glyph(glyph(rect(2.0, 3.0, 6.0, 8.0), uv));
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(20.0, 3.0, 6.0, 8.0),
        uv,
        opacity: 255,
    });
    let mut wide = quad(rect(2.0, 20.0, 6.0, 8.0));
    wide.border_width = f32::INFINITY;
    scene.push_quad(wide);
    scene.push_quad(quad(rect(12.0, 20.0, 6.0, 8.0)));
    let data = testing::instances(&scene);
    assert_eq!(
        data.glyphs.len() + data.color_glyphs.len() + data.quads.len(),
        4
    );
    assert_eq!(classes(&scene).non_finite, 3);
}

#[test]
fn non_finite_values_are_counted() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(any_non_finite(&[1.0, bad, 2.0]));
    }
    assert!(!any_non_finite(&[0.0, -0.0, 1.5, f32::MAX, f32::MIN]));
    assert!(!any_non_finite(&[]));
}

#[test]
fn the_jobs_are_the_scene_set_in_order() {
    let jobs = scene_jobs();
    assert_eq!(jobs.len(), 88);
    assert_eq!(jobs[0], (SceneId::ALL[0], Config::ALL[0], false));
    assert_eq!(jobs[1], (SceneId::ALL[0], Config::ALL[0], true));
    assert_eq!(jobs[2], (SceneId::ALL[0], Config::ALL[1], false));
    assert_eq!(jobs[87], (SceneId::ALL[21], Config::ALL[1], true));
}

/// `image` with `by` levels added to one channel of the first pixel.
fn raised(image: &Image, by: u8) -> Image {
    let mut changed = image.clone();
    raise(&mut changed, 0, by);
    changed
}

#[test]
fn the_bound_allows_four_levels_not_five() {
    // The literals are the maintainer's bound; the twin of the constant is
    // `MAX_METAL_CHANNEL_DELTA` in `framebind-render`'s `src/metal/tests/mod.rs`, and the two change
    // together.
    let reference = blank_image(4, 4);
    assert!(within_bound(&reference, &reference));
    assert!(within_bound(&reference, &raised(&reference, 4)));
    assert!(!within_bound(&reference, &raised(&reference, 5)));
    assert!(!within_bound(&raised(&reference, 5), &reference));
    assert!(within_bound(&raised(&reference, 4), &reference));
    let mut many = reference.clone();
    for index in 0..16 {
        raise(&mut many, index, 4);
    }
    assert!(within_bound(&reference, &many));
}

#[test]
#[should_panic(expected = "different sizes")]
fn the_bound_refuses_another_shape_of_equal_bytes() {
    within_bound(&blank_image(4, 4), &blank_image(8, 2));
}

#[test]
fn a_failing_frame_reports_its_counts() {
    let scene = Scene::default();
    let reference = blank_image(4, 4);
    let job = (SceneId::ALL[0], Config::POCO, true);
    let frame = Frame {
        name: "probe",
        steps: &[],
        at_rest: true,
        timer: None,
    };
    let held = |metal| MetalFrame {
        frame: &frame,
        scene: &scene,
        reference: &reference,
        metal,
    };
    assert!(bound_failure(job, &held(&reference)).is_none());
    let four = raised(&reference, 4);
    assert!(bound_failure(job, &held(&four)).is_none());
    let six = raised(&reference, 6);
    let line = bound_failure(job, &held(&six)).expect("a 6-level pixel is outside the bound");
    let mask = tie_mask(&scene, Size { w: 4, h: 4 });
    let counts = frame_counts(&reference, &six, &mask);
    assert_eq!(
        (counts.above, counts.largest, counts.largest_off_tie),
        (1, 6, 6)
    );
    assert_eq!(
        line,
        frame_line(job, "probe", &counts, &classes(&scene), mask.tied_edges)
    );
}

#[test]
fn a_non_finite_scene_fails_the_bound() {
    let mut scene = Scene::default();
    let mut wide = quad(rect(2.0, 2.0, 6.0, 8.0));
    wide.border_width = f32::INFINITY;
    scene.push_quad(wide);
    let reference = blank_image(4, 4);
    let job = (SceneId::ALL[0], Config::POCO, false);
    let frame = Frame {
        name: "probe",
        steps: &[],
        at_rest: true,
        timer: None,
    };
    let held = MetalFrame {
        frame: &frame,
        scene: &scene,
        reference: &reference,
        metal: &reference,
    };
    let line = bound_failure(job, &held).expect("a non-finite instance fails equal images");
    let mask = tie_mask(&scene, Size { w: 4, h: 4 });
    let counts = frame_counts(&reference, &reference, &mask);
    let found = classes(&scene);
    assert_eq!(found.non_finite, 1);
    assert_eq!(
        line,
        frame_line(job, "probe", &counts, &found, mask.tied_edges)
    );
    assert!(line.contains("non_finite=1"));
}

#[test]
fn a_run_that_draws_too_few_frames_fails() {
    let run = |frames, expected, failures: &[&str]| BoundRun {
        frames,
        expected,
        failures: failures.iter().map(|line| (*line).to_owned()).collect(),
    };
    assert_bound_run(&run(86, 86, &[]));
    for bad in [
        run(0, 86, &[]),
        run(85, 86, &[]),
        run(0, 0, &[]),
        run(86, 86, &["one frame"]),
    ] {
        let result = std::panic::catch_unwind(|| assert_bound_run(&bad));
        assert!(result.is_err());
    }
}
