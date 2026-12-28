use std::sync::Arc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative};
use framebind_core::{MAX_INBOX_VALUES, Rgba, UI_CHANNEL_CAPACITY, ui_channel};
use framebind_test::TestApp;
use framebind_test::heap::CountingAllocator;
use framebind_test::plugin::sent_calls;

use crate::{CHANNEL, LiveContent, Point, Progress, Segment};

mod calls;
mod characters;
mod content;
mod drops;
mod errors;
mod failures;
mod logging;
mod owed_ends;
mod pacing;
pub(crate) mod vectors;
mod wipe;

/// Shows that a live update that waits makes no heap operation in a steady frame.
#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const WHITE: Rgba = Rgba(255, 255, 255, 255);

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    id: u64,
    method: u32,
    sensitive: bool,
    payload: Vec<u8>,
}

/// An app with a bare root and a fake native side that answers nothing unless a test says so.
struct Phone {
    app: TestApp,
    native: Arc<TestNative>,
    log: Vec<Sent>,
    cancels: Vec<u64>,
}

impl Phone {
    fn new() -> Phone {
        let mut app = TestApp::bare();
        let native = app.install_native(|_| {});
        Phone {
            app,
            native,
            log: Vec::new(),
            cancels: Vec::new(),
        }
    }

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

    fn deliver(&mut self) {
        self.app.deliver_plugins();
        self.file();
    }

    fn file(&mut self) {
        let sent = self.native.take();
        self.log
            .extend(sent_calls(&sent).into_iter().map(|call| Sent {
                id: call.id,
                method: call.method,
                sensitive: call.sensitive,
                payload: call.payload.to_vec(),
            }));
        for message in &sent {
            if let Outgoing::Cancel { id, .. } = message {
                self.cancels.push(*id);
            }
        }
    }

    fn calls(&mut self, method: u32) -> Vec<Sent> {
        self.file();
        self.log
            .iter()
            .filter(|sent| sent.method == method)
            .cloned()
            .collect()
    }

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

/// Stands for a screen: a call made in `screen.run(..)` has the same owner as one in a tap handler
/// there, and ends with this scope.
fn screen(phone: &mut Phone) -> framebind_core::Scope {
    phone.update(|| framebind_core::create_scope(None))
}

fn titled_as(title: &str) -> LiveContent {
    LiveContent {
        title: title.to_owned(),
        ..LiveContent::default()
    }
}

/// `promotion` is as the wire writes it: 0 promoted, 1 requested, 2 not allowed, 3 unsupported.
fn shown(promotion: u8) -> Result<Vec<u8>, PluginError> {
    Ok(vec![0, promotion])
}

fn show_of(sent: &Sent) -> (u32, LiveContent) {
    match vectors::decode("show", &sent.payload) {
        Ok(vectors::Request::Show(id, content)) => (id, content),
        other => panic!("a show: {other:?}"),
    }
}

fn titles(calls: &[Sent]) -> Vec<String> {
    calls.iter().map(|sent| show_of(sent).1.title).collect()
}
