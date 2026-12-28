#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is read as the payload of a `SHOW`, a `SCHEDULE` and a `REMOVE` request. What decodes
// must encode to the same bytes, and what passes the rules must be within the limits.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_notifications::fuzz_entry::notifications_show(data);
});
