//! The plugin's channel, its manifest entry, the message budget and the client's handle.

use std::thread;

use framebind_test::TestApp;
use framebind_test::plugin::{
    assert_blocking_limit, assert_channel_contract, assert_channel_limit,
};

use super::{allowing, make_in};
use crate::limits::{REPLY_BESIDE_BODY_BYTES, REQUEST_BESIDE_BODY_BYTES};
use crate::{CHANNEL, Https, MAX_BODY_BYTES, MAX_MESSAGE_BYTES, wire};

#[test]
fn the_channel_is_sensitive_with_its_limit() {
    assert_channel_limit(&mut TestApp::bare(), CHANNEL, wire::SEND);
}

#[test]
fn the_client_calls_on_the_plugin_channel() {
    let mut app = TestApp::bare();
    let https = make_in(&mut app, allowing(&["api.example.com"])).expect("accepted");
    assert_blocking_limit(&mut app, https.channel.clone(), CHANNEL, wire::SEND);
}

#[test]
fn the_metadata_matches_the_channel() {
    assert_channel_contract(CHANNEL, include_str!("../../Cargo.toml"));
    assert_eq!(CHANNEL.name(), "framebind.https");
    assert!(CHANNEL.is_sensitive());
    assert_eq!(CHANNEL.message_limit(), MAX_MESSAGE_BYTES);
}

#[test]
fn the_framing_sums_are_pinned() {
    assert_eq!(REQUEST_BESIDE_BODY_BYTES, 42_308);
    assert_eq!(REPLY_BESIDE_BODY_BYTES, 8_245);
    assert_eq!(MAX_MESSAGE_BYTES, MAX_BODY_BYTES + 64 * 1024);
    const { assert!(REQUEST_BESIDE_BODY_BYTES <= 64 * 1024) };
}

#[test]
fn the_client_is_clone_send_and_sync() {
    fn shareable<T: Clone + Send + Sync + 'static>(_: &T) {}
    let https = make_in(&mut TestApp::bare(), allowing(&["api.example.com"])).expect("accepted");
    shareable(&https);
    let copy = https.clone();
    let hosts = thread::spawn(move || copy.config.hosts.len())
        .join()
        .expect("the thread returns");
    assert_eq!(hosts, 1);
}

#[test]
fn debug_shows_the_channel_and_host_count() {
    let https = make_in(
        &mut TestApp::bare(),
        allowing(&["api.example.com", "cdn.example.com:8443"]),
    )
    .expect("accepted");
    let shown = format!("{https:?}");
    assert!(shown.contains("framebind.https"), "{shown}");
    assert!(shown.contains("hosts: 2"), "{shown}");
    assert!(!shown.contains("example"), "no host appears: {shown}");
    assert!(!shown.contains("8443"), "no port appears: {shown}");
}

#[test]
#[should_panic(expected = "outside Runtime::enter")]
fn the_client_panics_outside_the_runtime() {
    let _ = Https::new(allowing(&["api.example.com"]));
}
