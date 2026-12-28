#![no_main]

use libfuzzer_sys::fuzz_target;

// The launch text of a toast, which any program of the user can send as a tap on Windows. An input is
// its UTF-16 units, two bytes each; `seed-bus-messages.sh` writes the seeds.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_notifications_desktop::fuzz_entry::toast_launch(data);
});
