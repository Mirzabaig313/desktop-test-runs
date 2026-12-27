//! The decoder's tests. `pictures` holds what a right file decodes to, `refusals` the files that
//! are refused, `limits` the working memory, the scans, the time and the turn of the large decodes,
//! `tables` what a lossless WebP's code tables take, and `time`, run by hand, how long a decode
//! runs with nothing to stop it. The peak of the heap is measured in `tests/memory/`, a program of
//! its own, and the wiping in `tests/wipe.rs` and `tests/zero_on_free.rs`.

mod color;
mod files;
mod fuzz_seeds;
mod limits;
mod orientation;
mod pictures;
mod refusals;
mod tables;
mod time;

use framebind_core::image::{DecodeAsk, DecodedImage, ImageDecoder, ImageError};
use framebind_core::plugin::CancelToken;

use crate::RustDecoder;

/// The largest ask: a picture at its own size, for the small ones here.
fn whole() -> DecodeAsk {
    DecodeAsk::new(4_096, 4_096)
}

fn decode(encoded: &[u8], ask: DecodeAsk) -> Result<DecodedImage, ImageError> {
    RustDecoder::new().decode(encoded, ask, &CancelToken::new())
}

fn header(encoded: &[u8]) -> Result<(u32, u32), ImageError> {
    let header = RustDecoder::new().header(encoded, &CancelToken::new())?;
    Ok((header.width_px(), header.height_px()))
}

fn sides(image: &DecodedImage) -> (u32, u32) {
    (image.width_px(), image.height_px())
}
