#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a font file followed by one byte: the face to open (a `.ttc` collection has many).
// The byte sits at the end so a font file is a seed as it is, with the byte appended.
fuzz_target!(|data: &[u8]| {
    let Some((&index, font)) = data.split_last() else {
        return;
    };
    framebind_text::fuzz_entry::font_open(font, index);
});
