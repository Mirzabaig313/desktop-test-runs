//! What each step of a drawing costs, worked out by hand and written as numbers: a charge that goes
//! missing, or changes, fails here. A pass over pixels is counted in quarters of a unit, 16 for each
//! row and the step's own for each pixel, rounded up to units.

use super::*;

/// What `draw` takes of the two budgets on a canvas of 100 px a side, for a glyph of `paints`
/// paints: of the one for outlines, then of the one for passes. Glyph 1 is a box of 4 x 5 px.
fn costs(paints: u64, draw: impl FnOnce(&mut ColrRaster<'_>)) -> (u64, u64) {
    let mut glyphs = Shapes::rects(&[
        (10.0, 10.0, 14.0, 15.0),
        (-10.0, 10.0, 14.0, 15.0),
        (-1e6, -1e6, 1e6, 1e6),
    ]);
    let work = ColorWork::new(u64::MAX, u64::MAX);
    let mut r = raster(100, 100, flip(100))
        .with_paints(paints)
        .with_work(&work)
        .with_outlines(&mut glyphs);
    draw(&mut r);
    assert!(!r.degraded());
    drop(r);
    (
        u64::MAX - work.outlines.left(),
        u64::MAX - work.passes.left(),
    )
}

/// The passes `draw` takes within a clip of the 4 x 5 px, whose own pass is left out.
fn in_the_box(draw: impl FnOnce(&mut ColrRaster<'_>)) -> u64 {
    let (_, passes) = costs(1, |r| {
        r.push_clip_glyph(gid(1));
        draw(r);
    });
    // The clip: 20 px at 1 and 5 rows at 16, 100 quarters.
    passes - 25
}

/// The fill of the 4 x 5 px: a line at 11 up each side, with 5 steps into the next row at 5, and one
/// along the top, which is one step. The one along the bottom is on the row below the box, and is
/// passed over. The 3 px of a row that no edge crosses are less than the 16 of a unit.
const BOX: u64 = 2 * (11 + 25) + 16;

fn red() -> Brush<'static> {
    solid(255, 0, 0, 255)
}

#[test]
fn each_clip_costs_its_mask() {
    assert_eq!(costs(1, |r| r.push_clip_glyph(gid(1))).1, 25);
    // A clip box is filled as an outline is, at the units of `BOX`.
    let clip_box = clip_box(10.0, 10.0, 14.0, 15.0);
    assert_eq!(costs(1, |r| r.push_clip_box(clip_box)), (BOX, 25));
}

#[test]
fn each_paint_costs_its_colors() {
    let gradient = |geometry: Geometry, stops: u16| {
        let at = |i: u16| f32::from(i) / f32::from(stops - 1);
        let stops = (0..stops).map(|i| stop(at(i), 255, 0, 0, 255));
        let line = ColorLine::new(stops, Extend::Pad);
        in_the_box(|r| r.paint_gradient(&Gradient { geometry, line }))
    };
    let linear = Geometry::Linear {
        p0: (0.0, 0.0),
        p1: (100.0, 0.0),
    };
    let radial = Geometry::Radial {
        c0: (12.0, 12.0),
        r0: 0.0,
        c1: (12.0, 12.0),
        r1: 50.0,
    };
    let sweep = Geometry::Sweep {
        center: (12.0, 12.0),
        start: 0.0,
        end: 360.0,
    };
    // 20 px at 1 and 5 rows are 100 quarters; then for each of the 20 px its color: 2 for a solid
    // one, and 19, 35 and 52 to find a pixel's place in a gradient.
    assert_eq!(in_the_box(|r| r.fill(red())), 35);
    assert_eq!(gradient(linear, 2), 120);
    assert_eq!(gradient(radial, 2), 200);
    assert_eq!(gradient(sweep, 2), 285);
    // Then 7 for each halving of the stops after the first: 1 of 4 stops, 8 of 1,000.
    assert_eq!(gradient(linear, 3), 120);
    assert_eq!(gradient(linear, 4), 155);
    assert_eq!(gradient(linear, 1_000), 400);
    assert_eq!(gradient(radial, 1_000), 480);
    assert_eq!(gradient(sweep, 1_000), 565);
}

#[test]
fn each_layer_costs_its_mode() {
    use CompositeMode as M;
    let layer = |mode| {
        in_the_box(|r| {
            r.push_layer(mode);
            r.fill(red());
            r.pop_layer();
        })
    };
    // The layer, 20 px at 2 and 5 rows: 30 units. The paint in it: 35. Then 20 px at the mode's own
    // 2, 9, 18 or 36, and 5 rows.
    assert_eq!(layer(M::SrcOver), 30 + 35 + 30);
    for mode in [M::Clear, M::SrcIn, M::Xor, M::Plus, M::Unknown] {
        assert_eq!(layer(mode), 30 + 35 + 65, "{mode:?}");
    }
    for mode in [M::Multiply, M::SoftLight, M::HslColor, M::HslLuminosity] {
        assert_eq!(layer(mode), 30 + 35 + 110, "{mode:?}");
    }
    for mode in [M::HslHue, M::HslSaturation] {
        assert_eq!(layer(mode), 30 + 35 + 200, "{mode:?}");
    }
}

#[test]
fn each_outline_costs_its_fill() {
    let outline = |glyph| costs(1, |r| r.push_clip_glyph(gid(glyph))).0;
    assert_eq!(outline(1), BOX);
    // One that leaves the canvas is flattened first, 5 points at 20, and cut a pixel left of it: its
    // lines have as many steps as those of the small box.
    assert_eq!(outline(2), 100 + BOX);
    // Clipped to a pixel around the canvas, its two sides go through 102 rows; the lines above and
    // below are passed over. Each of the 100 rows is 100 px inside, 6 units.
    assert_eq!(outline(3), 100 + 2 * (11 + 510) + 600);
}

#[test]
fn a_kept_mask_costs_its_copy() {
    let twice = |paints| {
        costs(paints, |r| {
            r.fill_glyph(gid(1), None, red());
            r.fill_glyph(gid(1), None, red());
        })
    };
    // Each time the clip is 25 units and the paint 35, whether its mask is copied or made; the
    // outline is read and filled once when it is kept.
    assert_eq!(twice(kept::MIN_PAINTS - 1), (2 * BOX, 2 * 60));
    assert_eq!(twice(kept::MIN_PAINTS), (BOX, 2 * 60));
}
