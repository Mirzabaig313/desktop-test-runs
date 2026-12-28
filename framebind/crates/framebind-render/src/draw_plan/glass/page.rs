//! Places a surface's page, its backdrop at full size, on the page target.
//!
//! One target serves every surface in turn. It is as wide as the widest page, and a page taller
//! than the target is cut into strips of the page's width. Strips lie side by side where they fit,
//! and otherwise each row is drawn and shrunk before the next.
//!
//! A strip has even sides, so it holds whole half-size texels and the shrink leaves no seam.

use super::{GlassSurface, TARGET_STEP_PX};
use crate::clip::PixelRect;
use crate::geometry::Size;

/// The most rows of the page target, in px. Keeps its memory small under a large sheet.
pub(crate) const MAX_PAGE_HEIGHT_PX: u32 = 1024;

/// The fewest rows of the target for a page that is cut. Limits a page to 32 strips.
const MIN_STRIP_PX: u32 = 256;

const _: () = assert!(MAX_PAGE_HEIGHT_PX.is_multiple_of(TARGET_STEP_PX));

/// The smallest target on which each page needs no more passes than on one of
/// [`MAX_PAGE_HEIGHT_PX`] rows. A backend's texture has a multiple of [`TARGET_STEP_PX`] rows
/// anyway, so those are used.
pub(super) fn target_size(pages: impl Iterator<Item = PixelRect> + Clone) -> Size {
    let w = pages.clone().map(|page| page.w).max().unwrap_or(0);
    let highest = pages.clone().map(|page| page.h).max().unwrap_or(0);
    let h = pages.map(|page| least_height(page, w)).max().unwrap_or(0);
    Size {
        w,
        h: h.next_multiple_of(TARGET_STEP_PX).min(highest),
    }
}

/// The rows `page` needs on a target of `width`. An even number, or the whole page.
fn least_height(page: PixelRect, width: u32) -> u32 {
    let in_a_row = width / page.w;
    let passes = page.h.div_ceil(MAX_PAGE_HEIGHT_PX).div_ceil(in_a_row);
    let strip = page.h.div_ceil(passes * in_a_row).next_multiple_of(2);
    strip.max(MIN_STRIP_PX).min(page.h)
}

/// How a page is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PageCut {
    pub(super) strips: u16,
    /// How many strips one pass draws side by side.
    pub(super) in_a_row: u16,
}

impl PageCut {
    /// `target` must be at least as wide as `page` and not empty.
    pub(super) fn of(page: PixelRect, target: Size) -> PageCut {
        PageCut {
            strips: page.h.div_ceil(target.h) as u16,
            in_a_row: (target.w / page.w) as u16,
        }
    }
}

/// One strip of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageStrip {
    /// Where it lies on the page target.
    pub(crate) place: PixelRect,
    /// The part of the surface's region that its shrink writes.
    pub(crate) region: PixelRect,
    /// The surface pixel at the corner of `place`.
    corner: [u32; 2],
    /// The part of the surface's reach in the strip, in surface px.
    held: PixelRect,
}

impl PageStrip {
    /// `None` past the last strip, or when the page does not fit `target`.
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

    /// The surface position at the page target's corner, which can be negative. Draws are moved by
    /// it.
    pub(crate) fn target_corner(&self) -> [f32; 2] {
        [0, 1].map(|axis| self.corner[axis] as f32 - [self.place.x, self.place.y][axis] as f32)
    }

    /// The pixels the shrink may read, as left, top, right and bottom on the page target.
    pub(crate) fn held_on_target(&self) -> [u32; 4] {
        let x = self.place.x + (self.held.x - self.corner[0]);
        let y = self.place.y + (self.held.y - self.corner[1]);
        [x, y, x + self.held.w, y + self.held.h]
    }

    /// The shrink's `page_origin`: a level 0 position times two, plus this, is a page target
    /// position.
    pub(crate) fn shrink_origin(&self) -> [f32; 2] {
        let from = [self.region.x, self.region.y].map(|v| 2.0 * v as f32);
        [self.place.x as f32 - from[0], self.place.y as f32 - from[1]]
    }

    /// Whether something on `rows` of `page` is in the strip.
    pub(super) fn meets(&self, rows: [u16; 2], page: PixelRect) -> bool {
        let top = self.corner[1] - page.y;
        u32::from(rows[0]) < top + self.place.h && top < u32::from(rows[1])
    }
}
