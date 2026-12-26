#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a PNG followed by five bytes: the strike's pixels per em (little-endian `u16`), the
// pixel size to draw at (`u16`, see `px_of` in `framebind-text`'s `fuzz_entry.rs`) and a mode
// byte. Bit 0 set skips the checksums (CRC-32, the zlib header's check bits and the Adler-32),
// which a fuzzer rarely forges; clear checks them as production does. Bit 1 set reads the input
// as an uncompressed bitmap instead (a width byte, a height byte, then 32-bit pixels). The five
// bytes sit at the end so a PNG file is a seed as it is, with them appended.
fuzz_target!(|data: &[u8]| {
    let Some((png, tail)) = data.split_last_chunk::<5>() else {
        return;
    };
    let ppem = u16::from_le_bytes([tail[0], tail[1]]);
    let px_raw = u16::from_le_bytes([tail[2], tail[3]]);
    framebind_text::fuzz_entry::strike_png(png, ppem, px_raw, tail[4]);
});
