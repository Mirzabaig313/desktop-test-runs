//! The cost model under stage 2: the interiors, the strips and the area a later interior hides.
//!
//! With the opaque path on, an opaque quad is cut as the packer cuts it
//! (`pack::opaque::split_quad`): its interior is drawn flat, so its area is `opaque_flat`, and
//! its strips are quad-shader instances of the quad's own class, each over the part of the quad
//! inside the strip. The quad's area is the interior plus the strips, so cutting changes no
//! total.
//!
//! With depth, a fragment of pass B whose pixel holds the interior of a later quad fails the
//! depth test before it is shaded. Its area is `hidden`, and it leaves the class the fragment
//! was in. The interiors of pass A are not priced as hidden where a nearer interior covers
//! them, as the reference's `hidden_under_interiors` count leaves them out. The two are equal
//! on whole-pixel rectangles, and a rectangle with an edge between pixels is counted as the
//! reference counts it, by the pixel centres it holds, so they are equal there too (a line's
//! rotated quad is still priced by its continuous area). Primitives are ordered by their place in the scene's draw order, as the paint-order
//! numbers are: a quad's later quads are those after it in the quad array, and any other
//! primitive's are those the walk has not reached yet.
//!
//! The hidden area of a primitive is the area of its shaded region under the union of the
//! interiors that come later, found without allocating: the region's bounding box is cut around
//! one interior at a time into up to four boxes that interior leaves open, and each box goes on
//! to the next interior. Interiors are cut again from their quads where they are needed, and
//! a quad whose bounds miss the box is skipped before it is cut.

use super::{Class, FrameCost, Polygon, View, area, pixel_bounds, polygon_area_in};
use crate::clip::snap_clip;
use crate::damage::rect_reach;
use crate::geometry::Size;
use crate::instances::{OpaqueInstance, QuadInstance, quad_instance_of};
use crate::pack::opaque::{FrameOrdering, Progress, RunBuilder, RunCount, Split, split_quad};
use crate::scene::{Bounds, Clipped, Quad};

/// The runs the packer closes over the quads a cost walk has reached, counted and not kept: the
/// walk feeds the packer's own `RunBuilder`, so a run ends where the packer ends it.
pub(super) struct RunTally {
    runs: RunBuilder<RunCount>,
    at: Progress,
}

impl RunTally {
    /// A tally of a frame ordered by `ordering`, before its first quad.
    pub(super) fn new(ordering: FrameOrdering) -> Self {
        Self {
            runs: RunBuilder::new(RunCount::default(), ordering),
            at: Progress::default(),
        }
    }

    /// Takes `q`, the next quad in draw order, and gives back how the packer cuts it.
    pub(super) fn quad(&mut self, q: &Clipped<Quad>, surface: Size) -> Split {
        let snapped = snap_clip(q.clip.to_array(), surface);
        let cut = split_quad(&quad_instance_of(q), snapped, surface);
        let reach = rect_reach(q.item.bounds);
        self.runs.quad(self.at, &cut, (snapped, surface), reach);
        self.at.take(&cut);
        cut
    }

    /// An instance of another kind is next: the open run ends.
    pub(super) fn other_kind(&mut self) {
        self.runs.close(self.at);
    }

    /// Ends the last run and gives the count of the runs that draw something.
    pub(super) fn finish(mut self) -> RunCount {
        self.other_kind();
        self.runs.into_sink()
    }
}

/// The most boxes the search for the open area of one region holds at once. Each interior that
/// cuts a box leaves up to four, so a chain of cuts holds three more for each. A box that does
/// not fit is counted as open as it is, with no further cut: the model then hides less than the
/// interiors cover, never more.
pub(super) const MAX_OPEN_BOXES: usize = 64;

/// The part of a primitive the shaders run on, for the area under later interiors.
#[derive(Clone, Copy)]
pub(super) enum Region {
    /// A rectangle.
    Rect(Bounds),
    /// A line's rotated quad, drawn only inside `within`.
    Line { quad: Polygon, within: Bounds },
}

impl Region {
    /// A box that holds the whole region: a rectangle's fragments lie in the whole pixels whose
    /// centres it holds.
    fn bounds(&self) -> Bounds {
        match self {
            Region::Rect(b) => centre_pixels(*b),
            Region::Line { within, .. } => *within,
        }
    }

    /// The region's area inside `b`, a box of whole pixels. A rectangle's is the count of the
    /// fragments it makes there: the pixels whose centres it holds, as the rasteriser covers
    /// them, so an edge between pixels adds a whole pixel or none and never a fraction.
    fn area_in(&self, b: Bounds) -> f64 {
        match self {
            Region::Rect(r) => area(centre_pixels(*r).intersect(b)),
            Region::Line { quad, within } => polygon_area_in(quad, within.intersect(b)),
        }
    }
}

impl FrameCost {
    /// Adds the opaque quad `q` as the opaque path draws it, when it has an interior: the
    /// interior in `opaque_flat` and the strips in `class`. Gives the quad back (`false`) when it
    /// has none, for the caller to add whole.
    pub(super) fn add_cut_quad(
        &mut self,
        q: &Clipped<Quad>,
        class: Class,
        (cut, view): (Split, View),
    ) -> bool {
        let Some(interior) = cut.interior else {
            return false;
        };
        let flat = area(pixel_bounds(interior));
        self.record::<OpaqueInstance>(Class::OpaqueFlat, (flat, flat));
        let raster = Bounds::covered(q.item.bounds).intersect(view.screen);
        for strip in cut.strips() {
            let part = raster.intersect(pixel_bounds(*strip));
            let drawn = area(part);
            self.record::<QuadInstance>(class, (drawn, drawn));
            self.hide(class, view, || Region::Rect(part));
        }
        true
    }

    /// Takes from `class` the area of the region that the interiors of later quads cover, when
    /// depth orders the frame, and counts it as hidden. The region is made only then. The
    /// hidden area of a rectangle is a count of pixel centres and the class holds continuous
    /// areas, so a small primitive's class can fall by a fraction of a pixel more than it holds
    /// until the others are added; the area is not clamped, so the shaded area and the hidden
    /// area stay the area drawn without the path.
    pub(super) fn hide(&mut self, class: Class, view: View, region: impl FnOnce() -> Region) {
        if view.opaque != Some(FrameOrdering::Depth) {
            return;
        }
        let hidden = hidden_area(&region(), view);
        if hidden <= 0.0 {
            return;
        }
        let counted = self.class_mut(class);
        counted.area_px -= hidden;
        self.hidden.add(hidden);
    }
}

/// The area of `region` under the interiors of the quads from `view.later_quads` on.
fn hidden_area(region: &Region, view: View) -> f64 {
    if view.later_quads >= view.scene.quads.len() {
        return 0.0;
    }
    let whole = region.bounds();
    let open = Open { region, view }.area(whole, view.later_quads);
    (region.area_in(whole) - open).max(0.0)
}

/// A region and the quads whose interiors cover it.
struct Open<'a> {
    region: &'a Region,
    view: View<'a>,
}

impl Open<'_> {
    /// The area of the region inside `b` that no interior of the quads from `first` on covers.
    /// Boxes wait in a list of [`MAX_OPEN_BOXES`]: each is cut by the first interior that
    /// meets it, and the pieces wait for the interiors after that one. A piece that does not
    /// fit the list counts as open as it is.
    fn area(&self, b: Bounds, first: usize) -> f64 {
        let mut waiting = [(Bounds::default(), 0); MAX_OPEN_BOXES];
        waiting[0] = (b, first);
        let mut len = 1;
        let mut open = 0.0;
        while len > 0 {
            len -= 1;
            let (b, first) = waiting[len];
            if b.is_empty() || self.region.area_in(b) <= 0.0 {
                continue;
            }
            let Some((later, interior)) = self.first_interior(b, first) else {
                open += self.region.area_in(b);
                continue;
            };
            for piece in around(b, interior).into_iter().filter(|p| !p.is_empty()) {
                if len < MAX_OPEN_BOXES {
                    waiting[len] = (piece, later + 1);
                    len += 1;
                } else {
                    open += self.region.area_in(piece);
                }
            }
        }
        open
    }

    /// The first quad from `first` on whose interior meets `b`, with that interior.
    fn first_interior(&self, b: Bounds, first: usize) -> Option<(usize, Bounds)> {
        (first..self.view.scene.quads.len())
            .find_map(|later| Some((later, self.interior_in(later, b)?)))
    }

    /// The interior of quad `at`, when it has one that meets `b`.
    fn interior_in(&self, at: usize, b: Bounds) -> Option<Bounds> {
        let q = &self.view.scene.quads[at];
        if Bounds::covered(q.item.bounds).intersect(b).is_empty() {
            return None;
        }
        let snapped = snap_clip(q.clip.to_array(), self.view.surface);
        let cut = split_quad(&quad_instance_of(q), snapped, self.view.surface);
        let interior = pixel_bounds(cut.interior?);
        (!interior.intersect(b).is_empty()).then_some(interior)
    }
}

/// The whole pixels whose centres lie in `b`: a pixel `n` is in when `x0 <= n + 0.5 < x1`, left
/// and top edges included and right and bottom excluded, as the rasteriser covers a rectangle
/// and the reference does. A box with no area, or a NaN edge, gives an empty one.
fn centre_pixels(b: Bounds) -> Bounds {
    if b.is_empty() {
        return Bounds::default();
    }
    let first = |edge: f32| (edge - 0.5).ceil();
    Bounds {
        x0: first(b.x0),
        y0: first(b.y0),
        x1: first(b.x1),
        y1: first(b.y1),
    }
}

/// `b` less `hole`, as the four boxes it leaves: above, below, left and right of the hole's
/// overlap with `b`. A box with no area is empty.
fn around(b: Bounds, hole: Bounds) -> [Bounds; 4] {
    let h = hole.intersect(b);
    [
        Bounds {
            x0: b.x0,
            y0: b.y0,
            x1: b.x1,
            y1: h.y0,
        },
        Bounds {
            x0: b.x0,
            y0: h.y1,
            x1: b.x1,
            y1: b.y1,
        },
        Bounds {
            x0: b.x0,
            y0: h.y0,
            x1: h.x0,
            y1: h.y1,
        },
        Bounds {
            x0: h.x1,
            y0: h.y0,
            x1: b.x1,
            y1: h.y1,
        },
    ]
}
