//! The plugin's channel, its manifest entry and the message budget.

use framebind_test::TestApp;
use framebind_test::plugin::{assert_channel_contract, assert_channel_limit};

use crate::limits::LARGEST_PUT_BYTES;
use crate::platform::{PUT, Strength};
use crate::wire::{Switches, request};
use crate::{CHANNEL, MAX_MESSAGE_BYTES, MAX_NAME_BYTES, MAX_SECRET_BYTES};

#[test]
fn the_channel_matches_the_metadata() {
    assert_channel_contract(CHANNEL, include_str!("../../Cargo.toml"));
    assert_eq!(CHANNEL.name(), "framebind.secure_store");
    assert!(CHANNEL.is_sensitive());
    assert_eq!(CHANNEL.message_limit(), MAX_MESSAGE_BYTES);
    assert_eq!(MAX_MESSAGE_BYTES, 16_512);
}

#[test]
fn the_largest_put_fits_the_channel() {
    let switches = Switches::of(Strength::app_only().in_hardware());
    let name = "n".repeat(MAX_NAME_BYTES);
    let put = request::put(switches, &name, &[b'x'; MAX_SECRET_BYTES]).finish();
    assert_eq!(put.len(), LARGEST_PUT_BYTES);
    assert_eq!(LARGEST_PUT_BYTES, 16_458);
}

#[test]
fn the_channel_is_sensitive_with_its_limit() {
    assert_channel_limit(&mut TestApp::bare(), CHANNEL, PUT);
}
