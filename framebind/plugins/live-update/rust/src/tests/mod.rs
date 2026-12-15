use std::sync::Arc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative};
use framebind_core::{BuildCx, MAX_INBOX_VALUES, Rgba, UI_CHANNEL_CAPACITY, ui_channel};
use framebind_test::TestApp;
use framebind_test::heap::CountingAllocator;

use crate::{CHANNEL, LiveContent, Point, Progress, Segment};

mod calls;
mod characters;
mod content;
mod drops;
mod errors;
mod failures;
mod pacing;
mod vectors;
mod wipe;

/// The counting allocator pins that a live update that waits makes no heap operation in a
/// steady frame.
#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const WHITE: Rgba = Rgba(255, 255, 255, 255);

/// `count` segments of `length` each.
fn segments(count: usize, length: u32) -> Vec<Segment> {
    vec![
        Segment {
            length,
            color: WHITE
        };
        count
    ]
}

fn point(position: u32) -> Point {
    Point {
        position,
        color: WHITE,
    }
}

/// Content with a journey of the given parts.
fn journey(value: u32, segments: Vec<Segment>, points: Vec<Point>) -> LiveContent {
    LiveContent {
        progress: Progress::Journey {
            value,
            segments,
            points,
        },
        ..titled_as("Uploading")
    }
}

/// A call that reached the native side.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    id: u64,
    method: u32,
    sensitive: bool,
    payload: Vec<u8>,
}

/// An app with a bare root and a fake native side that answers nothing unless a test says so.
/// The calls it received are kept in `log`, oldest first.
struct Phone {
    app: TestApp,
    native: Arc<TestNative>,
    log: Vec<Sent>,
    /// The ids of the calls Rust cancelled.
    cancels: Vec<u64>,
}

impl Phone {
    fn new() -> Phone {
        let mut app = TestApp::new(|| |cx: &mut BuildCx| cx.element());
        let native = app.install_native(|_| {});
        Phone {
            app,
            native,
            log: Vec::new(),
            cancels: Vec::new(),
        }
    }

    /// Answers every call of the plugin's channel with `answer(method)`.
    fn answer_with(
        &self,
        answer: impl Fn(u32) -> Result<Vec<u8>, PluginError> + Send + Sync + 'static,
    ) {
        self.native
            .answer(CHANNEL.name(), move |method, _| answer(method));
    }

    fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.app.update(f)
    }

    /// Delivers what waits for the UI thread until nothing is left, then files the calls the
    /// native side received.
    fn deliver(&mut self) {
        for _ in 0..32 {
            if !self.app.app_mut().deliver_plugin() {
                break;
            }
        }
        self.file();
    }

    /// Files the calls the native side received since the last time.
    fn file(&mut self) {
        for message in self.native.take() {
            match message {
                Outgoing::Call {
                    id,
                    method,
                    sensitive,
                    ref payload,
                    ..
                } => self.log.push(Sent {
                    id,
                    method,
                    sensitive,
                    payload: payload.clone(),
                }),
                Outgoing::Cancel { id, .. } => self.cancels.push(id),
                _ => {}
            }
        }
    }

    /// The calls of `method` so far, oldest first.
    fn calls(&mut self, method: u32) -> Vec<Sent> {
        self.file();
        self.log
            .iter()
            .filter(|sent| sent.method == method)
            .cloned()
            .collect()
    }

    /// The native side answers the call `id`, and the answer is delivered.
    fn reply(&mut self, id: u64, result: Result<Vec<u8>, PluginError>) {
        self.app.app().plugin_bridge().reply(id, result);
        self.deliver();
    }
}

/// Fills the app's inbox with values for receivers of its own, so that the next send to any
/// receiver is refused as full.
fn fill_the_inbox(phone: &mut Phone) {
    let receivers = MAX_INBOX_VALUES / UI_CHANNEL_CAPACITY;
    let senders: Vec<_> = (0..receivers)
        .map(|_| phone.update(|| ui_channel(|_: u8| {})))
        .collect();
    for sender in &senders {
        for _ in 0..UI_CHANNEL_CAPACITY {
            sender.send(0).expect("room left");
        }
    }
}

/// A scope that stands for a screen. Code run with `screen.run(..)` has the same owner as code in
/// a tap handler: `Channel::call` gives a call to the scope the handler was made in, so ending
/// this scope ends what a tap on that screen made.
fn screen(phone: &mut Phone) -> framebind_core::Scope {
    phone.update(|| framebind_core::create_scope(None))
}

/// Content with a title and the defaults.
fn titled_as(title: &str) -> LiveContent {
    LiveContent {
        title: title.to_owned(),
        ..LiveContent::default()
    }
}

/// A show's answer: shown, with `promotion` as the wire writes it (0 promoted, 1 requested, 2 not
/// allowed, 3 unsupported).
fn shown(promotion: u8) -> Result<Vec<u8>, PluginError> {
    Ok(vec![0, promotion])
}

/// The id and the content of a show the native side received.
fn show_of(sent: &Sent) -> (u32, LiveContent) {
    match vectors::decode("show", &sent.payload) {
        Ok(vectors::Request::Show(id, content)) => (id, content),
        other => panic!("a show: {other:?}"),
    }
}

/// The titles of the shows in `calls`, in order.
fn titles(calls: &[Sent]) -> Vec<String> {
    calls.iter().map(|sent| show_of(sent).1.title).collect()
}
