#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| framebind_android::fuzz_entry::fonts_xml(data));
