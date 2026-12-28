#![no_main]

use libfuzzer_sys::fuzz_target;

// What the desktop portal answers about the network. The first byte of an input chooses the form
// of the body, the rest is the body. `seed-bus-messages.sh` writes the seeds. The bus is Linux's:
// elsewhere the target does nothing.
fuzz_target!(|data: &[u8]| {
    #[cfg(target_os = "linux")]
    framebind_plugin_connectivity_desktop::fuzz_entry::network_status(data);
    #[cfg(not(target_os = "linux"))]
    let _ = data;
});
