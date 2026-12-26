#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is the font file followed by four bytes: the pixel size (little-endian `u16`, see
// `px_of` in `framebind-text`'s `fuzz_entry.rs`) and the first glyph to draw (`u16`). They sit
// at the end so a font file is a seed as it is, with the four bytes appended.
fuzz_target!(|data: &[u8]| {
    let Some((font, tail)) = data.split_last_chunk::<4>() else {
        return;
    };
    let px_raw = u16::from_le_bytes([tail[0], tail[1]]);
    let start = u16::from_le_bytes([tail[2], tail[3]]);
    framebind_text::fuzz_entry::colr(font, px_raw, start);
});
