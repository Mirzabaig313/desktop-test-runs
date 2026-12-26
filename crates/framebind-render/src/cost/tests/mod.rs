use super::*;
use crate::alloc_count::heap_ops;
use crate::color::Rgba;
use crate::renderer_config::{RendererStage, StageChoice};
use crate::scene::{Clipped, ColorGlyph, Glyph, NO_CLIP, Quad, Shadow};
use crate::test_support::{line, mixed_batch, rect};

/// The meter's surface: a Pixel 6 at 1080 × 2400 px.
const SURFACE: Size = Size { w: 1080, h: 2400 };

fn plain(bounds: Rect, alpha: u8) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill: Rgba(200, 100, 50, alpha),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// A scene holding `q` under `clip` exactly as given: no cull on push, so the cost model's
/// own arithmetic decides every area.
fn holding(q: Quad, clip: Rect) -> Scene {
    let mut s = Scene::default();
    s.quads.push(Clipped {
        item: q,
        clip,
        darken: 0,
    });
    s
}

/// The area of every class a pixel is shaded in, as the meter's total sums it.
fn shaded(c: &FrameCost) -> f64 {
    [
        c.opaque_flat,
        c.blended_plain,
        c.rounded,
        c.shadow,
        c.glyph,
        c.color_glyph,
        c.line,
        c.picture,
    ]
    .iter()
    .map(|class| class.area_px)
    .sum()
}

fn assert_near(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-9, "{got} px², want {want}");
}

#[test]
fn a_quad_counts_its_area_inside_its_clip_and_the_surface() {
    // The meter's five clip cases, the same numbers.
    let bounds = rect(10.0, 20.0, 30.0, 40.0);
    for (clip, expected) in [
        (rect(0.0, 0.0, 100.0, 100.0), 1200.0),
        (rect(20.0, 30.0, 10.0, 20.0), 200.0),
        (rect(0.0, 0.0, 20.0, 30.0), 100.0),
        (rect(40.0, 20.0, 1.0, 40.0), 0.0),
        (rect(0.0, 0.0, 0.0, 0.0), 0.0),
    ] {
        let c = holding(plain(bounds, 255), clip).cost(SURFACE);
        assert_eq!(c.blended_plain.area_px, expected, "clip={clip:?}");
        assert_eq!(c.blended_plain.instances, 1);
    }
    // The meter's case over the surface's top-left corner: 600 px² on the surface, 375 of
    // them inside the clip.
    let c = holding(
        plain(rect(-10.0, -20.0, 30.0, 50.0), 255),
        rect(5.0, 5.0, 100.0, 100.0),
    )
    .cost(SURFACE);
    assert_eq!(c.blended_plain.area_px, 375.0);
    assert_eq!(c.blended_plain.area_px + c.outside_clip.area_px, 600.0);
    // Past a small surface's right and bottom edges, with no clip.
    let c = holding(plain(rect(10.0, 10.0, 30.0, 30.0), 255), NO_CLIP).cost(Size { w: 20, h: 25 });
    assert_eq!(c.blended_plain.area_px, 150.0);
    assert_eq!(c.surface_px, 500.0);
}

#[test]
fn a_plain_opaque_quad_is_blended_plain() {
    let c = holding(plain(rect(0.0, 0.0, 10.0, 10.0), 255), NO_CLIP).cost(SURFACE);
    assert_eq!(c.blended_plain.instances, 1);
    assert_eq!(c.rounded.instances, 0);
    // No interior is routed to an opaque path.
    assert_eq!(c.opaque_flat, ClassCost::default());
}

#[test]
fn a_translucent_plain_quad_is_blended_plain_too() {
    let c = holding(plain(rect(0.0, 0.0, 10.0, 10.0), 100), NO_CLIP).cost(SURFACE);
    assert_eq!((c.blended_plain.instances, c.rounded.instances), (1, 0));
    assert_eq!(c.blended_plain.area_px, 100.0);
}

#[test]
fn a_quad_with_a_radius_or_a_visible_border_is_rounded() {
    let base = plain(rect(0.0, 0.0, 10.0, 10.0), 255);
    let rounded = [
        Quad {
            radii: [0.0, 0.0, 3.0, 0.0],
            ..base
        },
        Quad {
            border_width: 1.0,
            border: Rgba(255, 0, 0, 255),
            ..base
        },
    ];
    for (i, q) in rounded.into_iter().enumerate() {
        let c = holding(q, NO_CLIP).cost(SURFACE);
        assert_eq!(
            (c.rounded.instances, c.blended_plain.instances),
            (1, 0),
            "case {i}"
        );
        assert_eq!(c.rounded.area_px, 100.0);
    }
    // A border of no width, or of a transparent colour, shows nothing of its own.
    let flat = [
        Quad {
            border_width: 0.0,
            border: Rgba(255, 0, 0, 255),
            ..base
        },
        Quad {
            border_width: 2.0,
            border: Rgba(255, 0, 0, 0),
            ..base
        },
    ];
    for (i, q) in flat.into_iter().enumerate() {
        let c = holding(q, NO_CLIP).cost(SURFACE);
        assert_eq!(
            (c.rounded.instances, c.blended_plain.instances),
            (0, 1),
            "case {i}"
        );
    }
}

#[test]
fn a_shadow_counts_its_blurred_extent() {
    // 30 × 40 with sigma 2: the blur reaches 6 px past every edge, 42 × 52 = 2,184 px²,
    // of which the clip keeps 10 × 20.
    let mut s = Scene::default();
    s.push_clip(rect(20.0, 30.0, 10.0, 20.0));
    s.push_shadow(Shadow {
        bounds: rect(10.0, 20.0, 30.0, 40.0),
        radius: 3.0,
        blur: 2.0,
        color: Rgba(0, 0, 0, 100),
    });
    let c = s.cost(SURFACE);
    assert_eq!(c.shadow.instances, 1);
    assert_eq!(c.shadow.area_px, 200.0);
    assert_eq!(c.outside_clip.area_px, 2184.0 - 200.0);
    assert_eq!(c.outside_clip.instances, 1);
}

#[test]
fn glyphs_count_their_whole_rectangles_in_both_atlases() {
    // A 4 × 4 glyph of each atlas over the clip's top-left corner: 16 px² each, 4 inside.
    let bounds = rect(18.0, 28.0, 4.0, 4.0);
    let mut s = Scene::default();
    s.push_clip(rect(20.0, 30.0, 10.0, 20.0));
    s.push_glyph(Glyph {
        bounds,
        uv: bounds,
        color: Rgba(0, 0, 0, 255),
    });
    s.push_color_glyph(ColorGlyph {
        bounds,
        uv: bounds,
        opacity: 255,
    });
    let c = s.cost(SURFACE);
    assert_eq!((c.glyph.instances, c.glyph.area_px), (1, 4.0));
    assert_eq!((c.color_glyph.instances, c.color_glyph.area_px), (1, 4.0));
    assert_eq!(c.outside_clip.area_px, 2.0 * (16.0 - 4.0));
}

#[test]
fn an_axis_aligned_line_counts_its_feathered_rectangle() {
    // 4 px wide from (10, 10) to (30, 10): the shader's quad reaches the half-width plus the
    // 1 px feather pad past the segment on every side, x 7..33 and y 7..13.
    let mut s = Scene::default();
    s.push_line(line([10.0, 10.0], [30.0, 10.0], 4.0));
    let c = s.cost(SURFACE);
    assert_eq!(c.line.instances, 1);
    assert_near(c.line.area_px, 26.0 * 6.0);
    assert_eq!(c.outside_clip.instances, 0);
}

#[test]
fn a_diagonal_line_counts_its_rotated_rectangle_clipped_exactly() {
    // A 45° line from (20, 20) to (30, 30), length 10√2, width 2: half-width 1, pad 2, so
    // the shader's quad is the rectangle u in -2..10√2 + 2 along the segment and v in -2..2
    // across it, area 4 (10√2 + 4) = 40√2 + 16. Its axis-aligned box would be far larger.
    let quad_area = 40.0 * 2f64.sqrt() + 16.0;
    let mut s = Scene::default();
    s.push_line(line([20.0, 20.0], [30.0, 30.0], 2.0));
    let c = s.cost(SURFACE);
    assert_near(c.line.area_px, quad_area);

    // A clip whose right edge, x = 25, passes through the rectangle's centre (25, 25): the
    // rectangle is symmetric about its centre, so the clip keeps exactly half, 20√2 + 8.
    // The scene cuts the segment at the clip grown by its reach (2 px), so it is stored from
    // (20, 20) to (27, 27): its quad, 4 (7√2 + 4), still holds that half, and the rest of it,
    // 8√2 + 8, is rasterised outside the clip.
    let mut s = Scene::default();
    s.push_clip(rect(-100.0, -100.0, 125.0, 300.0));
    s.push_line(line([20.0, 20.0], [30.0, 30.0], 2.0));
    assert_eq!(
        (s.lines[0].item.from, s.lines[0].item.to),
        ([20.0; 2], [27.0; 2])
    );
    let c = s.cost(SURFACE);
    assert_near(c.line.area_px, quad_area / 2.0);
    assert_near(c.outside_clip.area_px, 8.0 * 2f64.sqrt() + 8.0);

    // The clip 18..32 on both axes cuts all four corners of the rectangle: an octagon. In
    // the rectangle's terms the rectangle is x + y in 40 - 2√2..60 + 2√2 and |y - x| <= 2√2.
    // The box's corners (18, 18) and (32, 32) lie past the ends, each cut by a right
    // triangle with legs 4 - 2√2; the corners (32, 18) and (18, 32) lie outside the band,
    // each cut by one with legs 14 - 2√2. Octagon: 196 - (4 - 2√2)² - (14 - 2√2)² =
    // 196 - (24 - 16√2) - (204 - 56√2) = 72√2 - 32.
    let mut s = Scene::default();
    s.push_clip(rect(18.0, 18.0, 14.0, 14.0));
    s.push_line(line([20.0, 20.0], [30.0, 30.0], 2.0));
    let c = s.cost(SURFACE);
    assert_near(c.line.area_px, 72.0 * 2f64.sqrt() - 32.0);
    assert_near(c.line.area_px + c.outside_clip.area_px, quad_area);
}

#[test]
fn outside_clip_is_the_raster_area_minus_the_clipped_area() {
    let c = holding(
        plain(rect(-10.0, -20.0, 30.0, 50.0), 255),
        rect(5.0, 5.0, 100.0, 100.0),
    )
    .cost(SURFACE);
    // 600 px² on the surface, 375 inside the clip.
    assert_eq!(c.outside_clip.area_px, 225.0);
    assert_eq!(c.outside_clip.instances, 1);
    // Off the surface is not rasterised, so it is not outside the clip either.
    let c = holding(plain(rect(-100.0, 0.0, 50.0, 10.0), 255), NO_CLIP).cost(SURFACE);
    assert_eq!(c.outside_clip, ClassCost::default());
}

#[test]
fn a_negative_size_quad_counts_the_area_it_draws() {
    // The rasteriser covers a negative width leftwards: 20..60 across, 0..50 down. (The
    // fragment shader then writes zero alpha there, as its rounded-rectangle distance with a
    // negative half size is positive; the cost model counts what is rasterised and shaded.)
    let c = holding(plain(rect(60.0, 0.0, -40.0, 50.0), 255), NO_CLIP).cost(SURFACE);
    assert_eq!(c.blended_plain.area_px, 2000.0);
    let c = holding(plain(rect(10.0, 60.0, 5.0, -40.0), 255), NO_CLIP).cost(SURFACE);
    assert_eq!(c.blended_plain.area_px, 200.0);
}

#[test]
fn nan_bounds_count_nothing_and_an_infinite_size_counts_its_clip() {
    for bounds in [
        rect(f32::NAN, 0.0, 10.0, 10.0),
        rect(0.0, 0.0, f32::NAN, 10.0),
        rect(f32::NEG_INFINITY, 0.0, f32::INFINITY, 10.0),
    ] {
        let c = holding(plain(bounds, 255), NO_CLIP).cost(SURFACE);
        assert_eq!(c.blended_plain.area_px, 0.0, "{bounds:?}");
        assert_eq!(c.outside_clip, ClassCost::default(), "{bounds:?}");
    }
    let clip = rect(10.0, 10.0, 20.0, 30.0);
    let c = holding(
        plain(rect(0.0, 0.0, f32::INFINITY, f32::INFINITY), 255),
        clip,
    )
    .cost(SURFACE);
    assert_eq!(c.blended_plain.area_px, 600.0);
    // The rest of the surface is rasterised and discarded.
    assert_eq!(c.outside_clip.area_px, c.surface_px - 600.0);
}

#[test]
fn batches_draws_and_clip_runs_match_the_scene() {
    let surface = Size { w: 100, h: 100 };
    let mut s = Scene::default();
    // Layer 1: three quads (clips A, A, B) and a glyph (clip B).
    s.push_clip(rect(0.0, 0.0, 50.0, 50.0));
    s.push_quad(plain(rect(0.0, 0.0, 10.0, 10.0), 255));
    s.push_quad(plain(rect(20.0, 0.0, 10.0, 10.0), 255));
    s.pop_clip();
    s.push_clip(rect(0.0, 0.0, 100.0, 100.0));
    s.push_quad(plain(rect(40.0, 40.0, 10.0, 10.0), 255));
    s.push_glyph(Glyph {
        bounds: rect(0.0, 0.0, 5.0, 5.0),
        uv: rect(0.0, 0.0, 5.0, 5.0),
        color: Rgba(0, 0, 0, 255),
    });
    // Over the glyph: layer 2, still clip B.
    s.push_quad(plain(rect(0.0, 0.0, 10.0, 10.0), 255));
    s.pop_clip();
    // A clip that differs from B but is B on this surface: the same run.
    s.push_clip(rect(-10.0, -10.0, 200.0, 200.0));
    s.push_quad(plain(rect(60.0, 60.0, 5.0, 5.0), 255));
    s.pop_clip();
    let c = s.cost(surface);
    assert_eq!(c.batches, s.batches().len());
    assert_eq!((c.batches, c.draws), (3, 3));
    // Batch 1: A, A | B; batch 2: B; batch 3: B, B.
    assert_eq!(c.clip_runs, 4);
    assert_eq!(c.instances, 6);
    assert_eq!(
        c.instance_bytes,
        5 * size_of::<QuadInstance>() as u64 + size_of::<GlyphInstance>() as u64
    );
}

#[test]
fn an_area_is_widened_before_its_edges_are_subtracted() {
    // From x = 0.25 to 2^25: 33,554,431.75 px wide. Subtracted in f32, where the step near
    // 2^25 is 2 px, the width would round to 33,554,432.
    let wide = Size {
        w: 40_000_000,
        h: 1,
    };
    let c = holding(plain(rect(0.25, 0.0, 33_554_432.0, 1.0), 255), NO_CLIP).cost(wide);
    assert_eq!(c.blended_plain.area_px, 33_554_431.75);
}

/// The gallery meter's `clipped_fixture`: one of each kind but lines, under one clip.
fn meter_fixture() -> Scene {
    let bounds = rect(10.0, 20.0, 30.0, 40.0);
    let glyph_bounds = rect(18.0, 28.0, 4.0, 4.0);
    let mut s = Scene::default();
    s.push_clip(rect(20.0, 30.0, 10.0, 20.0));
    s.push_shadow(Shadow {
        bounds,
        radius: 3.0,
        blur: 2.0,
        color: Rgba(0, 0, 0, 100),
    });
    s.push_quad(plain(bounds, 255));
    s.push_glyph(Glyph {
        bounds: glyph_bounds,
        uv: glyph_bounds,
        color: Rgba(0, 0, 0, 255),
    });
    s.push_color_glyph(ColorGlyph {
        bounds: glyph_bounds,
        uv: glyph_bounds,
        opacity: 255,
    });
    s
}

#[test]
fn the_meter_fixture_reads_the_meters_numbers() {
    let c = meter_fixture().cost(SURFACE);
    let per_kind = [
        c.shadow,
        ClassCost {
            instances: c.blended_plain.instances + c.rounded.instances,
            area_px: c.blended_plain.area_px + c.rounded.area_px,
        },
        c.line,
        c.glyph,
        c.color_glyph,
    ];
    assert_eq!(per_kind.map(|k| k.instances), [1, 1, 0, 1, 1]);
    assert_eq!(per_kind.map(|k| k.area_px), [200.0, 200.0, 0.0, 4.0, 4.0]);
    assert_eq!(shaded(&c), 408.0);
    // The meter's raster areas less its clipped ones: 2,184 + 1,200 + 16 + 16 - 408.
    assert_eq!(c.outside_clip.area_px, 3008.0);
    assert_eq!(c.instances, 4);
}

#[test]
fn cost_allocates_nothing() {
    let mut s = meter_fixture();
    s.push_line(line([20.0, 20.0], [30.0, 30.0], 2.0));
    s.new_layer();
    s.push_quad(Quad {
        radii: [4.0; 4],
        ..plain(rect(0.0, 0.0, 50.0, 50.0), 128)
    });
    assert_eq!(s.instance_counts(), [1, 0, 2, 0, 1, 1, 1]);
    let mut c = FrameCost::default();
    assert_eq!(heap_ops(|| c = s.cost(SURFACE)), 0);
    assert_eq!(c.instances, 6);
}

#[test]
fn class_costs_sum_and_overdraw_is_area_ratio() {
    let c = meter_fixture().cost(SURFACE);
    let classes = [
        c.opaque_flat,
        c.blended_plain,
        c.rounded,
        c.shadow,
        c.glyph,
        c.color_glyph,
        c.line,
    ];
    assert_eq!(
        classes.iter().map(|k| k.instances).sum::<usize>(),
        c.instances
    );
    assert_near(c.overdraw(), 408.0 / 2_592_000.0);
    // A line and a rounded quad too, so every class the walk fills is in the sum.
    let mut every_class = meter_fixture();
    every_class.push_line(line([20.0, 20.0], [30.0, 30.0], 2.0));
    every_class.push_quad(Quad {
        radii: [4.0; 4],
        ..plain(rect(0.0, 0.0, 50.0, 50.0), 128)
    });
    let c = every_class.cost(SURFACE);
    assert!(c.line.area_px > 0.0 && c.rounded.area_px > 0.0, "{c:?}");
    assert_near(c.overdraw() * c.surface_px, shaded(&c));
    // Two opaque quads over the whole surface shade it twice.
    let mut twice = Scene::default();
    for _ in 0..2 {
        twice.push_quad(plain(rect(0.0, 0.0, 1080.0, 2400.0), 255));
    }
    assert_near(twice.cost(SURFACE).overdraw(), 2.0);
    assert_eq!(Scene::default().cost(SURFACE).overdraw(), 0.0);
    let no_surface = Size { w: 0, h: 0 };
    assert_eq!(meter_fixture().cost(no_surface).overdraw(), 0.0);
}

#[test]
fn new_costs_are_empty_or_hold_their_arguments() {
    assert_eq!(FrameCost::new(), FrameCost::default());
    let class = ClassCost::new(3, 12.5);
    assert_eq!((class.instances, class.area_px), (3, 12.5));
    assert_eq!(ClassCost::new(0, 0.0), ClassCost::default());
}

/// Stage 1 as the backend draws it with stage 2 opted out: the clamped set needs the position
/// coordinates too.
const CLAMPED: RendererConfig = RendererConfig::new()
    .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
    .with_stage(RendererStage::ClampedClip, StageChoice::On)
    .with_stage(RendererStage::OpaquePath, StageChoice::Off);

/// One quad, shadow, glyph and colour glyph over `bounds`, each stored under `clip` as given.
fn one_of_each_cut_kind(bounds: Rect, clip: Rect) -> Scene {
    let mut s = Scene::default();
    s.quads.push(Clipped {
        item: plain(bounds, 255),
        clip,
        darken: 0,
    });
    s.shadows.push(Clipped {
        item: Shadow {
            bounds,
            radius: 0.0,
            blur: 0.0,
            color: Rgba(0, 0, 0, 100),
        },
        clip,
        darken: 0,
    });
    s.glyphs.push(Clipped {
        item: Glyph {
            bounds,
            uv: bounds,
            color: Rgba(0, 0, 0, 255),
        },
        clip,
        darken: 0,
    });
    s.color_glyphs.push(Clipped {
        item: ColorGlyph {
            bounds,
            uv: bounds,
            opacity: 255,
        },
        clip,
        darken: 0,
    });
    s
}

#[test]
fn clamping_removes_the_outside_clip_area() {
    // The clip 20.3 + 10.4 by 30 + 20 keeps the centres of columns 20 to 30 and rows 30 to 49
    // (`snap_clip`): 11 × 20 = 220 px², where the clip's own area is 208.
    let clip = rect(20.3, 30.0, 10.4, 20.0);
    let s = one_of_each_cut_kind(rect(0.0, 0.0, 100.0, 100.0), clip);
    let off = s.cost(SURFACE);
    assert!(off.outside_clip.area_px > 4.0 * 9_000.0, "{off:?}");
    let on = s.cost_for(SURFACE, &CLAMPED);
    for class in [on.blended_plain, on.shadow, on.glyph, on.color_glyph] {
        assert_eq!((class.instances, class.area_px), (1, 220.0), "{on:?}");
    }
    assert_eq!(on.outside_clip, ClassCost::default());
    // The same instances, bytes, batches and clip runs: only where the area is shaded moves.
    assert_eq!(
        (on.instances, on.instance_bytes, on.batches, on.clip_runs),
        (
            off.instances,
            off.instance_bytes,
            off.batches,
            off.clip_runs
        )
    );
    assert_eq!(on.draws, off.draws);
    // Everything the rasteriser shaded before is shaded now, less what the cut removed.
    let rasterised = |c: &FrameCost| shaded(c) + c.outside_clip.area_px;
    assert_near(rasterised(&off), 4.0 * 10_000.0);
    assert_eq!(rasterised(&on), 4.0 * 220.0);
}

#[test]
fn a_cut_instance_off_its_clip_shades_nothing() {
    // A quad over columns 40 to 49, a clip over columns 20 to 30: nothing is left of it, and
    // it is still an instance of the frame.
    let s = holding(
        plain(rect(40.0, 30.0, 10.0, 20.0), 255),
        rect(20.3, 30.0, 10.4, 20.0),
    );
    let on = s.cost_for(SURFACE, &CLAMPED);
    assert_eq!(
        (on.blended_plain.instances, on.blended_plain.area_px),
        (1, 0.0)
    );
    assert_eq!(on.outside_clip, ClassCost::default());
    assert_eq!(on.instances, 1);
}

#[test]
fn clamping_needs_position_coordinates_and_the_stage() {
    let s = one_of_each_cut_kind(rect(0.0, 0.0, 100.0, 100.0), rect(20.3, 30.0, 10.4, 20.0));
    let off = s.cost(SURFACE);
    // Stages 0b, 1 and 2 are on by default, so a new config clamps, and so does stage 1 alone.
    // The scene's quad shows 220 px² through its clip, under the 256 an interior needs, so stage
    // 2 cuts nothing here and `CLAMPED`, which opts stage 2 out, prices the same.
    assert_eq!(
        s.cost_for(SURFACE, &RendererConfig::new()),
        s.cost_for(SURFACE, &CLAMPED)
    );
    assert_ne!(s.cost_for(SURFACE, &RendererConfig::new()), off);
    let alone = RendererConfig::new().with_stage(RendererStage::ClampedClip, StageChoice::On);
    assert_eq!(s.cost_for(SURFACE, &alone), s.cost_for(SURFACE, &CLAMPED));
    assert_ne!(s.cost_for(SURFACE, &alone), off);
    // The backend ignores stage 1 while stage 0b is opted out, so the cost is the stage off.
    let opted_out = alone.with_stage(RendererStage::PositionCoordinates, StageChoice::Off);
    assert_eq!(s.cost_for(SURFACE, &opted_out), off);
    // Stage 0b alone, with stage 1 opted out, does not clamp.
    let position = RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::Off);
    assert_eq!(s.cost_for(SURFACE, &position), off);
    // Off is off, even beside stage 0b.
    let refused = CLAMPED.with_stage(RendererStage::ClampedClip, StageChoice::Off);
    assert_eq!(s.cost_for(SURFACE, &refused), off);
    assert_ne!(s.cost_for(SURFACE, &CLAMPED), off);
}

#[test]
fn crossing_lines_keep_their_outside_area() {
    // A 45 degree line cut through its middle by the clip's right edge, x = 25: it crosses
    // its clip, so it keeps the clip test and the area outside it.
    let l = line([20.0, 20.0], [30.0, 30.0], 2.0);
    let clip = rect(-100.0, -100.0, 125.0, 300.0);
    let mut crossing = Scene::default();
    crossing.lines.push(Clipped {
        item: l,
        clip,
        darken: 0,
    });
    let off = crossing.cost(SURFACE);
    assert!(off.outside_clip.area_px > 1.0, "{off:?}");
    assert_eq!(crossing.cost_for(SURFACE, &CLAMPED), off);
}

#[test]
fn an_inside_line_loses_its_outside_area() {
    // The quad is x 8 to 32, y 18 to 22: 96 px². The clip starts at x = 8.4, so the clip test
    // cuts 1.6 px² off it, but the snapped clip starts at column 8, holds the whole quad, and
    // the line draws with no test.
    let l = line([10.0, 20.0], [30.0, 20.0], 2.0);
    let mut s = Scene::default();
    s.lines.push(Clipped {
        item: l,
        clip: rect(8.4, 0.0, 40.0, 40.0),
        darken: 0,
    });
    let surface = Size { w: 64, h: 64 };
    let off = s.cost(surface);
    assert!(off.outside_clip.area_px > 1.0, "{off:?}");
    let on = s.cost_for(surface, &CLAMPED);
    assert_eq!((on.line.instances, on.line.area_px), (1, 96.0));
    assert_eq!(on.outside_clip, ClassCost::default());
}

#[test]
fn clamped_draws_count_the_line_runs() {
    // Inside, crossing, inside, inside, crossing: four runs, so four draws where the batch was
    // one.
    let surface = Size { w: 64, h: 64 };
    let s = mixed_batch();
    let off = s.cost(surface);
    assert_eq!((off.batches, off.draws), (1, 1));
    let on = s.cost_for(surface, &CLAMPED);
    assert_eq!((on.batches, on.draws), (1, 4));
    // Lines of one route are one run: every line here is inside its clip.
    let mut inside = Scene::default();
    inside.push_clip(rect(0.0, 0.0, 64.0, 64.0));
    inside.push_line(line([10.0, 10.0], [30.0, 10.0], 2.0));
    inside.push_line(line([10.0, 20.0], [30.0, 20.0], 2.0));
    assert_eq!(inside.cost_for(surface, &CLAMPED).draws, 1);
    // A batch of quads is not split.
    let quads = one_of_each_cut_kind(rect(0.0, 0.0, 10.0, 10.0), NO_CLIP);
    assert_eq!(
        quads.cost_for(surface, &CLAMPED).draws,
        quads.cost(surface).draws
    );
}

#[test]
fn a_kept_line_count_bounds_the_runs() {
    // The ring kept the first three lines (inside, crossing, inside): three runs. A dropped
    // line is not drawn, so it adds no run.
    let surface = Size { w: 64, h: 64 };
    let s = mixed_batch();
    let draws = |kept| {
        s.cost_routed(
            surface,
            ClipRouting::Clamped { kept_lines: kept },
            GlassForm::Fallback,
        )
        .draws
    };
    assert_eq!((draws(5), draws(3), draws(1), draws(0)), (4, 3, 1, 1));
    assert_eq!(draws(u32::MAX), s.cost_for(surface, &CLAMPED).draws);
}

#[test]
fn cost_for_allocates_nothing() {
    // The lines of the mixed batch, and one instance of each kind the clamped walk cuts to the
    // snapped clip, so `snap_clip` runs under the counter too.
    let mut s = mixed_batch();
    let cut = one_of_each_cut_kind(rect(0.0, 0.0, 60.0, 60.0), rect(10.3, 10.0, 20.4, 20.0));
    s.quads.extend(cut.quads);
    s.shadows.extend(cut.shadows);
    s.glyphs.extend(cut.glyphs);
    s.color_glyphs.extend(cut.color_glyphs);
    let surface = Size { w: 64, h: 64 };
    let mut c = FrameCost::default();
    assert_eq!(heap_ops(|| c = s.cost_for(surface, &CLAMPED)), 0);
    assert_eq!(c.instances, 9);
    assert!(
        c.blended_plain.area_px > 0.0 && c.line.instances == 5,
        "{c:?}"
    );
}

mod glass;
mod opaque;
mod picture;
