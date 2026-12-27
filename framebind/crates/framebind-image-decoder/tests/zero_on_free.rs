//! Under the allocator that `app!` installs, no block is freed with a picture in it: not the
//! packages' rows, planes and unpacked data either, which nothing else wipes. `wipe.rs` shows that
//! they are left without it, so a count of 0 here is the allocator's work.

#[path = "../src/tests/files.rs"]
#[expect(dead_code, reason = "the unit tests use the rest")]
mod files;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use framebind_core::image::{DecodeAsk, ImageDecoder};
use framebind_core::plugin::CancelToken;
use framebind_host::ZeroOnFree;
use framebind_image_decoder::RustDecoder;

/// Two pixels as the file and the packages have them, not premultiplied, and as the answer has
/// them.
const MARKERS: [&[u8; 8]; 2] = [b"~~~\x7f~~~\x7f", b"???\x7f???\x7f"];

thread_local! {
    /// The blocks looked through while this thread watches, and those with a marker in them.
    static SEEN: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
}

/// Stands where the system's allocator stands in an app, below `ZeroOnFree`, and looks through each
/// block it is handed back.
struct Below;

// SAFETY: every method hands the caller's arguments to the system allocator and returns its answer,
// so the system allocator's guarantees hold. The look reads the block that is about to be freed and
// a const-initialised thread-local: it never allocates and never unwinds.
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
