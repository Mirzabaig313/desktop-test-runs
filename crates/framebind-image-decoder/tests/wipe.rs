//! This crate's own pixel buffers are wiped before their blocks are freed, with an allocator that
//! wipes nothing itself. The packages' buffers are not: `zero_on_free.rs` holds what wipes those.

#[path = "../src/tests/files.rs"]
#[expect(dead_code, reason = "the unit tests use the rest")]
mod files;

use framebind_core::image::{DecodeAsk, ImageDecoder};
use framebind_core::plugin::CancelToken;
use framebind_image_decoder::RustDecoder;
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// Two pixels as only this crate has them: (126, 126, 126) at an alpha of 127, premultiplied.
const PREMULTIPLIED: &str = "???\u{7f}???\u{7f}";
/// The same pixels as the file and the packages have them.
const STORED: &str = "~~~\u{7f}~~~\u{7f}";

#[test]
fn our_pixels_are_wiped_in_every_format() {
    let rgba = [126, 126, 126, 127].repeat(40 * 40);
    let files = [
        ("png", files::png((40, 40), 4, &rgba)),
        (
            "webp",
            files::webp((40, 40), files::WebPKind::Lossless, &rgba),
        ),
    ];
    for (name, file) in files {
        for side in [40, 13] {
            let decoder = RustDecoder::new();
            let ask = DecodeAsk::new(side, side);
            let (held, freed) = watch(PREMULTIPLIED, || {
                let image = decoder
                    .decode(&file, ask, &CancelToken::new())
                    .expect("decodes");
                image.pixels().starts_with(PREMULTIPLIED.as_bytes())
            });
            assert!(held, "{name}: the marker is what the decode makes");
            assert_eq!(freed, 0, "{name} at {side} px: pixels were freed unwiped");
        }
    }
}

#[test]
fn the_packages_leave_pixels_behind() {
    // What the docs say of `zero_on_free = off`: a row of a PNG stays in freed memory.
    let rgba = [126, 126, 126, 127].repeat(40 * 40);
    let file = files::png((40, 40), 4, &rgba);
    let (_, freed) = watch(STORED, || {
        RustDecoder::new()
            .decode(&file, DecodeAsk::new(40, 40), &CancelToken::new())
            .expect("decodes")
            .is_opaque()
    });
    assert!(freed > 0, "the package wipes its rows by itself");
}
