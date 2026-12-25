//! `framebind_host_set_wake` and `framebind_host_deliver`: a value sent from another thread while
//! the host rests calls the shell's hook once, with the host's handle, and the delivery the hook
//! posts runs it on the main thread, with or without a layer.
//!
//! Handles are numbered per thread, so two tests running at once can hold hosts with the same
//! handle: each test has its own hook (`wake_into::<SLOT>`) and its own count.

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::thread;

use framebind_core::{UiSender, ui_channel};

use super::*;

/// The value the root of [`wake_app`] sends while it is built, when asked to.
const SENT_AT_BUILD: u32 = 7;

/// One slot per test that sets a hook.
const SLOTS: usize = 15;

static CALLS: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static HANDLES: [AtomicI64; SLOTS] = [const { AtomicI64::new(0) }; SLOTS];

/// A shell's hook as the header types it: records the handle and counts the call, from any
/// thread, and calls no export.
extern "C" fn wake_into<const SLOT: usize>(host: i64) {
    HANDLES[SLOT].store(host, Ordering::SeqCst);
    CALLS[SLOT].fetch_add(1, Ordering::SeqCst);
}

fn calls(slot: usize) -> usize {
    CALLS[slot].load(Ordering::SeqCst)
}

fn woken_handle(slot: usize) -> i64 {
    HANDLES[slot].load(Ordering::SeqCst)
}

/// Sets `wake` as `host`'s hook.
fn set_wake(host: i64, wake: Option<WakeFn>) -> bool {
    // SAFETY: every hook these tests pass is a `wake_into`, which may be called from any thread
    // for the rest of the process, only stores two atomics, and calls no export.
    unsafe { framebind_host_set_wake(host, wake) }
}

thread_local! {
    /// The sender the root of [`wake_app`] made, until the test takes it.
    static SENDER: RefCell<Option<UiSender<u32>>> = const { RefCell::new(None) };
    /// The values the receiver of [`wake_app`] ran, in order.
    static RECEIVED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// An app whose root shows the last value its `ui_channel` receiver ran, and keeps the sender
/// for the test; with `send_at_build`, the root sends [`SENT_AT_BUILD`] while it is built.
fn wake_app(send_at_build: bool) -> AppConfig {
    AppConfig::new(move || {
        let shown = signal(0_u32);
        let sender = ui_channel(move |value: u32| {
            RECEIVED.with(|received| received.borrow_mut().push(value));
            shown.set(value);
        });
        if send_at_build {
            assert!(
                sender.send(SENT_AT_BUILD).is_ok(),
                "the build's value is queued"
            );
        }
        SENDER.with(|slot| *slot.borrow_mut() = Some(sender));
        move |cx: &mut BuildCx| {
            cx.text(
                move || shown.get().to_string(),
                || (TextStyle::new(32.0), Rgba(0, 0, 0, 255)),
            )
        }
    })
}

/// A host of [`wake_app`] with no layer, its handle and the receiver's sender.
fn wake_host(send_at_build: bool) -> (i64, UiSender<u32>) {
    host_of_config(wake_app(send_at_build))
}

/// A host of `config`, an app of [`wake_app`], with no layer, its handle and its sender.
fn host_of_config(config: AppConfig) -> (i64, UiSender<u32>) {
    RECEIVED.with(|received| received.borrow_mut().clear());
    let host = create_with(
        config,
        fixture_collected(),
        info_log(Some(record)),
        error_log(Some(record)),
    )
    .expect("the wake app's host is built");
    let sender = SENDER
        .with(|slot| slot.borrow_mut().take())
        .expect("the root made a sender");
    (hand_out(host), sender)
}

/// A host of [`wake_app`] drawing into a fake backend, its first frame settled.
fn drawing_wake_host() -> (i64, UiSender<u32>, Clock) {
    drawing_host_of(wake_app(false))
}

/// A host of `config`, an app of [`wake_app`], drawing into a fake backend, settled.
fn drawing_host_of(config: AppConfig) -> (i64, UiSender<u32>, Clock) {
    let (host, sender) = host_of_config(config);
    assert!(framebind_host_config(host, SCALE, 1.0, 0, false));
    let (fake, _probe) = FakeBackend::new();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    let mut clock = Clock(FRAME_NS);
    settle(host, &mut clock);
    (host, sender, clock)
}

/// Sends `values` from a thread of the test's own and waits for it to end.
fn send_from_a_thread(sender: &UiSender<u32>, values: &[u32]) {
    let sender = sender.clone();
    let values = values.to_vec();
    thread::spawn(move || {
        for value in values {
            assert!(sender.send(value).is_ok(), "the value is queued");
        }
    })
    .join()
    .expect("the sending thread ends");
}

fn received() -> Vec<u32> {
    RECEIVED.with(|received| received.borrow().clone())
}

#[test]
fn set_wake_refuses_a_null_hook() {
    const SLOT: usize = 0;
    let (host, _sender) = wake_host(true);
    assert!(!set_wake(host, None));
    // The refusal set nothing: the value of the build still owes the wake a real hook gets.
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    assert_eq!(calls(SLOT), 1);
    framebind_host_destroy(host);
}

#[test]
fn set_wake_refuses_a_dead_handle() {
    const SLOT: usize = 1;
    assert!(!set_wake(0, Some(wake_into::<SLOT>)));
    let (host, sender) = wake_host(true);
    framebind_host_destroy(host);
    assert!(!set_wake(host, Some(wake_into::<SLOT>)));
    assert!(sender.send(1).is_err(), "the app is gone");
    assert_eq!(calls(SLOT), 0, "no hook was kept");
}

#[test]
fn set_wake_calls_an_owed_wake_once() {
    const SLOT: usize = 2;
    let (host, _sender) = wake_host(true);
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    assert_eq!(calls(SLOT), 1, "the build's value owes one wake");
    assert_eq!(woken_handle(SLOT), host, "the hook gets the host's handle");
    assert!(received().is_empty(), "the hook only asks");
    framebind_host_deliver(host);
    assert_eq!(received(), [SENT_AT_BUILD]);
    assert_eq!(calls(SLOT), 1, "the delivery asks no wake of its own");
    framebind_host_destroy(host);
}

#[test]
fn a_second_set_wake_replaces_the_hook() {
    const FIRST: usize = 3;
    const SECOND: usize = 4;
    let (host, sender) = wake_host(false);
    assert!(set_wake(host, Some(wake_into::<FIRST>)));
    assert!(set_wake(host, Some(wake_into::<SECOND>)));
    send_from_a_thread(&sender, &[1]);
    assert_eq!((calls(FIRST), calls(SECOND)), (0, 1));
    framebind_host_destroy(host);
}

#[test]
fn a_value_from_another_thread_wakes_once() {
    const SLOT: usize = 5;
    let (host, sender, mut clock) = drawing_wake_host();
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    assert_eq!(calls(SLOT), 0, "nothing was owed");
    send_from_a_thread(&sender, &[1, 2]);
    assert_eq!(calls(SLOT), 1, "two sends before a delivery make one wake");
    assert_eq!(woken_handle(SLOT), host);
    assert!(received().is_empty(), "nothing runs before the delivery");
    assert!(
        framebind_host_deliver(host),
        "the values ran: a frame is wanted"
    );
    assert_eq!(received(), [1, 2]);
    let drawn = framebind_host_submitted_frames(host);
    framebind_host_frame(host, clock.next());
    assert!(
        framebind_host_submitted_frames(host) > drawn,
        "the next frame draws the new value"
    );
    settle(host, &mut clock);
    assert!(!framebind_host_deliver(host), "nothing waits now");
    framebind_host_destroy(host);
}

#[test]
fn a_delivery_rearms_the_wake() {
    const SLOT: usize = 6;
    let (host, sender) = wake_host(false);
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    send_from_a_thread(&sender, &[1]);
    assert_eq!(calls(SLOT), 1);
    framebind_host_deliver(host);
    send_from_a_thread(&sender, &[2]);
    assert_eq!(calls(SLOT), 2, "a send after the delivery wakes again");
    framebind_host_deliver(host);
    assert_eq!(received(), [1, 2]);
    framebind_host_destroy(host);
}

#[test]
fn deliver_in_the_background_runs_the_callback() {
    const SLOT: usize = 7;
    let (host, sender) = wake_host(false);
    framebind_host_foreground(host, false);
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    send_from_a_thread(&sender, &[3]);
    assert_eq!(calls(SLOT), 1, "a hidden host is woken too");
    assert!(
        !framebind_host_deliver(host),
        "no layer and hidden: no frame"
    );
    assert_eq!(received(), [3], "the value ran");
    framebind_host_destroy(host);
}

#[test]
fn a_shown_host_without_layer_wants_no_frame() {
    const SLOT: usize = 13;
    let (host, sender) = wake_host(false);
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    send_from_a_thread(&sender, &[10]);
    assert_eq!(calls(SLOT), 1);
    assert!(!framebind_host_deliver(host), "shown, but no layer draws");
    assert_eq!(received(), [10], "the value ran");
    framebind_host_destroy(host);
}

#[test]
fn a_hidden_keep_text_host_wants_a_frame() {
    const SLOT: usize = 14;
    let (host, sender, _clock) = drawing_host_of(wake_app(false).keep_text_in_background());
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    framebind_host_foreground(host, false);
    send_from_a_thread(&sender, &[11]);
    assert!(
        framebind_host_deliver(host),
        "its frames go on while hidden"
    );
    assert_eq!(received(), [11], "the value ran");
    framebind_host_destroy(host);
}

#[test]
fn a_hidden_host_delivers_and_wants_no_frame() {
    const SLOT: usize = 8;
    let (host, sender, mut clock) = drawing_wake_host();
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    framebind_host_foreground(host, false);
    let drawn = framebind_host_submitted_frames(host);
    send_from_a_thread(&sender, &[4]);
    assert!(
        !framebind_host_deliver(host),
        "a hidden host wants no frame"
    );
    assert_eq!(received(), [4], "the value ran");
    assert!(!framebind_host_frame(host, clock.next()));
    assert_eq!(
        framebind_host_submitted_frames(host),
        drawn,
        "nothing drawn"
    );
    framebind_host_destroy(host);
}

#[test]
fn deliver_on_a_dead_handle_is_false() {
    assert!(!framebind_host_deliver(0));
    let (host, _sender) = wake_host(true);
    framebind_host_destroy(host);
    assert!(!framebind_host_deliver(host));
}

#[test]
fn a_delivered_value_leaves_the_host_at_rest() {
    const SLOT: usize = 12;
    let (host, sender, mut clock) = drawing_wake_host();
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    send_from_a_thread(&sender, &[9]);
    assert!(framebind_host_deliver(host));
    settle(host, &mut clock);
    let drawn = framebind_host_submitted_frames(host);
    let mut wanted = false;
    let ops = heap::ops_here(|| {
        for _ in 0..90 {
            wanted |= framebind_host_frame(host, clock.next());
        }
    });
    assert!(!wanted, "no frame is wanted at rest");
    assert_eq!(ops, 0, "90 steady frames touch no heap");
    assert_eq!(
        framebind_host_submitted_frames(host),
        drawn,
        "and draw nothing"
    );
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no deadline");
    assert_eq!(calls(SLOT), 1, "and ask no wake");
    framebind_host_destroy(host);
}

#[test]
fn a_delivery_with_nothing_waiting_allocates_nothing() {
    const SLOT: usize = 9;
    let (host, _sender, _clock) = drawing_wake_host();
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    let mut wanted = true;
    let ops = heap::ops_here(|| wanted = framebind_host_deliver(host));
    assert!(!wanted, "nothing waited");
    assert_eq!(ops, 0, "a delivery at rest touches no heap");
    assert_eq!(calls(SLOT), 0, "and asks no wake");
    framebind_host_destroy(host);
}

#[test]
fn a_delivery_posted_before_destroy_is_refused() {
    const SLOT: usize = 10;
    let (host, sender) = wake_host(false);
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    send_from_a_thread(&sender, &[5]);
    assert_eq!(calls(SLOT), 1, "the hook posted its delivery");
    // The shell destroys the host before the posted block runs.
    framebind_host_destroy(host);
    assert!(
        !framebind_host_deliver(woken_handle(SLOT)),
        "it finds no host"
    );
    assert!(received().is_empty(), "the value never ran");
    let late = sender.clone();
    let refused = thread::spawn(move || late.send(6).is_err())
        .join()
        .expect("the sending thread ends");
    assert!(refused, "a send after the destroy is refused");
    assert_eq!(calls(SLOT), 1, "and asks no wake");
}

#[test]
fn a_send_racing_destroy_is_never_delivered() {
    const SLOT: usize = 11;
    let (host, sender) = wake_host(false);
    assert!(set_wake(host, Some(wake_into::<SLOT>)));
    let racer = thread::spawn(move || {
        let _ = sender.send(8);
    });
    framebind_host_destroy(host);
    racer.join().expect("the sending thread ends");
    assert!(calls(SLOT) <= 1, "at most one wake");
    assert!(
        !framebind_host_deliver(host),
        "a late delivery finds no host"
    );
    assert!(received().is_empty());
}
