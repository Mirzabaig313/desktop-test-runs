#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is `[kept count][body cap, u32 LE][reply]`, decoded as `Https::send` does for a request
// with that many kept headers and that cap.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_https::fuzz_entry::https_reply(data);
});
