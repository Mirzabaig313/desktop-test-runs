#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/framebind-image-decoder/tests/memory/heap.rs"]
#[allow(dead_code, reason = "the memory test uses the rest")]
mod heap;

// The desktop picture decoder. The first byte names the format and the ask, the rest is the file.
// What the decode held on the heap is compared with what it said it would hold.
// `seed-image-decode.sh` writes the seeds, a folder for each format.
fuzz_target!(|input: &[u8]| {
    let (allowed, peak) =
        heap::peak_of(|| framebind_image_decoder::fuzz_entry::image_decode(input));
    assert!(peak <= allowed, "{peak} bytes held, {allowed} reserved");
});
