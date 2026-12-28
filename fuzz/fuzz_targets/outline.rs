#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a font file, then the pixel size (see `px_of` in `framebind-text`'s `fuzz_entry.rs`),
// the weight, the sub-pixel bucket and the first glyph. The bucket is a byte and the others are
// little-endian `u16`.
fuzz_target!(|data: &[u8]| {
    let Some((font, tail)) = data.split_last_chunk::<7>() else {
        return;
    };
    let px_raw = u16::from_le_bytes([tail[0], tail[1]]);
    let weight = u16::from_le_bytes([tail[2], tail[3]]);
    let start = u16::from_le_bytes([tail[5], tail[6]]);
    framebind_text::fuzz_entry::outline(font, px_raw, weight, tail[4], start);
});
