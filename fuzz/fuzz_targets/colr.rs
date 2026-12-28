#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a font file, then the pixel size (see `px_of` in `framebind-text`'s `fuzz_entry.rs`)
// and the first glyph, each a little-endian `u16`.
fuzz_target!(|data: &[u8]| {
    let Some((font, tail)) = data.split_last_chunk::<4>() else {
        return;
    };
    let px_raw = u16::from_le_bytes([tail[0], tail[1]]);
    let start = u16::from_le_bytes([tail[2], tail[3]]);
    framebind_text::fuzz_entry::colr(font, px_raw, start);
});
