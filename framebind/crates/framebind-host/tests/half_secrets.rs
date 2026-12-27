//! A sensitive call through a platform half leaves its marker in no freed block: on the UI
//! thread (the call, the router's refusals, the delivery) and on the half's own thread (the
//! call's drop and the reply's way to the bridge). `free_spy` watches one thread at a time, so
//! each side is watched on its own thread. It runs on the build machine only: `framebind-test`
//! is not a dev-dependency on Android.

#![cfg(not(target_os = "android"))]

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use framebind_core::BuildCx;
use framebind_core::plugin::{Channel, HalfCall, Payload, PlatformHalf};
use framebind_host::AppConfig;
use framebind_host::host::HostCore;
use framebind_host::plugin_halves::ShellPlugins;
use framebind_test::free_spy::{FreeSpy, watch, watch_every_thread};
use framebind_text::{Font, FontCollection};

// Counts the blocks freed while they still hold the marker. It passes every call to the system
// allocator.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

/// The text the payloads and the reply carry: a `'static` literal, so the test keeps no heap
/// copy of it.
const MARKER: &str = "framebind-half-secret-marker";

/// The same for the call that a close finds in the queue, which no other test frees.
const QUEUED_MARKER: &str = "framebind-queued-secret-marker";

/// The half's channel.
const SECRET: Channel = Channel::secret("test.secret").max_message(64);
/// Its name with a larger limit: a call over the half's limit.
const SECRET_WIDE: Channel = Channel::secret("test.secret").max_message(1024);
/// Its name, not sensitive: a flag mismatch.
const SECRET_PLAIN: Channel = Channel::plain("test.secret").max_message(64);
/// A sensitive channel no half answers.
const NO_HALF: Channel = Channel::secret("test.none");

/// A hang guard only.
const WAIT: Duration = Duration::from_secs(10);

/// Method 0 echoes the payload, watching this pool thread's frees while it handles the call;
/// method 1 says it started, then waits for the test's word before it echoes; method 2 takes the
/// payload out and only drops it.
struct SpyHalf {
    freed: Mutex<mpsc::Sender<u32>>,
    started: Mutex<mpsc::Sender<()>>,
    go: Mutex<mpsc::Receiver<()>>,
}

impl PlatformHalf for SpyHalf {
    fn channel(&self) -> Channel {
        SECRET
    }

    fn call(&self, call: HalfCall) {
        if call.method() == 1 {
            let _ = self.started.lock().expect("sender lock").send(());
            let _ = self.go.lock().expect("receiver lock").recv_timeout(WAIT);
            return;
        }
        if call.method() == 2 {
            let ((), freed) = watch(MARKER, move || {
                let mut call = call;
                let taken = call.take_payload();
                call.reply(Ok(Vec::new()));
                drop(taken);
            });
            let _ = self.freed.lock().expect("sender lock").send(freed);
            return;
        }
        let ((), freed) = watch(MARKER, move || {
            let echo = call.payload().to_vec();
            call.reply(Ok(echo));
        });
        let _ = self.freed.lock().expect("sender lock").send(freed);
    }
}

/// The marker, padded with zeros to `len` bytes.
fn marked(len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    bytes[..MARKER.len()].copy_from_slice(MARKER.as_bytes());
    bytes
}

/// The test's end of a host with a `SpyHalf`.
struct Spy {
    core: HostCore,
    freed: mpsc::Receiver<u32>,
    woke: mpsc::Receiver<()>,
    started: mpsc::Receiver<()>,
    go: mpsc::Sender<()>,
}

fn main_host() -> Spy {
    let (freed_tx, freed) = mpsc::channel();
    let (started_tx, started) = mpsc::channel();
    let (go, go_rx) = mpsc::channel();
    let half = SpyHalf {
        freed: Mutex::new(freed_tx),
        started: Mutex::new(started_tx),
        go: Mutex::new(go_rx),
    };
    let config = AppConfig::new(|| |cx: &mut BuildCx| cx.element()).platform_half(half);
    let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|_: &str| {});
    let mut core = HostCore::with_shell_plugins(
        FontCollection::single(font),
        log,
        config,
        ShellPlugins::None,
    );
    let (woke_tx, woke) = mpsc::channel();
    let woke_tx = Mutex::new(woke_tx);
    core.set_wake(Arc::new(move || {
        let _ = woke_tx.lock().expect("sender lock").send(());
    }));
    Spy {
        core,
        freed,
        woke,
        started,
        go,
    }
}

#[test]
fn a_sensitive_call_leaves_no_marker_in_freed_memory() {
    let Spy {
        mut core,
        freed,
        woke,
        ..
    } = main_host();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let ((), on_ui) = watch(MARKER, || {
        let payload = marked(MARKER.len());
        core.app_mut().update(move || {
            SECRET.call(0, payload, move |r| {
                sink.lock().expect("seen lock").push(r.map(|p| p.len()));
            });
        });
    });
    assert_eq!(on_ui, 0, "the call's way to the half's queue");
    let on_pool = freed.recv_timeout(WAIT).expect("the half ran the call");
    assert_eq!(
        on_pool, 0,
        "the call's drop and the reply's way to the bridge"
    );
    woke.recv_timeout(WAIT).expect("the reply asks a wake");
    let (ran, delivered) = watch(MARKER, || core.deliver_plugin());
    assert!(ran);
    assert_eq!(
        delivered, 0,
        "the reply's `Payload`, dropped after the callback"
    );
    assert_eq!(*seen.lock().expect("seen lock"), [Ok(MARKER.len())]);
}

#[test]
fn bytes_taken_out_leave_no_marker() {
    let Spy {
        mut core,
        freed,
        woke,
        ..
    } = main_host();
    let send = |core: &mut HostCore, method| {
        let payload = marked(MARKER.len());
        core.app_mut().update(move || {
            SECRET.call(method, payload, |r| drop(r.map(Payload::into_vec)));
        });
    };
    send(&mut core, 2);
    let on_pool = freed.recv_timeout(WAIT).expect("the half ran the call");
    assert_eq!(on_pool, 0, "what `HalfCall::take_payload` returned");
    woke.recv_timeout(WAIT).expect("the reply asks a wake");
    assert!(core.deliver_plugin());
    // The echo of method 0 brings the marker back in the reply.
    send(&mut core, 0);
    freed.recv_timeout(WAIT).expect("the half ran the call");
    woke.recv_timeout(WAIT).expect("the reply asks a wake");
    let (ran, delivered) = watch(MARKER, || core.deliver_plugin());
    assert!(ran);
    assert_eq!(delivered, 0, "what `Payload::into_vec` returned");
}

#[test]
fn refused_sensitive_calls_leave_no_marker() {
    let mut core = main_host().core;
    let ((), refused) = watch(MARKER, || {
        let (wide, plain, none) = (marked(100), marked(32), marked(32));
        core.app_mut().update(move || {
            SECRET_WIDE.call(0, wide, |_| {});
            SECRET_PLAIN.call(0, plain, |_| {});
            NO_HALF.call(0, none, |_| {});
        });
        core.deliver_plugin();
    });
    assert_eq!(
        refused, 0,
        "over the half's limit, a flag mismatch, and no half: each wiped before its free"
    );
}

/// It is handed to the half on the control thread, which drops it.
#[test]
fn a_sensitive_call_that_never_ran_leaves_no_marker() {
    let Spy {
        mut core,
        started,
        go,
        ..
    } = main_host();
    core.app_mut().update(|| SECRET.call(1, Vec::new(), |_| {}));
    started
        .recv_timeout(WAIT)
        .expect("the half's one thread is busy");
    let ((), dropped) = watch_every_thread(QUEUED_MARKER, || {
        let payload = QUEUED_MARKER.as_bytes().to_vec();
        core.app_mut().update(move || {
            SECRET.call(0, payload, |_| {});
        });
        // It waits until the control thread ran every hook.
        core.close_plugins();
    });
    let _ = go.send(());
    assert_eq!(dropped, 0);
}

#[test]
fn queued_sensitive_calls_leave_no_marker() {
    let Spy {
        mut core,
        started,
        go,
        ..
    } = main_host();
    core.app_mut().update(|| SECRET.call(1, Vec::new(), |_| {}));
    started
        .recv_timeout(WAIT)
        .expect("the half's one thread is busy");
    let ((), dropped) = watch(MARKER, || {
        let (cancelled, closed) = (marked(32), marked(32));
        let handle = core
            .app_mut()
            .update(move || SECRET.call(0, cancelled, |_| {}));
        core.app_mut().update(move || handle.cancel());
        core.app_mut().update(move || {
            SECRET.call(0, closed, |_| {});
        });
        drop(core);
    });
    let _ = go.send(());
    assert_eq!(
        dropped, 0,
        "a queued call cancelled and one dropped at close: each wiped before its free"
    );
}

/// The marker of a call the shell's pump takes after the close, and of one it never takes.
const SHELL_MARKER: &str = "framebind-shell-queue-secret-marker";

/// The queue of the shell's own plugins: its close keeps a call for the pump, and its discard
/// drops what no pump took.
#[test]
fn a_closed_shell_queue_leaves_no_marker() {
    for is_taken in [true, false] {
        let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
        let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|_: &str| {});
        let mut core = HostCore::with_shell_plugins(
            FontCollection::single(font),
            log,
            AppConfig::new(|| |cx: &mut BuildCx| cx.element()),
            ShellPlugins::Queue,
        );
        let queue = core.plugin_native();
        let ((), freed) = watch(SHELL_MARKER, || {
            let payload = SHELL_MARKER.as_bytes().to_vec();
            core.app_mut().update(move || {
                NO_HALF.call(0, payload, |_| {});
            });
            queue.close();
            if is_taken {
                let bytes = queue.wait().expect("kept for the pump");
                assert!(bytes.ends_with(SHELL_MARKER.as_bytes()));
            }
            drop(core);
            assert!(queue.wait().is_none());
        });
        assert_eq!(freed, 0, "taken: {is_taken}");
    }
}
