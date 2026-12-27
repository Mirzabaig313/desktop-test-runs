//! The store's calls from a worker thread, with `TestNative` as the platform half: what each sends,
//! what each returns, and what is refused before anything is sent.

use std::time::Duration;

use framebind_core::plugin::{CancelToken, Outgoing};
use framebind_test::TestApp;

use super::{
    answering, calls, failing, found_reply, get_bytes, next, on_worker, silent_store, store_with,
    wait_for,
};
use crate::platform::{CLEAR, DELETE, ErrorCode, GET, PUT, SECURITY, UNLOCK};
use crate::store::wait_of;
use crate::{
    KeyHolder, MAX_MESSAGE_BYTES, MAX_NAME_BYTES, MAX_SECRET_BYTES, Readers, SecureStore,
    SecureStoreError, StoreSecurity,
};

/// The `str` and `bytes` of the codec.
fn field(bytes: &[u8]) -> Vec<u8> {
    let len = u32::try_from(bytes.len()).expect("a short field");
    [&len.to_le_bytes()[..], bytes].concat()
}

#[test]
fn a_put_sends_one_sensitive_call() {
    let (_app, native, store) = store_with(answering(vec![1]));
    let put = wait_for(&store, |store| {
        store.put("refresh-token", b"secret", &CancelToken::new())
    });
    assert_eq!(put, Ok(()));
    let payload = [&[1, 0][..], &field(b"refresh-token"), &field(b"secret")].concat();
    assert_eq!(calls(&native.take()), [(PUT, payload)]);
}

#[test]
fn a_get_returns_the_secret() {
    let (_app, native, store) = store_with(answering(found_reply(b"secret")));
    assert_eq!(get_bytes(&store, "a"), Ok(Some(b"secret".to_vec())));
    let payload = [&[1, 0][..], &field(b"a")].concat();
    assert_eq!(calls(&native.take()), [(GET, payload)]);
}

#[test]
fn a_get_of_nothing_is_none() {
    let (_app, _native, store) = store_with(answering(vec![1, 0]));
    assert_eq!(get_bytes(&store, "a"), Ok(None));
}

#[test]
fn a_delete_says_whether_it_was_there() {
    for (reply, was_there) in [(vec![1, 1], true), (vec![1, 0], false)] {
        let (_app, native, store) = store_with(answering(reply));
        let deleted = wait_for(&store, |store| store.delete("a", &CancelToken::new()));
        assert_eq!(deleted, Ok(was_there));
        let payload = [&[1][..], &field(b"a")].concat();
        assert_eq!(calls(&native.take()), [(DELETE, payload)]);
    }
}

#[test]
fn every_store_sends_its_switches() {
    let mut app = TestApp::bare();
    let native = app.install_native(answering(vec![1]));
    let stores = app.update(|| {
        [
            SecureStore::any_strength(),
            SecureStore::app_only(),
            SecureStore::any_strength().in_hardware(),
            SecureStore::app_only().in_hardware(),
        ]
    });
    for (switches, store) in (0..).zip(&stores) {
        // The reply is a put's and an unlock's; the others are refused after they were sent.
        let _ = wait_for(store, |store| {
            let cancel = CancelToken::new();
            let _ = store.put("a", b"b", &cancel);
            let _ = store.get("a", &cancel).map(drop);
            let _ = store.security(&cancel);
            store.unlock(&cancel)
        });
        let sent: Vec<(u32, u8)> = calls(&native.take())
            .iter()
            .map(|(method, payload)| (*method, payload[1]))
            .collect();
        let expected = [PUT, GET, SECURITY, UNLOCK].map(|method| (method, switches));
        assert_eq!(sent, expected);
    }
}

#[test]
fn every_message_starts_with_the_version() {
    let (_app, native, store) = store_with(answering(vec![1]));
    let _ = wait_for(&store, |store| {
        let cancel = CancelToken::new();
        let _ = store.put("a", b"b", &cancel);
        let _ = store.get("a", &cancel).map(drop);
        let _ = store.delete("a", &cancel);
        let _ = store.clear(&cancel);
        let _ = store.security(&cancel);
        store.unlock(&cancel)
    });
    let sent = calls(&native.take());
    let methods: Vec<u32> = sent.iter().map(|(method, _)| *method).collect();
    assert_eq!(methods, [PUT, GET, DELETE, CLEAR, SECURITY, UNLOCK]);
    for (method, payload) in sent {
        assert_eq!(payload.first(), Some(&1), "method {method}");
    }
}

#[test]
fn security_is_read() {
    let (_app, _native, store) = store_with(answering(vec![1, 2, 4]));
    let security = wait_for(&store, |store| store.security(&CancelToken::new()));
    let expected = StoreSecurity::new(Readers::AnyProgramOfTheUser, KeyHolder::Tpm);
    assert_eq!(security, Ok(expected));
}

#[test]
fn a_store_works_from_a_worker_thread() {
    // Two clones on two threads, as two workers of an app have them.
    let (_app, _native, store) = store_with(answering(found_reply(b"secret")));
    let workers = [(), ()].map(|()| {
        on_worker(&store, |store| {
            let found = store.get("a", &CancelToken::new());
            found.map(|secret| secret.map(|secret| secret.expose().len()))
        })
    });
    for worker in workers {
        assert_eq!(next(&worker, "the call ends"), Ok(Some(6)));
    }
}

/// What a put, a get and a delete of `name` answer, and that nothing was sent.
fn refused_name(name: &'static str) {
    let (_app, native, store) = store_with(answering(vec![1]));
    let answers = wait_for(&store, move |store| {
        let cancel = CancelToken::new();
        [
            store.put(name, b"secret", &cancel),
            store.get(name, &cancel).map(drop),
            store.delete(name, &cancel).map(drop),
        ]
    });
    assert_eq!(answers, [Err(SecureStoreError::BadName); 3]);
    assert_eq!(native.take(), []);
}

#[test]
fn an_empty_name_is_refused() {
    refused_name("");
}

#[test]
fn a_name_with_a_slash_is_refused() {
    refused_name("a/b");
    refused_name("a\\b");
}

#[test]
fn a_name_starting_with_a_dot_is_refused() {
    refused_name(".a");
    refused_name("..");
}

#[test]
fn an_uppercase_name_is_refused() {
    refused_name("Token");
}

#[test]
fn a_name_with_another_character_is_refused() {
    for name in ["a b", "a\0", "a\n", "a:b", "a%", "é", "ａ"] {
        refused_name(name);
    }
}

#[test]
fn a_name_past_64_bytes_is_refused() {
    let name: &'static str = "n".repeat(MAX_NAME_BYTES + 1).leak();
    refused_name(name);
    let (_app, _native, store) = store_with(answering(vec![1, 0]));
    assert_eq!(get_bytes(&store, &name[1..]), Ok(None), "64 are taken");
}

#[test]
fn an_empty_secret_is_refused() {
    let (_app, native, store) = store_with(answering(vec![1]));
    let put = wait_for(&store, |store| store.put("a", b"", &CancelToken::new()));
    assert_eq!(put, Err(SecureStoreError::Empty));
    assert_eq!(native.take(), []);
}

#[test]
fn a_secret_past_the_cap_sends_nothing() {
    let (_app, native, store) = store_with(answering(vec![1]));
    let put = |len: usize| {
        wait_for(&store, move |store| {
            store.put("a", &vec![b'x'; len], &CancelToken::new())
        })
    };
    assert_eq!(put(MAX_SECRET_BYTES + 1), Err(SecureStoreError::TooLarge));
    assert_eq!(native.take(), []);
    assert_eq!(put(MAX_SECRET_BYTES), Ok(()));
}

#[test]
fn the_name_is_judged_before_the_secret() {
    let (_app, _native, store) = store_with(answering(vec![1]));
    let put = wait_for(&store, |store| store.put("A", b"", &CancelToken::new()));
    assert_eq!(put, Err(SecureStoreError::BadName));
}

#[test]
fn no_half_answers_unavailable() {
    let mut app = TestApp::bare();
    let store = app.update(SecureStore::app_only);
    let answers = wait_for(&store, |store| {
        let cancel = CancelToken::new();
        [
            store.put("a", b"b", &cancel),
            store.get("a", &cancel).map(drop),
            store.delete("a", &cancel).map(drop),
            store.clear(&cancel),
            store.security(&cancel).map(drop),
            store.unlock(&cancel),
        ]
    });
    assert_eq!(answers, [Err(SecureStoreError::Unavailable); 6]);
}

#[test]
fn a_cancelled_call_answers_cancelled() {
    // Cancelled before: nothing is sent.
    let (_app, native, store) = store_with(answering(vec![1]));
    let cleared = wait_for(&store, |store| {
        let cancel = CancelToken::new();
        cancel.cancel();
        store.clear(&cancel)
    });
    assert_eq!(cleared, Err(SecureStoreError::Cancelled));
    assert_eq!(native.take(), []);
    // Cancelled while it waits: the half is told.
    let (_app, native, store, announced) = silent_store();
    let cancel = CancelToken::new();
    let token = cancel.clone();
    let cleared = on_worker(&store, move |store| store.clear(&token));
    next(&announced, "the call is sent");
    cancel.cancel();
    let cleared = next(&cleared, "the call ends");
    assert_eq!(cleared, Err(SecureStoreError::Cancelled));
    let sent = native.take();
    assert!(matches!(sent.last(), Some(Outgoing::Cancel { .. })));
}

#[test]
fn a_closed_app_answers_closed() {
    let (app, _native, store, announced) = silent_store();
    let unlocked = on_worker(&store, |store| store.unlock(&CancelToken::new()));
    next(&announced, "the call is sent");
    app.app().plugin_bridge().close();
    let unlocked = next(&unlocked, "the call ends");
    assert_eq!(unlocked, Err(SecureStoreError::Closed));
    assert_eq!(get_bytes(&store, "a"), Err(SecureStoreError::Closed));
}

#[test]
fn unlock_waits_without_a_deadline() {
    // The bridge reads a wait that no `Instant` can add as none.
    assert_eq!(std::time::Instant::now().checked_add(wait_of(UNLOCK)), None);
    for method in [PUT, GET, DELETE, CLEAR, SECURITY] {
        assert_eq!(wait_of(method), Duration::from_secs(10), "method {method}");
    }
}

#[test]
fn a_reply_past_the_limit_is_refused() {
    let (_app, _native, store) = store_with(answering(vec![1; MAX_MESSAGE_BYTES + 1]));
    assert_eq!(get_bytes(&store, "a"), Err(SecureStoreError::Unavailable));
}

#[test]
fn a_halfs_refusal_is_the_calls() {
    let (_app, _native, store) = store_with(failing(ErrorCode::NoHardware.into()));
    let put = wait_for(&store, |store| store.put("a", b"b", &CancelToken::new()));
    assert_eq!(put, Err(SecureStoreError::NoHardware));
    assert_eq!(get_bytes(&store, "a"), Err(SecureStoreError::NoHardware));
}

#[test]
#[cfg(debug_assertions)]
fn a_call_from_the_ui_thread_panics() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let (_app, native, store) = store_with(answering(vec![1]));
    let clear = || store.clear(&CancelToken::new());
    let panic = catch_unwind(AssertUnwindSafe(clear)).expect_err("it panics");
    let message = panic.downcast_ref::<String>().expect("a message");
    assert!(message.contains("on the UI thread"), "{message}");
    assert_eq!(native.take(), []);
}

#[test]
#[should_panic(expected = "outside Runtime::enter")]
fn a_store_outside_the_runtime_panics() {
    let _ = SecureStore::app_only();
}

#[test]
fn the_stores_debug_shows_its_strength() {
    let mut app = TestApp::bare();
    let store = app.update(|| SecureStore::app_only().in_hardware());
    assert_eq!(
        format!("{store:?}"),
        "SecureStore { channel: \"framebind.secure_store\", strength: Strength { \
         needs_app_only: true, needs_hardware: true } }"
    );
}
