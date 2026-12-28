//! The parameters of the blur shaders, the same for every backend.

use std::mem::size_of;

use bytemuck::{Pod, Zeroable};

use super::PageStrip;
use crate::clip::PixelRect;
use crate::geometry::Size;
use crate::glass::{level_region, level_size};

/// Laid out like the block in `shaders/blur_common.wgsl`. `region` is left, top, right and bottom
/// of what the taps may read.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct BlurParams {
    source_size: [f32; 2],
    page_origin: [f32; 2],
    region: [f32; 4],
}

const _: () = assert!(size_of::<BlurParams>() == 32);

impl BlurParams {
    /// Shrinks `strip` from a page target of `page` px.
    pub(crate) fn of_strip(strip: &PageStrip, page: Size) -> BlurParams {
        BlurParams {
            source_size: [page.w as f32, page.h as f32],
            page_origin: strip.shrink_origin(),
            region: strip.held_on_target().map(|edge| edge as f32),
        }
    }

    /// Blurs `region` (in level 0 texels) from level `source`, in a target whose level 0 has `half`
    /// texels.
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
