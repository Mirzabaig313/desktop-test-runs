//! The plugin's channel, its manifest entry and the message budget.

use framebind_test::TestApp;
use framebind_test::plugin::{assert_channel_contract, assert_channel_limit};

use crate::limits::{REPLY_BESIDE_FILE_BYTES, REQUEST_BYTES};
use crate::{CHANNEL, MAX_MESSAGE_BYTES, MAX_PICKED_FILE_BYTES, wire};

#[test]
fn the_channel_matches_the_metadata() {
    assert_channel_contract(CHANNEL, include_str!("../../Cargo.toml"));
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

#[test]
fn the_channel_is_sensitive_with_its_limit() {
    assert_channel_limit(&mut TestApp::bare(), CHANNEL, wire::PICK);
}
