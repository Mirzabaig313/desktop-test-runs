#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a settings file, read as `Settings::open` does.
fuzz_target!(|data: &[u8]| {
    framebind_settings::fuzz_entry::settings_file(data);
});
