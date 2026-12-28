#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is `[method, u8][reply]`. What decodes must encode to the same bytes.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_secure_store::fuzz_entry::secure_store_reply(data);
});
