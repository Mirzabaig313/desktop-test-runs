#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is the payload of a `SHOW`, an `END` or a request with a channel's name. What decodes must
// encode to the same bytes, and what passes the rules must be within the limits.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_live_update::fuzz_entry::live_update_show(data);
});
