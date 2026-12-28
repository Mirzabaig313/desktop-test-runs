#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a secret's file on Windows, read as a get does, with a stand-in for the system's
// encryption.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_secure_store_desktop::fuzz_entry::secure_store_blob(data);
});
