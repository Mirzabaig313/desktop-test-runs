//! The entry for the fuzz target `image_io` in `fuzz/`: a thin function over the private ImageIO
//! decoder. The module exists only when cargo-fuzz builds with `--cfg fuzzing` on the Mac, so
//! the stable build never sees it.

use framebind_core::image::{DecodeAsk, ImageDecoder, ImageError};
use framebind_core::plugin::CancelToken;

use crate::image_decoder::AppleDecoder;

/// One header read and one decode of `encoded` at `width_px` by `height_px` (clamped as
/// `DecodeAsk` clamps), checked against the port's contract: a decode is never larger than its
/// ask, and the two calls agree on whether the header is refused for its size.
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
