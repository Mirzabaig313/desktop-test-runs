// Ported from swash 0.2.10, `src/scale/outline.rs` (`LayerMut::embolden`, `embolden`,
// `compute_winding`). Copyright (c) 2020 Chad Brokaw. Used under the MIT licence (swash is
// Apache-2.0 OR MIT).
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

//! Synthetic bold: FreeType's rule (`FT_Outline_EmboldenXY`) as swash ports it, so bold
//! glyphs keep the pixels they had when swash drew them. Each contour's points move outward
//! by the strength, along the bisector of the edges that meet at them, as far as the shorter
//! edge allows.

use zeno::{Point, Verb};

/// Moves every contour of the outline `points` and `verbs` (one point per line, two per
/// quadratic, three per cubic, one per move) outward by `x` and `y` px. The direction is the
/// winding of all the points together, as swash reads it.
pub(super) fn embolden(points: &mut [Point], verbs: &[Verb], x: f32, y: f32) {
    let winding = winding(points);
    let mut start = 0;
    let mut end = 0;
    for verb in verbs {
        match verb {
            Verb::MoveTo | Verb::Close => {
                let Some(contour) = points.get_mut(start..end) else {
                    return;
                };
                if !contour.is_empty() {
                    embolden_contour(contour, winding, x, y);
                }
                start = end;
                if *verb == Verb::MoveTo {
                    end += 1;
                }
            }
            Verb::LineTo => end += 1,
            Verb::QuadTo => end += 2,
            Verb::CurveTo => end += 3,
        }
    }
    if end > start
        && let Some(contour) = points.get_mut(start..end)
    {
        embolden_contour(contour, winding, x, y);
    }
}

/// Moves one closed contour's points outward (FreeType's walk, as swash writes it: `i` is the
/// point being moved, `j` the end of the edge leaving it, `k` the first point that was moved,
/// where the walk stops).
fn embolden_contour(points: &mut [Point], winding: Winding, x: f32, y: f32) {
    if points.is_empty() {
        return;
    }
    let last = points.len() - 1;
    let next = |n: usize| if n < last { n + 1 } else { 0 };
    let mut i = last;
    let mut j = 0;
    let mut k = usize::MAX;
    let mut in_len = 0.0;
    let mut anchor_len = 0.0;
    let mut anchor = Point::ZERO;
    let mut in_dir = Point::ZERO;
    while j != i && i != k {
        let (out, out_len) = if j != k {
            let out = points[j] - points[i];
            let len = out.length();
            if len == 0.0 {
                j = next(j);
                continue;
            }
            let s = 1.0 / len;
            (Point::new(out.x * s, out.y * s), len)
        } else {
            (anchor, anchor_len)
        };
        if in_len != 0.0 {
            if k == usize::MAX {
                k = i;
                anchor = in_dir;
                anchor_len = in_len;
            }
            let shift = corner_shift(in_dir, out, in_len.min(out_len), winding, (x, y));
            while i != j {
                points[i].x += x + shift.x;
                points[i].y += y + shift.y;
                i = next(i);
            }
        } else {
            i = j;
        }
        in_dir = out;
        in_len = out_len;
        j = next(j);
    }
}

/// How far a corner between the unit edges `in_dir` and `out` moves beyond the strength,
/// along their bisector: none for a corner sharper than about 160 degrees, and at most the
/// length `l` of the shorter edge.
fn corner_shift(in_dir: Point, out: Point, l: f32, winding: Winding, (x, y): (f32, f32)) -> Point {
    let mut d = in_dir.x * out.x + in_dir.y * out.y;
    if d <= -0.9396 {
        return Point::ZERO;
    }
    d += 1.0;
    let mut sx = in_dir.y + out.y;
    let mut sy = in_dir.x + out.x;
    let mut q = out.x * in_dir.y - out.y * in_dir.x;
    if winding == Winding::Clockwise {
        sx = -sx;
        q = -q;
    } else {
        sy = -sy;
    }
    sx = if x * q <= l * d {
        sx * x / d
    } else {
        sx * l / q
    };
    sy = if y * q <= l * d {
        sy * y / d
    } else {
        sy * l / q
    };
    Point::new(sx, sy)
}

/// The direction of an outline's points, from the sign of their shoelace area.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Winding {
    /// A positive area.
    CounterClockwise,
    /// Zero or a negative area.
    Clockwise,
}

fn winding(points: &[Point]) -> Winding {
    let Some(&last) = points.last() else {
        return Winding::Clockwise;
    };
    let mut area = 0.0;
    let mut prev = last;
    for &cur in points {
        area += (cur.y - prev.y) * (cur.x + prev.x);
        prev = cur;
    }
    if area > 0.0 {
        Winding::CounterClockwise
    } else {
        Winding::Clockwise
    }
}
