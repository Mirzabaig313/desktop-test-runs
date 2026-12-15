//! The calls that are not a live update, and the declaration of the channel.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::plugin::PluginError;

use super::{Phone, screen};
use crate::wire::{ACCESS, OPEN_PROMOTION_SETTINGS, REQUEST_NOTIFICATIONS, SET_CHANNEL_NAME};
use crate::{
    CHANNEL, ContentError, Field, MAX_MESSAGE_BYTES, MAX_TITLE_BYTES, PromotionAccess, access,
    open_promotion_settings, request_notifications, set_channel_name,
};

/// What a callback was given, shared with the test.
fn seen<T: 'static>() -> Rc<RefCell<Vec<T>>> {
    Rc::default()
}

fn keep<T: 'static>(log: &Rc<RefCell<Vec<T>>>) -> impl FnOnce(T) + 'static {
    let log = Rc::clone(log);
    move |value| log.borrow_mut().push(value)
}

#[test]
fn access_reads_the_reply_of_method_one() {
    let mut phone = Phone::new();
    phone.answer_with(|method| {
        assert_eq!(method, ACCESS);
        Ok(vec![1, 0, 36, 0, 0, 0])
    });
    let log = seen();
    let on_reply = keep(&log);
    phone.update(|| access(on_reply));
    phone.deliver();
    assert_eq!(
        log.borrow().as_slice(),
        [Ok(crate::Access {
            notifications: true,
            promotion: PromotionAccess::Allowed,
            platform_level: 36,
        })]
    );
    assert!(phone.calls(ACCESS)[0].payload.is_empty());
}

#[test]
fn request_notifications_reads_the_same_reply() {
    let mut phone = Phone::new();
    phone.answer_with(|_| Ok(vec![0, 1, 33, 0, 0, 0]));
    let log = seen();
    let on_reply = keep(&log);
    phone.update(|| request_notifications(on_reply));
    phone.deliver();
    assert_eq!(
        log.borrow().as_slice(),
        [Ok(crate::Access {
            notifications: false,
            promotion: PromotionAccess::NotAllowed,
            platform_level: 33,
        })]
    );
    assert_eq!(phone.calls(REQUEST_NOTIFICATIONS).len(), 1);
}

#[test]
fn open_promotion_settings_reads_a_flag() {
    for (reply, opened) in [(1, true), (0, false)] {
        let mut phone = Phone::new();
        phone.answer_with(move |_| Ok(vec![reply]));
        let log = seen();
        let on_reply = keep(&log);
        phone.update(|| open_promotion_settings(on_reply));
        phone.deliver();
        assert_eq!(log.borrow().as_slice(), [Ok(opened)]);
        assert_eq!(phone.calls(OPEN_PROMOTION_SETTINGS).len(), 1);
    }
}

#[test]
fn a_plugin_error_reaches_the_callback_whole() {
    for error in [
        PluginError::Missing,
        PluginError::HostGone,
        PluginError::Busy,
        PluginError::UnknownMethod,
        PluginError::Plugin {
            code: -1,
            message: "SecurityException".to_owned(),
        },
    ] {
        let mut phone = Phone::new();
        let answer = error.clone();
        phone.answer_with(move |_| Err(answer.clone()));
        let access_log = seen();
        let opened_log = seen();
        let (on_access, on_opened) = (keep(&access_log), keep(&opened_log));
        phone.update(|| {
            access(on_access);
            open_promotion_settings(on_opened);
        });
        phone.deliver();
        assert_eq!(access_log.borrow().as_slice(), [Err(error.clone())]);
        assert_eq!(opened_log.borrow().as_slice(), [Err(error.clone())]);
        assert_eq!(phone.calls(ACCESS).len(), 1, "{error:?} is not retried");
    }
}

#[test]
fn an_unreadable_reply_is_a_bad_message() {
    let mut phone = Phone::new();
    phone.answer_with(|_| Ok(vec![2, 0, 36, 0, 0, 0]));
    let log = seen();
    let on_reply = keep(&log);
    phone.update(|| access(on_reply));
    phone.deliver();
    assert_eq!(log.borrow().as_slice(), [Err(PluginError::BadMessage)]);

    let mut phone = Phone::new();
    phone.answer_with(|_| Ok(vec![1, 0]));
    let log = seen();
    let on_reply = keep(&log);
    phone.update(|| open_promotion_settings(on_reply));
    phone.deliver();
    assert_eq!(log.borrow().as_slice(), [Err(PluginError::BadMessage)]);
}

#[test]
fn a_caller_call_ends_with_its_screen() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    let log = seen();
    let on_reply = keep(&log);
    phone.update(|| screen.run(|| access(on_reply)));
    let sent = phone.calls(ACCESS);
    phone.update(|| screen.dispose());
    phone.file();
    assert_eq!(phone.cancels, [sent[0].id]);
    assert!(log.borrow().is_empty());
}

#[test]
fn set_channel_name_sends_the_name() {
    let mut phone = Phone::new();
    assert_eq!(phone.update(|| set_channel_name("Uploads")), Ok(()));
    let sent = phone.calls(SET_CHANNEL_NAME);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].payload, [&[7, 0, 0, 0][..], b"Uploads"].concat());
}

#[test]
fn a_bad_channel_name_is_refused_unsent() {
    let mut phone = Phone::new();
    let too_long = "x".repeat(MAX_TITLE_BYTES + 1);
    let cases = [
        ("", ContentError::OutOfRange(Field::ChannelName)),
        (too_long.as_str(), ContentError::TooLong(Field::ChannelName)),
        ("a\u{202E}b", ContentError::BadCharacter(Field::ChannelName)),
        ("a\nb", ContentError::BadCharacter(Field::ChannelName)),
    ];
    for (name, error) in cases {
        assert_eq!(phone.update(|| set_channel_name(name)), Err(error));
    }
    assert!(phone.calls(SET_CHANNEL_NAME).is_empty());
}

#[test]
fn a_channel_name_call_outlives_its_screen() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    phone
        .update(|| screen.run(|| set_channel_name("Uploads")))
        .expect("valid");
    phone.update(|| screen.dispose());
    phone.file();
    assert!(phone.cancels.is_empty(), "the name outlives the screen");
}

#[test]
fn the_channel_is_declared_as_the_manifest_says() {
    let manifest = include_str!("../../Cargo.toml");
    assert_eq!(CHANNEL.name(), "framebind.live_update");
    assert!(manifest.contains(&format!("channel = \"{}\"", CHANNEL.name())));
    assert!(manifest.contains("sensitive = true"));
    assert!(manifest.contains(&format!("max-message = {MAX_MESSAGE_BYTES}")));
}

#[test]
fn the_channel_is_sensitive_and_limited() {
    let mut phone = Phone::new();
    let log = seen();
    let (at_limit, over_limit) = (keep(&log), keep(&log));
    phone.update(|| {
        CHANNEL.call(ACCESS, vec![0; MAX_MESSAGE_BYTES], |r| {
            at_limit(r.map(|_| ()))
        });
        CHANNEL.call(ACCESS, vec![0; MAX_MESSAGE_BYTES + 1], |r| {
            over_limit(r.map(|_| ()))
        });
    });
    phone.deliver();
    let calls = phone.calls(ACCESS);
    assert_eq!(calls.len(), 1, "only the message at the limit is sent");
    assert!(calls[0].sensitive);
    assert_eq!(log.borrow().as_slice(), [Err(PluginError::TooLarge)]);
}
