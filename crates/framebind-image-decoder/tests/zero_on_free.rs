//! With the allocator that `app!` installs, no freed block still holds picture data, the decoding
//! packages' buffers included.

#[path = "../src/tests/files.rs"]
#[expect(dead_code, reason = "the unit tests use the rest")]
mod files;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use framebind_core::image::{DecodeAsk, ImageDecoder};
use framebind_core::plugin::CancelToken;
use framebind_host::ZeroOnFree;
use framebind_image_decoder::RustDecoder;

/// Two pixels before and after premultiplication.
const MARKERS: [&[u8; 8]; 2] = [b"~~~\x7f~~~\x7f", b"???\x7f???\x7f"];

thread_local! {
    /// The blocks freed while this thread watches, and how many held a marker.
    static SEEN: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
}

/// The allocator below `ZeroOnFree`. Searches each block it gets back.
struct Below;

// SAFETY: every method passes its arguments to the system allocator and returns its answer. The
// search reads the block before it is freed and a const-initialised thread-local, and neither
// allocates nor unwinds.
unsafe impl GlobalAlloc for Below {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let _ = SEEN.try_with(|seen| {
            if let Some((blocks, marked)) = seen.get() {
                // SAFETY: `block` is live and holds `layout.size()` bytes until the call below.
                let bytes = unsafe { std::slice::from_raw_parts(block, layout.size()) };
                let holds = bytes
                    .windows(8)
                    .any(|part| MARKERS.iter().any(|m| part == *m));
                seen.set(Some((blocks + 1, marked + u32::from(holds))));
            }
        });
        // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ZEROED: ZeroOnFree<Below> = ZeroOnFree::new(Below);

#[test]
fn no_freed_block_holds_a_pixel_marker() {
    let rgba = [126, 126, 126, 127].repeat(40 * 40);
    let rows = files::interlaced_rows((40, 40), 4, &rgba);
    let interlaced = files::ihdr((40, 40), 8, 6, true);
    let files = [
        ("png", files::png((40, 40), 4, &rgba)),
        (
            "interlaced png",
            files::png_of(&[
                (b"IHDR", &interlaced),
                (b"IDAT", &files::stored_zlib(&rows)),
            ]),
        ),
        (
            "lossless webp",
            files::webp((40, 40), files::WebPKind::Lossless, &rgba),
        ),
        (
            "lossy webp",
            files::webp((40, 40), files::WebPKind::Lossy, &rgba),
        ),
    ];
    for (name, file) in &files {
        for side in [40, 13] {
            let decoder = RustDecoder::new();
            let ask = DecodeAsk::new(side, side);
            SEEN.set(Some((0, 0)));
            let image = decoder.decode(file, ask, &CancelToken::new());
            drop(image.expect("decodes"));
            let (blocks, marked) = SEEN.take().expect("still watching");
            assert!(blocks > 3, "{name}: {blocks} blocks were freed");
            assert_eq!(marked, 0, "{name} at {side} px: pixels were freed unwiped");
        }
    }
}
