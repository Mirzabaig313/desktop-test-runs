#![no_main]

use libfuzzer_sys::fuzz_target;

// Apple's ImageIO decoder itself, on the Mac only: the header read and a decode at the ask the
// first two values give, over the rest as the encoded file. Elsewhere the target does nothing.
// `seed-image-io.sh` writes its seeds: each test picture after the 4 bytes of an ask. Coverage
// feedback comes from the Rust code only; ImageIO itself is not instrumented.
fuzz_target!(|input: (u16, u16, &[u8])| {
    let (width_px, height_px, encoded) = input;
    #[cfg(target_os = "macos")]
    framebind_apple::fuzz_entry::image_io(encoded, width_px, height_px);
    #[cfg(not(target_os = "macos"))]
    let _ = (width_px, height_px, encoded);
});

// The Apple host's library names the app's config function, which an app's `app!` line defines;
// this binary starts no host, so its app is one empty element. No allocator: libFuzzer's own
// sanitizer allocator stays the process's.
#[cfg(target_os = "macos")]
framebind_apple::app!(
    || framebind_apple::AppConfig::new(|| |cx: &mut framebind_core::BuildCx| cx.element()),
    zero_on_free = off
);
