use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{CancelToken, Outgoing, Payload, PluginError, TestNative, Writer};
use framebind_test::TestApp;
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin::{self, sent_calls};

use crate::{CHANNEL, FilePicker, PickError, PickOptions, PickedFile, wire};

/// Fails to compile when one of these stops being `Send` and `Sync`.
const _: () = {
    const fn crosses_threads<T: Send + Sync>() {}
    crosses_threads::<FilePicker>();
    crosses_threads::<PickOptions>();
    crosses_threads::<PickedFile>();
    crosses_threads::<PickError>();
};

mod channel;
mod decode;
mod logging;
mod options;
mod pick;
pub(crate) mod vectors;

// Counts the blocks freed while they still hold a marker text, so a test can see that a picked
// file's bytes, name and type were wiped first.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const HANG_GUARD: Duration = Duration::from_secs(10);

type Picked = Result<Option<PickedFile>, PickError>;

fn picker_with(set_answers: impl FnOnce(&TestNative)) -> (TestApp, Arc<TestNative>, FilePicker) {
    let mut app = TestApp::bare();
    let native = app.install_native(set_answers);
    let picker = app.update(FilePicker::new);
    (app, native, picker)
}

fn answering(reply: Vec<u8>) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| Ok(reply.clone()));
    }
}

fn failing(error: PluginError) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| Err(error.clone()));
    }
}

fn code(code: i32) -> PluginError {
    PluginError::Plugin {
        code,
        message: "a fixed message".to_owned(),
    }
}

/// On a worker thread, as a blocking call on the UI thread trips a debug assertion.
fn pick_on_worker(
    picker: &FilePicker,
    options: PickOptions,
    token: &CancelToken,
) -> Receiver<Picked> {
    let (picker, token) = (picker.clone(), token.clone());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(picker.pick(&options, &token));
    });
    rx
}

fn pick_and_wait(picker: &FilePicker) -> Picked {
    pick_on_worker(picker, PickOptions::new(), &CancelToken::new())
        .recv_timeout(HANG_GUARD)
        .expect("the pick ends within the hang guard")
}

/// A platform half that answers nothing. The receiver gets one message per message it gets.
fn silent_picker() -> (TestApp, Arc<TestNative>, FilePicker, Receiver<()>) {
    let mut app = TestApp::bare();
    let (native, announced) = app.install_announcing_native(|_| {});
    let picker = app.update(FilePicker::new);
    (app, native, picker, announced)
}

/// The calls the platform half got: id, sensitive flag and payload.
fn calls(sent: &[Outgoing]) -> Vec<(u64, bool, Vec<u8>)> {
    sent_calls(sent)
        .into_iter()
        .map(|call| {
            assert_eq!(call.channel, "framebind.file_picker");
            assert_eq!(call.method, wire::PICK);
            (call.id, call.sensitive, call.payload.to_vec())
        })
        .collect()
}

fn cancels(sent: &[Outgoing]) -> Vec<u64> {
    sent.iter()
        .filter_map(|message| match message {
            Outgoing::Cancel { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

/// The reply of a picked file with a size field of `size`.
fn reply_sized(name: &[u8], file_type: &str, size: u32, data: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1)
        .u8(1)
        .bytes(name)
        .str(file_type)
        .u32(size)
        .bytes(data);
    let mut reply = w.finish();
    // No spare room, so that a wipe test sees only the reply's own bytes.
    reply.shrink_to_fit();
    reply
}

pub(crate) fn reply_with(name: &str, file_type: &str, data: &[u8]) -> Vec<u8> {
    let size = u32::try_from(data.len()).expect("a test file fits a u32");
    reply_sized(name.as_bytes(), file_type, size, data)
}

pub(crate) fn closed_reply() -> Vec<u8> {
    vec![1, 0]
}

/// The `Payload` a call returns for `reply`, in `reply`'s own buffer. The app and the fake half are
/// gone when this returns, so they free nothing later.
fn delivered(reply: Vec<u8>) -> Payload {
    plugin::delivered(CHANNEL, wire::PICK, reply)
}

fn fields(file: &PickedFile) -> (String, String, Vec<u8>) {
    (
        file.name().to_owned(),
        file.mime_type().to_owned(),
        file.bytes().to_vec(),
    )
}
