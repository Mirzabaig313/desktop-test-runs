//! Checks of a plugin's `Channel` against its manifest and its message limit.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use framebind_core::plugin::{BlockingChannel, Channel, PluginError, TestNative};

use super::{CALL_TIMEOUT, sent_calls};
use crate::TestApp;

const TABLE: &str = "[package.metadata.framebind]";

/// In the order a plugin crate writes them.
const KEYS: [&str; 4] = ["kind", "channel", "sensitive", "max-message"];

/// Checks that `manifest`, the text of a plugin crate's `Cargo.toml`, declares `channel` in its
/// `[package.metadata.framebind]` table. Pass it `include_str!("../Cargo.toml")`.
///
/// The table must hold `kind = "plugin"`, `channel`, `sensitive` and `max-message`, in that order
/// and nothing else, with the values of [`Channel::name`], [`Channel::is_sensitive`] and
/// [`Channel::message_limit`]. Blank lines and `#` comment lines are skipped. Values are compared
/// as written, so `sensitive = true # x` fails.
///
/// A change to both sides at once passes, so also compare the channel's own values with literals.
///
/// # Panics
///
/// When the table is missing or written twice, or when a line, a key or a value differs.
pub fn assert_channel_contract(channel: Channel, manifest: &str) {
    let entries = metadata_entries(manifest);
    let keys: Vec<&str> = entries.iter().map(|(key, _)| *key).collect();
    assert_eq!(
        keys, KEYS,
        "the keys of {TABLE}, in order, are kind, channel, sensitive and max-message"
    );
    let expected = [
        "\"plugin\"".to_owned(),
        format!("\"{}\"", channel.name()),
        channel.is_sensitive().to_string(),
        channel.message_limit().to_string(),
    ];
    for ((key, value), wanted) in entries.iter().zip(&expected) {
        assert_eq!(
            value, wanted,
            "{TABLE} `{key}` is `{value}`, the channel's is `{wanted}`"
        );
    }
}

fn metadata_entries(manifest: &str) -> Vec<(&str, &str)> {
    let headers = manifest.lines().filter(|line| *line == TABLE).count();
    assert_eq!(headers, 1, "the manifest has one {TABLE} table");
    manifest
        .lines()
        .skip_while(|line| *line != TABLE)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            line.split_once(" = ")
                .unwrap_or_else(|| panic!("a line of {TABLE} is not `key = value`: {line}"))
        })
        .collect()
}

/// Checks `channel`'s message limit, from the UI thread and from another thread: a message of
/// [`Channel::message_limit`] bytes on `method` is sent with the channel's
/// [`Channel::is_sensitive`] flag, and one a byte longer is refused with `TooLarge` and not sent.
///
/// It replaces `app`'s native side with a [`TestNative`] that answers every call on the channel
/// with an empty reply.
///
/// # Panics
///
/// When the message at the limit is not sent once, whole and with the right flag, when it gets no
/// answer, or when the longer message is not refused.
pub fn assert_channel_limit(app: &mut TestApp, channel: Channel, method: u32) {
    let (native, seen) = answer_every_call(app, channel);
    assert_ui_limit(app, &native, channel, method);
    // `assert_ui_limit` already checked these.
    seen.drain();
    let handle = app.update(|| channel.blocking());
    assert_blocking(&native, &seen, handle, channel, method, "the blocking call");
}

/// As [`assert_channel_limit`], for a [`BlockingChannel`] that the caller made, such as a client's
/// own. The handle must belong to `channel`.
///
/// # Panics
///
/// As [`assert_channel_limit`], and when the handle calls another channel.
pub fn assert_blocking_limit(
    app: &mut TestApp,
    handle: BlockingChannel,
    channel: Channel,
    method: u32,
) {
    let (native, seen) = answer_every_call(app, channel);
    assert_blocking(&native, &seen, handle, channel, method, "the handle's call");
}

#[derive(Clone, Debug)]
enum Seen {
    /// The native side got a message, and answered it if it was a call on the channel.
    Sent,
    /// The blocking call at the limit returned.
    Returned(Result<(), PluginError>),
}

struct Events {
    sender: Sender<Seen>,
    receiver: Receiver<Seen>,
}

impl Events {
    fn drain(&self) {
        while self.receiver.try_recv().is_ok() {}
    }

    fn next(&self, form: &str) -> Seen {
        self.receiver
            .recv_timeout(CALL_TIMEOUT)
            .unwrap_or_else(|_| panic!("{form}: nothing happened within the call's timeout"))
    }
}

/// Installs a native side that answers every call on `channel` with an empty reply and reports each
/// message.
fn answer_every_call(app: &mut TestApp, channel: Channel) -> (Arc<TestNative>, Events) {
    let (sender, receiver) = mpsc::channel();
    let (native, _at_install) = app.install_announcing(
        |native| native.answer(channel.name(), |_, _| Ok(Vec::new())),
        sender.clone(),
        Seen::Sent,
    );
    // A `Listen` of the app, sent again to the new side, is not part of the check.
    drop(native.take());
    let events = Events { sender, receiver };
    events.drain();
    (native, events)
}

fn assert_ui_limit(app: &mut TestApp, native: &TestNative, channel: Channel, method: u32) {
    let limit = channel.message_limit();
    let at = Rc::new(RefCell::new(None));
    let over = Rc::new(RefCell::new(None));
    let (keep_at, keep_over) = (Rc::clone(&at), Rc::clone(&over));
    app.update(|| {
        channel.call(method, vec![0; limit], move |reply| {
            *keep_at.borrow_mut() = Some(reply.map(drop));
        });
        channel.call(method, vec![0; limit + 1], move |reply| {
            *keep_over.borrow_mut() = Some(reply.map(drop));
        });
    });
    app.deliver_plugins();
    assert_eq!(
        over.take(),
        Some(Err(PluginError::TooLarge)),
        "the UI call a byte over the limit is refused"
    );
    assert_eq!(
        at.take(),
        Some(Ok(())),
        "the UI call at the limit is answered"
    );
    assert_one_call_at_limit(native, channel, method, "the UI call");
}

/// Calls from other threads: a blocking call on the UI thread fails a debug assertion.
fn assert_blocking(
    native: &TestNative,
    seen: &Events,
    handle: BlockingChannel,
    channel: Channel,
    method: u32,
    form: &str,
) {
    let limit = channel.message_limit();
    let longer = handle.clone();
    let over = thread::spawn(move || {
        longer
            .call(method, vec![0; limit + 1], CALL_TIMEOUT)
            .map(drop)
    })
    .join()
    .expect("the caller returns");
    assert_eq!(
        over,
        Err(PluginError::TooLarge),
        "{form} a byte over the limit is refused"
    );
    assert!(
        native.take().is_empty(),
        "{form} a byte over the limit sends nothing"
    );
    let returned = seen.sender.clone();
    let caller = thread::spawn(move || {
        let at = handle.call(method, vec![0; limit], CALL_TIMEOUT).map(drop);
        // The check may have failed and dropped the receiver.
        let _ = returned.send(Seen::Returned(at));
    });
    if let Seen::Returned(at) = seen.next(form) {
        panic!("{form} at the limit is not sent: it returned {at:?}");
    }
    assert_one_call_at_limit(native, channel, method, form);
    let Seen::Returned(at) = seen.next(form) else {
        panic!("{form}: the native side got a second message");
    };
    assert_eq!(at, Ok(()), "{form} at the limit is answered");
    caller.join().expect("the caller returns");
}

fn assert_one_call_at_limit(native: &TestNative, channel: Channel, method: u32, form: &str) {
    let sent = native.take();
    let calls = sent_calls(&sent);
    assert_eq!(
        (sent.len(), calls.len()),
        (1, 1),
        "{form}: only the message at the limit is sent, as one call"
    );
    let call = calls[0];
    assert_eq!(call.channel, channel.name(), "{form}: the channel");
    assert_eq!(call.method, method, "{form}: the method");
    assert_eq!(
        call.sensitive,
        channel.is_sensitive(),
        "{form}: marked as the channel's flag says"
    );
    assert_eq!(
        call.payload.len(),
        channel.message_limit(),
        "{form}: the whole message"
    );
}
