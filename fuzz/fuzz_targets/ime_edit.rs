#![no_main]

use libfuzzer_sys::fuzz_target;

// The op is a byte shifted by two, so the codes just outside the known ones (-2, -1, 12 and up)
// are tried as often as the known ones; the arguments are full 32-bit values, so `i32::MIN` and
// `i32::MAX` are tried along with the small ones that carry meaning (menu items, editor
// actions, counts), which libFuzzer reaches by its interesting-value mutations.
fuzz_target!(|input: (u8, Option<Vec<u16>>, i32, i32)| {
    let (op, text, a, b) = input;
    framebind_android::fuzz_entry::ime_edit(i32::from(op) - 2, text.as_deref(), a, b);
});
