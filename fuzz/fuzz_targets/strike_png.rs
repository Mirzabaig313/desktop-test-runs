#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a PNG, then the strike's pixels per em, the pixel size to draw at (see `px_of` in
// `framebind-text`'s `fuzz_entry.rs`), both little-endian `u16`, and a mode byte. Bit 0 skips the
// checksums, which a fuzzer rarely gets right. Bit 1 reads the input as an uncompressed bitmap: a
// width byte, a height byte, then 32-bit pixels.
fuzz_target!(|data: &[u8]| {
    let Some((png, tail)) = data.split_last_chunk::<5>() else {
        return;
    };
    let ppem = u16::from_le_bytes([tail[0], tail[1]]);
    let px_raw = u16::from_le_bytes([tail[2], tail[3]]);
    framebind_text::fuzz_entry::strike_png(png, ppem, px_raw, tail[4]);
});
