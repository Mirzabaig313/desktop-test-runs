//! The calibration scenes: each fills the surface with one class of pixels, laid out as its
//! builder says.

use framebind_core::Scene;
use framebind_core::testing;
use framebind_widgets::{TypeRole, default_theme};

use super::{at_every_config_and_theme, frames, named, visible};
use crate::scene_set::calibration::{GLYPH_ROW, LINE_SPACING_DP, ROUNDED_RADIUS_DP};
use crate::scene_set::{Calibration, Config, SceneId};

/// The calibration scene `c`'s one frame.
fn scene(c: Calibration, config: Config, dark: bool) -> Scene {
    let mut f = frames(SceneId::Calibration(c), config, dark);
    assert_eq!(f.len(), 1, "{c:?}");
    f.remove(0).1
}

/// `[shadows, glass, quads, pictures, lines, glyphs, colour glyphs]`, with every count above 0
/// read as 1.
fn kinds(scene: &Scene) -> [usize; 7] {
    scene.instance_counts().map(|n| n.min(1))
}

/// Whether the part of `b` inside `clip` is the whole `w` × `h` surface.
fn fills(b: [f32; 4], clip: [f32; 4], w: f32, h: f32) -> bool {
    visible(b, clip) == Some([0.0, 0.0, w, h])
}

fn check_quads(c: Calibration, scene: &Scene, config: Config) {
    let (w, h) = (config.width_px as f32, config.height_px as f32);
    assert_eq!(scene.instance_counts(), [0, 0, 1, 0, 0, 0, 0], "{c:?}");
    let q = testing::instances(scene).quads[0];
    assert!(fills(q.bounds, q.clip, w, h), "{c:?}: {q:?}");
    assert_eq!(q.fill[3], 1.0, "{c:?}: opaque");
    let radius = if c == Calibration::RoundedQuad {
        ROUNDED_RADIUS_DP * config.scale
    } else {
        0.0
    };
    assert_eq!(q.radii, [radius; 4], "{c:?}");
}

/// The line grid: 45° lines, one physical px wide, `LINE_SPACING_DP` apart, from the left of
/// the canvas less its height to its right edge. The painter cuts each line to the canvas, so
/// a line is told by where it crosses the top edge's line, `x - y` along it.
fn check_lines(scene: &Scene, config: Config) {
    let w = config.width_px as f32;
    let h = config.height_px as f32;
    assert_eq!(kinds(scene), [0, 0, 0, 0, 1, 0, 0]);
    let lines = testing::instances(scene).lines;
    let (w_dp, h_dp) = (w / config.scale, h / config.scale);
    let expected = ((w_dp + h_dp) / LINE_SPACING_DP).ceil() as usize;
    assert_eq!(lines.len(), expected, "lines at {}", config.name);
    for l in &lines {
        let [x0, y0, x1, y1] = l.points;
        assert!((x1 - x0 - (y1 - y0)).abs() < 0.01 && y1 > y0, "45°: {l:?}");
    }
    let crossing = |p: [f32; 4]| p[0] - p[1];
    let step = LINE_SPACING_DP * config.scale;
    for pair in lines.windows(2) {
        let dx = crossing(pair[1].points) - crossing(pair[0].points);
        assert!((dx - step).abs() < 0.01, "spacing {dx}, expected {step}");
    }
    let last = crossing(lines.last().expect("lines").points);
    assert!(
        last < w && last + step >= w,
        "the grid reaches the right edge: {last}"
    );
}

/// The glyph grid: one row of `GLYPH_ROW` per body line, every row cut at the same glyph by
/// the right edge, and as many rows as start inside the surface.
fn check_glyphs(scene: &Scene, config: Config) {
    let (w, h) = (config.width_px as f32, config.height_px as f32);
    assert_eq!(kinds(scene), [0, 0, 0, 0, 0, 1, 0]);
    let body = default_theme(false).type_scale.get(TypeRole::Body);
    let line_px = body.size * body.line_height * config.scale;
    let glyphs = testing::instances(scene).glyphs;
    let mut rows: Vec<(f32, usize)> = Vec::new();
    for g in &glyphs {
        match rows.last_mut() {
            Some((y, n)) if *y == g.bounds[1] => *n += 1,
            _ => rows.push((g.bounds[1], 1)),
        }
    }
    let first_y = rows[0].0;
    let expected_rows = (0..)
        .map(|k| first_y + k as f32 * line_px)
        .take_while(|y| *y < h)
        .count();
    assert_eq!(rows.len(), expected_rows, "rows at {}", config.name);
    for pair in rows.windows(2) {
        assert!((pair[1].0 - pair[0].0 - line_px).abs() < 1.0, "{rows:?}");
    }
    let per_row = rows[0].1;
    assert!(rows.iter().all(|r| r.1 == per_row), "{rows:?}");
    assert!(per_row < GLYPH_ROW.len(), "the right edge cuts the row");
    let right = glyphs
        .iter()
        .filter_map(|g| visible(g.bounds, g.clip))
        .map(|b| b[0] + b[2])
        .fold(0.0, f32::max);
    assert!(right > 0.95 * w, "the rows reach the right edge: {right}");
}

/// The scene's one glass surface: `w` by `h` dp with `radius`, in the middle of the window.
fn check_surface(scene: &Scene, [w, h, radius]: [f32; 3], config: Config) {
    let glass = testing::instances(scene).glass[0];
    let [x, y, width, height] = glass.bounds;
    let near = |a: f32, b: f32| (a - b).abs() < 1.0;
    assert!(
        near(width, w * config.scale) && near(height, h * config.scale),
        "{glass:?}"
    );
    assert!(near(glass.radii[0], radius * config.scale), "{glass:?}");
    assert!(
        near(x + width / 2.0, config.width_px as f32 / 2.0),
        "{glass:?}"
    );
    assert!(
        near(y + height / 2.0, config.height_px as f32 / 2.0),
        "{glass:?}"
    );
}

fn check_calibration(c: Calibration, config: Config, dark: bool) {
    let scene = scene(c, config, dark);
    let (w, h) = (config.width_px as f32, config.height_px as f32);
    let i = testing::instances(&scene);
    match c {
        Calibration::PlainQuad | Calibration::RoundedQuad => check_quads(c, &scene, config),
        Calibration::Shadow => {
            assert_eq!(scene.instance_counts(), [1, 0, 0, 0, 0, 0, 0]);
            assert_eq!(
                i.shadows[0].bounds,
                [0.0, 0.0, w, h],
                "it covers the surface"
            );
            assert_eq!(i.shadows[0].clip, [0.0, 0.0, w, h]);
        }
        Calibration::Glyphs => check_glyphs(&scene, config),
        Calibration::Lines => check_lines(&scene, config),
        // The one scene of two classes: its subject is the number of draws.
        Calibration::Batches => {
            assert_eq!(scene.instance_counts(), [0, 0, 200, 0, 200, 0, 0]);
            let tiny = |b: [f32; 4]| b[2] <= 1.0 && b[3] <= 1.0;
            assert!(i.quads.iter().all(|q| tiny(q.bounds)), "1 px quads");
            assert!(
                i.lines.iter().all(|l| {
                    let [x0, y0, x1, y1] = l.points;
                    (x1 - x0).abs() <= 1.0 && (y1 - y0).abs() <= 1.0 && l.half_width <= 0.5
                }),
                "1 px lines"
            );
            assert_eq!(
                scene.batches().len(),
                400,
                "200 layers of a quad and a line"
            );
        }
        Calibration::Empty => {
            assert_eq!(scene.instance_counts(), [0; 7]);
            assert!(scene.batches().is_empty());
        }
        // One glass surface with its shadow, over what its pass blurs.
        Calibration::Glass => {
            assert_eq!(scene.instance_counts(), [1, 1, 1 + 34 * 26 / 2, 0, 0, 0, 0]);
            check_surface(&scene, [200.0, 120.0, 24.0], config);
        }
        Calibration::GlassLens => {
            // Its 44 dp are under the size class's 62: the model casts no shadow there.
            assert_eq!(kinds(&scene), [0, 1, 0, 0, 1, 1, 0]);
            assert_eq!(i.lines.len(), 200, "the stripes");
            assert!(i.lines.iter().all(|l| (l.half_width - 0.5).abs() < 0.001));
            check_surface(&scene, [200.0, 44.0, 22.0], config);
        }
    }
}

#[test]
fn calibration_scenes_hold_one_class_each() {
    at_every_config_and_theme(|config, dark| {
        for c in Calibration::ALL {
            check_calibration(c, config, dark);
        }
    });
    // The frame is looked up by name like every other scene's.
    let f = frames(
        SceneId::Calibration(Calibration::Empty),
        Config::PIXEL_6,
        false,
    );
    assert!(named(&f, "full surface").is_empty());
}
