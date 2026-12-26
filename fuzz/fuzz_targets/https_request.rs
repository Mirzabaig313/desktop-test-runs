#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a SEND request's payload: the entry reads it the way a platform half written in
// Rust reads one, and checks what decodes against the allowed hosts of the vectors' default
// configuration. `seed-https-vectors.sh` writes the seeds from the `request-` and `unsent-`
// lines of `plugins/https/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_https::fuzz_entry::https_request(data);
});
