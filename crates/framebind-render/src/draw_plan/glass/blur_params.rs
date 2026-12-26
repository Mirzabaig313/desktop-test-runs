//! The parameters of the glass pass's blur shaders (`shaders/blur_common.wgsl`), and what each pass of the
//! plan gives them: the same numbers for every backend.

use std::mem::size_of;

use bytemuck::{Pod, Zeroable};

use super::PageStrip;
use crate::clip::PixelRect;
use crate::geometry::Size;
use crate::glass::{level_region, level_size};

/// The block of `blur_common.wgsl`, in its layout: the source level's size, the page's origin and the
/// region the taps stay in, as left, top, right and bottom.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct BlurParams {
    source_size: [f32; 2],
    page_origin: [f32; 2],
    region: [f32; 4],
}

const _: () = assert!(size_of::<BlurParams>() == 32);

impl BlurParams {
    /// The shrink of `strip` from a page target of `page` px, a texture that can be larger than the plan's:
    /// the read is held to the part of the surface's reach the strip holds.
    pub(crate) fn of_strip(strip: &PageStrip, page: Size) -> BlurParams {
        BlurParams {
            source_size: [page.w as f32, page.h as f32],
            page_origin: strip.shrink_origin(),
            region: strip.held_on_target().map(|edge| edge as f32),
        }
    }

    /// A blur pass from level `source` over a surface's `region` (of level 0) in a target whose level 0 is
    /// of `half` texels: every tap is held inside the region on that level.
    pub(crate) fn of_region(region: PixelRect, source: u8, half: Size) -> BlurParams {
        let size = level_size(half, source);
        let from = level_region(region, source);
        let edges = [from.x, from.y, from.x + from.w, from.y + from.h];
        BlurParams {
            source_size: [size.w as f32, size.h as f32],
            page_origin: [0.0; 2],
            region: edges.map(|edge| edge as f32),
        }
    }
}
