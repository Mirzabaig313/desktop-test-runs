//! The router of platform halves, through the real `HostCore`: a fake half on its pool's
//! threads, the shell's two ways for a channel with no half, the checks and bounds, cancel,
//! panics, close, and the wake.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;

use framebind_core::BuildCx;
use framebind_core::plugin::{
    CallHandle, Channel, HalfCall, HalfEvents, HalfReply, Payload, PlatformHalf, PluginError,
};
use framebind_render::geometry::Size;
use framebind_text::FontCollection;

use super::*;
use crate::AppConfig;
use crate::host::{HostCore, NoAccessibility};
use crate::test_support::font;
use crate::testing::{FakeBackend, WAIT, lines, recording_log};

mod bounds;
mod cancel;
mod close;
mod routing;
mod wake;

/// The fake half's channel: a 64-byte limit, not sensitive.
const HALF: Channel = Channel::plain("test.half").max_message(64);
/// A sensitive channel with a half.
const SECRET: Channel = Channel::secret("test.secret").max_message(64);
/// A channel no half answers.
const OTHER: Channel = Channel::plain("test.other");

/// The fake half's methods.
const ECHO: u32 = 0;
/// Waits for the test to open the gate, then echoes.
const PARK: u32 = 1;
const PANIC: u32 = 2;
/// Drops the call unanswered.
const DROP: u32 = 3;
/// Keeps the call's reply for the test to send.
const KEEP: u32 = 4;
/// Answers 65 bytes, one over `HALF`'s limit.
const BIG: u32 = 5;
/// Answers a plugin error with a 300-char message.
const LONG_ERROR: u32 = 6;
/// Panics with a payload whose own drop panics.
const BOMB: u32 = 7;

/// What the fake half saw, with the thread it ran on.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Call {
        id: u64,
        method: u32,
        thread: String,
    },
    Cancel {
        id: u64,
        thread: String,
    },
    Listen {
        thread: String,
    },
    Unlisten,
    /// A call that waited when the host closed.
    Unrun {
        id: u64,
        method: u32,
        payload: Vec<u8>,
        thread: String,
    },
    Close {
        thread: String,
    },
    /// The half itself dropped.
    Dropped,
}

fn thread_name() -> String {
    thread::current().name().unwrap_or("").to_owned()
}

/// A gate a parked call waits at until the test opens it (a bounded wait: a hang guard).
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn wait(&self) {
        let open = self.open.lock().expect("gate lock");
        let (open, _) = self
            .changed
            .wait_timeout_while(open, WAIT, |open| !*open)
            .expect("gate lock");
        assert!(*open, "the test opens the gate within WAIT");
    }

    fn open(&self) {
        *self.open.lock().expect("gate lock") = true;
        self.changed.notify_all();
    }
}

/// What the fake half and the test share.
struct FakeState {
    seen: mpsc::Sender<Seen>,
    gate: Gate,
    kept: Mutex<Vec<HalfReply>>,
    events: Mutex<Option<HalfEvents>>,
    panic_in_cancel: AtomicBool,
    /// `cancel` waits at the gate.
    park_in_cancel: AtomicBool,
    /// `unrun` panics.
    panic_in_unrun: AtomicBool,
    /// `close` waits at the gate.
    park_in_close: AtomicBool,
    /// `close` panics with a payload whose own drop panics.
    panic_in_close: AtomicBool,
    /// `close` ran to its end.
    closed: AtomicBool,
    /// The half's `Drop` panics, after it says it dropped.
    panic_in_drop: AtomicBool,
}

impl FakeState {
    fn saw(&self, seen: Seen) {
        let _ = self.seen.send(seen);
    }
}

struct FakeHalf {
    channel: Channel,
    concurrency: usize,
    state: Arc<FakeState>,
}

impl Drop for FakeHalf {
    fn drop(&mut self) {
        self.state.saw(Seen::Dropped);
        if self.state.panic_in_drop.load(Ordering::SeqCst) {
            std::panic::panic_any("a fake half's drop panics");
        }
    }
}

impl PlatformHalf for FakeHalf {
    fn channel(&self) -> Channel {
        self.channel
    }

    fn concurrency(&self) -> usize {
        self.concurrency
    }

    fn call(&self, call: HalfCall) {
        let seen = Seen::Call {
            id: call.id(),
            method: call.method(),
            thread: thread_name(),
        };
        if call.method() == KEEP {
            // Kept before it is seen: a test takes the reply as soon as it saw the call.
            self.state
                .kept
                .lock()
                .expect("kept lock")
                .push(call.into_reply());
            self.state.saw(seen);
            return;
        }
        self.state.saw(seen);
        match call.method() {
            ECHO => {
                let payload = call.payload().to_vec();
                call.reply(Ok(payload));
            }
            PARK => {
                self.state.gate.wait();
                let payload = call.payload().to_vec();
                call.reply(Ok(payload));
            }
            PANIC => std::panic::panic_any("a fake half's call panics"),
            BOMB => std::panic::panic_any(crate::testing::Bomb::new()),
            DROP => drop(call),
            BIG => call.reply(Ok(vec![7; 65])),
            LONG_ERROR => call.reply(Err(PluginError::Plugin {
                code: 9,
                message: "e".repeat(300),
            })),
            _ => call.reply(Err(PluginError::UnknownMethod)),
        }
    }

    fn cancel(&self, id: u64) {
        self.state.saw(Seen::Cancel {
            id,
            thread: thread_name(),
        });
        if self.state.park_in_cancel.load(Ordering::SeqCst) {
            self.state.gate.wait();
        }
        if self.state.panic_in_cancel.load(Ordering::SeqCst) {
            std::panic::panic_any("a fake half's cancel panics");
        }
    }

    fn listen(&self, events: HalfEvents) {
        *self.state.events.lock().expect("events lock") = Some(events);
        self.state.saw(Seen::Listen {
            thread: thread_name(),
        });
    }

    fn unlisten(&self) {
        self.state.saw(Seen::Unlisten);
    }

    /// Answers too, which reaches nobody.
    fn unrun(&self, call: HalfCall) {
        self.state.saw(Seen::Unrun {
            id: call.id(),
            method: call.method(),
            payload: call.payload().to_vec(),
            thread: thread_name(),
        });
        if self.state.panic_in_unrun.load(Ordering::SeqCst) {
            std::panic::panic_any("a fake half's unrun panics");
        }
        call.reply(Ok(Vec::new()));
    }

    fn close(&self) {
        self.state.saw(Seen::Close {
            thread: thread_name(),
        });
        if self.state.park_in_close.load(Ordering::SeqCst) {
            self.state.gate.wait();
        }
        if self.state.panic_in_close.load(Ordering::SeqCst) {
            std::panic::panic_any(crate::testing::Bomb::new());
        }
        self.state.closed.store(true, Ordering::SeqCst);
    }
}

/// The test's end of a fake half.
struct Fake {
    state: Arc<FakeState>,
    seen: mpsc::Receiver<Seen>,
}

/// A fake half on `channel` running `concurrency` calls at once, and the test's end of it.
fn fake(channel: Channel, concurrency: usize) -> (FakeHalf, Fake) {
    let (tx, rx) = mpsc::channel();
    let state = Arc::new(FakeState {
        seen: tx,
        gate: Gate::default(),
        kept: Mutex::default(),
        events: Mutex::default(),
        panic_in_cancel: AtomicBool::new(false),
        park_in_cancel: AtomicBool::new(false),
        panic_in_unrun: AtomicBool::new(false),
        park_in_close: AtomicBool::new(false),
        panic_in_close: AtomicBool::new(false),
        closed: AtomicBool::new(false),
        panic_in_drop: AtomicBool::new(false),
    });
    let half = FakeHalf {
        channel,
        concurrency,
        state: Arc::clone(&state),
    };
    (half, Fake { state, seen: rx })
}

impl Fake {
    /// The next thing the half saw, within the hang guard.
    fn next(&self) -> Seen {
        self.seen
            .recv_timeout(WAIT)
            .expect("the half sees it within WAIT")
    }

    fn open(&self) {
        self.state.gate.open();
    }

    /// The oldest reply a `KEEP` call left.
    fn take_kept(&self) -> HalfReply {
        self.state.kept.lock().expect("kept lock").remove(0)
    }

    fn events(&self) -> HalfEvents {
        self.state
            .events
            .lock()
            .expect("events lock")
            .clone()
            .expect("the half listens")
    }

    /// Waits until the half saw `count` calls, and returns them.
    fn calls(&self, count: usize) -> Vec<Seen> {
        (0..count).map(|_| self.next()).collect()
    }
}

/// An app with a bare root.
fn bare() -> AppConfig {
    AppConfig::new(|| |cx: &mut BuildCx| cx.element())
}

type Replies = Rc<RefCell<Vec<Result<Payload, PluginError>>>>;

/// A host made with `with_shell_plugins`, its log, and a wake hook that counts.
struct Host {
    core: HostCore,
    lines: Arc<Mutex<Vec<String>>>,
    wakes: Arc<AtomicUsize>,
    woke: mpsc::Receiver<()>,
}

fn host(config: AppConfig, shell: ShellPlugins) -> Host {
    let mut host = host_without_wake(config, shell);
    host.set_counting_wake();
    host
}

/// A host whose shell has set no wake hook yet.
fn host_without_wake(config: AppConfig, shell: ShellPlugins) -> Host {
    let (lines, log) = recording_log();
    let core =
        HostCore::with_shell_plugins(FontCollection::single(font()), Arc::new(log), config, shell);
    let (_, woke) = mpsc::channel();
    Host {
        core,
        lines,
        wakes: Arc::default(),
        woke,
    }
}

impl Host {
    fn set_counting_wake(&mut self) {
        let (tx, rx) = mpsc::channel();
        let count = Arc::clone(&self.wakes);
        self.woke = rx;
        self.core.set_wake(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            let _ = tx.send(());
        }));
    }

    /// A UI call whose replies the test reads.
    fn call(&mut self, channel: Channel, method: u32, payload: &[u8]) -> Replies {
        let replies = Replies::default();
        let sink = Rc::clone(&replies);
        let payload = payload.to_vec();
        self.core.app_mut().update(move || {
            channel.call(method, payload, move |r| sink.borrow_mut().push(r));
        });
        replies
    }

    /// A UI call and its handle, to cancel it.
    fn call_handle(
        &mut self,
        channel: Channel,
        method: u32,
        payload: &[u8],
    ) -> (CallHandle, Replies) {
        let replies = Replies::default();
        let sink = Rc::clone(&replies);
        let payload = payload.to_vec();
        let handle = self
            .core
            .app_mut()
            .update(move || channel.call(method, payload, move |r| sink.borrow_mut().push(r)));
        (handle, replies)
    }

    fn cancel(&mut self, handle: CallHandle) {
        self.core.app_mut().update(move || handle.cancel());
    }

    /// Waits for one wake, within the hang guard.
    fn wait_wake(&self) {
        self.woke.recv_timeout(WAIT).expect("a wake within WAIT");
    }

    fn wakes(&self) -> usize {
        self.wakes.load(Ordering::SeqCst)
    }

    /// Waits for a wake, then delivers.
    fn deliver_after_wake(&mut self) -> bool {
        self.wait_wake();
        self.core.deliver_plugin()
    }

    fn halves(&self) -> &Halves {
        self.core.halves.as_deref().expect("the router is set")
    }

    fn log(&self) -> Vec<String> {
        lines(&self.lines)
    }
}

/// The bytes of a delivered reply.
fn bytes(replies: &Replies) -> Vec<Result<Vec<u8>, PluginError>> {
    replies
        .borrow()
        .iter()
        .map(|r| r.as_ref().map(|p| p.to_vec()).map_err(Clone::clone))
        .collect()
}

/// A config with `half` registered.
fn with_half(half: FakeHalf) -> AppConfig {
    bare().platform_half(half)
}

/// Joins `handles` within the hang guard.
fn join_all(handles: Vec<thread::JoinHandle<()>>) {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for handle in handles {
            let _ = handle.join();
        }
        let _ = tx.send(());
    });
    rx.recv_timeout(WAIT)
        .expect("every thread ends within WAIT");
}

const SIZE: Size = Size { w: 1080, h: 2400 };
const FRAME_NS: i64 = 16_666_667;
