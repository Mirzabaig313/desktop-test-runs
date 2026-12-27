#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a settings file, which the entry reads as `Settings::open` does.
// `seed-settings-files.sh` writes the seeds from `crates/framebind-settings/file-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_settings::fuzz_entry::settings_file(data);
});
