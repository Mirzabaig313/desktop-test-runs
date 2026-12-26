//! The half over this Mac's real path monitor. Ignored by default, since what it reads is the
//! machine's own network; run with
//! `cargo test -p framebind-plugin-connectivity-apple --test system_monitor -- --ignored --nocapture`,
//! which shows the three values it read.
#![cfg(target_vendor = "apple")]

use std::sync::Arc;

use framebind_plugin_connectivity::platform::{CHANGED, STATE};
use framebind_plugin_connectivity_apple::ConnectivityHalf;
use framebind_test::plugin::half::HalfDriver;

#[test]
#[ignore = "reads this machine's own network"]
fn the_system_gives_a_path_in_time() {
    let driver = HalfDriver::new(Arc::new(ConnectivityHalf::new()));
    // With no path within the half's bound this is `Missing`.
    let read = driver.call(STATE, Vec::new()).answer();
    let read = read.expect("the first path comes within the bound");
    println!("online, metered, kind: {read:?}");
    let log = driver.listen();
    let event = log.wait_next();
    assert_eq!(event.event, CHANGED);
    assert_eq!(event.payload, read, "the watch gives the same state");
    let watched = driver.call(STATE, Vec::new()).answer();
    assert_eq!(watched, Ok(read), "a watched call answers the last path");
    driver.close();
    driver.wait_for_hooks();
}
