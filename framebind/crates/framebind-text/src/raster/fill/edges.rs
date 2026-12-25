// Ported from zeno 0.3.3, `src/raster.rs` (`Rasterizer`, `split_quad`,
// `split_cubic`, `FixedPoint`). Copyright (c) 2020 Chad Brokaw. Used under the MIT
// licence (zeno is MIT OR Apache-2.0).
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of this
// software and associated documentation files (the "Software"), to deal in the Software
// without restriction, including without limitation the rights to use, copy, modify, merge,
// publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons
// to whom the Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all copies or
// substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
// INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR
// PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE
// FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
// DEALINGS IN THE SOFTWARE.

//! A path's edges, walked pixel by pixel into the grid. Points are taken in 24.8 fixed point,
//! curves are split in halves until a chord is close enough, and each line adds what it covers
//! to every pixel it crosses. The arithmetic is zeno's, so its rounding is too (see
//! [`super`]).
//!
//! No input makes it panic, overflow or run on:
//! - A point is held to [`MAX_FIXED`] each way (a NaN becomes 0), then the mask's origin is taken
//!   from it, which moves every point alike: a line spans less than 2^24 each way. A walk's
//!   products are taken in 64 bits: a line's two spans times a pixel can pass 2^31. Below that they
//!   are zeno's, whose 32 bits wrap.
//! - A line is walked by the sign of exact products, which moves it to the next pixel it
//!   crosses each time, so it ends after as many steps as there are pixels between its ends.
//! - Each split of a curve divides its distance from the chord by four, so the splits are
//!   bounded ([`MAX_CUBIC_SPLITS`]).

use zeno::{PathBuilder, Point, Vector};

use super::{CURVE_WORK, FillGrid, LINE_WORK, MAX_FILL_SIDE_PX, STEP_WORK};

/// The fraction bits of a coordinate.
pub(super) const PX_BITS: i32 = 8;

/// One pixel in fixed point.
pub(super) const ONE_PX: i32 = 1 << PX_BITS;

/// The furthest a point may lie from the mask's origin, in fixed point.
const MAX_FIXED: i32 = (MAX_FILL_SIDE_PX as i32 + 1) * ONE_PX - 1;

/// The most times a quadratic is halved. The deviation tested is below 2^25, and 2^6 or less
/// draws a chord: at most 10 halvings.
const MAX_QUAD_SPLITS: usize = 10;

/// The most times a cubic is halved. The deviations tested are below 2^26, and 2^7 or less
/// draws a chord: at most 10 halvings, and the halves' rounding can add a few more.
const MAX_CUBIC_SPLITS: usize = 16;

/// A point in fixed point.
#[derive(Clone, Copy, Default)]
struct Fixed {
    x: i32,
    y: i32,
}

impl Fixed {
    fn new(p: Point) -> Self {
        Fixed {
            x: to_fixed(p.x),
            y: to_fixed(p.y),
        }
    }
}

#[inline]
fn to_fixed(v: f32) -> i32 {
    ((v * ONE_PX as f32) as i32).clamp(-MAX_FIXED, MAX_FIXED)
}

/// The pixel a coordinate lies in.
#[inline]
fn pixel(v: i32) -> i32 {
    v >> PX_BITS
}

/// How far into its pixel a coordinate lies.
#[inline]
fn fraction(v: i32) -> i32 {
    v & (ONE_PX - 1)
}

/// Where a line's walk is: the pixel, and the point in it, each part from 0 to [`ONE_PX`].
#[derive(Clone, Copy)]
struct Spot {
    column: i32,
    row: i32,
    x: i32,
    y: i32,
}

impl Spot {
    fn new(p: Fixed) -> Self {
        Spot {
            column: pixel(p.x),
            row: pixel(p.y),
            x: fraction(p.x),
            y: fraction(p.y),
        }
    }

    fn same_pixel(&self, other: &Spot) -> bool {
        self.column == other.column && self.row == other.row
    }
}

/// The path being filled: what [`FillGrid::fill`] lends the code that draws it. Points are in
/// px on the mask, less the shift the fill was given. A contour left open is closed.
pub(crate) struct Edges<'a> {
    grid: &'a mut FillGrid,
    width: i32,
    height: i32,
    shift: Vector,
    /// The mask's first pixel, taken from every point.
    origin: Fixed,
    /// Where the contour started.
    start: Fixed,
    closed: bool,
    /// Where the pen is, and that point as it was given.
    pen: Fixed,
    current: Point,
    /// The pixel the pen is in, and what the edges added to it since they entered it. It is above
    /// the mask until the first contour starts, so what is drawn before is left out until it
    /// reaches the next pixel, as zeno does.
    column: i32,
    row: i32,
    cover: i32,
    area: i32,
}

impl<'a> Edges<'a> {
    pub(super) fn new(
        grid: &'a mut FillGrid,
        (width, height): (u32, u32),
        shift: Vector,
        (column, row): (u32, u32),
    ) -> Self {
        Edges {
            grid,
            width: width as i32,
            height: height as i32,
            shift,
            origin: Fixed {
                x: column as i32 * ONE_PX,
                y: row as i32 * ONE_PX,
            },
            start: Fixed::default(),
            closed: true,
            pen: Fixed::default(),
            current: Point::ZERO,
            column: 0,
            row: -1,
            cover: 0,
            area: 0,
        }
    }

    /// Closes the last contour and adds what is left to the grid.
    pub(super) fn finish(mut self) {
        self.close_open();
        self.flush();
    }

    fn close_open(&mut self) {
        if !self.closed {
            self.line(self.start);
        }
    }

    fn fixed(&self, p: Point) -> Fixed {
        let p = Fixed::new(p + self.shift);
        Fixed {
            x: p.x - self.origin.x,
            y: p.y - self.origin.y,
        }
    }

    /// Adds what the pixel left behind gathered to its cell.
    #[inline]
    fn flush(&mut self) {
        self.put(self.column, self.row, self.cover, self.area);
    }

    /// Adds to the cell of the pixel at `column` and `row`, when it has one: it lies on the mask,
    /// or left of it, where all pixels are one.
    #[inline]
    fn put(&mut self, column: i32, row: i32, cover: i32, area: i32) {
        let on_grid = (0..self.height).contains(&row) && column < self.width;
        if on_grid && (cover != 0 || area != 0) {
            let column = (column.max(-1) + 1) as usize;
            self.grid.add(column, row as usize, cover, area);
        }
    }

    /// Moves on to the pixel at `column` and `row`.
    #[inline]
    fn enter(&mut self, column: i32, row: i32) {
        self.flush();
        self.cover = 0;
        self.area = 0;
        self.column = column;
        self.row = row;
    }

    /// Adds an edge within one pixel, from `from` to (`x`, `y`) in it.
    #[inline]
    fn add(&mut self, from: &Spot, x: i32, y: i32) {
        let cover = y - from.y;
        self.cover = self.cover.wrapping_add(cover);
        self.area = self.area.wrapping_add(cover * (from.x + x));
    }

    /// Whether every one of `points` lies above the mask, or every one below it: what they
    /// draw covers nothing.
    fn misses(&self, points: &[Fixed]) -> bool {
        points.iter().all(|p| pixel(p.y) >= self.height) || points.iter().all(|p| p.y < 0)
    }

    fn line(&mut self, to: Fixed) {
        let from = std::mem::replace(&mut self.pen, to);
        // Free: it takes a few comparisons, less than reading its point or splitting its curve did.
        if self.misses(&[from, to]) {
            return;
        }
        let (mut at, end) = (Spot::new(from), Spot::new(to));
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let steps = at.column.abs_diff(end.column) + at.row.abs_diff(end.row);
        // A level line adds nothing to the pixels it passes: it is one step.
        let steps = if dy == 0 { steps.min(1) } else { steps };
        let units = LINE_WORK + u64::from(steps) * STEP_WORK;
        if !self.grid.allowance.pay(units) {
            return;
        }
        if !at.same_pixel(&end) {
            if dy == 0 {
                self.enter(end.column, end.row);
                return;
            }
            if dx == 0 {
                self.walk_upright(&mut at, end.row);
            } else {
                self.walk(&mut at, &end, dx, dy);
            }
        }
        self.add(&at, end.x, end.y);
    }

    /// Walks an upright line from `at` to the row `end`.
    fn walk_upright(&mut self, at: &mut Spot, end: i32) {
        let (step, leave, arrive) = if end > at.row {
            (1, ONE_PX, 0)
        } else {
            (-1, 0, ONE_PX)
        };
        self.add(at, at.x, leave);
        // The rows of the mask it runs all the way through.
        let (first, last) = (at.row.min(end) + 1, at.row.max(end));
        if at.column < self.width {
            let (cover, area) = (step * ONE_PX, step * ONE_PX * 2 * at.x);
            let column = (at.column.max(-1) + 1) as usize;
            for row in first.max(0)..last.min(self.height) {
                self.grid.add(column, row as usize, cover, area);
            }
        }
        (at.row, at.y) = (end, arrive);
        self.enter(at.column, at.row);
    }

    /// Walks a line of slope (`dx`, `dy`), neither zero, from `at` to the pixel of `end`.
    fn walk(&mut self, at: &mut Spot, end: &Spot, dx: i32, dy: i32) {
        // The spans' reciprocals, so that a crossing takes a multiplication and not a division.
        let columns = at.column.abs_diff(end.column);
        let rows = at.row.abs_diff(end.row);
        let per_dx = if columns > 0 {
            RECIPROCAL / dx.abs()
        } else {
            0
        };
        let per_dy = if rows > 0 { RECIPROCAL / dy.abs() } else { 0 };
        // The side a line leaves a pixel by is told by the sign of the cross product of the
        // line with the corner between the two sides it can leave by. `product` is the one of the
        // corner at (0, 0).
        let (wide_dx, wide_dy) = (i64::from(dx), i64::from(dy));
        let mut product = wide_dx * i64::from(at.y) - wide_dy * i64::from(at.x);
        let (across, down) = (wide_dx << PX_BITS, wide_dy << PX_BITS);
        let (mut column, mut row) = (self.column, self.row);
        let (mut cover, mut area) = (self.cover, self.area);
        for _ in 0..columns + rows {
            let sideways = match (dx > 0, dy > 0) {
                (true, true) => product - across + down <= 0,
                (true, false) => product + down >= 0,
                (false, true) => product - across > 0,
                (false, false) => product <= 0,
            };
            let (x, y);
            let before = product;
            match (sideways, dx > 0, dy > 0) {
                (true, true, _) => {
                    product += down;
                    (x, y) = (ONE_PX, crossing(product, per_dx));
                }
                (true, false, _) => {
                    product -= down;
                    (x, y) = (0, crossing(-before, per_dx));
                }
                (false, _, true) => {
                    product -= across;
                    (x, y) = (crossing(-product, per_dy), ONE_PX);
                }
                (false, _, false) => {
                    product += across;
                    (x, y) = (crossing(before, per_dy), 0);
                }
            }
            cover = cover.wrapping_add(y - at.y);
            area = area.wrapping_add((y - at.y) * (at.x + x));
            self.put(column, row, cover, area);
            (cover, area) = (0, 0);
            if sideways {
                (at.x, at.y) = (ONE_PX - x, y);
                at.column += dx.signum();
            } else {
                (at.x, at.y) = (x, ONE_PX - y);
                at.row += dy.signum();
            }
            (column, row) = (at.column, at.row);
        }
        (self.column, self.row) = (column, row);
        (self.cover, self.area) = (cover, area);
    }

    fn quad(&mut self, control: Fixed, to: Fixed) {
        let from = self.pen;
        if !self.grid.allowance.pay(CURVE_WORK) || self.misses(&[from, control, to]) {
            self.pen = to;
            return;
        }
        let off = |a: i32, b: i32, c: i32| (a + c - 2 * b).abs();
        let mut deviation = off(from.x, control.x, to.x).max(off(from.y, control.y, to.y));
        let mut lines = 1u32;
        while deviation > ONE_PX / 4 {
            deviation >>= 2;
            lines <<= 1;
        }
        // The pieces still to draw, the next one last, each from its end to its start.
        let mut arc = [Fixed::default(); 2 * MAX_QUAD_SPLITS + 3];
        arc[..3].copy_from_slice(&[to, control, from]);
        let mut at = 0;
        while lines > 0 {
            for _ in 0..lines.trailing_zeros() {
                split_quad(&mut arc[at..]);
                at += 2;
            }
            self.line(arc[at]);
            lines -= 1;
            at = at.saturating_sub(2);
        }
    }

    fn cubic(&mut self, control1: Fixed, control2: Fixed, to: Fixed) {
        let from = self.pen;
        if !self.grid.allowance.pay(CURVE_WORK) || self.misses(&[from, control1, control2, to]) {
            self.pen = to;
            return;
        }
        // The pieces still to draw, the next one last, each from its end to its start.
        let mut arc = [Fixed::default(); 3 * MAX_CUBIC_SPLITS + 4];
        arc[..4].copy_from_slice(&[to, control2, control1, from]);
        let mut at = 0;
        loop {
            if let Some(piece) = arc[at..].first_chunk_mut()
                && bends(piece)
            {
                split_cubic(piece);
                at += 3;
                continue;
            }
            self.line(arc[at]);
            if at == 0 {
                return;
            }
            at -= 3;
        }
    }
}

/// The fraction bits of a span's reciprocal.
const RECIPROCAL_BITS: i32 = 24;

/// One, less the last bit, as a span's reciprocal is a fraction of it.
const RECIPROCAL: i32 = (1 << RECIPROCAL_BITS) - 1;

/// Where a line crosses a pixel's side: `product` over a span, given the span's reciprocal.
/// Neither is negative.
#[inline]
fn crossing(product: i64, reciprocal: i32) -> i32 {
    ((product * i64::from(reciprocal)) >> RECIPROCAL_BITS) as i32
}

/// Whether the cubic `piece` starts with is too far from its chord to be drawn as one line.
#[inline]
fn bends(piece: &[Fixed; 7]) -> bool {
    let off = |a: i32, b: i32, c: i32| (2 * a - 3 * b + c).abs() > ONE_PX / 2;
    let [p0, p1, p2, p3, ..] = *piece;
    off(p0.x, p1.x, p3.x) || off(p0.y, p1.y, p3.y) || off(p3.x, p2.x, p0.x) || off(p3.y, p2.y, p0.y)
}

/// Splits the quadratic of the first 3 of `arc` into two, in the first 5.
fn split_quad(arc: &mut [Fixed]) {
    let halves = |p0: i32, p1: i32, p2: i32| {
        let (a, b) = (p0 + p1, p1 + p2);
        [a >> 1, (a + b) >> 2, b >> 1]
    };
    let [p0, p1, p2] = [arc[0], arc[1], arc[2]];
    let (x, y) = (halves(p0.x, p1.x, p2.x), halves(p0.y, p1.y, p2.y));
    for i in 0..3 {
        arc[1 + i] = Fixed { x: x[i], y: y[i] };
    }
    arc[4] = p2;
}

/// Splits the cubic of the first 4 of `arc` into two, in all 7.
fn split_cubic(arc: &mut [Fixed; 7]) {
    let halves = |p0: i32, p1: i32, p2: i32, p3: i32| {
        let (a, b, c) = (p0 + p1, p1 + p2, p2 + p3);
        let (ab, bc) = (a + b, b + c);
        [a >> 1, ab >> 2, (ab + bc) >> 3, bc >> 2, c >> 1]
    };
    let [p0, p1, p2, p3, ..] = *arc;
    let x = halves(p0.x, p1.x, p2.x, p3.x);
    let y = halves(p0.y, p1.y, p2.y, p3.y);
    for i in 0..5 {
        arc[1 + i] = Fixed { x: x[i], y: y[i] };
    }
    arc[6] = p3;
}

impl PathBuilder for Edges<'_> {
    fn current_point(&self) -> Point {
        self.current
    }

    fn move_to(&mut self, to: impl Into<Point>) -> &mut Self {
        self.close_open();
        self.current = to.into();
        self.closed = false;
        self.start = self.fixed(self.current);
        self.pen = self.start;
        self.enter(pixel(self.pen.x), pixel(self.pen.y));
        self
    }

    fn line_to(&mut self, to: impl Into<Point>) -> &mut Self {
        self.current = to.into();
        self.closed = false;
        self.line(self.fixed(self.current));
        self
    }

    fn quad_to(&mut self, control: impl Into<Point>, to: impl Into<Point>) -> &mut Self {
        self.current = to.into();
        self.closed = false;
        self.quad(self.fixed(control.into()), self.fixed(self.current));
        self
    }

    fn curve_to(
        &mut self,
        control1: impl Into<Point>,
        control2: impl Into<Point>,
        to: impl Into<Point>,
    ) -> &mut Self {
        self.current = to.into();
        self.closed = false;
        let (c1, c2) = (self.fixed(control1.into()), self.fixed(control2.into()));
        self.cubic(c1, c2, self.fixed(self.current));
        self
    }

    fn close(&mut self) -> &mut Self {
        self.line(self.start);
        self.closed = true;
        self
    }
}
