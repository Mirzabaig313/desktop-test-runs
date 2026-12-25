//! The half over this machine's real network: the connectivity hint on Windows, the desktop
//! portal of the session on Linux. Ignored by default, since what it reads is the machine's own;
//! run with
//! `cargo test -p framebind-plugin-connectivity-desktop --test system_network -- --ignored --nocapture`,
//! which shows the three values it read.
#![cfg(any(target_os = "linux", target_os = "windows"))]

use std::sync::Arc;

use framebind_plugin_connectivity::platform::{CHANGED, STATE};
use framebind_plugin_connectivity_desktop::ConnectivityHalf;
use framebind_test::plugin::half::HalfDriver;

#[test]
#[ignore = "reads this machine's own network: needs Windows 10 version 2004, or a desktop portal"]
fn the_system_gives_a_state() {
    let driver = HalfDriver::new(Arc::new(ConnectivityHalf::new()));
    let read = driver.call(STATE, Vec::new()).answer();
    let read = read.expect("the system knows the state");
    println!("online, metered, kind: {read:?}");
    let log = driver.listen();
    let event = log.wait_next();
    assert_eq!(event.event, CHANGED);
    assert_eq!(event.payload, read, "the watch gives the same state");
    let watched = driver.call(STATE, Vec::new()).answer();
    assert_eq!(watched, Ok(read), "a watched call answers the last report");
    driver.unlisten();
    driver.close();
    driver.wait_for_hooks();
}
