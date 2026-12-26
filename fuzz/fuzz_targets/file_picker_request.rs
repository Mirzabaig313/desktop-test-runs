#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a `PICK` request's payload: the entry reads it the way a platform half written in
// Rust reads one, and writes what decodes back as the same bytes. `seed-file-picker-vectors.sh`
// writes the seeds from the `pick` lines of `plugins/file-picker/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_file_picker::fuzz_entry::file_picker_request(data);
});
