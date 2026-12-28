//! The opaque path in a scaled subtree, where bounds and lengths are fractional.

use super::*;
use crate::scene::Batch;
use crate::test_support::Zoom;

const PANEL_SURFACE: Size = Size { w: 200, h: 160 };

/// Fractional, as laid out.
const PANEL_PLACES: [[f32; 2]; 3] = [[10.3, 20.7], [47.0, 33.25], [0.5, 0.5]];

/// The last one is not scaled at all.
const SCALES: [f32; 6] = [0.9, 0.9375, 0.95, 0.9731, 0.99, 1.0];

/// A panel of 120 by 90, scaled about its centre.
fn drawn_panel(place: [f32; 2], k: f32, radius: f32, border: f32) -> QuadInstance {
    let panel = rect(place[0], place[1], 120.0, 90.0);
    let zoom = Zoom::about(k, [place[0] + 60.0, place[1] + 45.0]);
    instance_of(quad_of(
        zoom.rect(panel),
        zoom.radii([radius; 4]),
        zoom.length(border),
        FILL,
    ))
}

#[test]
fn a_scaled_quads_interior_has_full_coverage() {
    let mut checked = 0;
    for place in PANEL_PLACES {
        for k in SCALES {
            for radius in [0.0, 12.0, 28.0] {
                for border in [0.0, 1.0, 2.5] {
                    let quad = drawn_panel(place, k, radius, border);
                    let clip = snap_clip(quad.clip, PANEL_SURFACE);
                    let interior = split_quad(&quad, clip, PANEL_SURFACE)
                        .interior
                        .unwrap_or_else(|| panic!("{place:?} at {k}: no interior ({quad:?})"));
                    match check_full_coverage(&quad, interior) {
                        Ok(count) => checked += count,
                        Err((x, y)) => {
                            panic!(
                                "{place:?} at {k}, radius {radius}, border {border}: pixel ({x}, {y}) is partial"
                            )
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 1_000_000, "{checked} interior pixels checked");
}

/// The first number of each batch.
fn recorder_numbers(scene: &Scene) -> Vec<u32> {
    let mut sequencer = Sequencer::new();
    let mut firsts = Vec::new();
    scene.for_each_batch(|batch| firsts.push(sequencer.batch(&batch)));
    firsts
}

/// `layered_scene` with three glyphs. The glyphs' `uv` is not scaled.
fn layered_scene_scaled(zoom: Zoom) -> Scene {
    let mut s = Scene::default();
    for x in [8.0, 120.0] {
        s.push_shadow(Shadow {
            bounds: zoom.rect(rect(x, 8.0, 100.0, 40.0)),
            radius: zoom.length(4.0),
            blur: zoom.length(3.0),
            color: FILL,
        });
    }
    s.push_quad(quad_of(
        zoom.rect(rect(10.0, 10.0, 100.0, 40.0)),
        [0.0; 4],
        0.0,
        NO_BORDER,
    ));
    s.push_line(Line {
        from: zoom.point([10.0, 30.0]),
        to: zoom.point([100.0, 30.0]),
        width: zoom.length(2.0),
        color: FILL,
    });
    for x in [40.0, 300.0] {
        s.push_quad(quad_of(
            zoom.rect(rect(x, 20.0, 40.0, 20.0)),
            [0.0; 4],
            0.0,
            NO_BORDER,
        ));
    }
    for x in [200.0, 210.0, 220.0] {
        s.push_glyph(Glyph {
            bounds: zoom.rect(rect(x, 200.0, 8.0, 12.0)),
            uv: rect(0.0, 0.0, 8.0, 12.0),
            color: FILL,
        });
    }
    s.push_color_glyph(ColorGlyph {
        bounds: zoom.rect(rect(250.0, 250.0, 14.0, 14.0)),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 200,
    });
    s
}

fn shape_of(scene: &Scene) -> Vec<(Kind, u32)> {
    scene
        .batches()
        .iter()
        .map(|b: &Batch| (b.kind, b.range.end - b.range.start))
        .collect()
}

#[test]
fn a_scale_never_changes_the_numbers() {
    let unscaled = layered_scene_scaled(Zoom::NONE);
    let (packed, bytes) = pack_numbered(&unscaled);
    let expected = numbers_in_draw_order(&unscaled, &packed, &bytes);
    // The three glyphs share number 7.
    assert_eq!(expected, [1, 2, 3, 4, 5, 6, 8]);
    for k in [0.9, 0.95, 0.99, 1.0, 1.0001, 1.1] {
        let scaled = layered_scene_scaled(Zoom::about(k, [160.0, 130.0]));
        assert_eq!(shape_of(&scaled), shape_of(&unscaled), "batches at {k}");
        let (packed, bytes) = pack_numbered(&scaled);
        assert!(packed.sequenced, "at {k}");
        assert_eq!(
            numbers_in_draw_order(&scaled, &packed, &bytes),
            expected,
            "numbers at {k}"
        );
        assert_eq!(
            recorder_numbers(&scaled),
            recorder_numbers(&unscaled),
            "the recorder's numbers at {k}"
        );
        assert_eq!(frame_ordering(&scaled), FrameOrdering::Depth, "at {k}");
    }
}

const DIALOG_PIVOT: [f32; 2] = [634.0, 950.0];

/// A page fill and a sheet that are not scaled, a translucent scrim, and a panel with two buttons.
fn dialog_scene(zoom: Zoom) -> Scene {
    let scaled = |bounds: Rect, radius: f32, border: f32| {
        quad_of(
            zoom.rect(bounds),
            zoom.radii([radius; 4]),
            zoom.length(border),
            FILL,
        )
    };
    let mut scene = Scene::default();
    scene.push_quad(quad_of(rect(0.0, 0.0, 1268.0, 2756.0), [0.0; 4], 0.0, FILL));
    scene.push_quad(quad_of(
        rect(40.5, 1500.25, 1187.0, 1200.0),
        [0.0; 4],
        0.0,
        FILL,
    ));
    scene.push_quad(Quad {
        fill: Rgba(0, 0, 0, 120),
        ..quad_of(rect(0.0, 0.0, 1268.0, 2756.0), [0.0; 4], 0.0, FILL)
    });
    scene.push_quad(scaled(rect(200.5, 600.25, 867.0, 700.0), 40.0, 2.0));
    scene.push_quad(scaled(rect(240.5, 1160.25, 300.0, 100.0), 24.0, 0.0));
    scene.push_quad(scaled(rect(560.5, 1160.25, 300.0, 100.0), 24.0, 0.0));
    scene
}

#[test]
fn a_scale_keeps_the_split_and_the_runs() {
    let unscaled = dialog_scene(Zoom::NONE);
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let (packed, _, runs) = pack_cut(&unscaled, ordering);
        assert!(packed.split && !packed.split_skipped, "{ordering:?}");
        // All but the scrim have an interior.
        assert_eq!(packed.arrays[OPAQUE_ARRAY].1, 5, "{ordering:?}");
        // In runs, the scrim and the overlapping page fills end the first run.
        let expected = match ordering {
            FrameOrdering::Depth => vec![run_of(0..6, 0..5, 0..21)],
            FrameOrdering::Runs => vec![run_of(0..3, 0..2, 0..9), run_of(3..6, 2..5, 9..21)],
        };
        assert_eq!(runs, expected, "{ordering:?}");
        for k in [0.9, 0.95, 0.99, 1.0, 1.0001] {
            let scene = dialog_scene(Zoom::about(k, DIALOG_PIVOT));
            let (scaled, _, scaled_runs) = pack_cut(&scene, ordering);
            assert_eq!(
                scaled.arrays[OPAQUE_ARRAY].1, packed.arrays[OPAQUE_ARRAY].1,
                "interiors at {k}, {ordering:?}"
            );
            assert_eq!(
                scaled.arrays[kind_index(Kind::Quad)].1,
                packed.arrays[kind_index(Kind::Quad)].1,
                "strips and whole quads at {k}, {ordering:?}"
            );
            assert_eq!(scaled_runs, runs, "runs at {k}, {ordering:?}");
        }
    }
}

/// Its interior has 256 px, the least allowed, and fewer when scaled down.
fn small_quad(zoom: Zoom) -> QuadInstance {
    instance_of(quad_of(
        zoom.rect(rect(100.3, 100.3, 17.6, 17.0)),
        [0.0; 4],
        0.0,
        FILL,
    ))
}

#[test]
fn a_small_scaled_interior_draws_whole() {
    let surface = PANEL_SURFACE;
    let split = |quad: &QuadInstance| split_quad(quad, snap_clip(quad.clip, surface), surface);
    let unscaled = split(&small_quad(Zoom::NONE));
    let interior = unscaled
        .interior
        .expect("the unscaled quad has an interior");
    assert_eq!(
        u64::from(interior.w) * u64::from(interior.h),
        u64::from(MIN_INTERIOR_PIXELS)
    );
    let scaled = split(&small_quad(Zoom::about(0.9, [109.1, 108.8])));
    assert!(has_no_pieces(&scaled), "{scaled:?}");
}
