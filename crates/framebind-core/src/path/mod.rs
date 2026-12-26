//! The outline of lines and curves a canvas fills or strokes.

use std::fmt;

use zeroize::{DefaultIsZeroes, Zeroize};

use crate::MAX_DP;
use crate::canvas::PaintRect;

/// The most verbs (moves, lines, curves and closes) one [`Path`] holds. An add past it is
/// refused: the path keeps what it had, refuses every later add, and [`Path::is_cut`] is true.
pub const MAX_PATH_VERBS: usize = 1024;

/// The most points (end points and control points) one [`Path`] holds, refused past it as
/// [`MAX_PATH_VERBS`] is. A move or a line adds one point, a quadratic curve two, a cubic curve
/// three and a close none, so a path that reaches [`MAX_PATH_VERBS`] holds at most 3,072
/// points and the verb bound refuses first.
pub const MAX_PATH_POINTS: usize = 4096;

// The docs say the verb bound refuses first: a verb adds at most three points.
const _: () = assert!(3 * MAX_PATH_VERBS <= MAX_PATH_POINTS);

/// How a filled [`Path`] decides which points are inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FillRule {
    /// Inside where the outline winds round the point a number of times other than zero,
    /// each turn counted by its direction: an inner outline drawn the other way round cuts a
    /// hole, one drawn the same way does not.
    #[default]
    NonZero,
    /// Inside where a ray from the point crosses the outline an odd number of times: an inner
    /// outline cuts a hole whichever way it is drawn.
    EvenOdd,
}

/// One step of a [`Path`]; its points are in [`Path`]'s point list, in order.
///
/// `repr(u8)` with `Move` first and the default: the wipe writes the default over each verb,
/// which `DefaultIsZeroes` needs to be the all-zero byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Verb {
    /// Starts a subpath at one point.
    #[default]
    Move = 0,
    /// A straight line to one point.
    Line,
    /// A quadratic curve: a control point, then the end point.
    Quad,
    /// A cubic curve: two control points, then the end point.
    Cubic,
    /// A straight line back to the subpath's first point, which ends the subpath.
    Close,
}

impl DefaultIsZeroes for Verb {}

/// An outline of straight lines and quadratic and cubic curves, in the canvas's dp, built
/// before a paint (adding to it allocates).
///
/// Each subpath starts with [`move_to`](Self::move_to) and may end with
/// [`close`](Self::close). A line, a curve or a close with no subpath open (before the first
/// move, or after a close) is refused. An add with a point that is not finite is refused, and
/// the path stays as it was, except that a refused move ends the open subpath, so a line, a
/// curve or a close after it is refused until a move with a finite point. A finite point is
/// held to ±[`MAX_DP`] dp. Past [`MAX_PATH_VERBS`] or [`MAX_PATH_POINTS`] the add is refused,
/// the path keeps what it had and refuses every later add, and [`is_cut`](Self::is_cut) is
/// true. The add methods return the path, so calls chain. `Debug` shows the verb and point
/// counts only, never a point.
///
/// A path can trace what a user drew, such as a signature, so it wipes its verbs and points
/// when it drops, and never lets its lists grow by moving to a larger block on their own: it
/// copies them into a new block and wipes the old one, so no copy is left in freed memory. A
/// clone is a path of its own and wipes itself the same way. The test of this
/// (`framebind-test`'s `path_wipe`) watches the point bytes only, so it does not show the verbs
/// wiped; and the wipe does not reach the caller's own copies of the points, nor a command list
/// made from the path.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct Path {
    verbs: Vec<Verb>,
    points: Vec<(f32, f32)>,
    /// Whether a subpath is open: a move started it and no close has ended it.
    open: bool,
    cut: bool,
    /// The verb and point bounds, smaller in tests so the point bound can be reached.
    #[cfg(test)]
    limits: (usize, usize),
}

impl Path {
    /// An empty path. It does not allocate.
    pub const fn new() -> Path {
        Path {
            verbs: Vec::new(),
            points: Vec::new(),
            open: false,
            cut: false,
            #[cfg(test)]
            limits: (MAX_PATH_VERBS, MAX_PATH_POINTS),
        }
    }

    /// An empty path with bounds of `verbs` and `points` in place of the crate's.
    #[cfg(test)]
    fn with_limits(verbs: usize, points: usize) -> Path {
        let mut path = Path::new();
        path.limits = (verbs, points);
        path
    }

    /// Starts a subpath at `to`.
    pub fn move_to(&mut self, to: (f32, f32)) -> &mut Path {
        self.add(Verb::Move, &[to])
    }

    /// A straight line from the current point to `to`.
    pub fn line_to(&mut self, to: (f32, f32)) -> &mut Path {
        self.add(Verb::Line, &[to])
    }

    /// A quadratic curve from the current point to `to`, pulled towards `control`.
    pub fn quad_to(&mut self, control: (f32, f32), to: (f32, f32)) -> &mut Path {
        self.add(Verb::Quad, &[control, to])
    }

    /// A cubic curve from the current point to `to`, leaving towards `control1` and arriving
    /// from `control2`.
    pub fn cubic_to(
        &mut self,
        control1: (f32, f32),
        control2: (f32, f32),
        to: (f32, f32),
    ) -> &mut Path {
        self.add(Verb::Cubic, &[control1, control2, to])
    }

    /// A straight line back to the subpath's first point, which ends the subpath.
    pub fn close(&mut self) -> &mut Path {
        self.add(Verb::Close, &[])
    }

    /// Whether an add was refused at [`MAX_PATH_VERBS`] or [`MAX_PATH_POINTS`], so the path
    /// holds less than was asked.
    pub fn is_cut(&self) -> bool {
        self.cut
    }

    /// The smallest rectangle that holds every point, control points included, so it holds
    /// the outline too; `None` for an empty path.
    pub fn bounds(&self) -> Option<PaintRect> {
        let (&first, rest) = self.points.split_first()?;
        let (mut min, mut max) = (first, first);
        for &(x, y) in rest {
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x), max.1.max(y));
        }
        Some(PaintRect::new(min.0, min.1, max.0 - min.0, max.1 - min.1))
    }

    /// Adds `verb` with its `points`, or refuses it as the type's doc says.
    fn add(&mut self, verb: Verb, points: &[(f32, f32)]) -> &mut Path {
        let finite = points.iter().all(|p| p.0.is_finite() && p.1.is_finite());
        if !finite && verb == Verb::Move {
            // The next line must not join the old subpath to where the app meant to move.
            self.open = false;
        }
        let needs_open = verb != Verb::Move;
        if self.cut || !finite || (needs_open && !self.open) {
            return self;
        }
        let (max_verbs, max_points) = self.limits();
        if self.verbs.len() >= max_verbs || self.points.len() + points.len() > max_points {
            self.cut = true;
            return self;
        }
        grow_wiped(&mut self.verbs, 1, max_verbs);
        grow_wiped(&mut self.points, points.len(), max_points);
        // Neither call below reallocates: the room was made above.
        self.verbs.push(verb);
        let held = |v: f32| v.clamp(-MAX_DP, MAX_DP);
        self.points
            .extend(points.iter().map(|&(x, y)| (held(x), held(y))));
        self.open = verb != Verb::Close;
        self
    }

    /// The verb and point bounds.
    #[cfg(not(test))]
    fn limits(&self) -> (usize, usize) {
        (MAX_PATH_VERBS, MAX_PATH_POINTS)
    }

    /// The verb and point bounds: a test's.
    #[cfg(test)]
    fn limits(&self) -> (usize, usize) {
        self.limits
    }
}

/// Makes room in `list` for `more` items without letting it reallocate on its own, which
/// would free the old block unwiped: past its capacity, the items move into a new list of
/// twice the capacity (at least what is needed, at most `bound`) and the old one is wiped.
/// `bound` is at least the length needed, as the caller checked.
fn grow_wiped<T: Zeroize + Copy>(list: &mut Vec<T>, more: usize, bound: usize) {
    let needed = list.len() + more;
    if needed <= list.capacity() {
        return;
    }
    let mut grown = Vec::with_capacity(needed.max(2 * list.capacity()).min(bound));
    grown.extend_from_slice(list);
    let mut old = std::mem::replace(list, grown);
    old.zeroize();
}

impl Default for Path {
    fn default() -> Path {
        Path::new()
    }
}

impl Drop for Path {
    // `Vec`'s wipe covers its spare capacity too, where a shorter list left old bytes.
    fn drop(&mut self) {
        self.verbs.zeroize();
        self.points.zeroize();
    }
}

impl fmt::Debug for Path {
    // Counts only: a path can trace what a user drew, such as a signature.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Path")
            .field("verbs", &self.verbs.len())
            .field("points", &self.points.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
