//! Where the pixels of a frame's picture creates lie in its staging buffer, the same places for
//! each backend.

use crate::backend::{PictureUpload, TextureUpload};
use crate::upload_plan::CopyRegion;

/// Where the pixels of a frame's picture creates go in its staging buffer: one region for each
/// create, in the order of the steps, from the end of the glyph atlases' bytes on.
pub(crate) struct PictureCopies<'a> {
    pub(crate) regions: Vec<CopyRegion<'a>>,
    /// The end of the last create's bytes; the atlases' end when there is none.
    pub(crate) staging_bytes: u64,
}

/// The staging regions of the picture creates in `steps`, placed from `start` on, each at an
/// offset that is a multiple of 4 (`vkCmdCopyBufferToImage` and Metal's buffer to texture copy ask
/// it of an RGBA texture). It allocates only for a frame that creates.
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
