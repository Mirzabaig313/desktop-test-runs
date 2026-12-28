#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/framebind-image-decoder/tests/memory/heap.rs"]
#[allow(dead_code, reason = "the memory test uses the rest")]
mod heap;

// The first byte selects the format and the ask, and the rest is the file. The decoder may not hold
// more memory than it reserved.
fuzz_target!(|input: &[u8]| {
    let (allowed, peak) =
        heap::peak_of(|| framebind_image_decoder::fuzz_entry::image_decode(input));
    assert!(peak <= allowed, "{peak} bytes held, {allowed} reserved");
});
