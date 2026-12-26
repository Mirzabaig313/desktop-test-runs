#![no_main]

use libfuzzer_sys::fuzz_target;

// The input is read as little-endian UTF-16 code units; an odd last byte is dropped.
fuzz_target!(|data: &[u8]| {
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    framebind_android::fuzz_entry::decode_utf16(&units);
});
