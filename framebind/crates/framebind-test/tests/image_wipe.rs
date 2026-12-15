//! Decoded pixels and paths are wiped before their block is freed: when a `DecodedImage`
//! drops, when one is refused, when the fake decoder's output drops, and when an `AssetPath`
//! or a `FilePath` drops. The spy allocator is this binary's global allocator, so it is its own
//! test binary; `watch` counts the blocks freed holding the marker.

use framebind_core::image::{
    AssetPath, DecodeAsk, DecodedImage, FilePath, ImageDecoder, ImageError, Zeroizing,
};
use framebind_core::plugin::CancelToken;
use framebind_test::free_spy::{FreeSpy, watch};
use framebind_test::images::FakeDecoder;

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The pixel bytes: 24 bytes, so 6 by 1 pixels. A `'static` literal: the heap copies of it
/// are the image's.
const MARKER: &str = "pixel-marker-row-4242-ab";

#[test]
fn decoded_pixels_are_wiped_on_drop() {
    let pixels = Zeroizing::new(MARKER.as_bytes().to_vec());
    let image = DecodedImage::new(6, 1, false, pixels).expect("6 x 1 x 4 bytes");
    let ((), freed) = watch(MARKER, || drop(image));
    assert_eq!(freed, 0, "the pixels were freed unwiped");

    let pixels = Zeroizing::new(MARKER.as_bytes().to_vec());
    let (refused, freed) = watch(MARKER, || {
        DecodedImage::new(5, 1, false, pixels).map(|_| ())
    });
    assert_eq!(refused, Err(ImageError::Malformed));
    assert_eq!(freed, 0, "a refused buffer was freed unwiped");
}

/// The text both paths hold. `'static` literals: the heap copies are the paths' own.
const PATH_MARKER: &str = "path-marker-4242-cd";
const ASSET: &str = "images/path-marker-4242-cd.png";
const FILE: &str = "/data/path-marker-4242-cd.png";

#[test]
fn paths_are_wiped_on_drop() {
    let asset = AssetPath::new(ASSET).expect("a relative path");
    let file = FilePath::new(FILE).expect("an absolute path");
    let ((), freed) = watch(PATH_MARKER, || {
        drop(asset);
        drop(file);
    });
    assert_eq!(freed, 0, "a path was freed unwiped");
}

#[test]
fn the_fake_decoders_pixels_are_wiped_on_drop() {
    // Straight (126, 126, 126, 127) premultiplies to (63, 63, 63, 127): '?', '?', '?', DEL.
    let encoded = FakeDecoder::encode(16, 1, [126, 126, 126, 127]);
    let decoder = FakeDecoder::new();
    let image = decoder
        .decode(&encoded, DecodeAsk::new(16, 1), &CancelToken::new())
        .expect("decodes");
    assert_eq!(&image.pixels()[..4], b"???\x7f");
    let ((), freed) = watch("???\u{7f}???\u{7f}", || drop(image));
    assert_eq!(freed, 0, "the fake's pixels were freed unwiped");
}
