//! The half's constants, its answers where it has no store, and what holds for the crate's sources.
//! The keyring has its tests in `service`, the files on Windows theirs in `blob`, `blob_files`,
//! `blob_keeper` and `win32`.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_plugin_secure_store::CHANNEL;
use framebind_plugin_secure_store::platform::{CLEAR, PUT, SECURITY, UNLOCK};
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin::half::HalfDriver;

use crate::{AppIdError, SecureStoreHalf};

pub(crate) mod folder;
mod logging;
pub(crate) mod notes;
mod sources;

/// Lets a test see a block that is freed with a secret in it.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = SecureStoreHalf::new("org.example.App").expect("the id is good");
    assert_eq!(half.channel().name(), CHANNEL.name());
    assert!(half.channel().is_sensitive());
    assert_eq!(half.channel().message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), 1, "a get never passes a put");
}

#[test]
fn a_half_with_a_bad_id_is_refused() {
    let refused = SecureStoreHalf::new("my app").err();
    assert_eq!(refused, Some(AppIdError::Invalid));
    let shown = AppIdError::Invalid.to_string();
    assert_eq!(shown, "the app id of the secure store is not valid");
}

#[test]
fn debug_shows_no_app_id() {
    let half = SecureStoreHalf::new("org.example.App").expect("the id is good");
    let shown = format!("{half:?}");
    assert!(shown.starts_with("SecureStoreHalf { engine: "), "{shown}");
    assert!(!shown.to_lowercase().contains("example"), "{shown}");
}

/// Checks that every call to `half` is answered `Missing`.
fn assert_unavailable(half: SecureStoreHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    for method in [PUT, CLEAR, SECURITY, UNLOCK, UNLOCK + 1] {
        let answer = driver.call(method, Vec::new()).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_half_with_no_store_is_missing() {
    assert_unavailable(SecureStoreHalf::with_engine(None));
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[test]
fn off_the_desktop_every_call_is_missing() {
    assert_unavailable(SecureStoreHalf::new("org.example.App").expect("the id is good"));
}
