//! `time` is run by hand. Heap peaks are measured in `tests/memory/`, and wiping in `tests/wipe.rs`
//! and `tests/zero_on_free.rs`.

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

/// An ask larger than the test pictures, which gives them at their own size.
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
