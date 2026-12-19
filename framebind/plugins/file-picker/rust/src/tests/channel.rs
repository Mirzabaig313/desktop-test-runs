//! The plugin's channel, its manifest entry and the message budget.

use std::thread;

use framebind_core::plugin::{BlockingChannel, Outgoing, PluginError};

use super::{HANG_GUARD, app};
use crate::limits::{REPLY_BESIDE_FILE_BYTES, REQUEST_BYTES};
use crate::{CHANNEL, MAX_MESSAGE_BYTES, MAX_PICKED_FILE_BYTES};

/// The `[package.metadata.framebind]` table of the crate's manifest, up to the next table.
fn metadata_table() -> &'static str {
    let manifest = include_str!("../../Cargo.toml");
    let (_, table) = manifest
        .split_once("[package.metadata.framebind]\n")
        .expect("the manifest has the table");
    table.split("\n[").next().expect("split yields a piece")
}

/// The value of `key` in the manifest's `[package.metadata.framebind]` table.
fn metadata(key: &str) -> &'static str {
    let found: Vec<&str> = metadata_table()
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .filter(|(name, _)| *name == key)
        .map(|(_, value)| value)
        .collect();
    assert_eq!(found.len(), 1, "one `{key}` key");
    found[0]
}

#[test]
fn the_channel_matches_the_metadata() {
    assert_eq!(metadata("kind"), "\"plugin\"");
    assert_eq!(metadata("channel"), format!("\"{}\"", CHANNEL.name()));
    assert_eq!(metadata("sensitive"), CHANNEL.is_sensitive().to_string());
    assert_eq!(metadata("max-message"), CHANNEL.message_limit().to_string());
    assert_eq!(CHANNEL.name(), "framebind.file_picker");
    assert!(CHANNEL.is_sensitive());
    assert_eq!(CHANNEL.message_limit(), MAX_MESSAGE_BYTES);
    assert_eq!(MAX_MESSAGE_BYTES, 33_619_968);
}

#[test]
fn the_message_budget_holds_the_largest_file() {
    assert_eq!(MAX_PICKED_FILE_BYTES, 32 * 1024 * 1024);
    assert_eq!(MAX_MESSAGE_BYTES, MAX_PICKED_FILE_BYTES + 64 * 1024);
    assert_eq!(REPLY_BESIDE_FILE_BYTES, 1_169);
    assert_eq!(REQUEST_BYTES, 1_053);
    const { assert!(MAX_PICKED_FILE_BYTES + REPLY_BESIDE_FILE_BYTES <= MAX_MESSAGE_BYTES) };
    const { assert!(REQUEST_BYTES <= MAX_MESSAGE_BYTES) };
}

/// Calls `channel` from another thread with a payload of `at_limit` bytes and one of a byte
/// more: their results, with the payload dropped.
fn call_at_and_over(
    channel: BlockingChannel,
    at_limit: usize,
) -> (Result<(), PluginError>, Result<(), PluginError>) {
    thread::spawn(move || {
        let over = channel.call(0, vec![0; at_limit + 1], HANG_GUARD).map(drop);
        let at = channel.call(0, vec![0; at_limit], HANG_GUARD).map(drop);
        (at, over)
    })
    .join()
    .expect("the caller returns")
}

#[test]
fn the_channel_is_sensitive_with_its_limit() {
    let mut app = app();
    let native = app.install_native(|native| native.answer(CHANNEL.name(), |_, _| Ok(vec![])));
    let blocking = app.update(|| CHANNEL.blocking());
    let (at, over) = call_at_and_over(blocking, MAX_MESSAGE_BYTES);
    assert_eq!(over, Err(PluginError::TooLarge));
    assert_eq!(at, Ok(()));
    let sent: Vec<(&str, bool, usize)> = native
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
        .collect();
    assert_eq!(sent, [("framebind.file_picker", true, MAX_MESSAGE_BYTES)]);
}
