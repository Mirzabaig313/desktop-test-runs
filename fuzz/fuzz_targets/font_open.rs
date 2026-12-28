#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a font file, then a byte with the index of the face to open.
fuzz_target!(|data: &[u8]| {
    let Some((&index, font)) = data.split_last() else {
        return;
    };
    framebind_text::fuzz_entry::font_open(font, index);
});
