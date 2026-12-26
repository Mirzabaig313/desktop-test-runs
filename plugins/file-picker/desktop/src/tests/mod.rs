//! The half's constants, its answers where it has no picker, and the crate's no-logging scan. The
//! rules of a URI and of the system's type list have their tests beside them; the portal's are in
//! `portal/tests`.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_plugin_file_picker::CHANNEL;
use framebind_plugin_file_picker::platform::PICK;
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin::half::HalfDriver;

use crate::half::FilePickerHalf;

mod logging;

/// Lets a test see a block that is freed with a path or a name in it.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// A pick that offers any file.
const ANY_FILE: [u8; 5] = [1, 0, 0, 0, 0];

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = FilePickerHalf::new();
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert!(channel.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
}

/// Checks that every call to `half` is answered `Missing`.
fn assert_unavailable(half: FilePickerHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    for (method, payload) in [
        (PICK, ANY_FILE.to_vec()),
        (PICK, vec![0]),
        (PICK + 1, Vec::new()),
    ] {
        let answer = driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_half_with_no_picker_answers_missing() {
    assert_unavailable(FilePickerHalf::with_source(None));
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[test]
fn with_no_picker_for_the_system_every_call_is_missing() {
    assert_unavailable(FilePickerHalf::new());
}
