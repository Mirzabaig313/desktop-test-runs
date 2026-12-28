//! The entry of the fuzz target `image_io` to the private ImageIO decoder.

use framebind_core::image::{DecodeAsk, ImageDecoder, ImageError};
use framebind_core::plugin::CancelToken;

use crate::image_decoder::AppleDecoder;

/// Reads the header of `encoded` and decodes it at `width_px` by `height_px`. The picture must not
/// be larger than asked, and both calls must agree on a refusal for its size.
pub fn image_io(encoded: &[u8], width_px: u16, height_px: u16) {
    let cancel = CancelToken::new();
    let ask = DecodeAsk::new(u32::from(width_px), u32::from(height_px));
    let header = AppleDecoder.header(encoded, &cancel);
    match AppleDecoder.decode(encoded, ask, &cancel) {
        Ok(image) => {
            assert!(header.is_ok(), "a decode passes the header's checks");
            assert!(image.width_px() <= ask.max_width_px());
            assert!(image.height_px() <= ask.max_height_px());
            assert_eq!(
                image.pixels().len(),
                image.width_px() as usize * image.height_px() as usize * 4
            );
        }
        Err(_) => {}
    }
    if header == Err(ImageError::TooManyPixels) {
        assert!(AppleDecoder.decode(encoded, ask, &cancel).is_err());
    }
}
