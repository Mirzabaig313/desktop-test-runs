//! Android's panic hook: the neutral hook is `framebind_host::panic_hook`; this installs it with
//! a sink that writes each line to logcat.

use std::sync::Once;

use framebind_host::panic_hook::install_in;

/// Installs the host's panic hook once per process, writing each line to logcat as an error,
/// straight from the stack buffer. `nativeCreate` calls it before anything else.
#[cfg(target_os = "android")]
pub fn install() {
    static INSTALLED: Once = Once::new();
    install_in(&INSTALLED, |line| crate::logcat::error_c(line.as_c_str()));
}
