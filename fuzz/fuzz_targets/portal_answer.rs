#![no_main]

use libfuzzer_sys::fuzz_target;

// What the desktop portal answers about notifications: the name of an error, or its version. The
// first byte of an input chooses the form of the body, the rest is the body. `seed-bus-
// messages.sh` writes the seeds. The bus is Linux's: elsewhere the target does nothing.
fuzz_target!(|data: &[u8]| {
    #[cfg(target_os = "linux")]
    framebind_portal::fuzz_entry::portal_answer(data);
    #[cfg(not(target_os = "linux"))]
    let _ = data;
});
