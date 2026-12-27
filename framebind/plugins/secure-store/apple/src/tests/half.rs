//! The half as an app registers it: the shared checks over each fake system, its constants, and
//! what it is off Apple systems.

use framebind_core::plugin::PlatformHalf;
use framebind_plugin_secure_store::CHANNEL;
use framebind_plugin_secure_store::platform::testing::check_half;

use super::fake::{Iphone, Mac, Simulator};
use crate::SecureStoreHalf;

#[test]
fn an_iphone_passes_the_shared_checks() {
    check_half::<Iphone>();
}

#[test]
fn a_mac_passes_the_shared_checks() {
    check_half::<Mac>();
}

#[test]
fn the_simulator_passes_the_shared_checks() {
    check_half::<Simulator>();
}

#[test]
fn the_half_is_on_the_plugins_channel() {
    let half = SecureStoreHalf::new();
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
    assert!(channel.is_sensitive());
    assert_eq!(half.concurrency(), 1);
}

#[test]
fn debug_shows_no_name_and_no_secret() {
    let shown = format!("{:?}", SecureStoreHalf::default());
    assert!(shown.starts_with("SecureStoreHalf { engine: "), "{shown}");
    assert!(!shown.contains("framebind.secure_store"), "{shown}");
}

#[cfg(not(target_vendor = "apple"))]
#[test]
fn off_apple_every_call_is_missing() {
    use framebind_core::plugin::PluginError;

    let half = SecureStoreHalf::new();
    assert_eq!(super::ask(&half, 4, vec![1]), Err(PluginError::Missing));
}
