#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is `[method, u8][reply]`: the entry reads the reply the way that method's call reads a
// platform half's reply, and writes what decodes back as the same bytes.
// `seed-secure-store-vectors.sh` writes the seeds from the reply lines of
// `plugins/secure-store/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_secure_store::fuzz_entry::secure_store_reply(data);
});
