use super::*;

/// The coverage of `path` over a canvas of 16 px a side, whatever it costs.
fn whole(path: &Path, grid: &mut FillGrid) -> WipedBytes {
    let (all, plenty) = (Area::new(0..16, 0..16), Work::new(u64::MAX));
    let mask = path.coverage(
        all,
        WipedBytes::zeroed(256),
        16,
        grid,
        Rows::TopDown,
        &plenty,
    );
    mask.expect("there is no end of units")
}

#[test]
fn a_far_curve_is_flattened_and_still_fills_inside() {
    // x(t) = 2e7·t(1-t), y = 10t: the curve bulges far right of a 16 px canvas, so rows
    // 0..10 are covered and the rest is empty.
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(0.0, 0.0);
    b.quad_to(1e7, 5.0, 0.0, 10.0);
    b.close();
    let path = b.finish(MAX_FLATTEN_POINTS);
    let mask = whole(&path, &mut FillGrid::default());
    for y in 0..16 {
        for x in 0..16 {
            let c = mask[y * 16 + x];
            if y < 10 {
                assert!(c >= 250, "{x},{y}: {c}");
            } else {
                assert_eq!(c, 0, "{x},{y}");
            }
        }
    }
}

#[test]
fn outline_commands_are_overwritten_when_let_go_of() {
    use crate::atlas::wiped_by;
    let size = std::mem::size_of::<Command>();
    // Kept whole: overwritten, spare capacity too, when the path goes.
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(1.0, 1.0);
    b.line_to(8.0, 1.0);
    b.line_to(8.0, 8.0);
    b.close();
    let path = b.finish(MAX_FLATTEN_POINTS);
    let cap = path.commands.0.capacity();
    assert!(cap >= 4);
    assert_eq!(wiped_by(|| drop(path)), cap * size);
    // Clipped: the unclipped commands go when the clipped ones replace them.
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(0.0, 0.0);
    b.line_to(100.0, 0.0);
    b.line_to(0.0, 10.0);
    b.close();
    let cap = b.path.commands.0.capacity();
    let mut path = None;
    assert_eq!(
        wiped_by(|| path = Some(b.finish(MAX_FLATTEN_POINTS))),
        cap * size
    );
    assert!(!path.expect("finished").commands.0.is_empty());
}

/// Flattening a path that leaves the canvas works in lists that hold its points: the contour,
/// the polygons each side of the box clips, the commands and the clipped commands. Each is
/// wiped when it is let go of, and so is each block left behind when one outgrows its room.
#[test]
fn flattening_wipes_every_list_it_lets_go_of() {
    use crate::wrap::list_wipes;
    let (lists, _) = list_wipes();
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(0.0, 0.0);
    // A zig-zag across the right edge of the box: every edge crosses it, so the clipped
    // polygon has hundreds of points.
    for i in 0..300 {
        b.line_to(if i % 2 == 0 { 4.0 } else { 30.0 }, (i / 2 % 14) as f32);
    }
    b.close();
    let path = b.finish(MAX_FLATTEN_POINTS);
    assert!(path.is_usable() && path.flattened() > 64);
    let (after, _) = list_wipes();
    // The 301 commands outgrow a block of 64 three times (and the whole unclipped list is wiped
    // when the clipped one replaces it); the contour of 301 points does the same, and ends
    // wiped with the two polygons; the clipped commands outgrow it again.
    assert!(after - lists >= 12, "{} lists", after - lists);
}

#[test]
fn a_contour_fully_outside_the_canvas_is_dropped() {
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(50.0, 0.0);
    b.line_to(60.0, 0.0);
    b.line_to(60.0, 10.0);
    b.close();
    assert!(b.finish(MAX_FLATTEN_POINTS).commands.0.is_empty());
    // Inside the canvas and its margin, the path is kept as given (curves too).
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(-1.0, 0.0);
    b.quad_to(17.0, 8.0, 0.0, 17.0);
    b.close();
    assert_eq!(b.finish(MAX_FLATTEN_POINTS).commands.0.len(), 3);
}

/// A builder for a 16 px canvas at `s` px per font unit around its centre, holding one
/// contour of `quads` quadratic curves that swing between font x -1 and 1 through y 1 and -1:
/// every curve crosses the canvas, and at a large `s` each is flattened into
/// `MAX_FLATTEN_SEGMENTS` segments.
fn swinging(quads: usize, s: f32) -> PathBuilder {
    let t = Affine {
        a: s,
        b: 0.0,
        c: 0.0,
        d: -s,
        e: 8.0,
        f: 8.0,
    };
    let mut b = PathBuilder::new(t, 16, 16);
    b.move_to(-1.0, 0.0);
    for k in 0..quads {
        let (x, y) = if k % 2 == 0 { (1.0, 1.0) } else { (-1.0, -1.0) };
        b.quad_to(0.0, y, x, 0.0);
    }
    b.close();
    b
}

#[test]
fn flattening_past_its_bound_makes_nothing() {
    // 1,024 curves of 256 segments: 262,145 points with the move, one past the bound.
    let quads = MAX_FLATTEN_POINTS / MAX_FLATTEN_SEGMENTS;
    let before = flattened_so_far();
    let path = swinging(quads, 1_048_576.0).finish(MAX_FLATTEN_POINTS);
    assert!(!path.is_usable());
    assert!(path.commands.0.is_empty());
    assert_eq!(flattened_so_far(), before, "no point was made");
    // One curve fewer fits, and is flattened.
    let path = swinging(quads - 1, 1_048_576.0).finish(MAX_FLATTEN_POINTS);
    assert!(path.is_usable());
    assert!(path.flattened() <= MAX_FLATTEN_POINTS);
    assert_eq!(flattened_so_far() - before, path.flattened() - 1);
    // A smaller limit (what a glyph's budget has left) refuses sooner.
    let path = swinging(4, 1_048_576.0).finish(3 * MAX_FLATTEN_SEGMENTS);
    assert!(!path.is_usable());
}

#[test]
fn curves_outside_one_side_become_chords() {
    // A rectangle whose right side runs far out of the canvas and back by a curve that lies
    // wholly right of the canvas: it is flattened to its chord, and covers exactly what the
    // same rectangle with a straight right side covers.
    let shape = |curved: bool| {
        let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
        b.move_to(2.0, 2.0);
        b.line_to(100.0, 2.0);
        if curved {
            b.quad_to(1e6, 4.0, 100.0, 6.0);
        } else {
            b.line_to(100.0, 6.0);
        }
        b.line_to(2.0, 6.0);
        b.close();
        b.finish(MAX_FLATTEN_POINTS)
    };
    let before = flattened_so_far();
    let curved = shape(true);
    assert!(flattened_so_far() - before < 8, "the curve is one chord");
    assert_eq!(curved.flattened(), 5);
    let straight = shape(false);
    let mut grid = FillGrid::default();
    let mut mask = |path: &Path| whole(path, &mut grid).to_vec();
    let covered = mask(&curved);
    assert_eq!(covered, mask(&straight));
    assert!(covered.iter().any(|&c| c > 0));
}

/// A small clip of a colour glyph is filled in tiles: a paint graph can have thousands, and the
/// budget pays for a fill by its edges, not for a sweep of every pixel.
#[test]
fn a_small_path_is_filled_in_tiles() {
    let corners = [(2.0, 2.0), (12.0, 2.0), (12.0, 12.0)];
    let path = Path::polygon(&corners, PathBuilder::new(Affine::IDENTITY, 16, 16));
    let mut grid = FillGrid::default();
    let mask = whole(&path, &mut grid);
    assert!(mask.iter().any(|&c| c > 0));
    assert!(grid.has_blocks(), "a dense mask takes no block");
}
