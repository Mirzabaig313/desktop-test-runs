#![no_main]

use libfuzzer_sys::fuzz_target;

// What the Linux host takes from the session bus and the system bus: the desktop's settings, the power
// saver and the session's lock. The first byte of an input chooses the form of the body, the rest is
// the body. `seed-bus-messages.sh` writes the seeds. Elsewhere the target does nothing.
fuzz_target!(|data: &[u8]| {
    #[cfg(target_os = "linux")]
    framebind_linux::fuzz_entry::host_bus_message(data);
    #[cfg(not(target_os = "linux"))]
    let _ = data;
});
