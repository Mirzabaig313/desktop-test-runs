#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is `[method, u8][request]`: the entry reads the request the way a platform half written
// in Rust reads one, makes the checks that need no store, and writes what decodes back as the same
// bytes. `seed-secure-store-vectors.sh` writes the seeds from the request lines of
// `plugins/secure-store/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_secure_store::fuzz_entry::secure_store_request(data);
});
