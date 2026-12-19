use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::BuildCx;
use framebind_core::plugin::{
    CancelToken, NativeSide, Outgoing, Payload, PluginError, TestNative, Writer,
};
use framebind_test::TestApp;
use framebind_test::free_spy::FreeSpy;

use crate::{CHANNEL, FilePicker, PickError, PickOptions, PickedFile, wire};

mod channel;
mod decode;
mod options;
mod pick;
mod vectors;

// Counts the blocks freed while they still hold a marker text, so a test can see that a picked
// file's bytes, name and type are wiped before their block is freed. It passes every call to the
// system allocator.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// How long a test waits for another thread before it fails instead of hanging; no call below
/// takes it.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// What a pick returns.
type Picked = Result<Option<PickedFile>, PickError>;

/// An app with a bare root.
fn app() -> TestApp {
    TestApp::new(|| |cx: &mut BuildCx| cx.element())
}

/// An app with `TestNative` installed by `set_answers`, and a picker made inside its runtime.
fn picker_with(set_answers: impl FnOnce(&TestNative)) -> (TestApp, Arc<TestNative>, FilePicker) {
    let mut app = app();
    let native = app.install_native(set_answers);
    let picker = app.update(FilePicker::new);
    (app, native, picker)
}

/// A platform half that answers every call of the channel with `reply`.
fn answering(reply: Vec<u8>) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| Ok(reply.clone()));
    }
}

/// A platform half that answers every call of the channel with `error`.
fn failing(error: PluginError) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| Err(error.clone()));
    }
}

/// The platform half's error code `code`, with a fixed message, as a bridge delivers it.
fn code(code: i32) -> PluginError {
    PluginError::Plugin {
        code,
        message: "a fixed message".to_owned(),
    }
}

/// Picks with `options` and `token` on a worker thread (a blocking call on the UI thread trips a
/// debug assertion); the result arrives on the receiver.
fn pick_on_worker(
    picker: &FilePicker,
    options: PickOptions,
    token: &CancelToken,
) -> Receiver<Picked> {
    let (picker, token) = (picker.clone(), token.clone());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        // The test may have failed and dropped the receiver: nothing is left to tell.
        let _ = tx.send(picker.pick(&options, &token));
    });
    rx
}

/// `pick_on_worker` with any type and a fresh token, then its result.
fn pick_and_wait(picker: &FilePicker) -> Picked {
    pick_on_worker(picker, PickOptions::new(), &CancelToken::new())
        .recv_timeout(HANG_GUARD)
        .expect("the pick ends within the hang guard")
}

/// A native side that tells the test of each message, then hands it to `TestNative`, which
/// records it: so a test knows a `Call` was handed over without polling.
struct Announcing {
    native: Arc<TestNative>,
    sent: Mutex<Sender<()>>,
}

impl NativeSide for Announcing {
    fn send(&self, message: Outgoing) {
        self.native.send(message);
        let sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        // The test may be gone: nothing is left to tell.
        let _ = sent.send(());
    }
}

/// An app with a picker and a `TestNative` that answers nothing, behind `Announcing`: the
/// receiver gets one message per message the native side gets.
fn silent_picker() -> (TestApp, Arc<TestNative>, FilePicker, Receiver<()>) {
    let (app, native, picker) = picker_with(|_| {});
    let (tx, rx) = mpsc::channel();
    let announcing = Announcing {
        native: Arc::clone(&native),
        sent: Mutex::new(tx),
    };
    // Replaces the bare `TestNative` before any call: no call is pending to end.
    app.app()
        .plugin_bridge()
        .set_native(Arc::new(announcing) as Arc<dyn NativeSide>);
    (app, native, picker, rx)
}

/// The calls the native side got: id, sensitive flag and payload; a call on another channel or
/// method fails the test.
fn calls(sent: &[Outgoing]) -> Vec<(u64, bool, Vec<u8>)> {
    sent.iter()
        .filter_map(|message| match message {
            Outgoing::Call {
                id,
                channel,
                method,
                sensitive,
                payload,
            } => {
                assert_eq!(*channel, "framebind.file_picker");
                assert_eq!(*method, wire::PICK);
                Some((*id, *sensitive, payload.clone()))
            }
            _ => None,
        })
        .collect()
}

/// The ids of the `Cancel`s the native side got.
fn cancels(sent: &[Outgoing]) -> Vec<u64> {
    sent.iter()
        .filter_map(|message| match message {
            Outgoing::Cancel { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

/// The reply of a picked file, written field by field as a platform half writes it, with a size
/// field of `size`.
fn reply_sized(name: &[u8], file_type: &str, size: u32, data: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1)
        .u8(1)
        .bytes(name)
        .str(file_type)
        .u32(size)
        .bytes(data);
    let mut reply = w.finish();
    // No spare room: every byte of the block is one this test wrote, so a wipe test sees only
    // the reply's own bytes.
    reply.shrink_to_fit();
    reply
}

/// The reply of a picked file with a size field that matches its bytes.
fn reply_with(name: &str, file_type: &str, data: &[u8]) -> Vec<u8> {
    let size = u32::try_from(data.len()).expect("a test file fits a u32");
    reply_sized(name.as_bytes(), file_type, size, data)
}

/// The reply of a closed picker.
fn closed_reply() -> Vec<u8> {
    vec![1, 0]
}

/// `reply` as a platform half's answer to a `PICK`: the `Payload` the call returns, which holds
/// `reply`'s own buffer. The app and the fake native side are gone when it returns, so they free
/// nothing later.
fn delivered(reply: Vec<u8>) -> Payload {
    let mut app = app();
    let answer = Mutex::new(Some(reply));
    app.install_native(move |native| {
        native.answer(CHANNEL.name(), move |_, _| {
            let mut answer = answer.lock().unwrap_or_else(PoisonError::into_inner);
            answer.take().ok_or(PluginError::BadMessage)
        });
    });
    let channel = app.update(|| CHANNEL.blocking());
    // A blocking call on the UI thread trips a debug assertion.
    thread::spawn(move || channel.call(wire::PICK, Vec::new(), HANG_GUARD))
        .join()
        .expect("the caller returns")
        .expect("the fake native side answers")
}

/// A picked file's name, type and bytes, copied out for comparisons.
fn fields(file: &PickedFile) -> (String, String, Vec<u8>) {
    (
        file.name().to_owned(),
        file.mime_type().to_owned(),
        file.bytes().to_vec(),
    )
}
