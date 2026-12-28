#![no_main]

use libfuzzer_sys::fuzz_target;

// Apple's ImageIO decoder, on the Mac only: reads the header and decodes at the given size. ImageIO
// is not instrumented, so coverage comes from the Rust code alone.
fuzz_target!(|input: (u16, u16, &[u8])| {
    let (width_px, height_px, encoded) = input;
    #[cfg(target_os = "macos")]
    framebind_apple::fuzz_entry::image_io(encoded, width_px, height_px);
    #[cfg(not(target_os = "macos"))]
    let _ = (width_px, height_px, encoded);
});

// The Apple host needs an app to link. No allocator, so that libFuzzer's own stays.
#[cfg(target_os = "macos")]
framebind_apple::app!(
    || framebind_apple::AppConfig::new(|| |cx: &mut framebind_core::BuildCx| cx.element()),
    zero_on_free = off
);
