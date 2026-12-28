//! The cost model of the opaque path.
//!
//! Quads are cut and grouped by the packer's own code. With depth, the area of a primitive under
//! the interiors of later quads is hidden. It is found without allocating: the primitive's box is
//! cut around one interior at a time, into up to four boxes that stay open. Rectangles count pixel
//! centres, like the rasteriser, and lines count continuous area. Interiors under a nearer interior
//! are not counted as hidden.

use super::{Class, FrameCost, Polygon, View, area, pixel_bounds, polygon_area_in};
use crate::clip::snap_clip;
use crate::damage::rect_reach;
use crate::geometry::Size;
use crate::instances::{OpaqueInstance, QuadInstance, quad_instance_of};
use crate::pack::opaque::{FrameOrdering, Progress, RunBuilder, RunCount, Split, split_quad};
use crate::scene::{Bounds, Clipped, Quad};

/// Counts the runs the packer would close, using its own [`RunBuilder`].
pub(super) struct RunTally {
    runs: RunBuilder<RunCount>,
    at: Progress,
}

impl RunTally {
    pub(super) fn new(ordering: FrameOrdering) -> Self {
        Self {
            runs: RunBuilder::new(RunCount::default(), ordering),
            at: Progress::default(),
        }
    }

    /// Adds the next quad and returns how the packer cuts it.
    pub(super) fn quad(&mut self, q: &Clipped<Quad>, surface: Size) -> Split {
        let snapped = snap_clip(q.clip.to_array(), surface);
        let cut = split_quad(&quad_instance_of(q), snapped, surface);
        let reach = rect_reach(q.item.bounds);
        self.runs.quad(self.at, &cut, (snapped, surface), reach);
        self.at.take(&cut);
        cut
    }

    /// Another kind follows, which ends the open run.
    pub(super) fn other_kind(&mut self) {
        self.runs.close(self.at);
    }

    /// Ends the last run.
    pub(super) fn finish(mut self) -> RunCount {
        self.other_kind();
        self.runs.into_sink()
    }
}

/// The most boxes that wait in [`Open::area`]. A box that does not fit counts as open, so the model
/// may hide too little but never too much.
pub(super) const MAX_OPEN_BOXES: usize = 64;

/// The shaded part of a primitive.
#[derive(Clone, Copy)]
pub(super) enum Region {
    Rect(Bounds),
    /// A line's rotated quad, drawn only inside `within`.
    Line {
        quad: Polygon,
        within: Bounds,
    },
}

impl Region {
    /// A box around the region.
    fn bounds(&self) -> Bounds {
        match self {
            Region::Rect(b) => centre_pixels(*b),
            Region::Line { within, .. } => *within,
        }
    }

    /// The region's area inside `b`, a box of whole pixels.
    fn area_in(&self, b: Bounds) -> f64 {
        match self {
            Region::Rect(r) => area(centre_pixels(*r).intersect(b)),
            Region::Line { quad, within } => polygon_area_in(quad, within.intersect(b)),
        }
    }
}

impl FrameCost {
    /// Adds an opaque quad as its interior and strips. Returns false, adding nothing, when it has
    /// no interior.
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

    /// Moves the hidden part of an instance's area from `class` to [`FrameCost::hidden`], when
    /// depth orders the frame. Hidden area counts pixel centres while the class holds continuous
    /// area, so a class can fall slightly too far. It is not clamped, which keeps the total right.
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

/// Finds the part of a region that no later interior covers.
struct Open<'a> {
    region: &'a Region,
    view: View<'a>,
}

impl Open<'_> {
    /// The open area inside `b`, looking at the quads from `first` on. The first interior that
    /// meets a box cuts it, and its pieces wait to be tested against the quads after that one.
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

    /// The first quad from `first` on whose interior meets `b`.
    fn first_interior(&self, b: Bounds, first: usize) -> Option<(usize, Bounds)> {
        (first..self.view.scene.quads.len())
            .find_map(|later| Some((later, self.interior_in(later, b)?)))
    }

    /// The interior of quad `at`, if it meets `b`.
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

/// The pixels whose centres lie in `b`, with the left and top edge included, as the rasteriser
/// covers them.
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

/// `b` without `hole`: above, below, left and right of it.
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
