//! How a surface's page lies on the page target: whole, or cut into strips.
//!
//! One target serves every surface of a frame, one after another. As large as the widest and as the
//! tallest of them, it would be as large as the window for a toolbar beside a sidebar (22 MB at 3024 x
//! 1964 px, where the two pages alone are 2.2 and 4.0 MB). So it is as wide as the widest page, and a
//! taller page than it is high is cut into strips, each the page's width:
//!
//! - **Side by side.** The strips of a narrow page lie next to each other, as many as the target is wide
//!   for, and are drawn in one pass. The target is only as high as that needs ([`target_size`]).
//! - **One after another.** Where they do not fit in one row, each row is a pass of its own, shrunk before
//!   the next one is drawn over it. That starts at a page higher than [`MAX_PAGE_HEIGHT_PX`], such as a
//!   sheet as large as a phone's screen, whatever its width.
//!
//! A strip draws every run of the backdrop that meets it, at its own place and scissored to it. The
//! strips' sides are even, so each holds whole half-size texels: the shrink, which reads two by two pixels
//! and no pixel twice, gives the texels a page in one piece gives, with no seam.

use super::{GlassSurface, TARGET_STEP_PX};
use crate::clip::PixelRect;
use crate::geometry::Size;

/// The most rows of the page target, in surface px, a multiple of [`TARGET_STEP_PX`]. A page higher than it that is as wide as the target is
/// drawn in passes, one strip each. It holds the bars and buttons of a phone and of a Mac whole.
pub(crate) const MAX_PAGE_HEIGHT_PX: u32 = 1024;

/// The least rows of the target a cut page asks for, in surface px, so no page is cut into more than 32
/// strips: a page has at most 8,192 rows
/// ([`MAX_BACKDROP_SIDE_PX`](super::MAX_BACKDROP_SIDE_PX)).
const MIN_STRIP_PX: u32 = 256;

const _: () = assert!(MAX_PAGE_HEIGHT_PX.is_multiple_of(TARGET_STEP_PX));

/// The target for `pages`, in surface px: as wide as the widest, and the lowest on which each is drawn in
/// as few passes as on one [`MAX_PAGE_HEIGHT_PX`] high. The rows that a backend's texture has in any case
/// ([`TARGET_STEP_PX`]) count, up to the highest page, so no page is cut for nothing. Empty for no page.
pub(super) fn target_size(pages: impl Iterator<Item = PixelRect> + Clone) -> Size {
    let w = pages.clone().map(|page| page.w).max().unwrap_or(0);
    let highest = pages.clone().map(|page| page.h).max().unwrap_or(0);
    let h = pages.map(|page| least_height(page, w)).max().unwrap_or(0);
    Size {
        w,
        h: h.next_multiple_of(TARGET_STEP_PX).min(highest),
    }
}

/// The fewest rows, an even count, of a target `width` px wide that take `page` in as few passes as
/// [`MAX_PAGE_HEIGHT_PX`] rows do. `page` is no wider than the target and has a pixel.
fn least_height(page: PixelRect, width: u32) -> u32 {
    let in_a_row = width / page.w;
    let passes = page.h.div_ceil(MAX_PAGE_HEIGHT_PX).div_ceil(in_a_row);
    let strip = page.h.div_ceil(passes * in_a_row).next_multiple_of(2);
    strip.max(MIN_STRIP_PX).min(page.h)
}

/// How one surface's page is cut on the frame's page target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PageCut {
    /// How many strips it has.
    pub(super) strips: u16,
    /// How many of them one pass draws side by side.
    pub(super) in_a_row: u16,
}

impl PageCut {
    /// The cut of `page` on `target` ([`target_size`] of it among others).
    pub(super) fn of(page: PixelRect, target: Size) -> PageCut {
        PageCut {
            strips: page.h.div_ceil(target.h) as u16,
            in_a_row: (target.w / page.w) as u16,
        }
    }
}

/// One strip of a surface's page on the page target: where a pass draws it, and what the shrink reads of
/// it and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageStrip {
    /// Where it lies on the page target: what its draws are scissored to.
    pub(crate) place: PixelRect,
    /// Its part of the surface's region on level 0: what its shrink writes.
    pub(crate) region: PixelRect,
    /// The surface pixel at the corner of `place`.
    corner: [u32; 2],
    /// The surface's reach inside the strip, in surface px.
    held: PixelRect,
}

impl PageStrip {
    /// Strip `index` of `surface`'s page on `target`, or `None` past its last one and on a target its page
    /// does not lie on.
    pub(super) fn of(surface: &GlassSurface, target: Size, index: u16) -> Option<PageStrip> {
        let page = surface.page();
        if target.w < page.w || target.h == 0 {
            return None;
        }
        let cut = PageCut::of(page, target);
        if index >= cut.strips {
            return None;
        }
        let top = u32::from(index) * target.h;
        let h = target.h.min(page.h - top);
        let corner = [page.x, page.y + top];
        let reach = surface.reach;
        let first = reach.y.max(corner[1]);
        let end = (reach.y + reach.h).min(corner[1] + h);
        Some(PageStrip {
            place: PixelRect {
                x: u32::from(index % cut.in_a_row) * page.w,
                y: 0,
                w: page.w,
                h,
            },
            region: PixelRect {
                y: surface.region.y + top / 2,
                h: h / 2,
                ..surface.region
            },
            corner,
            held: PixelRect {
                y: first,
                h: end - first,
                ..reach
            },
        })
    }

    /// The surface position of the page target's corner, by which the strip's draws are moved: past the
    /// surface's own edge, below 0, for a strip that lies farther right than its surface does.
    pub(crate) fn target_corner(&self) -> [f32; 2] {
        [0, 1].map(|axis| self.corner[axis] as f32 - [self.place.x, self.place.y][axis] as f32)
    }

    /// What the shrink reads of the page target: the surface's reach inside the strip, as left, top, right
    /// and bottom, whole pixels.
    pub(crate) fn held_on_target(&self) -> [u32; 4] {
        let x = self.place.x + (self.held.x - self.corner[0]);
        let y = self.place.y + (self.held.y - self.corner[1]);
        [x, y, x + self.held.w, y + self.held.h]
    }

    /// Where the page target's corner lies from twice a position on level 0: the shrink's `page_origin`.
    pub(crate) fn shrink_origin(&self) -> [f32; 2] {
        let from = [self.region.x, self.region.y].map(|v| 2.0 * v as f32);
        [self.place.x as f32 - from[0], self.place.y as f32 - from[1]]
    }

    /// Whether a run of the backdrop whose instances draw on the rows `rows` of the surface's page meets
    /// the strip.
    pub(super) fn meets(&self, rows: [u16; 2], page: PixelRect) -> bool {
        let top = self.corner[1] - page.y;
        u32::from(rows[0]) < top + self.place.h && top < u32::from(rows[1])
    }
}
