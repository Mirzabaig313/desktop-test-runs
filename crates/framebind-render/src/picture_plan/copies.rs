//! Places the pixels of picture creates in a frame's staging buffer.

use crate::backend::{PictureUpload, TextureUpload};
use crate::upload_plan::CopyRegion;

/// One region per create, in the order of the steps.
pub(crate) struct PictureCopies<'a> {
    pub(crate) regions: Vec<CopyRegion<'a>>,
    /// The end of the last region.
    pub(crate) staging_bytes: u64,
}

/// Places the creates from offset `start` on. Offsets are multiples of 4, as Vulkan and Metal
/// require for RGBA copies.
pub(crate) fn picture_copies(steps: &[TextureUpload], start: u64) -> PictureCopies<'_> {
    let mut copies = PictureCopies {
        regions: Vec::new(),
        staging_bytes: start,
    };
    for step in steps {
        if let TextureUpload::Picture(PictureUpload::Create {
            width,
            height,
            pixels,
            ..
        }) = step
        {
            let offset = copies.staging_bytes.next_multiple_of(4);
            copies.staging_bytes = offset + pixels.len() as u64;
            copies.regions.push(CopyRegion {
                x: 0,
                y: 0,
                w: *width,
                h: *height,
                data: pixels,
                offset,
            });
        }
    }
    copies
}
