use super::*;
use crate::alloc_count::heap_ops;
use crate::color::Rgba;
use crate::damage::{DamageTracker, FrameFacts};
use crate::draw_plan::GlassForm;
use crate::geometry::Rect;
use crate::instances::{ColorGlyphInstance, LineInstance, OpaqueInstance, ShadowInstance};
use crate::pack::{
    OPAQUE_ARRAY, Packed, Ring, SplitFrame, pack_instances, pack_sequenced, pack_split, pack_with,
};
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{ColorGlyph, Glyph, Kind, Line, Quad, Scene, Shadow, kind_index};
use crate::test_support::rect;
use crate::testing::instances;
use crate::testing::reference::fuzz::{SURFACE, generate};
use crate::testing::reference::shaders::{quad_shade, quad_vs_main};
use crate::testing::reference::{ReferenceAtlases, Routing, covered_pixels, render_routed};

mod darken;
mod scaled;

const FILL: Rgba = Rgba(255, 255, 255, 255);
const NO_BORDER: Rgba = Rgba(0, 0, 0, 0);

/// A surface and a clip far larger than the 64 px fuzz surface, for the cases of the limit.
const WORLD: Size = Size {
    w: 20_000,
    h: 20_000,
};
const WORLD_CLIP: PixelRect = PixelRect {
    x: 0,
    y: 0,
    w: 20_000,
    h: 20_000,
};

fn px(x: u32, y: u32, w: u32, h: u32) -> PixelRect {
    PixelRect { x, y, w, h }
}

fn quad_of(bounds: Rect, radii: [f32; 4], border_width: f32, border: Rgba) -> Quad {
    Quad {
        bounds,
        radii,
        fill: FILL,
        border_width,
        border,
    }
}

/// The instance a scene makes of `quad`, with the scene's clip.
fn instance_of(quad: Quad) -> QuadInstance {
    let mut scene = Scene::default();
    scene.push_quad(quad);
    scene.quad_instances().next().expect("one quad was pushed")
}

fn plain(x: f32, y: f32, w: f32, h: f32) -> QuadInstance {
    instance_of(quad_of(rect(x, y, w, h), [0.0; 4], 0.0, NO_BORDER))
}

fn rounded(x: f32, y: f32, w: f32, h: f32, radii: [f32; 4]) -> QuadInstance {
    instance_of(quad_of(rect(x, y, w, h), radii, 0.0, NO_BORDER))
}

/// `quad` split on the 64 px fuzz surface with the clip the scene gave it.
fn split_on_surface(quad: &QuadInstance) -> Split {
    split_quad(quad, snap_clip(quad.clip, SURFACE), SURFACE)
}

fn holds(piece: PixelRect, x: u32, y: u32) -> bool {
    piece.columns().contains(&x) && piece.rows().contains(&y)
}

fn has_no_pieces(split: &Split) -> bool {
    split.interior.is_none() && split.strip_count == 0
}

/// Every piece of `split`: the interior, then the strips.
fn pieces(split: &Split) -> Vec<PixelRect> {
    split
        .interior
        .into_iter()
        .chain(split.strips().iter().copied())
        .collect()
}

/// The pixels the quad covers within its snapped clip, by the reference's coverage rule.
fn covered_pixels_of(quad: &QuadInstance) -> Vec<(u32, u32)> {
    let [x, y, w, h] = quad.bounds;
    let (columns, rows) = covered_pixels(rect(x, y, w, h), SURFACE);
    let clip = snap_clip(quad.clip, SURFACE);
    let mut covered = Vec::new();
    for row in rows.filter(|r| clip.rows().contains(r)) {
        for column in columns.clone().filter(|c| clip.columns().contains(c)) {
            covered.push((column, row));
        }
    }
    covered
}

/// The quads of the fuzzed scenes of seeds `0..seeds`, each with its seed and its snapped
/// clip.
fn fuzzed_quads(seeds: u64) -> Vec<(u64, QuadInstance, PixelRect)> {
    (0..seeds)
        .flat_map(|seed| {
            let quads = instances(&generate(seed, false).scene).quads;
            quads
                .into_iter()
                .map(move |q| (seed, q, snap_clip(q.clip, SURFACE)))
        })
        .collect()
}

#[test]
fn a_plain_opaque_quad_has_an_interior() {
    let split = split_on_surface(&plain(8.0, 8.0, 32.0, 24.0));
    // The margin keeps the pixels on a whole-pixel edge out: their distance is exactly -0.5.
    assert_eq!(split.interior, Some(px(9, 9, 30, 22)));
    assert_eq!(
        split.strips(),
        [
            px(7, 7, 34, 2),
            px(7, 31, 34, 2),
            px(7, 9, 2, 22),
            px(39, 9, 2, 22)
        ]
    );
}

#[test]
fn fractional_edges_go_to_the_strips() {
    // Columns 8..39 and rows 4..24 are covered; the left and top edges are partial. The
    // strips reach one pixel past them.
    let split = split_on_surface(&plain(8.5, 4.25, 31.0, 20.0));
    assert_eq!(split.interior, Some(px(9, 5, 30, 19)));
    assert_eq!(
        split.strips(),
        [
            px(7, 3, 33, 2),
            px(7, 24, 33, 1),
            px(7, 5, 2, 19),
            px(39, 5, 1, 19)
        ]
    );
}

#[test]
fn a_border_insets_the_interior() {
    let border = Rgba(1, 2, 3, 255);
    let bordered = |width| {
        let quad = quad_of(rect(10.0, 10.0, 40.0, 30.0), [0.0; 4], width, border);
        split_on_surface(&instance_of(quad))
    };
    assert_eq!(bordered(3.0).interior, Some(px(14, 14, 32, 22)));
    assert_eq!(bordered(0.0).interior, Some(px(11, 11, 38, 28)));
    // A negative width leaves `inner` at 1 wherever `outer` is 1, so it counts as 0.
    assert_eq!(bordered(-2.0).interior, Some(px(11, 11, 38, 28)));
}

#[test]
fn radii_pick_the_larger_band() {
    // A wide quad keeps the band that is tall and clear of the side corners.
    let wide = split_on_surface(&rounded(2.0, 2.0, 60.0, 30.0, [10.0; 4]));
    assert_eq!(wide.interior, Some(px(12, 3, 40, 28)));
    assert_eq!(
        wide.strips(),
        [
            px(1, 1, 62, 2),
            px(1, 31, 62, 2),
            px(1, 3, 11, 28),
            px(52, 3, 11, 28)
        ]
    );
    // A tall quad keeps the band that is wide and clear of the top and bottom corners.
    let tall = split_on_surface(&rounded(2.0, 2.0, 30.0, 60.0, [10.0; 4]));
    assert_eq!(tall.interior, Some(px(3, 12, 28, 40)));
}

#[test]
fn asymmetric_radii_use_the_largest() {
    let mixed = split_on_surface(&rounded(2.0, 2.0, 30.0, 60.0, [2.0, 0.0, 12.0, 4.0]));
    let largest = split_on_surface(&rounded(2.0, 2.0, 30.0, 60.0, [12.0; 4]));
    let smallest = split_on_surface(&rounded(2.0, 2.0, 30.0, 60.0, [2.0; 4]));
    assert_eq!(mixed.interior, largest.interior);
    assert_eq!(mixed.strips(), largest.strips());
    assert_ne!(mixed.interior, smallest.interior);
    // The shader limits a radius to half the shorter side: 15 here.
    let past_half = split_on_surface(&rounded(2.0, 2.0, 30.0, 60.0, [100.0; 4]));
    assert_eq!(past_half.interior, Some(px(3, 17, 28, 30)));
}

#[test]
fn translucent_quads_have_no_interior() {
    let mut quad = plain(8.0, 8.0, 32.0, 24.0);
    quad.fill[3] = 254.0 / 255.0;
    assert!(has_no_pieces(&split_on_surface(&quad)));

    let translucent_border = quad_of(
        rect(8.0, 8.0, 32.0, 24.0),
        [0.0; 4],
        2.0,
        Rgba(9, 9, 9, 254),
    );
    assert!(has_no_pieces(&split_on_surface(&instance_of(
        translucent_border
    ))));

    // Without a border width the border colour does not matter.
    let hidden_border = quad_of(rect(8.0, 8.0, 32.0, 24.0), [0.0; 4], 0.0, Rgba(9, 9, 9, 0));
    assert!(
        split_on_surface(&instance_of(hidden_border))
            .interior
            .is_some()
    );
}

#[test]
fn a_small_interior_is_dropped() {
    // 16 by 16 is 256 px, the least kept.
    let kept = split_on_surface(&plain(10.0, 10.0, 18.0, 18.0));
    assert_eq!(kept.interior, Some(px(11, 11, 16, 16)));
    // 16 by 15 is 240 px and 17 by 15 is 255 px: the quad draws whole.
    for (w, h) in [(18.0, 17.0), (19.0, 17.0)] {
        let split = split_on_surface(&plain(10.0, 10.0, w, h));
        assert!(has_no_pieces(&split), "{w} by {h}");
    }
    assert!(
        split_on_surface(&plain(10.0, 10.0, 19.0, 18.0))
            .interior
            .is_some()
    );
}

#[test]
fn coordinates_past_the_limit_have_no_interior() {
    let split = |x, y, w, h| split_quad(&plain(x, y, w, h), WORLD_CLIP, WORLD);
    // The right edge on the limit is allowed; one pixel past it is not.
    assert!(split(16_184.0, 100.0, 200.0, 200.0).interior.is_some());
    assert!(has_no_pieces(&split(16_185.0, 100.0, 200.0, 200.0)));
    assert!(split(100.0, 16_184.0, 200.0, 200.0).interior.is_some());
    assert!(has_no_pieces(&split(100.0, 16_185.0, 200.0, 200.0)));
    assert!(has_no_pieces(&split(-16_385.0, 100.0, 40_000.0, 200.0)));
    assert!(has_no_pieces(&split(100.0, -16_385.0, 200.0, 40_000.0)));
}

#[test]
fn negative_sizes_and_nan_have_no_interior() {
    let bordered = quad_of(
        rect(8.0, 8.0, 32.0, 24.0),
        [0.0; 4],
        2.0,
        Rgba(1, 2, 3, 255),
    );
    let bases = [plain(8.0, 8.0, 32.0, 24.0), instance_of(bordered)];
    // Each edit makes a quad with and without a border draw whole.
    let whole = |edit: &dyn Fn(&mut QuadInstance)| {
        bases.iter().all(|base| {
            let mut quad = *base;
            edit(&mut quad);
            has_no_pieces(&split_on_surface(&quad))
        })
    };
    assert!(whole(&|q| q.bounds[2] = -32.0));
    assert!(whole(&|q| q.bounds[3] = -24.0));
    assert!(whole(&|q| q.bounds[2] = 0.0));
    assert!(whole(&|q| q.bounds[0] = f32::NAN));
    assert!(whole(&|q| q.bounds[1] = f32::NAN));
    assert!(whole(&|q| q.bounds[2] = f32::NAN));
    assert!(whole(&|q| q.bounds[3] = f32::INFINITY));
    assert!(whole(&|q| q.radii[1] = f32::NAN));
    assert!(whole(&|q| q.radii[2] = -1.0));
    assert!(whole(&|q| q.border_width = f32::NAN));
    assert!(whole(&|q| q.border_width = f32::INFINITY));
    assert!(whole(&|q| q.fill[3] = f32::NAN));
}

#[test]
fn interiors_stay_inside_the_surface() {
    // A clip larger than the surface does not let the interior out of it.
    let overhang = split_quad(&plain(-10.0, -10.0, 100.0, 100.0), WORLD_CLIP, SURFACE);
    assert_eq!(overhang.interior, Some(px(0, 0, 64, 64)));
    assert_eq!(overhang.strip_count, 0);

    let corner = split_quad(&plain(40.5, 30.5, 60.0, 60.0), WORLD_CLIP, SURFACE);
    assert_eq!(corner.interior, Some(px(41, 31, 23, 33)));
    // The strips reach one pixel past the covered area on the open sides, not past the surface.
    assert_eq!(corner.strips(), [px(39, 29, 25, 2), px(39, 31, 2, 33)]);
    for piece in pieces(&corner) {
        assert!(piece.x + piece.w <= SURFACE.w && piece.y + piece.h <= SURFACE.h);
    }

    // Within the coordinate limit the interior fits `[u16; 4]`, whatever the surface.
    let far = split_quad(&plain(16_000.5, 16_000.5, 383.0, 383.0), WORLD_CLIP, WORLD);
    let interior = far.interior.expect("a far quad has an interior");
    for value in [interior.x, interior.y, interior.w, interior.h] {
        assert!(u16::try_from(value).is_ok(), "{interior:?}");
    }
    assert!(u16::try_from(interior.x + interior.w).is_ok());
    assert!(u16::try_from(interior.y + interior.h).is_ok());
}

#[test]
fn strips_reach_one_pixel_past_the_covered_area() {
    // The device snaps vertices to a sub-pixel grid, so a fractional edge just past a pixel
    // centre can cover that pixel. The strips reach one pixel out so the quad's own
    // geometry decides its edge pixels, where the clip allows.
    let quad = plain(8.0, 8.0, 32.0, 24.0);
    let open = split_quad(&quad, WORLD_CLIP, WORLD);
    assert_eq!(open.interior, Some(px(9, 9, 30, 22)));
    assert_eq!(
        open.strips(),
        [
            px(7, 7, 34, 2),
            px(7, 31, 34, 2),
            px(7, 9, 2, 22),
            px(39, 9, 2, 22)
        ]
    );
    // A clip on the covered area's left and top edges stops the growth there.
    let held = split_quad(&quad, px(8, 8, 40, 100), WORLD);
    assert_eq!(
        held.strips(),
        [
            px(8, 8, 33, 1),
            px(8, 31, 33, 2),
            px(8, 9, 1, 22),
            px(39, 9, 2, 22)
        ]
    );
    // The snap case: a top edge just past a pixel centre, which a device's sub-pixel grid
    // moves onto row 3's centre, so the quad draws row 3. The interior reaches the covered
    // area's top row here, and the strip above it is still made.
    let flush = split_quad(
        &plain(8.0, 3.5 + 1.0 / 1024.0, 32.0, 40.0),
        WORLD_CLIP,
        WORLD,
    );
    assert_eq!(flush.interior, Some(px(9, 4, 30, 39)));
    assert_eq!(flush.strips()[0], px(7, 3, 34, 1));
}

#[test]
fn strips_and_interior_tile_the_quad() {
    let (mut split_quads, mut most_strips) = (0, 0);
    let surface = px(0, 0, SURFACE.w, SURFACE.h);
    for (seed, quad, clip) in &fuzzed_quads(1_500) {
        let split = split_on_surface(quad);
        let Some(interior) = split.interior else {
            assert_eq!(split.strip_count, 0, "seed {seed}");
            continue;
        };
        split_quads += 1;
        most_strips = most_strips.max(split.strip_count);
        let (covered, pieces) = (covered_pixels_of(quad), pieces(&split));
        // The pieces tile the covered pixels: each is in exactly one piece.
        for &(x, y) in &covered {
            let owners = pieces.iter().filter(|p| holds(**p, x, y)).count();
            assert_eq!(owners, 1, "seed {seed}: pixel ({x}, {y})");
        }
        // The interior is covered, the pieces never overlap, and a strip stays inside the
        // snapped clip and the surface even where it reaches past the covered pixels.
        let interior_covered = covered.iter().filter(|(x, y)| holds(interior, *x, *y));
        assert_eq!(
            interior_covered.count() as u64,
            area(interior),
            "seed {seed}"
        );
        for (i, a) in pieces.iter().enumerate() {
            for b in &pieces[i + 1..] {
                assert_eq!(
                    intersect(*a, *b),
                    PixelRect::EMPTY,
                    "seed {seed}: {a:?} {b:?}"
                );
            }
        }
        let limit = intersect(*clip, surface);
        for strip in split.strips() {
            assert_eq!(intersect(*strip, limit), *strip, "seed {seed}: {strip:?}");
        }
    }
    // The run reaches what it claims: many split quads, and quads with all four strips.
    assert!(split_quads > 300, "{split_quads} split quads");
    assert_eq!(most_strips, 4);
}

/// The pixels of `scene` that were written, from a clear of transparent black.
fn written_pixels(scene: &Scene) -> Vec<bool> {
    let image = render_routed(
        scene,
        Rgba(0, 0, 0, 0),
        SURFACE,
        &ReferenceAtlases::new(),
        Routing::Clamped,
    )
    .image;
    image.pixels.chunks(4).map(|p| p != [0; 4]).collect()
}

#[test]
fn a_strip_clip_draws_only_the_strip() {
    let cases = [
        (rect(8.5, 4.25, 31.0, 20.0), None),
        (rect(8.25, 8.75, 40.5, 30.5), None),
        // Cut by its clip on the left and top: the strips lie inside the snapped clip.
        (
            rect(-5.5, -5.25, 40.0, 40.0),
            Some(rect(10.5, 10.5, 30.0, 30.0)),
        ),
    ];
    for (bounds, clip) in cases {
        let make_scene = |clip: Option<Rect>| {
            let mut scene = Scene::default();
            if let Some(clip) = clip {
                scene.push_clip(clip);
            }
            scene.push_quad(quad_of(bounds, [0.0; 4], 0.0, NO_BORDER));
            scene
        };
        let clip_rect = clip;
        let quad = make_scene(clip).quad_instances().next().expect("a quad");
        let split = split_on_surface(&quad);
        assert!(split.strip_count > 0, "{bounds:?} has strips");
        let clip = snap_clip(quad.clip, SURFACE);
        let covered = covered_pixels_of(&quad);
        let mut union = vec![false; (SURFACE.w * SURFACE.h) as usize];
        for strip in split.strips().iter().copied() {
            // A strip lies inside the quad's snapped clip, so its own clip field only narrows it.
            assert_eq!(intersect(strip, clip), strip, "{bounds:?} strip {strip:?}");
            let strip_rect = rect(
                strip.x as f32,
                strip.y as f32,
                strip.w as f32,
                strip.h as f32,
            );
            let drawn = written_pixels(&make_scene(Some(strip_rect)));
            for y in 0..SURFACE.h {
                for x in 0..SURFACE.w {
                    let at = (y * SURFACE.w + x) as usize;
                    // The quad's own coverage decides which pixels of the strip it draws.
                    let expected = holds(strip, x, y) && covered.contains(&(x, y));
                    assert_eq!(
                        drawn[at], expected,
                        "{bounds:?} strip {strip:?} at ({x}, {y})"
                    );
                    union[at] |= drawn[at];
                }
            }
            // The copied instance carries the strip's rectangle in its clip field.
            let piece = make_scene(Some(strip_rect))
                .quad_instances()
                .next()
                .expect("a quad");
            assert_eq!(strip_instance(&quad, strip).clip, piece.clip);
        }
        // The interior and the strips together draw what the whole quad draws.
        let interior = split.interior.expect("an interior");
        let whole = written_pixels(&make_scene(clip_rect));
        for y in 0..SURFACE.h {
            for x in 0..SURFACE.w {
                let at = (y * SURFACE.w + x) as usize;
                assert_eq!(
                    whole[at],
                    union[at] || holds(interior, x, y),
                    "{bounds:?} at ({x}, {y})"
                );
            }
        }
    }
}

/// The first interior pixel of `quad` whose coverage is not exactly full, and how many pixels
/// it checked. The probe has fill `(1, 0, 0, 0)` and border `(0, 1, 0, 0)`, so channel 0 of
/// the replica's output is `inner` and channel 1 is `outer - inner`.
fn check_full_coverage(quad: &QuadInstance, interior: PixelRect) -> Result<u64, (u32, u32)> {
    let mut probe = *quad;
    probe.fill = [1.0, 0.0, 0.0, 0.0];
    probe.border = [0.0, 1.0, 0.0, 0.0];
    let varying = quad_vs_main(&probe);
    let mut checked = 0;
    for y in interior.rows() {
        for x in interior.columns() {
            let local = varying.position_local([x as f32 + 0.5, y as f32 + 0.5]);
            let shade = quad_shade(&varying, local);
            if shade[0] != 1.0 || shade[1] != 0.0 {
                return Err((x, y));
            }
            checked += 1;
        }
    }
    Ok(checked)
}

#[test]
fn interior_pixels_have_full_coverage() {
    let mut checked = 0;
    for (seed, quad, clip) in &fuzzed_quads(3_000) {
        let Some(interior) = split_quad(quad, *clip, SURFACE).interior else {
            continue;
        };
        match check_full_coverage(quad, interior) {
            Ok(count) => checked += count,
            Err((x, y)) => panic!("seed {seed} ({quad:?}): pixel ({x}, {y}) is partial"),
        }
    }
    assert!(checked > 100_000, "{checked} interior pixels checked");

    // The far end of the coordinate range, where an `f32` resolves the least.
    let far = PixelRect {
        x: 0,
        y: 0,
        w: 16_384,
        h: 16_384,
    };
    let size = Size {
        w: 16_384,
        h: 16_384,
    };
    for (x, w) in [(8_191.75, 120.37), (16_000.3, 283.6), (16_234.15, 149.5)] {
        for (y, h) in [(100.7, 40.5), (16_000.3, 90.9), (16_300.1, 83.6)] {
            for (radius, border) in [(0.0, 0.0), (6.5, 0.0), (0.0, 2.25), (9.0, 3.5)] {
                let quad = instance_of(quad_of(rect(x, y, w, h), [radius; 4], border, FILL));
                let interior = split_quad(&quad, far, size).interior.expect("far interior");
                if let Err((px, py)) = check_full_coverage(&quad, interior) {
                    panic!("far quad ({x}, {y}, {w}, {h}) pixel ({px}, {py}) is partial");
                }
            }
        }
    }
}

/// Corner radii for the bound test, from just over half a pixel to past what the quads hold.
const BOUND_RADII: [f32; 12] = [
    0.6, 0.9, 1.1, 1.4, 1.7, 2.3, 3.1, 4.5, 7.2, 10.0, 14.0, 20.0,
];

#[test]
fn band_edges_on_the_bound_stay_full() {
    let margin = INTERIOR_MARGIN_PX;
    let (mut with_interior, mut checked) = (0, 0);
    for base in [4.0_f32, 8_000.0, 16_000.0] {
        for border in [0.0_f32, 0.5, 1.25, 3.0] {
            let thin = 2.5 + 2.0 * border;
            for (width, height) in [(60.0, 100.0), (100.0, 60.0), (300.0, thin), (thin, 300.0)] {
                for radius in BOUND_RADII {
                    // The radius the shader uses, and the inset of the band beside the corners.
                    let used = radius.min(width.min(height) / 2.0);
                    let beside = border.max(used - 0.5);
                    // The first interior pixel sits on the bound on both axes: the narrow inset
                    // on one, the wide inset on the other, and then the other way round.
                    for (inset_x, inset_y) in [(border, beside), (beside, border)] {
                        let (x, y) = (base - margin - inset_x, base - margin - inset_y);
                        let quad = instance_of(quad_of(
                            rect(x, y, width, height),
                            [radius; 4],
                            border,
                            FILL,
                        ));
                        let Some(interior) = split_quad(&quad, WORLD_CLIP, WORLD).interior else {
                            continue;
                        };
                        with_interior += 1;
                        match check_full_coverage(&quad, interior) {
                            Ok(count) => checked += count,
                            Err(at) => panic!("{quad:?}: pixel {at:?} is partial"),
                        }
                    }
                }
            }
        }
    }
    assert!(with_interior > 600, "{with_interior} quads had an interior");
    assert!(checked > 1_000_000, "{checked} interior pixels checked");
}

#[test]
fn splitting_allocates_nothing() {
    let cases = fuzzed_quads(200);
    let mut split_count = 0;
    let ops = heap_ops(|| {
        for (_, quad, clip) in &cases {
            let split = std::hint::black_box(split_quad(quad, *clip, SURFACE));
            split_count += usize::from(split.interior.is_some());
        }
    });
    assert_eq!(ops, 0);
    assert!(split_count > 20, "{split_count} quads were split");
}

// Sequence numbers and the depth convention.

const RING_BYTES: u64 = 1 << 16;

/// A scene whose draw order is not its per-kind order, with batches of more than one
/// instance: two shadows, quad A and a line over it, then quads B and C, B over the line, which
/// starts a new layer, then a glyph and a colour glyph. The draw order is
/// `shadow shadow, A, line | B C, glyph, colour glyph`: the numbered instances are 1 to 6 and 8,
/// and the glyph batch takes 7 from the push constants.
fn layered_scene() -> Scene {
    let mut s = Scene::default();
    for x in [8.0, 120.0] {
        s.push_shadow(Shadow {
            bounds: rect(x, 8.0, 100.0, 40.0),
            radius: 4.0,
            blur: 3.0,
            color: FILL,
        });
    }
    s.push_quad(quad_of(
        rect(10.0, 10.0, 100.0, 40.0),
        [0.0; 4],
        0.0,
        NO_BORDER,
    ));
    s.push_line(Line {
        from: [10.0, 30.0],
        to: [100.0, 30.0],
        width: 2.0,
        color: FILL,
    });
    for x in [40.0, 300.0] {
        s.push_quad(quad_of(rect(x, 20.0, 40.0, 20.0), [0.0; 4], 0.0, NO_BORDER));
    }
    s.push_glyph(Glyph {
        bounds: rect(200.0, 200.0, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        color: FILL,
    });
    s.push_color_glyph(ColorGlyph {
        bounds: rect(250.0, 250.0, 14.0, 14.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 200,
    });
    s
}

/// `scene` packed with numbers into a byte image of the whole ring.
fn pack_numbered(scene: &Scene) -> (Packed, Vec<u8>) {
    let ring = Ring::new(RING_BYTES, 2);
    let mut bytes = vec![0u8; RING_BYTES as usize];
    let packed = pack_sequenced(&ring, 0, (scene, GlassForm::Fallback), None, |at, data| {
        bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    });
    (packed, bytes)
}

/// Instance `i` of `array` as the GPU reads it.
fn read_instance<T: bytemuck::Pod>(bytes: &[u8], array: (u64, u32), i: u32) -> T {
    let at = array.0 as usize + i as usize * size_of::<T>();
    bytemuck::pod_read_unaligned(&bytes[at..at + size_of::<T>()])
}

/// The number written into instance `i` of `kind`'s array; `None` for a glyph, which has none.
fn number_of(kind: Kind, packed: &Packed, bytes: &[u8], i: u32) -> Option<u32> {
    let array = packed.arrays[kind_index(kind)];
    match kind {
        Kind::Shadow => Some(read_instance::<ShadowInstance>(bytes, array, i).sequence),
        // A glass surface is packed as its fallback quad.
        Kind::Quad | Kind::Glass => Some(read_instance::<QuadInstance>(bytes, array, i).sequence),
        Kind::Line => Some(read_instance::<LineInstance>(bytes, array, i).sequence),
        Kind::ColorGlyph => Some(read_instance::<ColorGlyphInstance>(bytes, array, i).sequence),
        _ => None,
    }
}

/// Every written number, in the scene's draw order.
fn numbers_in_draw_order(scene: &Scene, packed: &Packed, bytes: &[u8]) -> Vec<u32> {
    let mut numbers = Vec::new();
    for batch in scene.batches() {
        for i in batch.range {
            numbers.extend(number_of(batch.kind, packed, bytes, i));
        }
    }
    numbers
}

#[test]
fn sequence_numbers_start_at_one() {
    let mut s = Scene::default();
    s.push_quad(quad_of(
        rect(0.0, 0.0, 30.0, 30.0),
        [0.0; 4],
        0.0,
        NO_BORDER,
    ));
    let (packed, bytes) = pack_numbered(&s);
    assert_eq!(numbers_in_draw_order(&s, &packed, &bytes), [1]);
    // Depth is cleared to 1.0 and the test is LESS: the first primitive must be nearer.
    assert!(sequence_depth(1) < 1.0);
    let layered = layered_scene();
    let (packed, bytes) = pack_numbered(&layered);
    let numbers = numbers_in_draw_order(&layered, &packed, &bytes);
    assert_eq!(numbers.iter().min(), Some(&1));
}

#[test]
fn sequence_numbers_rise_in_paint_order() {
    let s = layered_scene();
    let shape: Vec<(Kind, u32)> = s
        .batches()
        .iter()
        .map(|b| (b.kind, b.range.end - b.range.start))
        .collect();
    assert_eq!(
        shape,
        [
            (Kind::Shadow, 2),
            (Kind::Quad, 1),
            (Kind::Line, 1),
            (Kind::Quad, 2),
            (Kind::Glyph, 1),
            (Kind::ColorGlyph, 1)
        ],
        "the scene must draw in an order other than its per-kind order, in batches of several"
    );
    let (packed, bytes) = pack_numbered(&s);
    assert!(packed.sequenced);
    assert_eq!(
        numbers_in_draw_order(&s, &packed, &bytes),
        [1, 2, 3, 4, 5, 6, 8]
    );
    // Within one kind's array the numbers rise too: quad A is 3, quads B and C are 5 and 6.
    let quads: Vec<_> = (0..3)
        .map(|i| number_of(Kind::Quad, &packed, &bytes, i))
        .collect();
    assert_eq!(quads, [Some(3), Some(5), Some(6)]);
}

#[test]
fn glyph_batches_in_a_row_share_a_number() {
    // Two glyph batches with no numbered primitive between them (a layer boundary only): the
    // packer sees instances and the recorder batches, and both must agree on what follows.
    let ink = Glyph {
        bounds: rect(0.0, 0.0, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        color: FILL,
    };
    let mut s = Scene::default();
    s.push_glyph(Glyph { ..ink });
    s.new_layer();
    s.push_glyph(ink);
    s.push_color_glyph(ColorGlyph {
        bounds: rect(30.0, 0.0, 14.0, 14.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 255,
    });
    let batches = s.batches();
    assert_eq!(
        batches.iter().map(|b| b.kind).collect::<Vec<_>>(),
        [Kind::Glyph, Kind::Glyph, Kind::ColorGlyph]
    );
    let mut sequencer = Sequencer::new();
    let firsts: Vec<u32> = batches.iter().map(|b| sequencer.batch(b)).collect();
    assert_eq!(firsts, [1, 1, 2]);
    let (packed, bytes) = pack_numbered(&s);
    assert_eq!(number_of(Kind::ColorGlyph, &packed, &bytes, 0), Some(2));
}

#[test]
fn a_picture_batch_takes_no_number() {
    // No picture is packed, so none asks for a number: the batches around a picture batch
    // number as if it were not there, a glyph batch after it included.
    let picture = |x: f32| crate::scene::Picture {
        bounds: rect(x, 0.0, 8.0, 8.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        radii: [0.0; 4],
        opacity: 255,
        texture: crate::backend::TextureSlot::new(0),
        generation: 0,
        opaque: false,
    };
    let ink = |x: f32| Glyph {
        bounds: rect(x, 0.0, 8.0, 8.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(0, 0, 0, 255),
    };
    let mut s = Scene::default();
    s.push_quad(Quad {
        bounds: rect(0.0, 0.0, 8.0, 8.0),
        radii: [0.0; 4],
        fill: Rgba(1, 2, 3, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    s.push_glyph(ink(20.0));
    // The first picture, over the glyph, starts a layer; the second joins it, as the glyph after.
    s.push_picture(picture(20.0));
    s.push_picture(picture(21.0));
    s.push_glyph(ink(40.0));
    let batches = s.batches();
    let kinds: Vec<Kind> = batches.iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Glyph, Kind::Picture, Kind::Glyph]);
    let mut sequencer = Sequencer::new();
    let firsts: Vec<u32> = batches.iter().map(|b| sequencer.batch(b)).collect();
    assert_eq!(firsts[..2], [1, 2]);
    assert_eq!(
        firsts[3], 2,
        "the glyph batch after it shares the glyphs' number"
    );
}

#[test]
fn a_glass_batch_numbers_each_surface() {
    // Each surface is drawn as a quad, so it takes a number as a quad does, and the glyph
    // batches on either side of it have numbers of their own.
    let ink = |x: f32| Glyph {
        bounds: rect(x, 0.0, 8.0, 8.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(0, 0, 0, 255),
    };
    let mut s = Scene::default();
    s.push_quad(Quad {
        bounds: rect(0.0, 0.0, 8.0, 8.0),
        radii: [0.0; 4],
        fill: Rgba(1, 2, 3, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    s.push_glyph(ink(20.0));
    // The glass starts a layer over the glyph; the glyph after it joins that layer.
    s.push_glass(crate::test_support::glass_at(rect(40.0, 0.0, 30.0, 10.0)));
    s.push_glass(crate::test_support::glass_at(rect(80.0, 0.0, 30.0, 10.0)));
    s.push_glyph(ink(400.0));
    let batches = s.batches();
    let kinds: Vec<Kind> = batches.iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Glyph, Kind::Glass, Kind::Glyph]);
    let mut sequencer = Sequencer::new();
    let firsts: Vec<u32> = batches.iter().map(|b| sequencer.batch(b)).collect();
    assert_eq!(firsts, [1, 2, 3, 5]);
    let (packed, bytes) = pack_numbered(&s);
    assert_eq!(numbers_in_draw_order(&s, &packed, &bytes), [1, 3, 4]);
}

#[test]
fn a_batch_starts_at_its_first_number() {
    // The recorder asks for each batch's first number, a glyph batch's from the push constants:
    // what the packer wrote into the batch's instances is that number and the ones after it.
    let s = layered_scene();
    let (packed, bytes) = pack_numbered(&s);
    let mut sequencer = Sequencer::new();
    let mut glyph_base = None;
    for batch in s.batches() {
        let first = sequencer.batch(&batch);
        if batch.kind == Kind::Glyph {
            glyph_base = Some(first);
            continue;
        }
        for (offset, i) in batch.range.clone().enumerate() {
            let written = number_of(batch.kind, &packed, &bytes, i);
            assert_eq!(written, Some(first + offset as u32), "{:?} {i}", batch.kind);
        }
    }
    // The number after the six numbered instances before it; the colour glyph takes the next.
    assert_eq!(glyph_base, Some(7));
}

#[test]
fn a_quads_strips_share_its_number() {
    let mut s = Scene::default();
    s.push_shadow(Shadow {
        bounds: rect(4.0, 4.0, 50.0, 40.0),
        radius: 2.0,
        blur: 2.0,
        color: FILL,
    });
    s.push_quad(quad_of(
        rect(10.5, 10.5, 40.0, 30.0),
        [0.0; 4],
        0.0,
        NO_BORDER,
    ));
    let (packed, bytes) = pack_numbered(&s);
    let quad: QuadInstance = read_instance(&bytes, packed.arrays[kind_index(Kind::Quad)], 0);
    assert_eq!(quad.sequence, 2, "the shadow is 1");
    let split = split_on_surface(&quad);
    assert!(split.interior.is_some(), "the quad has an interior");
    assert!(split.strips().len() >= 2, "and strips");
    for strip in split.strips() {
        assert_eq!(strip_instance(&quad, *strip).sequence, 2);
    }
}

/// The depth a 16-bit unsigned normalised attachment stores for `depth` under a rounding rule
/// of the 65,535 steps. Vulkan returns one of the two nearest integers; round-to-nearest is the
/// usual rule and floor and ceil are the other ways to round every value alike.
fn d16(depth: f32, round: fn(f64) -> f64) -> i64 {
    round(f64::from(depth) * 65_535.0) as i64
}

#[test]
fn depth_values_are_two_units_apart() {
    assert_eq!(sequence_depth(0), 1.0, "0 is the clear value, never drawn");
    // Round-to-nearest: exactly two apart, and the last number stays one above 0.
    let mut previous = d16(sequence_depth(0), f64::round);
    for number in 1..=MAX_DEPTH_SEQUENCE {
        let stored = d16(sequence_depth(number), f64::round);
        assert_eq!(previous - stored, 2, "number {number}");
        previous = stored;
    }
    assert!(previous >= 1, "the last number stays clear of depth 0");
    assert!(sequence_depth(MAX_DEPTH_SEQUENCE) > 0.0);
}

#[test]
fn depth_order_holds_under_floor_and_ceil() {
    // Vulkan does not require round-to-nearest. Under floor or ceil no two numbers store one
    // value and none stores below 0, whatever the float error.
    for (name, round) in [("floor", f64::floor as fn(f64) -> f64), ("ceil", f64::ceil)] {
        let mut previous = d16(sequence_depth(0), round);
        for number in 1..=MAX_DEPTH_SEQUENCE {
            let stored = d16(sequence_depth(number), round);
            assert!(stored < previous, "{name}: number {number}");
            assert!(stored >= 0, "{name}: number {number}");
            previous = stored;
        }
    }
}

/// A scene of `quads` quads and, with `glyph`, a glyph batch after them.
fn scene_of_quads(quads: u32, glyph: bool) -> Scene {
    let mut s = Scene::default();
    for _ in 0..quads {
        s.push_quad(quad_of(rect(0.0, 0.0, 4.0, 4.0), [0.0; 4], 0.0, NO_BORDER));
    }
    if glyph {
        s.push_glyph(Glyph {
            bounds: rect(0.0, 0.0, 8.0, 12.0),
            uv: rect(0.0, 0.0, 8.0, 12.0),
            color: FILL,
        });
    }
    s
}

#[test]
fn a_frame_past_the_limit_uses_runs() {
    assert_eq!(MAX_DEPTH_SEQUENCE, 32_767);
    let full = scene_of_quads(MAX_DEPTH_SEQUENCE, false);
    assert_eq!(frame_ordering(&full), FrameOrdering::Depth);
    let past = scene_of_quads(MAX_DEPTH_SEQUENCE + 1, false);
    assert_eq!(frame_ordering(&past), FrameOrdering::Runs);
    // A glyph batch after the last number takes the next one, which is past the limit.
    let glyph_past = scene_of_quads(MAX_DEPTH_SEQUENCE, true);
    assert_eq!(frame_ordering(&glyph_past), FrameOrdering::Runs);
    let glyph_inside = scene_of_quads(MAX_DEPTH_SEQUENCE - 1, true);
    assert_eq!(frame_ordering(&glyph_inside), FrameOrdering::Depth);
    assert_eq!(frame_ordering(&Scene::default()), FrameOrdering::Depth);
    assert_eq!(WARN_DEPTH_SEQUENCE_FULL, "DepthSequenceFull");
}

#[test]
fn the_stage_off_writes_no_numbers() {
    let s = layered_scene();
    let ring = Ring::new(RING_BYTES, 2);
    let mut bytes = vec![0u8; RING_BYTES as usize];
    let packed = pack_instances(&ring, 0, &s, GlassForm::Fallback, |at, data| {
        bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    });
    assert!(!packed.sequenced);
    assert_eq!(numbers_in_draw_order(&s, &packed, &bytes), [0; 7]);
}

#[test]
fn a_frame_that_drops_is_not_numbered() {
    // A frame slice of 256 bytes holds the two shadows and a quad: instances are dropped, so
    // no number is valid.
    let ring = Ring::new(512, 2);
    let s = layered_scene();
    let mut bytes = vec![0u8; 512];
    let packed = pack_sequenced(&ring, 0, (&s, GlassForm::Fallback), None, |at, data| {
        bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    });
    assert!(packed.dropped);
    assert!(!packed.sequenced);
    let kept: u32 = packed.arrays.iter().map(|&(_, count)| count).sum();
    assert!(kept > 0 && kept < 8, "{kept} of 8 instances kept");
    for kind in [Kind::Shadow, Kind::Quad, Kind::Line, Kind::ColorGlyph] {
        for i in 0..packed.arrays[kind_index(kind)].1 {
            assert_eq!(number_of(kind, &packed, &bytes, i), Some(0), "{kind:?} {i}");
        }
    }
}

fn facts() -> FrameFacts {
    FrameFacts {
        surface: SURFACE,
        clear: Rgba(10, 20, 30, 255),
        atlas_uploaded: false,
    }
}

#[test]
fn numbers_do_not_change_the_hashes() {
    // The damage hash covers the instance without its number, so a frame is hashed as it is
    // with the numbers off.
    let s = layered_scene();
    let ring = Ring::new(RING_BYTES, 2);
    let mut write = vec![0u8; RING_BYTES as usize];
    let mut put = |at: u64, data: &[u8]| {
        write[at as usize..at as usize + data.len()].copy_from_slice(data);
    };
    let mut plain = DamageTracker::new();
    let plain_packed = crate::pack::pack_with(
        &ring,
        0,
        (&s, GlassForm::Fallback),
        Some((&mut plain, facts())),
        &mut put,
    );
    let mut numbered = DamageTracker::new();
    let numbered_packed = pack_sequenced(
        &ring,
        0,
        (&s, GlassForm::Fallback),
        Some((&mut numbered, facts())),
        &mut put,
    );
    assert!(numbered_packed.sequenced);
    assert_eq!(numbered.hashes(), plain.hashes());
    assert_eq!(numbered.hashes().len(), 8);
    assert_eq!(numbered_packed.damage, plain_packed.damage);
    assert_eq!(numbered_packed.arrays, plain_packed.arrays);
}

#[test]
fn numbering_allocates_nothing() {
    let s = layered_scene();
    let ring = Ring::new(RING_BYTES, 2);
    let mut bytes = vec![0u8; RING_BYTES as usize];
    let ops = heap_ops(|| {
        let ordering = std::hint::black_box(frame_ordering(&s));
        assert_eq!(ordering, FrameOrdering::Depth);
        pack_sequenced(&ring, 0, (&s, GlassForm::Fallback), None, |at, data| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        });
    });
    assert_eq!(ops, 0);
    // With the damage tracker too, as a frame with partial redraw and numbers on packs. The
    // tracker's arrays are made by `new`; a frame after the first allocates nothing.
    let mut tracker = DamageTracker::new();
    let mut write = |at: u64, data: &[u8]| {
        bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    };
    pack_sequenced(
        &ring,
        0,
        (&s, GlassForm::Fallback),
        Some((&mut tracker, facts())),
        &mut write,
    );
    let tracked = heap_ops(|| {
        pack_sequenced(
            &ring,
            1,
            (&s, GlassForm::Fallback),
            Some((&mut tracker, facts())),
            &mut write,
        );
    });
    assert_eq!(tracked, 0, "numbered and hashed");
}

/// A config with the opaque path, stage 1 and stage 0b all on.
fn opaque_stages_on() -> RendererConfig {
    RendererConfig::new()
        .with_stage(RendererStage::OpaquePath, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::On)
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
}

#[test]
fn numbering_follows_the_stage() {
    // The stage is on by default, with or without the lab override.
    assert!(opaque_path_choice(&RendererConfig::new()));
    assert!(opaque_path_choice(
        &RendererConfig::new().with_lab_override(true)
    ));
    assert!(opaque_path_choice(&opaque_stages_on()));
    // The stage without stage 1 is not used, so nothing is numbered.
    let no_clamp = opaque_stages_on().with_stage(RendererStage::ClampedClip, StageChoice::Off);
    assert!(!opaque_path_choice(&no_clamp));
    let off = opaque_stages_on().with_stage(RendererStage::OpaquePath, StageChoice::Off);
    assert!(!opaque_path_choice(&off));
    // At its default the stage follows an opt-out of stage 1 or of the stage itself.
    let default_no_clamp =
        RendererConfig::new().with_stage(RendererStage::ClampedClip, StageChoice::Off);
    assert!(!opaque_path_choice(&default_no_clamp));
    let opted_out = RendererConfig::new().with_stage(RendererStage::OpaquePath, StageChoice::Off);
    assert!(!opaque_path_choice(&opted_out));
}

// Runs and the split packer.

/// The Poco's surface in px: room for a list of rows.
const PHONE: Size = Size { w: 1268, h: 2756 };

/// A ring big enough for every frame of these tests, for one frame in flight.
const CUT_RING: u64 = 1 << 20;

fn solid(x: f32, y: f32, w: f32, h: f32, fill: Rgba) -> Quad {
    Quad {
        bounds: rect(x, y, w, h),
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: NO_BORDER,
    }
}

fn card(x: f32, y: f32, w: f32, h: f32) -> Quad {
    solid(x, y, w, h, FILL)
}

fn scene_of(quads: impl IntoIterator<Item = Quad>) -> Scene {
    let mut scene = Scene::default();
    for quad in quads {
        scene.push_quad(quad);
    }
    scene
}

/// A page fill and `rows` abutting rows of height `height`, the first at `100 + offset`.
fn list_scene(offset: f32, height: f32, rows: u32) -> Scene {
    let mut quads = vec![card(0.0, 0.0, 1268.0, 2756.0)];
    quads.extend((0..rows).map(|i| card(16.0, 100.0 + offset + i as f32 * height, 1236.0, height)));
    scene_of(quads)
}

/// `count` opaque 100 px cards, 120 px apart, 8 to a row: none touches another's pieces.
fn grid_scene(count: u32) -> Scene {
    scene_of((0..count).map(|i| {
        let (column, row) = (i % 8, i / 8);
        card(
            20.0 + 120.0 * column as f32,
            20.0 + 120.0 * row as f32,
            100.0,
            100.0,
        )
    }))
}

/// `scene` packed split on `surface` into a ring of `capacity` bytes for one frame.
fn pack_cut_on(
    surface: Size,
    scene: &Scene,
    capacity: u64,
    ordering: FrameOrdering,
) -> (Packed, Vec<u8>, Vec<Run>) {
    let ring = Ring::new(capacity, 1);
    let mut bytes = vec![0u8; capacity as usize];
    let mut runs = Vec::new();
    let frame = SplitFrame {
        scene,
        glass: GlassForm::Fallback,
        surface,
        ordering,
    };
    let packed = pack_split(
        &ring,
        0,
        frame,
        None,
        |at, data| bytes[at as usize..at as usize + data.len()].copy_from_slice(data),
        &mut runs,
    );
    (packed, bytes, runs)
}

fn pack_cut(scene: &Scene, ordering: FrameOrdering) -> (Packed, Vec<u8>, Vec<Run>) {
    pack_cut_on(PHONE, scene, CUT_RING, ordering)
}

fn run_of(source: Range<u32>, interiors: Range<u32>, pieces: Range<u32>) -> Run {
    Run {
        source,
        interiors,
        pieces,
    }
}

#[test]
fn an_overlapping_strip_ends_the_run() {
    // B's interior (21..119) covers A's right strip (109..111): B cannot share A's run, or
    // A's strip would draw over B's interior.
    let overlap = scene_of([
        card(10.0, 10.0, 100.0, 100.0),
        card(20.0, 20.0, 100.0, 100.0),
    ]);
    let (_, _, runs) = pack_cut(&overlap, FrameOrdering::Runs);
    assert_eq!(runs, [run_of(0..1, 0..1, 0..4), run_of(1..2, 1..2, 4..8)]);
    // B clear of A, and B inside A's interior (an interior is not a strip), stay in A's run.
    for b in [(300.0, 300.0, 100.0), (30.0, 30.0, 40.0)] {
        let scene = scene_of([card(10.0, 10.0, 100.0, 100.0), card(b.0, b.1, b.2, b.2)]);
        let (_, _, runs) = pack_cut(&scene, FrameOrdering::Runs);
        assert_eq!(runs, [run_of(0..2, 0..2, 0..8)], "{b:?}");
    }
}

#[test]
fn touching_pieces_do_not_end_the_run() {
    // A covers columns 10..110 and its right strip, cut to that, is column 109. B starting at
    // 110 or 109.5 has its interior at 111.. or 110..: past the strip, touching it. B starting
    // at 108.5 has its interior at 109..: on the strip.
    let beside = |x: f32| scene_of([card(10.0, 10.0, 100.0, 100.0), card(x, 10.0, 100.0, 100.0)]);
    for x in [110.0, 109.5] {
        let (_, _, touching) = pack_cut(&beside(x), FrameOrdering::Runs);
        assert_eq!(touching, [run_of(0..2, 0..2, 0..8)], "x = {x}");
    }
    let (_, _, overlapping) = pack_cut(&beside(108.5), FrameOrdering::Runs);
    assert_eq!(overlapping.len(), 2);
}

#[test]
fn a_whole_quad_is_kept_like_a_strip() {
    // A is translucent, so it has no interior and draws whole, after the run's interiors. B's
    // interior covers part of it, so B starts a new run.
    let translucent = solid(50.0, 50.0, 100.0, 100.0, Rgba(255, 255, 255, 128));
    let b = card(60.0, 60.0, 100.0, 100.0);
    let (packed, _, runs) = pack_cut(&scene_of([translucent, b]), FrameOrdering::Runs);
    assert_eq!(runs, [run_of(0..1, 0..0, 0..1), run_of(1..2, 0..1, 1..5)]);
    assert_eq!(packed.arrays[kind_index(Kind::Quad)].1, 5);
    assert_eq!(packed.arrays[OPAQUE_ARRAY].1, 1);
}

#[test]
fn a_batch_of_another_kind_ends_the_run() {
    // Quad A, then a line, then (a new layer) quad B, far from A: the line is drawn between
    // them, so they cannot share a run.
    let mut scene = scene_of([card(10.0, 10.0, 100.0, 100.0)]);
    scene.push_line(Line {
        from: [300.0, 300.0],
        to: [400.0, 300.0],
        width: 2.0,
        color: FILL,
    });
    scene.new_layer();
    scene.push_quad(card(500.0, 500.0, 100.0, 100.0));
    let (_, _, runs) = pack_cut(&scene, FrameOrdering::Runs);
    assert_eq!(runs, [run_of(0..1, 0..1, 0..4), run_of(1..2, 1..2, 4..8)]);
    // Two quad batches with nothing between them are one run.
    let mut adjacent = scene_of([card(10.0, 10.0, 100.0, 100.0)]);
    adjacent.new_layer();
    adjacent.push_quad(card(500.0, 500.0, 100.0, 100.0));
    let (_, _, runs) = pack_cut(&adjacent, FrameOrdering::Runs);
    assert_eq!(runs, [run_of(0..2, 0..2, 0..8)]);
}

#[test]
fn a_full_strip_list_ends_the_run() {
    assert_eq!(MAX_RUN_PIECES, 64);
    // Each card keeps 4 strips, so 16 fill the list exactly and the 17th starts a run.
    let (_, _, sixteen) = pack_cut(&grid_scene(16), FrameOrdering::Runs);
    assert_eq!(sixteen, [run_of(0..16, 0..16, 0..64)]);
    let (_, _, seventeen) = pack_cut(&grid_scene(17), FrameOrdering::Runs);
    assert_eq!(
        seventeen,
        [run_of(0..16, 0..16, 0..64), run_of(16..17, 16..17, 64..68)]
    );
}

#[test]
fn list_rows_stay_in_one_run() {
    // A page fill and 15 rows keep 16 x 4 = 64 strips: one run, for whole-pixel rows and for
    // every fractional offset of the scroll, because a row's strip reaches the next row's
    // interior only through pixels the row does not draw.
    for height in [96.0, 96.7] {
        for offset in [0.0, 0.3, 0.5, 0.9, 0.99] {
            let (packed, _, runs) = pack_cut(&list_scene(offset, height, 15), FrameOrdering::Runs);
            assert_eq!(runs.len(), 1, "height {height}, offset {offset}");
            assert_eq!(runs[0].interiors, 0..16);
            assert_eq!(packed.arrays[kind_index(Kind::Quad)].1, 64);
        }
    }
    // The 17th quad is past the list's 64 entries.
    let (_, _, runs) = pack_cut(&list_scene(0.3, 96.0, 16), FrameOrdering::Runs);
    assert_eq!(runs.len(), 2);
}

#[test]
fn runs_cover_every_piece() {
    // Whatever the scene and the ordering, the runs partition the quads, the interiors and
    // the pieces.
    for seed in 0..300 {
        let fuzzed = (SURFACE, generate(seed, false).scene);
        for (surface, scene) in [fuzzed, (CROWD, crowded_scene(seed))] {
            for ordering in [FrameOrdering::Runs, FrameOrdering::Depth] {
                check_runs_partition(surface, &scene, ordering, seed);
            }
        }
    }
}

#[test]
fn depth_runs_end_only_at_another_kind() {
    // Depth orders overlapping quads, so only another kind's batch ends a group.
    let overlap = scene_of([
        card(10.0, 10.0, 100.0, 100.0),
        card(20.0, 20.0, 100.0, 100.0),
    ]);
    let (_, _, runs) = pack_cut(&overlap, FrameOrdering::Depth);
    assert_eq!(runs, [run_of(0..2, 0..2, 0..8)]);
    let (_, _, runs) = pack_cut(&grid_scene(17), FrameOrdering::Depth);
    assert_eq!(
        runs,
        [run_of(0..17, 0..17, 0..68)],
        "no list bound under depth"
    );
    let mut scene = scene_of([card(10.0, 10.0, 100.0, 100.0)]);
    scene.push_line(Line {
        from: [300.0, 300.0],
        to: [400.0, 300.0],
        width: 2.0,
        color: FILL,
    });
    scene.new_layer();
    scene.push_quad(card(20.0, 20.0, 100.0, 100.0));
    let (_, _, runs) = pack_cut(&scene, FrameOrdering::Depth);
    assert_eq!(runs, [run_of(0..1, 0..1, 0..4), run_of(1..2, 1..2, 4..8)]);
}

fn check_runs_partition(surface: Size, scene: &Scene, ordering: FrameOrdering, seed: u64) {
    let (packed, _, runs) = pack_cut_on(surface, scene, CUT_RING, ordering);
    assert!(packed.split, "seed {seed}");
    let mut next = (0, 0, 0);
    for run in &runs {
        let starts = (run.source.start, run.interiors.start, run.pieces.start);
        assert_eq!(starts, next, "seed {seed}");
        assert!(run.source.start < run.source.end, "seed {seed}");
        next = (run.source.end, run.interiors.end, run.pieces.end);
    }
    let counts = (
        scene.instance_counts()[kind_index(Kind::Quad)] as u32,
        packed.arrays[OPAQUE_ARRAY].1,
        packed.arrays[kind_index(Kind::Quad)].1,
    );
    assert_eq!(next, counts, "seed {seed}");
}

/// The surface of the crowded scenes.
const CROWD: Size = Size { w: 300, h: 300 };

/// Numbers in `[0, 1)` from `seed`.
fn unit_stream(seed: u64) -> impl FnMut() -> f32 {
    let mut rng = crate::testing::reference::fuzz::SplitMix64::new(seed);
    move || (rng.next_u64() >> 40) as f32 / (1u32 << 24) as f32
}

#[test]
fn kept_pieces_hold_every_written_pixel() {
    // The run list keeps each piece cut to its quad's extent. That is safe only if the cut
    // pieces and the interior still hold every pixel the quad writes (the reference draws with
    // exact edges; the extent's room for a device's sub-pixel snap is argued in the module doc,
    // and the Poco's readback is the proof of it).
    let mut written_total = 0;
    for seed in 0..300 {
        let mut unit = unit_stream(seed);
        let mut scene = Scene::default();
        if seed % 3 == 0 {
            scene.push_clip(rect(
                unit() * 20.0,
                unit() * 20.0,
                10.0 + unit() * 40.0,
                10.0 + unit() * 40.0,
            ));
        }
        let alpha = if seed % 5 == 0 { 128 } else { 255 };
        let fill = Rgba(255, 255, 255, alpha);
        let bounds = (
            unit() * 70.0 - 10.0,
            unit() * 70.0 - 10.0,
            4.0 + unit() * 56.0,
            4.0 + unit() * 56.0,
        );
        scene.push_quad(solid(bounds.0, bounds.1, bounds.2, bounds.3, fill));
        let Some(quad) = scene.quad_instances().next() else {
            continue;
        };
        let snapped = snap_clip(quad.clip, SURFACE);
        let cut = split_quad(&quad, snapped, SURFACE);
        let reach = Bounds::covered(rect(bounds.0, bounds.1, bounds.2, bounds.3));
        let extent = extent_of(reach, &snapped, SURFACE);
        let (kept, len) = kept_pieces(&cut, snapped, Some(reach), SURFACE);
        let written = written_pixels(&scene);
        for (at, drawn) in written.iter().enumerate().filter(|(_, drawn)| **drawn) {
            let (x, y) = (at as u32 % SURFACE.w, at as u32 / SURFACE.w);
            let in_kept = kept[..len].iter().any(|k| holds(*k, x, y));
            let in_interior = cut.interior.is_some_and(|i| holds(i, x, y));
            assert!(
                holds(extent, x, y),
                "seed {seed}: ({x}, {y}) is outside the extent"
            );
            assert!(
                in_kept || in_interior,
                "seed {seed}: ({x}, {y}) is in no piece"
            );
            written_total += usize::from(*drawn);
        }
    }
    assert!(
        written_total > 10_000,
        "{written_total} written pixels checked"
    );
}

/// 60 quads at random fractional places, sizes 10 to 130 px, one in five translucent, on
/// `CROWD`: a pile of overlapping quads, so runs end often.
fn crowded_scene(seed: u64) -> Scene {
    let mut unit = unit_stream(seed);
    let mut quads = Vec::new();
    for _ in 0..60 {
        let (x, y) = (unit() * 250.0, unit() * 250.0);
        let (w, h) = (10.0 + unit() * 120.0, 10.0 + unit() * 120.0);
        let alpha = if unit() < 0.2 { 128 } else { 255 };
        quads.push(solid(x, y, w, h, Rgba(255, 255, 255, alpha)));
    }
    scene_of(quads)
}

#[test]
fn fuzzed_runs_keep_painters_order() {
    // In a run the interiors draw before the pieces, so no piece of an earlier quad may lie
    // under an interior of a later quad of the same run. Every pair is checked, not only the
    // ones the run's list saw.
    let mut pairs = 0;
    for seed in 0..300 {
        let scene = crowded_scene(seed);
        let cuts: Vec<(Split, Vec<PixelRect>)> = scene
            .quad_instances()
            .map(|quad| {
                let snapped = snap_clip(quad.clip, CROWD);
                let cut = split_quad(&quad, snapped, CROWD);
                let [x, y, w, h] = quad.bounds;
                let reach = Bounds::covered(rect(x, y, w, h));
                let (kept, len) = kept_pieces(&cut, snapped, Some(reach), CROWD);
                (cut, kept[..len].to_vec())
            })
            .collect();
        let (_, _, runs) = pack_cut_on(CROWD, &scene, CUT_RING, FrameOrdering::Runs);
        for run in &runs {
            for later in run.source.clone() {
                let Some(interior) = cuts[later as usize].0.interior else {
                    continue;
                };
                for earlier in run.source.start..later {
                    for piece in &cuts[earlier as usize].1 {
                        assert!(
                            intersect(*piece, interior).is_empty(),
                            "seed {seed}: quad {earlier}'s piece lies under quad {later}'s interior"
                        );
                        pairs += 1;
                    }
                }
            }
        }
    }
    assert!(pairs > 1_000, "{pairs} pairs checked");
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "cannot be ordered by depth")]
fn depth_refuses_a_frame_past_the_limit() {
    let scene = scene_of_quads(MAX_DEPTH_SEQUENCE + 1, false);
    pack_cut_on(PHONE, &scene, 1 << 23, FrameOrdering::Depth);
}

#[test]
fn runs_take_a_frame_past_the_limit() {
    let scene = scene_of_quads(MAX_DEPTH_SEQUENCE + 1, false);
    assert_eq!(frame_ordering(&scene), FrameOrdering::Runs);
    let (packed, _, runs) = pack_cut_on(PHONE, &scene, 1 << 23, FrameOrdering::Runs);
    assert!(packed.split && !packed.sequenced);
    assert!(!runs.is_empty());
}

#[test]
fn a_frame_too_big_packs_unsplit() {
    let scene = scene_of([card(10.0, 10.0, 100.0, 100.0)]);
    // The split quad is 4 strips and an interior: 4 x 96 + 32 = 416 bytes. A slice of 400
    // keeps the 4 strips and would drop the interior, so the frame is packed whole instead.
    let (packed, bytes, runs) = pack_cut_on(PHONE, &scene, 400, FrameOrdering::Runs);
    let ring = Ring::new(400, 1);
    let mut plain_bytes = vec![0u8; 400];
    let plain = pack_with(&ring, 0, (&scene, GlassForm::Fallback), None, |at, data| {
        plain_bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    });
    assert!(!packed.split && packed.split_skipped);
    assert!(!packed.dropped, "the whole quad fits");
    assert_eq!(packed.arrays, plain.arrays);
    assert_eq!(packed.arrays[OPAQUE_ARRAY].1, 0);
    assert_eq!(packed.arrays[kind_index(Kind::Quad)].1, 1);
    assert_eq!(bytes, plain_bytes);
    assert!(runs.is_empty());
    assert_eq!(WARN_OPAQUE_SPLIT_SKIPPED, "OpaqueSplitSkipped");
    // 416 bytes hold the split frame.
    let (fits, _, _) = pack_cut_on(PHONE, &scene, 416, FrameOrdering::Runs);
    assert!(fits.split && !fits.split_skipped);
    assert_eq!(fits.arrays[kind_index(Kind::Quad)].1, 4);
    assert_eq!(fits.arrays[OPAQUE_ARRAY].1, 1);
    // The depth path follows the same rule.
    let (depth, _, _) = pack_cut_on(PHONE, &scene, 400, FrameOrdering::Depth);
    assert!(!depth.split && depth.split_skipped && !depth.sequenced);
}

#[test]
fn the_opaque_array_is_front_to_back() {
    let fills = [
        Rgba(255, 0, 0, 255),
        Rgba(0, 255, 0, 255),
        Rgba(0, 0, 255, 255),
    ];
    let scene = scene_of([
        solid(10.0, 10.0, 100.0, 100.0, fills[0]),
        solid(200.0, 10.0, 100.0, 100.0, fills[1]),
        solid(400.0, 10.0, 100.0, 100.0, fills[2]),
    ]);
    let (packed, bytes, runs) = pack_cut(&scene, FrameOrdering::Depth);
    assert!(packed.split && packed.sequenced && !packed.split_skipped);
    assert_eq!(runs, [run_of(0..3, 0..3, 0..12)], "one group of quads");
    let array = packed.arrays[OPAQUE_ARRAY];
    assert_eq!(array.1, 3);
    let interiors: Vec<OpaqueInstance> = (0..3).map(|i| read_instance(&bytes, array, i)).collect();
    // The last quad is the nearest, so it comes first: depth LESS rejects what is behind it.
    let numbers: Vec<u32> = interiors.iter().map(|i| i.sequence).collect();
    assert_eq!(numbers, [3, 2, 1]);
    let quad_fills: Vec<[f32; 4]> = scene.quad_instances().map(|q| q.fill).collect();
    let array_fills: Vec<[f32; 4]> = interiors.iter().map(|i| i.fill).collect();
    assert_eq!(array_fills, [quad_fills[2], quad_fills[1], quad_fills[0]]);
    assert_eq!(interiors[0].rect, [401, 11, 98, 98]);
    // The strips are written in paint order and carry their quad's number.
    let quads = packed.arrays[kind_index(Kind::Quad)];
    let strip_numbers: Vec<u32> = (0..quads.1)
        .map(|i| read_instance::<QuadInstance>(&bytes, quads, i).sequence)
        .collect();
    assert_eq!(strip_numbers, [1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3]);
}

#[test]
fn runs_keep_the_opaque_array_in_paint_order() {
    // In runs there is no depth, so interiors that overlap must draw in paint order.
    let fills = [
        Rgba(255, 0, 0, 255),
        Rgba(0, 255, 0, 255),
        Rgba(0, 0, 255, 255),
    ];
    let scene = scene_of([
        solid(10.0, 10.0, 100.0, 100.0, fills[0]),
        solid(20.0, 20.0, 100.0, 100.0, fills[1]),
        solid(30.0, 30.0, 100.0, 100.0, fills[2]),
    ]);
    let (packed, bytes, _) = pack_cut(&scene, FrameOrdering::Runs);
    assert!(packed.split && !packed.sequenced);
    let array = packed.arrays[OPAQUE_ARRAY];
    let interiors: Vec<OpaqueInstance> = (0..3).map(|i| read_instance(&bytes, array, i)).collect();
    let quad_fills: Vec<[f32; 4]> = scene.quad_instances().map(|q| q.fill).collect();
    assert_eq!(
        interiors.iter().map(|i| i.fill).collect::<Vec<_>>(),
        quad_fills
    );
    assert_eq!(
        interiors.iter().map(|i| i.sequence).collect::<Vec<_>>(),
        [0, 0, 0]
    );
    assert_eq!(interiors[0].rect, [11, 11, 98, 98]);
}

fn phone_facts() -> FrameFacts {
    FrameFacts {
        surface: PHONE,
        clear: Rgba(10, 20, 30, 255),
        atlas_uploaded: false,
    }
}

#[test]
fn run_splitting_allocates_nothing() {
    let scene = list_scene(0.3, 96.7, 15);
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let ring = Ring::new(CUT_RING, 2);
        let mut bytes = vec![0u8; CUT_RING as usize];
        let mut write = |at: u64, data: &[u8]| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        };
        let mut tracker = DamageTracker::new();
        let mut runs: Vec<Run> = Vec::new();
        let frame = SplitFrame {
            scene: &scene,
            glass: GlassForm::Fallback,
            surface: PHONE,
            ordering,
        };
        // The first frame sizes the run list; a frame after it allocates nothing, hashed too.
        pack_split(
            &ring,
            0,
            frame,
            Some((&mut tracker, phone_facts())),
            &mut write,
            &mut runs,
        );
        let ops = heap_ops(|| {
            pack_split(
                &ring,
                1,
                frame,
                Some((&mut tracker, phone_facts())),
                &mut write,
                &mut runs,
            );
        });
        assert_eq!(ops, 0, "{ordering:?}");
        assert!(!runs.is_empty() || ordering == FrameOrdering::Depth);
    }
}

#[test]
fn a_split_frame_hashes_like_an_unsplit_one() {
    // The damage identity is the primitive at its draw position, not the pieces it was cut
    // into: a split frame is hashed with the original instances, without numbers.
    let scene = list_scene(0.3, 96.0, 6);
    let ring = Ring::new(CUT_RING, 2);
    let mut bytes = vec![0u8; CUT_RING as usize];
    let mut write = |at: u64, data: &[u8]| {
        bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    };
    let mut plain = DamageTracker::new();
    let plain_packed = pack_with(
        &ring,
        0,
        (&scene, GlassForm::Fallback),
        Some((&mut plain, phone_facts())),
        &mut write,
    );
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let mut tracker = DamageTracker::new();
        let frame = SplitFrame {
            scene: &scene,
            glass: GlassForm::Fallback,
            surface: PHONE,
            ordering,
        };
        let packed = pack_split(
            &ring,
            0,
            frame,
            Some((&mut tracker, phone_facts())),
            &mut write,
            &mut Vec::new(),
        );
        assert!(packed.split);
        assert_eq!(tracker.hashes(), plain.hashes(), "{ordering:?}");
        assert_eq!(tracker.hashes().len(), 7, "the pieces get no position");
        assert_eq!(packed.damage, plain_packed.damage, "{ordering:?}");
    }
}

#[test]
fn unsplit_packers_leave_the_opaque_array_empty() {
    let scene = list_scene(0.3, 96.0, 3);
    let ring = Ring::new(CUT_RING, 2);
    let mut write = |_: u64, _: &[u8]| {};
    for packed in [
        pack_instances(&ring, 0, &scene, GlassForm::Fallback, &mut write),
        pack_sequenced(&ring, 0, (&scene, GlassForm::Fallback), None, &mut write),
    ] {
        assert_eq!(packed.arrays[OPAQUE_ARRAY].1, 0);
        assert!(!packed.split && !packed.split_skipped);
        assert_eq!(packed.arrays[kind_index(Kind::Quad)].1, 4);
    }
}
