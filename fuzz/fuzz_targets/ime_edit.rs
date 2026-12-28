#![no_main]

use libfuzzer_sys::fuzz_target;

// The op is shifted by two, so that the codes just outside the known ones (-2, -1, 12 and up) are
// tried as well.
fuzz_target!(|input: (u8, Option<Vec<u16>>, i32, i32)| {
    let (op, text, a, b) = input;
    framebind_android::fuzz_entry::ime_edit(i32::from(op) - 2, text.as_deref(), a, b);
});
