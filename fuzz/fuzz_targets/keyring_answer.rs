#![no_main]

use libfuzzer_sys::fuzz_target;

// What a keyring answers on the session bus, and the two signals that end its prompt. The first
// byte of an input chooses the form of the body, the rest is the body. `seed-bus-messages.sh`
// writes the seeds. The bus is Linux's: elsewhere the target does nothing.
fuzz_target!(|data: &[u8]| {
    #[cfg(target_os = "linux")]
    framebind_plugin_secure_store_desktop::fuzz_entry::keyring_answer(data);
    #[cfg(not(target_os = "linux"))]
    let _ = data;
});
