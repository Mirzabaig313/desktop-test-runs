use super::*;
use crate::test_support::font;
use crate::testing::{WAIT, heap};
use framebind_core::App;
use framebind_core::plugin::{BlockingChannel, CancelToken, Channel, Payload, TestNative};
use framebind_core::reactive::create_root_scope;
use framebind_text::{FontCollection, TextPainter};
use framebind_widgets::button;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

mod close;
mod queue_bounds;

const SECRET: Channel = Channel::secret("a.b");
const PLAIN: Channel = Channel::plain("a.b");

fn app() -> App {
    let text = TextPainter::with_collection(FontCollection::single(font()));
    App::new(text, || button(|| "x".to_owned()))
}

/// The `Outgoing`s an app sends while `f` runs in it, as a native side gets them.
fn sent(f: impl FnOnce(&mut App)) -> Vec<Outgoing> {
    let mut app = app();
    let native = TestNative::install(&mut app);
    f(&mut app);
    native.take()
}

#[test]
fn encode_matches_the_wire_layout() {
    let call = sent(|app| {
        app.update(|| {
            SECRET.call(7, vec![9], |_| {});
        });
    });
    assert_eq!(call.len(), 1);
    assert_eq!(
        *encode(&call[0]),
        [
            0, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, b'a', b'.', b'b', 7, 0, 0, 0, 1, 1, 0, 0, 0, 9
        ]
    );

    let cancel = sent(|app| {
        app.update(|| PLAIN.call(1, Vec::new(), |_| {}).cancel());
    });
    assert_eq!(cancel.len(), 2, "the call, then its cancel");
    assert_eq!(
        *encode(&cancel[1]),
        [1, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, b'a', b'.', b'b']
    );

    let listen = sent(|app| {
        let scope = app.update(|| {
            let scope = create_root_scope();
            scope.run(|| PLAIN.listen(|_, _| {}));
            scope
        });
        app.update(|| scope.dispose());
    });
    assert_eq!(listen.len(), 2, "listen, then unlisten");
    assert_eq!(*encode(&listen[0]), [2, 3, 0, 0, 0, b'a', b'.', b'b']);
    assert_eq!(*encode(&listen[1]), [3, 3, 0, 0, 0, b'a', b'.', b'b']);
}

#[test]
fn call_id_reads_only_calls() {
    let messages = sent(|app| {
        app.update(|| PLAIN.call(1, vec![5], |_| {}).cancel());
    });
    assert_eq!(call_id(&encode(&messages[0])), Some(1));
    assert_eq!(call_id(&encode(&messages[1])), None, "a cancel");
    assert_eq!(call_id(&[0, 1, 2]), None, "cut short");
    assert_eq!(call_id(&[]), None);
}

/// An app whose bridge talks to a `QueueNative`, as the host sets it up.
fn native_app() -> (App, Arc<QueueNative>) {
    let app = app();
    let native = QueueNative::new(app.plugin_bridge());
    app.plugin_bridge()
        .set_native(Arc::clone(&native) as Arc<dyn NativeSide>);
    (app, native)
}

/// The bytes `PLAIN.call(method, payload)` with call id `id` encodes to.
fn call_bytes(id: u64, method: u32, payload: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(0)
        .u64(id)
        .str("a.b")
        .u32(method)
        .bool(false)
        .bytes(payload);
    w.finish()
}

#[test]
fn wait_returns_messages_in_order_then_none_after_close() {
    let (mut app, native) = native_app();
    let (tx, rx) = mpsc::channel();
    let pump = {
        let native = Arc::clone(&native);
        thread::spawn(move || {
            while let Some(bytes) = native.wait() {
                tx.send(bytes.to_vec()).expect("test listens");
            }
            "closed"
        })
    };
    app.update(|| {
        PLAIN.call(1, vec![1], |_| {});
    });
    assert_eq!(rx.recv_timeout(WAIT), Ok(call_bytes(1, 1, &[1])));
    app.update(|| {
        PLAIN.call(2, vec![2, 2], |_| {});
    });
    assert_eq!(rx.recv_timeout(WAIT), Ok(call_bytes(2, 2, &[2, 2])));
    native.close();
    assert_eq!(pump.join().expect("pump ends"), "closed");
    assert!(rx.try_recv().is_err(), "nothing after the two");
}

/// A pump thread that makes one `wait()` and sends its result; returns once the pump is blocked
/// inside the condvar's wait, so a message sent next must wake it.
fn blocked_pump(native: &Arc<QueueNative>) -> mpsc::Receiver<Option<Vec<u8>>> {
    let (tx, rx) = mpsc::channel();
    let pump = Arc::clone(native);
    thread::spawn(move || {
        tx.send(pump.wait().map(|b| b.to_vec()))
            .expect("test listens")
    });
    let deadline = std::time::Instant::now() + WAIT;
    while native.waiting_pumps() == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the pump never blocked"
        );
        thread::yield_now();
    }
    rx
}

#[test]
fn close_wakes_a_waiting_thread() {
    let (_app, native) = native_app();
    let woken = blocked_pump(&native);
    native.close();
    assert_eq!(woken.recv_timeout(WAIT), Ok(None), "woken by the close");
}

#[test]
fn close_drops_a_wake_that_is_owed() {
    let (_app, native) = native_app();
    native.wake();
    native.close();
    assert_eq!(native.wait(), None, "no wake after close");
    assert_eq!(native.wait(), None, "and none later");
}

#[test]
fn discard_drops_what_is_queued_and_everything_sent_later() {
    let (mut app, native) = native_app();
    let failed = Rc::new(Cell::new(None));
    let record = Rc::clone(&failed);
    app.update(|| {
        SECRET.call(1, vec![7; 32], move |r: Result<_, PluginError>| {
            record.set(r.err());
        });
    });
    native.discard();
    assert_eq!(native.wait(), None, "the queued call was dropped");
    app.deliver_plugin();
    assert_eq!(
        failed.take(),
        Some(PluginError::HostGone),
        "the pending call ended with the bridge"
    );

    // The closed bridge sends nothing more, so a message from another app stands in for
    // one a second bridge would send.
    let late = sent(|app| {
        app.update(|| {
            SECRET.call(1, vec![8; 32], |_| {});
        })
    });
    for message in late {
        native.send(message);
    }
    assert_eq!(native.wait(), None, "a message after the close is dropped");
    assert_eq!(
        format!("{native:?}"),
        "QueueNative { queued: 0, queued_bytes: 0, closed: true, .. }"
    );
}

#[test]
fn a_full_queue_answers_new_calls_busy() {
    let (mut app, native) = native_app();
    let last = Rc::new(Cell::new(None));
    let record = Rc::clone(&last);
    let first = app.update(|| {
        let first = PLAIN.call(0, vec![0], |_| {});
        for n in 1..MAX_QUEUED as u32 {
            PLAIN.call(n, vec![1], |_| {});
        }
        // The 1,025th.
        PLAIN.call(9, vec![2], move |r: Result<_, PluginError>| {
            record.set(Some(r.err()));
        });
        first
    });
    app.deliver_plugin();
    assert_eq!(
        last.take(),
        Some(Some(PluginError::Busy)),
        "the call past the limit"
    );
    app.update(|| first.cancel());
    assert_eq!(
        format!("{native:?}"),
        format!(
            "QueueNative {{ queued: {}, queued_bytes: {}, closed: false, .. }}",
            MAX_QUEUED + 1,
            MAX_QUEUED
        ),
        "a cancel still queues"
    );
    for id in 1..=MAX_QUEUED as u64 {
        let bytes = native.wait().expect("queued");
        assert_eq!(call_id(&bytes), Some(id), "in order");
    }
    assert_eq!(
        native.wait(),
        Some(
            [1, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, b'a', b'.', b'b']
                .to_vec()
                .into()
        ),
        "then the cancel"
    );
}

/// Spawns a worker that makes one blocking `PLAIN` call with `token`.
fn call_with_on_a_worker(
    blocking: &BlockingChannel,
    token: &CancelToken,
    method: u32,
) -> thread::JoinHandle<Result<Payload, PluginError>> {
    let (blocking, token) = (blocking.clone(), token.clone());
    thread::spawn(move || blocking.call_with(method, vec![1], WAIT, &token))
}

#[test]
fn cancelling_a_token_makes_no_heap_operation_on_the_ui_thread() {
    let _serial = heap::exclusive();
    let (mut app, native) = native_app();
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| PLAIN.blocking());
    let token = CancelToken::new();
    // Used once, so the token remembers the bridge and its cancel walks the pending calls.
    let first = call_with_on_a_worker(&blocking, &token, 1);
    let first_id = call_id(&native.wait().expect("the first call")).expect("a call");
    assert!(!bridge.reply(first_id, Ok(vec![2])));
    assert!(first.join().expect("answered").is_ok());
    // In flight: registered, and its `Call` taken off the queue by the "pump".
    let in_flight = call_with_on_a_worker(&blocking, &token, 2);
    let id = call_id(&native.wait().expect("the second call")).expect("a call");
    let never_used = CancelToken::new();
    // The test thread made the app: it is the UI thread. The worker is not marked.
    heap::mark(heap::Role::Ui);
    let (ui, _) = heap::measure(|| token.cancel());
    assert_eq!(
        ui, 0,
        "UI-thread heap operations of a cancel with a call in flight"
    );
    let (ui, _) = heap::measure(|| never_used.cancel());
    assert_eq!(
        ui, 0,
        "UI-thread heap operations of a cancel of an unused token"
    );
    assert_eq!(
        in_flight.join().expect("woken"),
        Err(PluginError::Cancelled)
    );
    let mut cancel = Writer::new();
    cancel.u8(1).u64(id).str("a.b");
    assert_eq!(
        native.wait(),
        Some(cancel.finish().into()),
        "the worker's cancel"
    );
}

/// The wake message: kind 4, one byte, no body.
const WAKE: [u8; 1] = [4];

/// A pump thread that forwards every `wait()` result until the queue closes, as Kotlin's does.
fn pump(native: &Arc<QueueNative>) -> (thread::JoinHandle<()>, mpsc::Receiver<Vec<u8>>) {
    let (tx, rx) = mpsc::channel();
    let native = Arc::clone(native);
    let handle = thread::spawn(move || {
        while let Some(bytes) = native.wait() {
            tx.send(bytes.to_vec()).expect("test listens");
        }
    });
    (handle, rx)
}

#[test]
fn several_wakes_make_one_message_of_one_byte() {
    let (mut app, native) = native_app();
    native.wake();
    native.wake();
    native.wake();
    let (pump, rx) = pump(&native);
    let mut received = vec![rx.recv_timeout(WAIT).expect("the wake")];
    app.update(|| {
        PLAIN.call(1, vec![1], |_| {});
    });
    received.push(rx.recv_timeout(WAIT).expect("the call"));
    native.close();
    pump.join().expect("pump ends");
    received.extend(rx.try_iter());
    assert_eq!(received, [WAKE.to_vec(), call_bytes(1, 1, &[1])]);
}

#[test]
fn a_wake_waits_behind_queued_messages() {
    let (mut app, native) = native_app();
    app.update(|| {
        PLAIN.call(1, vec![1], |_| {});
    });
    native.wake();
    let (pump, rx) = pump(&native);
    let received = [
        rx.recv_timeout(WAIT).expect("the call"),
        rx.recv_timeout(WAIT).expect("the wake"),
    ];
    native.close();
    pump.join().expect("pump ends");
    assert_eq!(received, [call_bytes(1, 1, &[1]), WAKE.to_vec()]);
    assert!(rx.try_recv().is_err(), "one wake only");
}

#[test]
fn wake_wakes_a_waiting_pump() {
    let (_app, native) = native_app();
    let woken = blocked_pump(&native);
    native.wake();
    assert_eq!(
        woken.recv_timeout(WAIT),
        Ok(Some(WAKE.to_vec())),
        "woken by the wake"
    );
}

#[test]
fn a_wake_comes_even_with_a_full_queue() {
    let (mut app, native) = native_app();
    app.update(|| {
        for n in 1..=MAX_QUEUED as u32 {
            PLAIN.call(n, vec![1], |_| {});
        }
    });
    assert_eq!(
        format!("{native:?}"),
        format!(
            "QueueNative {{ queued: {MAX_QUEUED}, queued_bytes: {MAX_QUEUED}, closed: false, .. }}"
        ),
        "full"
    );
    native.wake();
    for id in 1..=MAX_QUEUED as u64 {
        let bytes = native.wait().expect("queued");
        assert_eq!(call_id(&bytes), Some(id), "in order");
    }
    assert_eq!(native.wait(), Some(WAKE.to_vec().into()), "then the wake");
}

#[test]
fn a_wake_after_close_is_dropped() {
    let (_app, native) = native_app();
    native.close();
    native.wake();
    assert_eq!(native.wait(), None);
}

#[test]
fn a_wake_makes_no_heap_operation_on_the_calling_thread() {
    let (_app, native) = native_app();
    // Warm-up. On macOS, where these tests run, std's `Mutex` and `Condvar` are pthread-based
    // and box their pthread object on first use: one heap operation each, once per queue. On
    // Android and Linux they are futex-based and box nothing.
    native.wake();
    assert_eq!(native.wait(), Some(WAKE.to_vec().into()));

    // `ops_here` counts the calling thread only: the pump's one-byte `Vec` is not counted.
    assert_eq!(heap::ops_here(|| native.wake()), 0, "a wake");
    assert_eq!(heap::ops_here(|| native.wake()), 0, "a wake already owed");
    assert_eq!(native.wait(), Some(WAKE.to_vec().into()));

    let (started, waiting) = mpsc::channel();
    let pump = {
        let native = Arc::clone(&native);
        thread::spawn(move || {
            started.send(()).expect("test listens");
            native.wait().map(|b| b.to_vec())
        })
    };
    waiting.recv_timeout(WAIT).expect("pump started");
    assert_eq!(
        heap::ops_here(|| native.wake()),
        0,
        "a wake while another thread waits"
    );
    assert_eq!(pump.join().expect("pump ends"), Some(WAKE.to_vec()));

    native.close();
    assert_eq!(heap::ops_here(|| native.wake()), 0, "a wake after close");
}

#[test]
fn reply_result_maps_every_status() {
    assert_eq!(reply_result(0, 5, None, Some(vec![1, 2])), Ok(vec![1, 2]));
    assert_eq!(reply_result(0, 0, None, None), Ok(vec![]));
    assert_eq!(
        reply_result(1, 0, None, Some(vec![3])),
        Err(PluginError::UnknownMethod)
    );
    assert_eq!(reply_result(2, 0, None, None), Err(PluginError::BadMessage));
    assert_eq!(
        reply_result(3, 42, Some("no".to_owned()), None),
        Err(PluginError::Plugin {
            code: 42,
            message: "no".to_owned()
        })
    );
    assert_eq!(
        reply_result(3, 1, None, None),
        Err(PluginError::Plugin {
            code: 1,
            message: String::new()
        })
    );
    assert_eq!(reply_result(4, 0, None, None), Err(PluginError::Missing));
    assert_eq!(reply_result(5, 0, None, None), Err(PluginError::HostGone));
    // Kotlin refused a reply (or the call) over the plugin's limit: its payload is wiped.
    assert_eq!(
        reply_result(6, 0, None, Some(vec![1; 4])),
        Err(PluginError::TooLarge)
    );
    // A queue on the way to the plugin was full; a payload sent with it is wiped.
    assert_eq!(
        reply_result(7, 0, None, Some(vec![1; 4])),
        Err(PluginError::Busy)
    );
    assert_eq!(reply_result(8, 0, None, None), Err(PluginError::BadMessage));
    assert_eq!(
        reply_result(99, 0, None, None),
        Err(PluginError::BadMessage)
    );
    assert_eq!(
        reply_result(-1, 0, None, None),
        Err(PluginError::BadMessage)
    );

    let long = "é".repeat(1000);
    let Err(PluginError::Plugin { message, .. }) = reply_result(3, 0, Some(long), None) else {
        panic!("a plugin error");
    };
    assert_eq!(message.chars().count(), 256);
    assert_eq!(message, "é".repeat(256));
}

/// How many blocking calls the round trip below makes, one after another, as the HTTPS lab's
/// run does.
const ROUND_TRIPS: usize = 10;

/// The size of each reply below: the HTTPS lab's small body.
const MIB: usize = 1 << 20;

/// The Android path of a blocking call without JNI: a worker's calls on a sensitive channel go
/// through the queue to a pump thread, which hands each call's id to a plugin thread, which
/// answers 1 MiB through the bridge (as `nativePluginReply` does from `plugin-bg`). This thread,
/// the UI thread, runs no delivery and no frame until the worker is done: each reply reaches
/// its caller from the replying thread and leaves nothing for a delivery to run.
#[test]
fn blocking_replies_reach_their_caller_from_the_replying_thread_with_no_delivery() {
    let (mut app, native) = native_app();
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| SECRET.blocking());
    let (to_plugin, calls) = mpsc::channel::<u64>();
    let pump = {
        let native = Arc::clone(&native);
        thread::spawn(move || {
            while let Some(bytes) = native.wait() {
                if let Some(id) = call_id(&bytes) {
                    to_plugin.send(id).expect("the plugin thread listens");
                }
            }
        })
    };
    let (answered, ui_waits) = mpsc::channel::<bool>();
    let plugin = thread::spawn(move || {
        for id in calls {
            let waits = bridge.reply(id, Ok(vec![7; MIB]));
            answered.send(waits).expect("the test listens");
        }
    });
    let worker = thread::spawn(move || {
        let token = CancelToken::new();
        (0..ROUND_TRIPS)
            .map(|_| {
                blocking
                    .call_with(0, vec![1], WAIT, &token)
                    .map(|p| p.len())
            })
            .collect::<Vec<_>>()
    });
    let lengths = worker.join().expect("the worker returns");
    assert_eq!(lengths, vec![Ok(MIB); ROUND_TRIPS], "every reply, whole");
    let waits: Vec<bool> = (0..ROUND_TRIPS)
        .map(|_| {
            ui_waits
                .recv_timeout(WAIT)
                .expect("the plugin thread answered")
        })
        .collect();
    assert_eq!(
        waits,
        vec![false; ROUND_TRIPS],
        "no reply waits for the UI thread"
    );
    assert!(!app.plugin_work_pending(), "nothing left for a delivery");
    native.close();
    pump.join().expect("the pump ends");
    plugin.join().expect("the plugin thread ends");
}
