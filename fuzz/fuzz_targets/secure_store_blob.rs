#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is the file of a secret on Windows, which the entry reads as a get does, with a stand-in
// for Windows' encryption. `seed-secure-store-blobs.sh` writes the seeds from
// `plugins/secure-store/desktop/blob-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_secure_store_desktop::fuzz_entry::secure_store_blob(data);
});
