//! The app's side leaves no copy of a secret: the request it sent, a reply that is read, refused or
//! late, and a call that panics.

use std::sync::{Mutex, PoisonError};

use framebind_core::plugin::CancelToken;
use framebind_test::free_spy::watch;
use framebind_test::plugin::sent_calls;

use super::{answering, found_reply, next, on_worker, silent_store, store_with, wait_for};
use crate::{CHANNEL, SecureStore, SecureStoreError};

const MARKER: &str = "marker of a sent secret";

/// An answer of the platform half that is handed over once, in its own buffer.
fn answering_once(reply: Vec<u8>) -> impl FnOnce(&framebind_core::plugin::TestNative) {
    let reply = Mutex::new(Some(reply));
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| {
            let mut reply = reply.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(reply.take().expect("one call"))
        });
    }
}

#[test]
fn the_sent_request_is_wiped() {
    let (_app, native, store) = store_with(answering(vec![1]));
    let (put, freed) = wait_for(&store, |store| {
        watch(MARKER, || {
            store.put("a", MARKER.as_bytes(), &CancelToken::new())
        })
    });
    assert_eq!((put, freed), (Ok(()), 0));
    let sent = native.take();
    let holds_marker = sent_calls(&sent)[0].payload.ends_with(MARKER.as_bytes());
    assert!(holds_marker, "the half got the secret");
    let ((), freed) = watch(MARKER, || drop(sent));
    assert_eq!(freed, 0);
}

#[test]
fn a_put_that_is_not_sent_is_wiped() {
    let (_app, native, store) = store_with(answering(vec![1]));
    let (put, freed) = wait_for(&store, |store| {
        let cancel = CancelToken::new();
        cancel.cancel();
        watch(MARKER, || store.put("a", MARKER.as_bytes(), &cancel))
    });
    assert_eq!((put, freed), (Err(SecureStoreError::Cancelled), 0));
    assert_eq!(native.take(), []);
}

/// What a get makes of `reply`, and the blocks it freed holding the marker; the secret drops in it.
fn freed_by_get(reply: Vec<u8>) -> (Result<Option<usize>, SecureStoreError>, u32) {
    let (_app, _native, store) = store_with(answering_once(reply));
    wait_for(&store, |store: &SecureStore| {
        watch(MARKER, || {
            let found = store.get("a", &CancelToken::new())?;
            Ok(found.map(|secret| secret.expose().len()))
        })
    })
}

#[test]
fn a_read_reply_is_wiped() {
    let read = freed_by_get(found_reply(MARKER.as_bytes()));
    assert_eq!(read, (Ok(Some(MARKER.len())), 0));
}

#[test]
fn a_refused_reply_is_wiped() {
    let mut too_long = found_reply(MARKER.as_bytes());
    too_long.push(0);
    let mut other_version = found_reply(MARKER.as_bytes());
    other_version[0] = 2;
    let mut bad_flag = found_reply(MARKER.as_bytes());
    bad_flag[1] = 0;
    let large = [&[b'x'; crate::MAX_SECRET_BYTES][..], MARKER.as_bytes()].concat();
    for reply in [too_long, other_version, bad_flag, found_reply(&large)] {
        let refused = (Err(SecureStoreError::Unavailable), 0);
        assert_eq!(freed_by_get(reply), refused);
    }
}

#[test]
fn a_reply_after_the_cancel_is_wiped() {
    let (app, native, store, announced) = silent_store();
    let cancel = CancelToken::new();
    let token = cancel.clone();
    let got = on_worker(&store, move |store| store.get("a", &token).map(drop));
    next(&announced, "the call is sent");
    let id = sent_calls(&native.take())[0].id;
    cancel.cancel();
    let got = next(&got, "the call ends");
    assert_eq!(got, Err(SecureStoreError::Cancelled));
    let reply = found_reply(MARKER.as_bytes());
    let bridge = app.app().plugin_bridge();
    let (_, freed) = watch(MARKER, || bridge.reply(id, Ok(reply)));
    assert_eq!(freed, 0);
}

#[test]
#[cfg(debug_assertions)]
fn a_put_on_the_ui_thread_is_wiped() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let (_app, _native, store) = store_with(answering(vec![1]));
    let put = || store.put("a", MARKER.as_bytes(), &CancelToken::new());
    let (panic, freed) = watch(MARKER, || catch_unwind(AssertUnwindSafe(put)));
    assert!(panic.is_err());
    assert_eq!(freed, 0);
}
