//! The `STATE` call: its reply, the refusals of the strict decoder, the answer where no half is
//! registered, and the channel.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::plugin::PluginError;
use framebind_test::TestApp;
use framebind_test::plugin::{assert_channel_contract, assert_channel_limit};

use crate::{CHANNEL, Connectivity, MAX_MESSAGE_BYTES, NetworkKind, connectivity};

use super::{Phone, STATE, reply_to};

#[test]
fn a_valid_reply_arrives_as_the_state() {
    assert_eq!(
        reply_to(&[1, 1, 2]),
        Ok(Connectivity::new(true, true, NetworkKind::Cellular))
    );
    assert_eq!(
        reply_to(&[0, 0, 0]),
        Ok(Connectivity::new(false, false, NetworkKind::None))
    );
}

#[test]
fn a_wrong_length_reply_is_bad_message() {
    for bytes in [&[][..], &[1], &[1, 0], &[1, 0, 1, 0], &[1, 0, 1, 0, 0, 0]] {
        assert_eq!(reply_to(bytes), Err(PluginError::BadMessage), "{bytes:?}");
    }
}

#[test]
fn a_flag_byte_of_two_is_bad_message() {
    assert_eq!(reply_to(&[2, 0, 1]), Err(PluginError::BadMessage), "online");
    assert_eq!(
        reply_to(&[1, 2, 1]),
        Err(PluginError::BadMessage),
        "metered"
    );
}

#[test]
fn an_unknown_kind_is_bad_message() {
    assert_eq!(
        reply_to(&[1, 0, 4]),
        Ok(Connectivity::new(true, false, NetworkKind::Other)),
        "4 is the last kind"
    );
    for kind in [5, 6, 255] {
        assert_eq!(
            reply_to(&[1, 0, kind]),
            Err(PluginError::BadMessage),
            "{kind}"
        );
    }
}

#[test]
fn a_platform_error_reaches_the_callback() {
    let mut phone = Phone::answering(|| Err(PluginError::UnknownMethod));
    assert_eq!(
        super::ask(&mut phone),
        Some(Err(PluginError::UnknownMethod))
    );
}

#[test]
fn no_half_answers_missing() {
    // No platform half is registered, as on a platform with no half of this plugin.
    let mut app = TestApp::bare();
    let seen = Rc::new(RefCell::new(None));
    let keep = Rc::clone(&seen);
    app.update(|| connectivity(move |reply| *keep.borrow_mut() = Some(reply)));
    app.app_mut().deliver_plugin();
    assert_eq!(seen.take(), Some(Err(PluginError::Missing)));
}

#[test]
fn the_channel_matches_the_metadata() {
    assert_channel_contract(CHANNEL, include_str!("../../Cargo.toml"));
    assert_eq!(CHANNEL.name(), "framebind.connectivity");
    assert_eq!(CHANNEL.message_limit(), MAX_MESSAGE_BYTES);
    assert_eq!(MAX_MESSAGE_BYTES, 64);
}

#[test]
fn the_channel_is_plain_and_limited() {
    assert!(!CHANNEL.is_sensitive(), "the channel is not sensitive");
    assert_channel_limit(&mut TestApp::bare(), CHANNEL, STATE);
}
