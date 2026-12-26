//! A plugin crate's `Channel` against its manifest's `[package.metadata.framebind]`, and the
//! channel's message limit: a message at it is sent, one a byte over is refused.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use framebind_core::plugin::{BlockingChannel, Channel, PluginError, TestNative};

use super::{CALL_TIMEOUT, sent_calls};
use crate::TestApp;

/// The header line of the table the app's build reads.
const TABLE: &str = "[package.metadata.framebind]";

/// The table's keys, in the order a plugin crate writes them.
const KEYS: [&str; 4] = ["kind", "channel", "sensitive", "max-message"];

/// Checks that `manifest`, the text of a plugin crate's `Cargo.toml`, declares `channel` in its
/// `[package.metadata.framebind]` table: `kind = "plugin"`, then `channel`, `sensitive` and
/// `max-message` equal to [`Channel::name`], [`Channel::is_sensitive`] and
/// [`Channel::message_limit`]. Pass it `include_str!("../Cargo.toml")` from the crate's tests.
///
/// The check is strict. It reads only that table, from its header line to the next line that
/// starts with `[`, and skips blank lines and `#` comments in it. Every other line must be
/// `key = value`, and the keys must be exactly those four, once each and in that order. A value
/// is compared as written, so `sensitive = true # x` or a key outside the table fails. The
/// crate's own test still pins its channel's values (`CHANNEL.name()` against a literal), so a
/// change to both sides at once fails there.
///
/// # Panics
///
/// When the table is missing or written twice, a line in it is not `key = value`, the keys
/// differ, or a value differs from the channel's; the message names the key and both values.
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

/// The `key = value` lines of the manifest's one `[package.metadata.framebind]` table.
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

/// Checks `channel`'s message limit from the UI thread and from another thread: a message of
/// [`Channel::message_limit`] bytes on `method` is sent, marked as the channel's
/// [`Channel::is_sensitive`] says, and one a byte longer is refused `TooLarge` with nothing
/// sent. The UI form calls [`Channel::call`] inside `app`'s runtime and delivers the replies;
/// the blocking form calls [`Channel::blocking`]'s handle on a thread of its own.
///
/// `app`'s native side is replaced by a [`TestNative`] that answers every call on the channel
/// with an empty reply. What the app sent its native side before (a listening root's
/// `Listen`, replayed to the new side) is set aside, so only the check's own calls count.
///
/// # Panics
///
/// When the message at the limit is not sent alone, on the channel and method, with the
/// channel's flag and its whole length, when it is not answered, or when the longer message is
/// not refused `TooLarge` or sends anything.
pub fn assert_channel_limit(app: &mut TestApp, channel: Channel, method: u32) {
    let (native, seen) = answer_every_call(app, channel);
    assert_ui_limit(app, &native, channel, method);
    // The UI call's own message was checked through `native`.
    seen.drain();
    let handle = app.update(|| channel.blocking());
    assert_blocking(&native, &seen, handle, channel, method, "the blocking call");
}

/// The blocking form of [`assert_channel_limit`] on `handle`, a handle made from `channel`
/// (a client's own, say): a message of the channel's limit on `method` goes out on `channel`
/// through it, and one a byte longer is refused `TooLarge`. `app`'s native side is replaced as
/// that check replaces it.
///
/// The message at the limit is checked as soon as the native side gets it, before its reply,
/// so a handle of another channel fails on the channel's name at once rather than at the
/// call's timeout.
///
/// # Panics
///
/// As [`assert_channel_limit`]'s blocking form; also when the handle calls another channel.
pub fn assert_blocking_limit(
    app: &mut TestApp,
    handle: BlockingChannel,
    channel: Channel,
    method: u32,
) {
    let (native, seen) = answer_every_call(app, channel);
    assert_blocking(&native, &seen, handle, channel, method, "the handle's call");
}

/// What the check's native side and caller thread tell it, in the order they happen.
#[derive(Clone, Debug)]
enum Seen {
    /// The native side got a message (and answered it, when it is a call on the channel).
    Sent,
    /// The blocking call at the limit returned this.
    Returned(Result<(), PluginError>),
}

/// The check's end of the `Seen` messages, with a sender for its caller thread.
struct Events {
    sender: Sender<Seen>,
    receiver: Receiver<Seen>,
}

impl Events {
    /// Drops what was told so far.
    fn drain(&self) {
        while self.receiver.try_recv().is_ok() {}
    }

    /// The next message, waiting at most the call's timeout.
    fn next(&self, form: &str) -> Seen {
        self.receiver
            .recv_timeout(CALL_TIMEOUT)
            .unwrap_or_else(|_| panic!("{form}: nothing happened within the call's timeout"))
    }
}

/// Installs a native side that answers every call on `channel` with an empty reply and tells
/// of each message, and sets aside what the app sent before.
fn answer_every_call(app: &mut TestApp, channel: Channel) -> (Arc<TestNative>, Events) {
    let (sender, receiver) = mpsc::channel();
    let (native, _at_install) = app.install_announcing(
        |native| native.answer(channel.name(), |_, _| Ok(Vec::new())),
        sender.clone(),
        Seen::Sent,
    );
    // A listening root's `Listen`, replayed to the new side, is the app's, not the check's.
    drop(native.take());
    let events = Events { sender, receiver };
    events.drain();
    (native, events)
}

/// The UI form: both calls in one update, then every reply delivered.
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

/// The blocking form: the longer message, then the one at the limit, each on another thread
/// (a blocking call on the UI thread trips a debug assertion).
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
        // The check may have failed and gone: nothing is left to tell.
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

/// The native side got exactly one message since the last take: the call at the limit.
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
