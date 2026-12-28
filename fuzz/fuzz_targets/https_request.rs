#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is the payload of a `SEND` request. What decodes is checked against the allowed hosts.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_https::fuzz_entry::https_request(data);
});
