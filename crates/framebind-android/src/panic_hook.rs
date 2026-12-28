//! Installs `framebind_host::panic_hook` with logcat as its sink.

use std::sync::Once;

use framebind_host::panic_hook::install_in;

/// Installs the hook once per process.
#[cfg(target_os = "android")]
pub fn install() {
    static INSTALLED: Once = Once::new();
    install_in(&INSTALLED, |line| crate::logcat::error_c(line.as_c_str()));
}
