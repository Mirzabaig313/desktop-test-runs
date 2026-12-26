//! The cost model under stage 2: interiors are drawn flat, strips keep their quad's class, and
//! with depth the area under a later interior is the hidden class.

use super::super::opaque::MAX_OPEN_BOXES;
use super::*;
use crate::instances::OpaqueInstance;
use crate::scene::Shadow;
use crate::testing::reference::{OpaqueOrdering, ReferenceAtlases, render, render_ordered};

/// Stage 2 as the backend draws it: the opaque path needs stage 1 and stage 0b.
const OPAQUE: RendererConfig = RendererConfig::new()
    .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
    .with_stage(RendererStage::ClampedClip, StageChoice::On)
    .with_stage(RendererStage::OpaquePath, StageChoice::On);

/// Stage 2 asked to draw in runs, as a device without depth does.
const RUNS: RendererConfig = OPAQUE.with_lab_override(true).with_depth(false);

/// A surface small enough for the reference to draw, with whole-pixel scenes on it.
const SMALL: Size = Size { w: 128, h: 128 };

const CLEAR: Rgba = Rgba(16, 20, 30, 255);

fn opaque_quad(bounds: Rect) -> Quad {
    plain(bounds, 255)
}

fn scene_of(quads: impl IntoIterator<Item = Quad>) -> Scene {
    let mut s = Scene::default();
    for q in quads {
        s.push_quad(q);
    }
    s
}

/// The pixels of `bounds`, a whole-pixel rectangle, that a quad's interior leaves out: one pixel
/// on every side, since the interior keeps a margin from the edge.
fn interior_area(bounds: Rect) -> f64 {
    f64::from(bounds.w - 2.0) * f64::from(bounds.h - 2.0)
}

#[test]
fn interiors_count_as_opaque_flat() {
    let bounds = rect(10.0, 10.0, 100.0, 100.0);
    let s = scene_of([opaque_quad(bounds)]);
    let on = s.cost_for(SMALL, &OPAQUE);
    assert_eq!(on.opaque_flat.instances, 1);
    assert_eq!(on.opaque_flat.area_px, interior_area(bounds));
    // The quad's area is the interior plus the strips, whatever the class they are in.
    assert_eq!(shaded(&on), 10_000.0);
    // Off, or without the clamped pipelines the strips need, the quad is one blended quad.
    for config in [
        CLAMPED,
        OPAQUE.with_stage(RendererStage::ClampedClip, StageChoice::Off),
    ] {
        let off = s.cost_for(SMALL, &config);
        assert_eq!(off.opaque_flat, ClassCost::default(), "{config:?}");
        assert_eq!(off.blended_plain.area_px, 10_000.0, "{config:?}");
    }
}

#[test]
fn a_translucent_or_tiny_quad_has_no_interior() {
    let s = scene_of([
        plain(rect(10.0, 10.0, 100.0, 100.0), 254),
        opaque_quad(rect(0.0, 0.0, 10.0, 10.0)),
    ]);
    let on = s.cost_for(SMALL, &OPAQUE);
    assert_eq!(on.opaque_flat, ClassCost::default());
    assert_eq!(on.blended_plain.instances, 2);
    assert_eq!(on.blended_plain.area_px, 10_100.0);
}

#[test]
fn strips_count_as_their_quad_class() {
    // A rounded quad's strips stay in `rounded`, and a plain quad's in `blended_plain`.
    let bounds = rect(10.0, 10.0, 100.0, 100.0);
    let rounded = Quad {
        radii: [8.0; 4],
        ..opaque_quad(bounds)
    };
    let on = scene_of([rounded]).cost_for(SMALL, &OPAQUE);
    assert_eq!(on.blended_plain, ClassCost::default());
    // The strips are the top, the bottom, the left and the right.
    assert_eq!(on.rounded.instances, 4);
    // The full-width band is inset by the radius less half a pixel on its rows: 98 by 84.
    assert_eq!(on.opaque_flat.area_px, 98.0 * 84.0);
    assert_eq!(on.rounded.area_px, 10_000.0 - 98.0 * 84.0);
    let on = scene_of([opaque_quad(bounds)]).cost_for(SMALL, &OPAQUE);
    assert_eq!(on.rounded, ClassCost::default());
    assert_eq!(on.blended_plain.instances, 4);
    assert_near(on.blended_plain.area_px, 10_000.0 - interior_area(bounds));
}

#[test]
fn the_cut_frame_counts_its_instances_and_bytes() {
    let s = scene_of([opaque_quad(rect(10.0, 10.0, 100.0, 100.0))]);
    let off = s.cost_for(SMALL, &CLAMPED);
    let on = s.cost_for(SMALL, &OPAQUE);
    // One interior and four strips replace the quad.
    assert_eq!((off.instances, on.instances), (1, 5));
    let bytes = |n: usize, size: usize| (n * size) as u64;
    assert_eq!(off.instance_bytes, bytes(1, size_of::<QuadInstance>()));
    assert_eq!(
        on.instance_bytes,
        bytes(4, size_of::<QuadInstance>()) + bytes(1, size_of::<OpaqueInstance>())
    );
    // Depth draws the interiors in one more draw.
    assert_eq!((off.draws, on.draws), (1, 2));
}

/// A page, a card over it with a shadow under the card, a line across both, a translucent quad
/// over the card, and a sheet over a corner of all of it, every edge on a whole pixel.
fn stacked_scene() -> Scene {
    let mut s = Scene::default();
    s.push_quad(opaque_quad(rect(0.0, 0.0, 128.0, 128.0)));
    s.push_shadow(Shadow {
        bounds: rect(24.0, 24.0, 64.0, 48.0),
        radius: 0.0,
        blur: 2.0,
        color: Rgba(0, 0, 0, 120),
    });
    s.push_quad(opaque_quad(rect(24.0, 24.0, 64.0, 48.0)));
    s.push_line(line([8.0, 40.0], [120.0, 40.0], 2.0));
    s.push_quad(plain(rect(40.0, 30.0, 40.0, 40.0), 128));
    s.push_quad(Quad {
        radii: [6.0; 4],
        ..opaque_quad(rect(70.0, 60.0, 50.0, 60.0))
    });
    s
}

#[test]
fn hidden_area_matches_the_interior_count() {
    let s = stacked_scene();
    let atlases = ReferenceAtlases::new();
    let rendered = render_ordered(&s, CLEAR, SMALL, &atlases, OpaqueOrdering::Depth);
    let cost = s.cost_for(SMALL, &OPAQUE);
    assert!(rendered.hidden_under_interiors > 0, "the scene hides work");
    let counted = rendered.hidden_under_interiors as f64;
    assert!(
        (cost.hidden.area_px - counted).abs() <= 1.0,
        "{} px² against {counted} fragments",
        cost.hidden.area_px
    );
    // Stage 0's count of the writes a later opaque quad covers is an upper bound.
    let covered = render(&s, CLEAR, SMALL, &atlases).hidden_writes as f64;
    assert!(counted <= covered, "{counted} against {covered}");
    // The area under the interiors is out of the classes, not counted twice: the shaded area
    // and the hidden area are the area drawn without the opaque path, less nothing.
    let drawn_before = shaded(&s.cost_for(SMALL, &CLAMPED));
    assert_near(shaded(&cost) + cost.hidden.area_px, drawn_before);
}

#[test]
fn hidden_counts_the_instances_with_hidden_area() {
    let on = stacked_scene().cost_for(SMALL, &OPAQUE);
    // The shadow lies under the card's interior, and the translucent quad and the card's bottom
    // and right strips under the sheet's. The page's strips are at its edge, and the line is
    // drawn above the card and clear of the sheet.
    assert_eq!(on.hidden.instances, 4, "{:?}", on.hidden);
}

#[test]
fn runs_hide_nothing() {
    let s = stacked_scene();
    let runs = s.cost_for(SMALL, &RUNS);
    assert_eq!(runs.hidden, ClassCost::default());
    // Interiors are flat in runs too, and every other area is as drawn without the path.
    let depth = s.cost_for(SMALL, &OPAQUE);
    assert_eq!(runs.opaque_flat, depth.opaque_flat);
    assert_near(shaded(&runs), shaded(&depth) + depth.hidden.area_px);
    let atlases = ReferenceAtlases::new();
    let rendered = render_ordered(&s, CLEAR, SMALL, &atlases, OpaqueOrdering::Runs);
    assert_eq!(rendered.hidden_under_interiors, 0);
}

#[test]
fn forcing_runs_needs_the_lab_override() {
    // The depth choice is honoured only when the config allows the lab override.
    let s = stacked_scene();
    let ignored = OPAQUE.with_depth(false);
    assert_eq!(s.cost_for(SMALL, &ignored), s.cost_for(SMALL, &OPAQUE));
    assert!(s.cost_for(SMALL, &RUNS).hidden.instances == 0);
    assert!(s.cost_for(SMALL, &ignored).hidden.instances > 0);
}

#[test]
fn the_cost_in_runs_needs_no_lab() {
    // What the report's hidden pixels are counted from, in a build with no lab override to ask for.
    let s = stacked_scene();
    assert_eq!(s.cost_in_runs(SMALL), s.cost_for(SMALL, &RUNS));
}

#[test]
fn a_frame_with_too_many_numbers_prices_as_runs() {
    // Past MAX_DEPTH_SEQUENCE numbers depth cannot order the frame: it draws in runs.
    let mut s = Scene::default();
    for i in 0..=crate::pack::opaque::MAX_DEPTH_SEQUENCE {
        let x = (i % 100) as f32;
        s.shadows.push(Clipped {
            item: Shadow {
                bounds: rect(x, 50.0, 1.0, 1.0),
                radius: 0.0,
                blur: 0.0,
                color: Rgba(0, 0, 0, 90),
            },
            clip: NO_CLIP,
            darken: 0,
        });
    }
    s.quads.push(Clipped {
        item: opaque_quad(rect(0.0, 0.0, 100.0, 100.0)),
        clip: NO_CLIP,
        darken: 0,
    });
    let on = s.cost_for(SMALL, &OPAQUE);
    assert_eq!(on.hidden, ClassCost::default());
    assert_eq!(on.opaque_flat.instances, 1);
}

/// A translucent page under `levels` opaque quads in a row, each interior strictly inside the
/// box the one before leaves on its right: every cut leaves four boxes, so the search holds
/// three more for each level. Gives the scene and the area its interiors cover, which are
/// disjoint.
fn staircase(levels: u16) -> (Scene, f64) {
    let mut s = Scene::default();
    s.push_quad(plain(rect(0.0, 0.0, 1300.0, 300.0), 128));
    let mut covered = 0.0;
    for k in 0..levels {
        let k = f32::from(k);
        let (x, y, h) = (30.0 * k + 5.0, 100.0 + k, 100.0 - 2.0 * k);
        s.push_quad(opaque_quad(rect(x, y, 20.0, h)));
        covered += 18.0 * f64::from(h - 2.0);
    }
    (s, covered)
}

#[test]
fn the_hidden_search_stops_at_its_bound() {
    let wide = Size { w: 1300, h: 300 };
    let hidden_of = |levels| {
        let (s, covered) = staircase(levels);
        (s.cost_for(wide, &OPAQUE).hidden.area_px, covered)
    };
    // Within the bound the search is exact.
    let (hidden, covered) = hidden_of(10);
    const { assert!(3 * 10 < MAX_OPEN_BOXES) };
    assert_near(hidden, covered);
    // Past it a box is counted open as it is: some area is not hidden, none is hidden twice.
    let (hidden, covered) = hidden_of(40);
    const { assert!(3 * 40 + 1 > MAX_OPEN_BOXES) };
    assert!(
        hidden > 0.0 && hidden < covered,
        "{hidden} against {covered}"
    );
}

#[test]
fn opaque_cost_for_allocates_nothing() {
    let s = stacked_scene();
    let mut c = FrameCost::default();
    assert_eq!(heap_ops(|| c = s.cost_for(SMALL, &OPAQUE)), 0);
    assert!(
        c.opaque_flat.instances > 0 && c.hidden.instances > 0,
        "{c:?}"
    );
}

/// How far the model's hidden area may differ from the reference's fragment count, as a share
/// of the count: the maintainer's 0.2% for every frame of the scene set.
const HIDDEN_TOLERANCE: f64 = 0.002;

/// A bordered, rounded or plain opaque quad at a fractional offset, and a later quad whose
/// interior covers the right part of it: the model's hidden area against the reference's count
/// of the fragments the interior's depth rejects. A fragment is a pixel whose centre lies inside
/// the quad, so an edge between pixels adds the whole pixel when its centre is inside and none
/// when it is not, never a fraction of one.
#[test]
fn hidden_area_counts_pixel_centres_at_fractional_edges() {
    let atlases = ReferenceAtlases::new();
    let size = Size { w: 400, h: 400 };
    for (radius, border) in [(0.0, 0.0), (0.0, 2.625), (42.0, 0.0), (42.0, 2.625)] {
        for offset in [0.25_f32, 0.5, 0.75] {
            let mut s = Scene::default();
            s.push_quad(Quad {
                bounds: rect(20.0 + offset, 20.0 + offset, 300.0, 200.0),
                radii: [radius; 4],
                fill: Rgba(200, 100, 50, 255),
                border_width: border,
                border: Rgba(10, 10, 10, 255),
            });
            s.push_quad(opaque_quad(rect(200.0, 0.0, 200.0, 400.0)));
            let rendered = render_ordered(&s, CLEAR, size, &atlases, OpaqueOrdering::Depth);
            let counted = rendered.hidden_under_interiors as f64;
            assert!(counted > 0.0, "the later interior hides work");
            let modelled = s.cost_for(size, &OPAQUE).hidden.area_px;
            assert!(
                (modelled - counted).abs() <= HIDDEN_TOLERANCE * counted,
                "radius {radius}, border {border}, offset {offset}: {modelled} px² against {counted} fragments"
            );
        }
    }
}
