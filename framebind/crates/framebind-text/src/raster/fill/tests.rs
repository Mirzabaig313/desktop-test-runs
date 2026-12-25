//! The fill against zeno's own, byte for byte, and what the grid keeps.

use std::panic::{AssertUnwindSafe, catch_unwind};

use read_fonts::model::glyph::outline::{self as font_outline, DrawMemory, DrawOptions};
use read_fonts::types::GlyphId;
use zeno::{Cap, Command, Fill, Join, Mask, Origin, PathBuilder, Point, Stroke, Style, Transform};

use super::*;
use crate::font::Font;
use crate::raster::outline::{self, Drawn, OutlineScratch, OutlineSettings};
use crate::test_support::{full_bytes, latin_font};

/// A path to fill, and how: on a mask of its own size, y up or down.
struct Case {
    commands: Vec<Command>,
    width: u32,
    height: u32,
    /// Flips the path as the painter of colour glyphs does for a version 0 layer.
    flipped: bool,
    stroke: Option<f32>,
}

impl Case {
    fn style(&self) -> Style<'static> {
        match self.stroke {
            None => Fill::NonZero.into(),
            Some(width) => {
                let mut stroke = Stroke::new(width);
                stroke.cap(Cap::Round).join(Join::Round);
                stroke.into()
            }
        }
    }

    fn flip(&self) -> Option<Transform> {
        self.flipped
            .then(|| Transform::new(1.0, 0.0, 0.0, -1.0, 0.0, self.height as f32))
    }

    fn mask(&self) -> Vec<u8> {
        vec![0; self.width as usize * self.height as usize]
    }

    fn by_zeno(&self) -> Vec<u8> {
        let mut mask = self.mask();
        let mut render = Mask::new(&self.commands);
        render
            .style(self.style())
            .transform(self.flip())
            .size(self.width, self.height);
        if self.flipped {
            render.origin(Origin::BottomLeft);
        }
        render.render_into(&mut mask, None);
        mask
    }

    /// The mask, which is the same whether a small one is dense or not.
    fn by_grid(&self, grid: &mut FillGrid) -> Vec<u8> {
        let [in_blocks, dense] = [false, true].map(|is_dense| self.by_grid_as(grid, is_dense));
        assert!(dense == in_blocks);
        dense
    }

    fn by_grid_as(&self, grid: &mut FillGrid, is_dense: bool) -> Vec<u8> {
        let mut mask = self.mask();
        let placed = Placed {
            width: self.width,
            height: self.height,
            shift: Vector::ZERO,
            first_row: if self.flipped {
                FirstRow::Highest
            } else {
                FirstRow::Lowest
            },
            is_dense,
        };
        grid.fill(placed, &mut mask, |edges| {
            zeno::apply(&self.commands, self.style(), self.flip(), edges);
        });
        mask
    }

    /// Whether every point zeno walks lies where its 32-bit products hold. A stroke of a
    /// degenerate curve can throw a point far out, or make it NaN.
    fn is_near(&self) -> bool {
        let mut walked: Vec<Command> = Vec::new();
        zeno::apply(&self.commands, self.style(), self.flip(), &mut walked);
        let near = |p: &Point| p.x.abs() < 8000.0 && p.y.abs() < 8000.0;
        walked.iter().all(|command| match command {
            Command::MoveTo(p) | Command::LineTo(p) => near(p),
            Command::QuadTo(c, p) => near(c) && near(p),
            Command::CurveTo(c1, c2, p) => near(c1) && near(c2) && near(p),
            Command::Close => true,
        })
    }
}

/// The splitmix64 generator.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// A coordinate from -`side` to twice `side`: on a whole pixel, on a quarter or anywhere.
    fn coordinate(&mut self, side: f32) -> f32 {
        let v = side * (3.0 * (self.next() >> 40) as f32 / (1 << 24) as f32 - 1.0);
        match self.below(3) {
            0 => v.round(),
            1 => (v * 4.0).round() / 4.0,
            _ => v,
        }
    }

    fn point(&mut self, side: f32) -> Point {
        Point::new(self.coordinate(side), self.coordinate(side))
    }

    /// A path of a few contours, some never moved to, some left open.
    fn path(&mut self, side: f32) -> Vec<Command> {
        let mut path = Vec::new();
        for _ in 0..=self.below(4) {
            if self.below(12) != 0 {
                path.move_to(self.point(side));
            }
            for _ in 0..self.below(10) {
                let (a, b, c) = (self.point(side), self.point(side), self.point(side));
                let pen = path.current_point();
                match self.below(6) {
                    0 | 1 => path.line_to(a),
                    2 => path.line_to(Point::new(pen.x, a.y)),
                    3 => path.line_to(Point::new(a.x, pen.y)),
                    4 => path.quad_to(a, b),
                    _ => path.curve_to(a, b, c),
                };
            }
            if self.below(4) != 0 {
                path.close();
            }
        }
        path
    }
}

#[test]
fn random_paths_fill_as_zeno_fills() {
    let mut random = Random(7);
    let mut grid = FillGrid::default();
    let mut compared = 0;
    for i in 0..4000 {
        let side = [3.0f32, 20.0, 70.0, 300.0][i % 4];
        let case = Case {
            commands: random.path(side),
            width: 1 + random.below(side as u64) as u32,
            height: 1 + random.below(side as u64) as u32,
            flipped: random.below(2) == 0,
            stroke: (random.below(4) == 0).then_some(side / 9.0),
        };
        if case.is_near() {
            assert!(case.by_grid(&mut grid) == case.by_zeno(), "path {i}");
            compared += 1;
        }
    }
    assert!(compared > 3500, "only {compared} were compared");
}

/// zeno's mask of an outline as the grey path once asked for it, by its own bounds.
fn glyph_by_zeno(path: &[Command], offset_px: f32) -> (Vec<u8>, zeno::Placement) {
    let offset = Vector::new(offset_px, 0.0);
    Mask::new(path)
        .origin(Origin::BottomLeft)
        .offset(offset)
        .render_offset(offset)
        .inspect(|_, _, _| {})
        .render()
}

/// Takes read-fonts' outline as commands.
struct Commands(Vec<Command>);

impl font_outline::PathSink for Commands {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x, y));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to((cx0, cy0), (x, y));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to((cx0, cy0), (cx1, cy1), (x, y));
    }

    fn close(&mut self) {
        self.0.close();
    }
}

/// Compares every `step`th glyph of `font` at `px` with zeno's; returns how many had pixels.
fn compare_glyphs(font: &Font, px: f32, step: usize) -> usize {
    let mut scratch = OutlineScratch::default();
    let mut drawn = 0;
    for glyph in (0..u16::MAX).step_by(step) {
        let settings = OutlineSettings {
            px,
            offset_px: f32::from(glyph % 4) / 4.0,
            embolden_px: 0.0,
            max_side_px: 1024,
        };
        let mut path = Commands(Vec::new());
        let read = font.call(|model| {
            let outline = model.outline_glyphs().get(GlyphId::new(glyph.into()))?;
            let mut memory = vec![0; outline.required_memory_size()];
            let options = DrawOptions::new().with_ppem(Some(px));
            let memory = DrawMemory::from(&mut memory[..]);
            outline.draw(&options, memory, &mut path).ok().map(|_| ())
        });
        if read.flatten().is_none() {
            break;
        }
        let ours = font.call(|model| outline::draw(model, glyph, settings, &mut scratch));
        let (mask, at) = glyph_by_zeno(&path.0, settings.offset_px);
        if let Some(Drawn::Coverage(bitmap)) = ours {
            let place = (bitmap.w, bitmap.h, bitmap.left, bitmap.top);
            assert_eq!(place, (at.width, at.height, at.left, at.top), "{glyph}");
            assert!(bitmap.data == mask, "glyph {glyph} at {px} px");
            drawn += 1;
        } else {
            assert!(mask.is_empty(), "glyph {glyph} at {px} px is blank");
        }
    }
    drawn
}

#[test]
fn glyphs_fill_as_zeno_fills() {
    let latin = latin_font();
    for px in [12.0, 17.0, 33.3, 48.0, 150.0] {
        assert!(compare_glyphs(&latin, px, 1) > 150);
    }
    let full = Font::from_bytes(full_bytes(), 0).expect("fixture font parses");
    assert!(compare_glyphs(&full, 24.0, 23) > 150);
}

/// A zigzag of `lines` lines over a `side` px square.
fn zigzag(lines: usize, side: f32) -> Case {
    let mut commands = Vec::new();
    commands.move_to((0.0, 0.0));
    for i in 0..lines {
        let y = if i % 2 == 0 { side } else { 0.0 };
        commands.line_to((side * i as f32 / lines as f32, y));
    }
    commands.close();
    Case {
        commands,
        width: side as u32,
        height: side as u32,
        flipped: false,
        stroke: None,
    }
}

#[test]
fn a_dense_outline_fills_as_zeno_fills() {
    let case = zigzag(2000, 48.0);
    assert!(case.by_grid(&mut FillGrid::default()) == case.by_zeno());
}

/// No point is too far or not a number for the fill: it is held to the largest coordinate.
/// The tests run with overflow checks.
#[test]
fn extreme_points_neither_panic_nor_overflow() {
    let extremes = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
        f32::MIN,
        32_767.99,
        -32_767.99,
        0.0,
        5.5,
    ];
    let mut random = Random(3);
    let mut grid = FillGrid::default();
    for _ in 0..300 {
        let mut point = || {
            let mut any = || extremes[random.below(extremes.len() as u64) as usize];
            Point::new(any(), any())
        };
        let mut commands = Vec::new();
        commands.move_to(point());
        commands.line_to(point());
        commands.quad_to(point(), point());
        commands.curve_to(point(), point(), point());
        let case = Case {
            commands,
            width: 9,
            height: 7,
            flipped: false,
            stroke: None,
        };
        case.by_grid(&mut grid);
        assert!(is_zero(&grid));
    }
}

/// The sums of a pixel that an outline winds around thousands of times wrap.
#[test]
fn a_pixel_wound_around_often_does_not_overflow() {
    let mut commands = Vec::new();
    commands.move_to((0.0, 0.0));
    // Each round adds 2 x 253 x 253 to the pixel's area: the sum ends 91,414 short of 2^32.
    for _ in 0..33_549 {
        for corner in [(0.99, 0.0), (0.99, 0.99), (0.0, 0.99), (0.0, 0.0)] {
            commands.line_to(corner);
        }
    }
    let case = Case {
        commands,
        width: 2,
        height: 2,
        flipped: false,
        stroke: None,
    };
    let mask = case.by_grid(&mut FillGrid::default());
    // 91,414 / 512: a sum that did not wrap gives 255.
    assert_eq!(mask, [178, 0, 0, 0]);
}

/// Whether nothing of a shape is in the grid.
fn is_zero(grid: &FillGrid) -> bool {
    grid.places.iter().all(|place| *place == 0)
        && grid.blocks.iter().all(|block| *block == NO_BLOCK)
        && grid.tiles.iter().all(|tile| *tile == NO_TILE)
}

#[test]
fn a_filled_grid_holds_only_zeros() {
    let mut grid = FillGrid::default();
    let mask = zigzag(50, 20.0).by_grid(&mut grid);
    assert!(mask.iter().any(|&c| c != 0));
    assert!(!grid.tiles.is_empty(), "a small grid is kept");
    assert!(is_zero(&grid));
}

#[test]
fn a_large_grid_is_not_kept() {
    let mut grid = FillGrid::default();
    zigzag(50, 20.0).by_grid(&mut grid);
    let small = grid.held_bytes();
    assert!(small > 0);
    for side in [300.0, 400.0] {
        zigzag(500, side).by_grid(&mut grid);
        assert!(is_zero(&grid), "nothing of the shape is left to free");
    }
    assert!(grid.tiles.len() >= 50 * 50, "each tile was crossed");
    grid.free_large();
    assert_eq!(grid.held_bytes(), small, "the small grid is kept");
}

/// A dense mask whose tiles are all kept has a cell for each pixel and takes no block.
/// It holds what a mask in blocks holds, and its fill takes the same work, or more where edges
/// cancel out: at most one for 16 of its pixels.
#[test]
fn small_masks_fill_alike_in_both_forms() {
    let mut random = Random(11);
    let (mut small, mut blocks) = (FillGrid::default(), FillGrid::default());
    let mut same = 0;
    for i in 0..500 {
        let path = random.path(60.0);
        // At most 64 tiles, in every shape they have.
        let size = [(63, 64), (7, 512), (511, 8), (31, 128), (1, 1)][i % 5];
        let (units, mask) = fill_as(&mut small, true, u64::MAX, &path, size);
        assert!(small.blocks.is_empty() && is_zero(&small));
        let (of_blocks, in_blocks) = fill_as(&mut blocks, false, u64::MAX, &path, size);
        assert!(mask == in_blocks, "path {i}");
        assert!(units >= of_blocks && units <= of_blocks.map(|units| units + 256));
        same += usize::from(units == of_blocks);
    }
    assert!(same > 450, "only {same} took the same");
    for size in [(64, 64), (63, 65), (300, 300)] {
        let mut grid = FillGrid::default();
        fill_as(&mut grid, true, u64::MAX, &random.path(60.0), size);
        assert!(!grid.blocks.is_empty(), "{size:?} is in blocks");
    }
}

/// The units a fill of `commands` in `width` x `height` px takes within `most`, `None` when they
/// are too few, and the mask it leaves.
fn fill_for(
    grid: &mut FillGrid,
    most: u64,
    commands: &[Command],
    size: (u32, u32),
) -> (Option<u64>, Vec<u8>) {
    fill_as(grid, false, most, commands, size)
}

/// [`fill_for`] in a mask that is dense where it is small, or not.
fn fill_as(
    grid: &mut FillGrid,
    is_dense: bool,
    most: u64,
    commands: &[Command],
    (width, height): (u32, u32),
) -> (Option<u64>, Vec<u8>) {
    let placed = Placed {
        width,
        height,
        shift: Vector::ZERO,
        first_row: FirstRow::Lowest,
        is_dense,
    };
    let mut mask = vec![0; width as usize * height as usize];
    let work = Work::new(most);
    let filled = grid.fill_within(&work, placed, (0, 0), &mut mask, |edges| {
        zeno::apply(commands, Fill::NonZero, None, edges);
    });
    assert_eq!(filled, !work.is_over());
    (filled.then(|| most - work.left()), mask)
}

/// What a fill takes, worked out by hand: 11 units a line, 5 for each pixel it steps into, 18 for
/// a curve, 90 for each tile past the 64 kept, and one for 16 pixels of a row that lie inside.
#[test]
fn a_fill_takes_what_is_counted_by_hand() {
    let mut grid = FillGrid::default();
    let mut units = |commands: &[Command], size| {
        fill_for(&mut grid, u64::MAX, commands, size)
            .0
            .expect("there is no end of units")
    };
    let path = |points: &[(f32, f32)]| {
        let mut commands = Vec::new();
        commands.move_to(points[0]);
        for point in &points[1..] {
            commands.line_to(*point);
        }
        commands.close();
        commands
    };
    // Up 12 px and across 9, then back along both sides: a level line is one step.
    let triangle = path(&[(0.5, 0.5), (9.5, 12.5), (0.5, 12.5)]);
    assert_eq!(units(&triangle, (16, 16)), 3 * 11 + 5 * ((9 + 12) + 1 + 12));
    // A line inside one pixel steps nowhere.
    let speck = path(&[(3.1, 3.1), (3.5, 3.9)]);
    assert_eq!(units(&speck, (16, 16)), 2 * 11);
    // A quadratic whose control point is 8 px from its chord's middle, so 16 units of bend: three
    // halvings leave a quarter of a pixel, so 8 lines. They go 4 px down and up again.
    let mut arc = Vec::new();
    arc.move_to((0.5, 0.5))
        .quad_to((8.5, 8.5), (16.5, 0.5))
        .close();
    assert_eq!(units(&arc, (32, 16)), 18 + 9 * 11 + 5 * (16 + 4 + 4 + 1));
    // An upright line and its way back at the left of 80 rows of 8 tiles, one for each 8 px: 80
    // of them, 64 kept.
    let upright = path(&[(4.5, 0.0), (4.5, 639.9)]);
    assert_eq!(units(&upright, (8, 640)), 2 * 11 + 2 * 5 * 639 + 16 * 90);
    // Between the upright sides of a square, 39 pixels of each of its 40 rows: 2 units a row. The
    // box around it is free.
    let square = path(&[(4.0, 4.0), (44.0, 4.0), (44.0, 44.0), (4.0, 44.0)]);
    assert_eq!(
        units(&square, (2_000, 48)),
        4 * 11 + 5 * (1 + 40 + 1 + 40) + 40 * 2
    );
}

/// A tile that a path took is there for the next path of the glyph: its memory is paid for once.
#[test]
fn a_tile_is_paid_for_once_a_glyph() {
    let mut grid = FillGrid::default();
    let mut upright = Vec::new();
    upright.move_to((4.5, 0.0)).line_to((4.5, 639.9)).close();
    let units = |grid: &mut FillGrid| fill_for(grid, u64::MAX, &upright, (8, 640)).0;
    // The lines, and 16 of their 80 tiles past those kept.
    let lines = 2 * 11 + 2 * 5 * 639;
    assert_eq!(units(&mut grid), Some(lines + 16 * 90));
    assert_eq!(units(&mut grid), Some(lines));
    grid.free_large();
    assert_eq!(units(&mut grid), Some(lines + 16 * 90), "the next glyph");
}

/// A fill that runs out of work stops there, says so and leaves nothing in the grid, in both forms
/// of a mask.
#[test]
fn a_fill_stops_when_its_work_is_spent() {
    stops_when_its_work_is_spent(false, &zigzag(500, 300.0));
    // Of the widest dense mask that is about as high.
    stops_when_its_work_is_spent(true, &zigzag(100, 62.0));
}

fn stops_when_its_work_is_spent(is_dense: bool, case: &Case) {
    let mut grid = FillGrid::default();
    let size = (case.width, case.height);
    let mut fill = |most, commands: &[Command]| {
        // Each fill is a glyph's first, so its tiles are new.
        grid.free_large();
        let filled = fill_as(&mut grid, is_dense, most, commands, size);
        assert!(is_zero(&grid), "nothing of the shape is left");
        assert_eq!(grid.has_blocks(), !is_dense, "the form asked for");
        filled
    };
    let (took, whole) = fill(u64::MAX, &case.commands);
    let took = took.expect("there is no end of units");
    assert!(whole == case.by_zeno());
    assert_eq!(fill(took, &case.commands).0, Some(took));
    for most in [took - 1, took / 2, 1, 0] {
        let (filled, mask) = fill(most, &case.commands);
        assert_eq!(filled, None, "{most} of {took}");
        assert!(most > took / 2 || mask != whole, "a part of it is left out");
    }
    // The next path has all the work it needs.
    assert!(fill(u64::MAX, &case.commands).1 == whole);
    // Curves after the end of the work are passed over whole.
    let far = case.width as f32 - 10.0;
    let mut curves = Vec::new();
    curves.move_to((0.0, 0.0));
    for _ in 0..10 {
        curves.quad_to((0.0, far), (far, 0.0));
        curves.curve_to((far, far), (0.0, far), (0.0, 0.0));
    }
    let whole = fill(u64::MAX, &curves).0.expect("there is no end of units");
    assert_eq!(fill(whole / 3, &curves).0, None);
    // Without a budget, the grid fills as if nothing had been cut short.
    assert!(case.by_grid(&mut grid) == case.by_zeno());
}

/// A list's room goes up in the same steps whatever masks came before: 4 times the last one, or all
/// that the mask can need.
#[test]
fn a_small_mask_leaves_the_steps_alone() {
    // Lists of bytes, 64 of them kept beside a larger one.
    let mut list = Kept::new(64, 0u8);
    let mut held = |len, most| {
        list.grow(len, most);
        list.held_bytes()
    };
    assert_eq!(held(1, 240), 64);
    assert_eq!(held(65, 176), 64 + 176);
    assert_eq!(held(177, 1_088), 64 + 256);
    assert_eq!(held(257, 1_088), 64 + 1_024);
}

/// An outline of three points in a box of 2,044 px a side: the grid holds the tiles its two long
/// edges cross and not those of the box.
#[test]
fn an_empty_box_takes_few_tiles() {
    let side = 2044.0;
    let mut commands = Vec::new();
    commands.move_to((0.0, 0.0));
    commands.line_to((side, side));
    commands.line_to((side, side - 1.0));
    commands.close();
    let case = Case {
        commands,
        width: side as u32,
        height: side as u32,
        flipped: true,
        stroke: None,
    };
    let mut grid = FillGrid::default();
    assert!(case.by_grid(&mut grid) == case.by_zeno());
    // 256 tiles along the diagonal and those it cuts beside them, of 65,536 in the box.
    assert!(grid.tiles.len() <= 768, "{} tiles", grid.tiles.len());
    assert!(grid.held_bytes() < 1 << 20, "{} bytes", grid.held_bytes());
}

#[test]
fn a_fill_that_unwinds_leaves_no_shape() {
    for is_dense in [false, true] {
        unwinds_and_leaves_no_shape(is_dense);
    }
}

fn unwinds_and_leaves_no_shape(is_dense: bool) {
    let mut grid = FillGrid::default();
    let half_drawn = |grid: &mut FillGrid| {
        let placed = Placed {
            width: 20,
            height: 20,
            shift: Vector::ZERO,
            first_row: FirstRow::Lowest,
            is_dense,
        };
        // Within a budget of its own, which the fill after it does not take on.
        let work = Work::new(300);
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            grid.fill_within(&work, placed, (0, 0), &mut [0; 400], |edges| {
                edges.move_to((1.0, 1.0)).line_to((9.0, 18.0));
                panic!("a path that fails");
            });
        }));
        assert!(unwound.is_err());
        assert!(!is_zero(grid), "the shape is in the grid");
    };
    half_drawn(&mut grid);
    let case = zigzag(50, 20.0);
    assert!(case.by_grid(&mut grid) == case.by_zeno(), "the next fill");
    half_drawn(&mut grid);
    let held = grid.held_bytes();
    assert_eq!(crate::atlas::wiped_by(|| drop(grid)), held);
}

/// Any part of a mask is filled as the whole one is, byte for byte, with points left of it and
/// above it, whichever way its rows run.
#[test]
fn a_part_is_what_the_whole_mask_holds_there() {
    let mut random = Random(41);
    let mut grid = FillGrid::default();
    let mut inked = 0;
    for round in 0..3_000 {
        let (width, height) = (1 + random.below(90) as u32, 1 + random.below(90) as u32);
        let side = width.max(height) as f32;
        let mut p = || Point::new(random.coordinate(side), random.coordinate(side));
        let commands = vec![
            Command::MoveTo(p()),
            Command::LineTo(p()),
            Command::QuadTo(p(), p()),
            Command::CurveTo(p(), p(), p()),
            Command::Close,
        ];
        let case = Case {
            commands,
            width,
            height,
            flipped: round % 2 == 1,
            stroke: None,
        };
        let whole = case.by_grid(&mut grid);
        let (left, top) = (random.below(width.into()), random.below(height.into()));
        let columns = left as usize..=(left + random.below(u64::from(width) - left)) as usize;
        let rows = top as usize..=(top + random.below(u64::from(height) - top)) as usize;
        let mut part = vec![0; columns.clone().count() * rows.clone().count()];
        let placed = Placed {
            width: columns.clone().count() as u32,
            height: rows.clone().count() as u32,
            shift: Vector::ZERO,
            first_row: if case.flipped {
                FirstRow::Highest
            } else {
                FirstRow::Lowest
            },
            is_dense: false,
        };
        let lowest = if case.flipped {
            height - 1 - *rows.end() as u32
        } else {
            *rows.start() as u32
        };
        let work = Work::new(u64::MAX);
        let filled = grid.fill_within(&work, placed, (left as u32, lowest), &mut part, |edges| {
            zeno::apply(&case.commands, case.style(), case.flip(), edges);
        });
        assert!(filled);
        let there: Vec<u8> = rows
            .flat_map(|y| &whole[y * width as usize..][columns.clone()])
            .copied()
            .collect();
        assert!(part == there, "round {round}");
        inked += usize::from(part.iter().any(|c| *c > 0));
    }
    assert!(inked > 1_000, "{inked} parts had ink");
}
