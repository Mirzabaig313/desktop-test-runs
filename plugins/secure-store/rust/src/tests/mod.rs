use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{CancelToken, Outgoing, PluginError, TestNative, Writer};
use framebind_test::TestApp;
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin::sent_calls;

use crate::{CHANNEL, Secret, SecureStore, SecureStoreError, StoreSecurity};

/// Fails to compile when one of these stops being `Send` and `Sync`: an app calls from a thread of
/// its own, and the public API's record does not show it.
const _: () = {
    const fn crosses_threads<T: Send + Sync>() {}
    crosses_threads::<SecureStore>();
    crosses_threads::<Secret>();
    crosses_threads::<StoreSecurity>();
    crosses_threads::<SecureStoreError>();
    crosses_threads::<crate::platform::UnlockCancel>();
    crosses_threads::<crate::platform::Strength>();
};

mod calls;
mod channel;
mod decode;
mod doc_example;
mod errors;
mod logging;
mod secret;
pub(crate) mod vectors;
mod wipes;

// Counts the blocks freed while they still hold a marker text, so a test can see that a secret is
// wiped before its block is freed. It passes every call to the system allocator.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// How long a test waits for another thread before it fails instead of hanging; no call below takes
/// it.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// An app with `TestNative` installed by `set_answers`, and a store of any strength.
fn store_with(set_answers: impl FnOnce(&TestNative)) -> (TestApp, Arc<TestNative>, SecureStore) {
    let mut app = TestApp::bare();
    let native = app.install_native(set_answers);
    let store = app.update(SecureStore::any_strength);
    (app, native, store)
}

/// A platform half that answers every call with `reply`.
fn answering(reply: Vec<u8>) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| Ok(reply.clone()));
    }
}

/// A platform half that answers every call with `error`.
fn failing(error: PluginError) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| Err(error.clone()));
    }
}

/// An app with a store and a platform half that answers nothing; the receiver gets one message for
/// each message the half gets.
fn silent_store() -> (TestApp, Arc<TestNative>, SecureStore, Receiver<()>) {
    let mut app = TestApp::bare();
    let (native, announced) = app.install_announcing_native(|_| {});
    let store = app.update(SecureStore::any_strength);
    (app, native, store, announced)
}

/// Runs `call` on a worker thread (a call on the UI thread panics); its result arrives on the
/// receiver.
fn on_worker<T: Send + 'static>(
    store: &SecureStore,
    call: impl FnOnce(&SecureStore) -> T + Send + 'static,
) -> Receiver<T> {
    let store = store.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        // The test may have failed and dropped the receiver.
        let _ = tx.send(call(&store));
    });
    rx
}

/// `on_worker`, and its result.
fn wait_for<T: Send + 'static>(
    store: &SecureStore,
    call: impl FnOnce(&SecureStore) -> T + Send + 'static,
) -> T {
    next(&on_worker(store, call), "the call ends")
}

fn next<T>(from: &Receiver<T>, what: &str) -> T {
    from.recv_timeout(HANG_GUARD).expect(what)
}

/// A get of `name` with its secret copied out, for comparisons.
fn get_bytes(store: &SecureStore, name: &'static str) -> Result<Option<Vec<u8>>, SecureStoreError> {
    wait_for(store, move |store| {
        let found = store.get(name, &CancelToken::new())?;
        Ok(found.map(|secret| secret.expose().to_vec()))
    })
}

/// The calls the platform half got: method and payload. A call on another channel, or one that is
/// not sensitive, fails the test.
fn calls(sent: &[Outgoing]) -> Vec<(u32, Vec<u8>)> {
    sent_calls(sent)
        .into_iter()
        .map(|call| {
            assert_eq!(call.channel, "framebind.secure_store");
            assert!(call.sensitive);
            (call.method, call.payload.to_vec())
        })
        .collect()
}

/// The reply of a get that found `secret`, written field by field, with no spare room: every byte
/// of the block is one that this wrote.
fn found_reply(secret: &[u8]) -> Vec<u8> {
    let mut w = Writer::sensitive();
    w.u8(1).u8(1).bytes(secret);
    let mut reply = Vec::with_capacity(6 + secret.len());
    let written = framebind_core::plugin::Zeroizing::new(w.finish());
    reply.extend_from_slice(&written);
    reply
}
