#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is the payload of a `PICK` request. What decodes must encode to the same bytes.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_file_picker::fuzz_entry::file_picker_request(data);
});
