//! Values sent through `ui_channel`. The queue's `wait` stands in for Kotlin's pump thread, and
//! `Host::deliver_plugin` for the delivery it posts.

use super::frames::STEADY_FRAMES;
use super::*;
use crate::test_support::heap;
use framebind_core::{UiSendError, UiSender, ui_channel};
use std::sync::mpsc;
use std::thread;

/// `plugin_native`'s `KIND_WAKE`.
const WAKE: [u8; 1] = [4];

/// The channel's sender, handed out by the root view.
type Made = Rc<RefCell<Option<UiSender<u64>>>>;

/// Each value is added to `seen`. With `shows` the root shows the last value as text, else running
/// a value sets no signal. `at_build` is sent while the root is built, before the wake hook exists.
fn channel_app(shows: bool, at_build: Option<u64>) -> (AppConfig, Made, Rc<Cell<u64>>) {
    let made: Made = Rc::default();
    let seen = Rc::new(Cell::new(0_u64));
    let (m, s) = (Rc::clone(&made), Rc::clone(&seen));
    let config = AppConfig::new(move || {
        let last = signal(7_u64);
        let sender = ui_channel(move |v: u64| {
            s.set(s.get() + v);
            if shows {
                last.set(v);
            }
        });
        if let Some(v) = at_build {
            sender.send(v).expect("queued while the root is built");
        }
        *m.borrow_mut() = Some(sender);
        move |cx: &mut BuildCx| {
            if shows {
                framebind_widgets::text(move || last.get().to_string()).build(cx)
            } else {
                framebind_widgets::spacer().build(cx)
            }
        }
    });
    (config, made, seen)
}

fn sender(made: &Made) -> UiSender<u64> {
    made.borrow().clone().expect("the root made its channel")
}

/// From a thread that is joined before this returns.
fn send_from_thread(sender: &UiSender<u64>, values: &[u64]) {
    thread::scope(|s| {
        s.spawn(|| {
            for &v in values {
                sender.send(v).expect("queued");
            }
        });
    });
}

/// Taken on another thread. When nothing comes within [`WAIT`] the queue is closed, so the test
/// fails rather than hangs.
fn next_message(native: &Arc<QueueNative>) -> Option<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    let pump = Arc::clone(native);
    let waiting = thread::spawn(move || {
        let _ = tx.send(pump.wait().map(|b| b.to_vec()));
    });
    let got = rx.recv_timeout(WAIT);
    if got.is_err() {
        native.close();
    }
    waiting.join().expect("the pump thread");
    got.expect("no message came: the queue was never woken")
}

/// A host drawn until it is at rest, and the next frame's number.
fn at_rest() -> (Host, Probe, Made, i64) {
    let (config, made, _) = channel_app(true, None);
    let (mut host, probe, _) = attached_with(config);
    let mut n = 0;
    while draw(&mut host, &probe, n).0 {
        n += 1;
        assert!(n < 10, "the app comes to rest");
    }
    (host, probe, made, n + 1)
}

#[test]
fn thread_value_wakes_queue_and_reaches_the_app() {
    let (config, made, seen) = channel_app(false, None);
    let (mut host, _) = host_with(config);
    send_from_thread(&sender(&made), &[5]);
    assert_eq!(next_message(&host.plugin_native()), Some(WAKE.to_vec()));
    assert!(host.deliver_plugin(), "the delivery ran the value");
    assert_eq!(seen.get(), 5);
}

/// An app without a surface still gets its delivery.
#[test]
fn value_sent_during_build_wakes_queue_at_start() {
    let (config, _made, seen) = channel_app(false, Some(3));
    let (mut host, _) = host_with(config);
    assert_eq!(next_message(&host.plugin_native()), Some(WAKE.to_vec()));
    assert!(host.deliver_plugin());
    assert_eq!(seen.get(), 3);
}

#[test]
fn values_are_delivered_without_a_surface() {
    let (config, made, seen) = channel_app(false, None);
    let (mut host, _) = host_with(config);
    send_from_thread(&sender(&made), &[2, 4]);
    assert!(!host.frame(0), "no surface, no frame");
    assert_eq!(seen.get(), 0, "a surfaceless frame runs no value");
    assert!(host.deliver_plugin());
    assert_eq!(seen.get(), 6);
}

#[test]
fn a_live_channel_at_rest_wants_no_frame_and_no_deadline() {
    let (mut host, _probe, made, n) = at_rest();
    assert!(!sender(&made).is_closed(), "the channel is live");
    assert_eq!(host.next_deadline_ns(), None);
    let submitted = host.core.progress.submitted();
    assert!(!host.frame(n * FRAME_NS), "no frame wanted");
    assert_eq!(host.next_deadline_ns(), None);
    assert_eq!(host.core.progress.submitted(), submitted, "nothing drawn");
}

#[test]
fn a_value_at_rest_wants_one_frame_then_none() {
    let (mut host, probe, made, n) = at_rest();
    let before = draw_glyphs_now(&mut host, &probe, n);
    send_from_thread(&sender(&made), &[12_345]);
    let now = host.core.last_frame_ns.max(host.core.last_touch_ns);
    assert!(
        host.next_deadline_ns().is_some_and(|d| d <= now),
        "a frame is wanted now"
    );
    let (wanted, drawn) = draw(&mut host, &probe, n + 1);
    assert!(!wanted, "the delivering frame wants no other");
    assert_eq!((before, drawn.glyphs), (1, 5), "\"7\", then \"12345\"");
    assert_eq!(host.next_deadline_ns(), None);
    let submitted = host.core.progress.submitted();
    assert!(!host.frame((n + 2) * FRAME_NS), "no further frame wanted");
    assert_eq!(host.core.progress.submitted(), submitted, "drawn once");
}

fn draw_glyphs_now(host: &mut Host, probe: &Probe, n: i64) -> usize {
    host.core.app.repaint_all();
    let (wanted, drawn) = draw(host, probe, n);
    assert!(!wanted, "at rest after the forced frame");
    drawn.glyphs
}

/// A sender on another thread gets its value back as `Closed`, and a wake of the closed queue does
/// nothing.
#[test]
fn dropping_the_host_closes_its_senders() {
    let (config, made, _) = channel_app(false, None);
    let (host, _) = host_with(config);
    let native = host.plugin_native();
    let sender = sender(&made);
    drop(made);
    let (go, ready) = mpsc::channel::<()>();
    let worker = thread::spawn(move || {
        ready.recv_timeout(WAIT).expect("told to send");
        sender.send(9)
    });
    drop(host);
    assert_eq!(
        Arc::strong_count(&native),
        1,
        "neither the app's hook nor the host holds the queue"
    );
    go.send(()).expect("the worker waits");
    let sent = worker.join().expect("the worker ends");
    assert!(matches!(sent, Err(UiSendError::Closed(9))), "{sent:?}");
    native.wake();
    assert_eq!(native.wait(), None, "closed: no message, no wake");
}

#[test]
fn steady_frames_with_live_channel_touch_no_heap() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (config, made, _) = channel_app(false, None);
    let (mut host, probe, log_lines) = recycling_with(config);
    assert!(!sender(&made).is_closed(), "the channel is live");
    let logged = || log_lines.lock().expect("log lock").len();
    let frame = |host: &mut Host, n: i64| {
        let before = logged();
        let (ui, _) = heap::measure(|| {
            host.core.app.repaint_all();
            host.frame(n * FRAME_NS);
        });
        probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        (ui, logged() != before)
    };
    for n in 0..WARM_UP_FRAMES {
        frame(&mut host, n);
    }
    let mut ui = 0;
    for n in WARM_UP_FRAMES..WARM_UP_FRAMES + STEADY_FRAMES {
        let (ops, wrote_log) = frame(&mut host, n);
        // A statistics line is the log's cost.
        if !wrote_log {
            ui += ops;
        }
    }
    assert_eq!(ui, 0, "UI-thread heap operations in steady frames");
}

/// A `u64` is boxed on the sender's thread and freed on the UI thread, one heap operation per
/// value. The sender's own operations are not counted.
#[test]
fn delivery_frees_one_box_per_value_only() {
    const VALUES: [u64; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (config, made, seen) = channel_app(false, None);
    let (mut host, _) = host_with(config);
    let sender = sender(&made);
    let mut delivery_of = |values: &[u64]| {
        send_from_thread(&sender, values);
        let (ui, _) = heap::measure(|| {
            assert!(host.deliver_plugin());
        });
        ui
    };
    delivery_of(&VALUES);
    let eight = delivery_of(&VALUES);
    let three = delivery_of(&VALUES[..3]);
    assert_eq!(seen.get(), 2 * 36 + 6, "every value ran once");
    let (empty, _) = heap::measure(|| {
        assert!(!host.deliver_plugin());
    });
    assert_eq!(
        (eight, three, empty),
        (8, 3, 0),
        "UI-thread heap operations: 8 values, 3 values, none"
    );
}
