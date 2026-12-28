#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a font file, the text to shape, then the text's length, the pixel size (see `px_of`
// in `framebind-text`'s `fuzz_entry.rs`) and the weight, each a little-endian `u16`.
fuzz_target!(|data: &[u8]| {
    let Some((rest, tail)) = data.split_last_chunk::<6>() else {
        return;
    };
    let len = usize::from(u16::from_le_bytes([tail[0], tail[1]])).min(rest.len());
    let px_raw = u16::from_le_bytes([tail[2], tail[3]]);
    let weight = u16::from_le_bytes([tail[4], tail[5]]);
    let (font, text) = rest.split_at(rest.len() - len);
    framebind_text::fuzz_entry::shape(font, text, px_raw, weight);
});
