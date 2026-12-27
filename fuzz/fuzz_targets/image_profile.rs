#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| framebind_image_decoder::fuzz_entry::image_profile(bytes));
