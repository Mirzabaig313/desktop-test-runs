#![no_main]

use libfuzzer_sys::fuzz_target;

// A call to the app's name on the session bus, which any program of the user can make. The first
// byte of an input chooses the form of the body, the rest is the body. `seed-bus-messages.sh`
// writes the seeds. The bus is Linux's: elsewhere the target does nothing.
fuzz_target!(|data: &[u8]| {
    #[cfg(target_os = "linux")]
    framebind_plugin_notifications_desktop::fuzz_entry::app_call(data);
    #[cfg(not(target_os = "linux"))]
    let _ = data;
});
