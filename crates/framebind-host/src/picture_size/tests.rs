//! The target size of a decode, over sources and asks.

use framebind_core::image::{DecodeAsk, ImageHeader, MAX_DECODED_IMAGE_BYTES};

use super::Target;

/// The target for a source and an ask, each `(width, height)`.
fn target(source: (u32, u32), ask: (u32, u32)) -> (u32, u32) {
    let source = ImageHeader::new(source.0, source.1).expect("the source is within the caps");
    let target = Target::new(source, DecodeAsk::new(ask.0, ask.1)).sides;
    (target.width_px(), target.height_px())
}

#[test]
fn the_target_never_scales_up() {
    assert_eq!(target((50, 40), (4096, 4096)), (50, 40));
}

#[test]
fn the_target_fits_the_ask() {
    assert_eq!(target((4000, 3000), (1024, 1024)), (1024, 768));
    assert_eq!(target((3000, 4000), (1024, 1024)), (768, 1024));
    assert_eq!(target((4000, 3000), (1024, 300)), (400, 300));
    // A side never rounds to nothing.
    assert_eq!(target((32_768, 1), (64, 64)), (64, 1));
    assert_eq!(target((1, 32_768), (64, 64)), (1, 64));
}

#[test]
fn a_target_past_the_byte_cap_shrinks() {
    let (width, height) = target((8000, 6000), (4096, 4096));
    assert_eq!((width, height), (2364, 1773));
    assert!(width as usize * height as usize * 4 <= MAX_DECODED_IMAGE_BYTES);
    assert_eq!(target((8000, 8000), (4096, 4096)), (2048, 2048));
}
