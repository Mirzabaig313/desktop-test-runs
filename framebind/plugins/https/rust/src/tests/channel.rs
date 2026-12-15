//! The plugin's channel, its manifest entry, the message budget and the client's handle.

use std::thread;

use framebind_core::plugin::{BlockingChannel, Outgoing, PluginError, TestNative};

use super::{LONG, allowing, app, make_in};
use crate::limits::{REPLY_BESIDE_BODY_BYTES, REQUEST_BESIDE_BODY_BYTES};
use crate::{CHANNEL, Https, MAX_BODY_BYTES, MAX_MESSAGE_BYTES};

/// Calls `channel` from another thread (a blocking call on the UI thread trips a debug
/// assertion) with a payload of `at_limit` bytes and one of a byte more: their results, with the
/// payload dropped.
fn call_at_and_over(
    channel: BlockingChannel,
    at_limit: usize,
) -> (Result<(), PluginError>, Result<(), PluginError>) {
    thread::spawn(move || {
        let over = channel.call(1, vec![0; at_limit + 1], LONG).map(drop);
        let at = channel.call(1, vec![0; at_limit], LONG).map(drop);
        (at, over)
    })
    .join()
    .expect("the caller returns")
}

/// The calls `native` got since the last take: channel, sensitive flag and payload length.
fn calls_sent(native: &TestNative) -> Vec<(&'static str, bool, usize)> {
    native
        .take()
        .into_iter()
        .filter_map(|message| match message {
            Outgoing::Call {
                channel,
                sensitive,
                ref payload,
                ..
            } => Some((channel, sensitive, payload.len())),
            _ => None,
        })
        .collect()
}

#[test]
fn the_channel_is_sensitive_with_its_limit() {
    let mut app = app();
    let native = app.install_native(|native| native.answer(CHANNEL.name(), |_, _| Ok(vec![])));
    let blocking = app.update(|| CHANNEL.blocking());
    let (at, over) = call_at_and_over(blocking, MAX_MESSAGE_BYTES);
    assert_eq!(over, Err(PluginError::TooLarge));
    assert_eq!(at, Ok(()));
    assert_eq!(
        calls_sent(&native),
        [("framebind.https", true, MAX_MESSAGE_BYTES)],
        "only the message at the limit is sent, marked sensitive"
    );
}

#[test]
fn the_client_calls_on_the_plugin_channel() {
    let mut app = app();
    let native = app.install_native(|native| native.answer(CHANNEL.name(), |_, _| Ok(vec![])));
    let https = make_in(&mut app, allowing(&["api.example.com"])).expect("accepted");
    let (at, over) = call_at_and_over(https.channel.clone(), MAX_MESSAGE_BYTES);
    assert_eq!(over, Err(PluginError::TooLarge));
    assert_eq!(at, Ok(()));
    assert_eq!(
        calls_sent(&native),
        [("framebind.https", true, MAX_MESSAGE_BYTES)]
    );
}

/// The `[package.metadata.framebind]` table of the crate's manifest, up to the next table.
fn metadata_table() -> &'static str {
    let manifest = include_str!("../../Cargo.toml");
    let (_, table) = manifest
        .split_once("[package.metadata.framebind]\n")
        .expect("the manifest has the table");
    table.split("\n[").next().expect("split yields a piece")
}

#[test]
fn the_metadata_matches_the_channel() {
    let table = metadata_table();
    let lines: Vec<&str> = table.lines().filter(|line| line.contains(" = ")).collect();
    assert_eq!(
        lines,
        [
            "kind = \"plugin\"".to_owned(),
            format!("channel = \"{}\"", CHANNEL.name()),
            "sensitive = true".to_owned(),
            format!("max-message = {MAX_MESSAGE_BYTES}"),
        ]
    );
    assert_eq!(CHANNEL.name(), "framebind.https");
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
    let https = make_in(&mut app(), allowing(&["api.example.com"])).expect("accepted");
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
        &mut app(),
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
