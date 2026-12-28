#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is `[file cap, u32 LE][reply]`, decoded as `FilePicker::pick` does.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_file_picker::fuzz_entry::file_picker_reply(data);
});
