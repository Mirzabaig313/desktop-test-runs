//! Plugin tests: calls reaching the native queue, replies wanting frames, delivery without a
//! surface, and closing on drop.

use super::*;

const PING: Channel = Channel::plain("framebind.ping");

/// The bytes `PING.call(method, payload)` with call id `id` is sent to Kotlin as.
fn ping_bytes(id: u64, method: u32, payload: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(0)
        .u64(id)
        .str(PING.name())
        .u32(method)
        .bool(false)
        .bytes(payload);
    w.finish()
}

/// A host running one button, with a frame drawn and nothing left to draw.
fn idle_host() -> (Host, Probe) {
    let (mut host, probe, _) = attached_with(AppConfig::new(|| button(|| "Only me".to_owned())));
    assert!(!draw(&mut host, &probe, 0).0);
    (host, probe)
}

#[test]
fn plugin_call_reaches_queue_and_reply_wants_frame() {
    let got = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&got);
    // The root view calls in its builder, before the host has set the queue: the bridge
    // holds the call and `Host::new` sends it on.
    let config = AppConfig::new(move || {
        PING.call(7, vec![9], move |r| {
            *sink.borrow_mut() = Some(r.map(|p| p.to_vec()));
        });
        button(|| "Only me".to_owned())
    });
    let (mut host, probe, _) = attached_with(config);
    assert!(!draw(&mut host, &probe, 0).0, "idle: no reply yet");
    let native = host.plugin_native();
    assert_eq!(native.wait(), Some(ping_bytes(1, 7, &[9]).into()));
    assert!(
        native.bridge().reply(1, Ok(vec![4, 2])),
        "the main thread must deliver it"
    );
    assert!(got.borrow().is_none(), "not before the UI thread runs it");
    host.frame(FRAME_NS);
    assert_eq!(*got.borrow(), Some(Ok(vec![4, 2])), "the frame ran it");
}

#[test]
fn a_plugin_call_made_after_the_build_reaches_the_native_queue() {
    let (mut host, _probe) = idle_host();
    let got = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&got);
    host.core.app.update(|| {
        PING.call(7, vec![9], move |r| {
            *sink.borrow_mut() = Some(r.map(|p| p.to_vec()));
        });
    });
    let native = host.plugin_native();
    assert_eq!(native.wait(), Some(ping_bytes(1, 7, &[9]).into()));
    assert!(
        native.bridge().reply(1, Ok(vec![4, 2])),
        "the main thread must deliver it"
    );
    assert!(got.borrow().is_none(), "not before the UI thread runs it");
    host.frame(FRAME_NS);
    assert_eq!(*got.borrow(), Some(Ok(vec![4, 2])), "the frame ran it");
}

#[test]
fn a_reply_that_comes_during_a_frame_wants_the_next() {
    let (mut host, _probe) = idle_host();
    let native = host.plugin_native();
    let bridge = native.bridge().clone();
    let second = Rc::new(Cell::new(false));
    let ran = Rc::clone(&second);
    host.core.app.update(|| {
        // The first reply's callback answers the second call, as another thread could while
        // the frame runs.
        PING.call(1, Vec::new(), move |_| {
            bridge.reply(2, Ok(Vec::new()));
        });
        PING.call(2, Vec::new(), move |_| ran.set(true));
    });
    assert!(native.bridge().reply(1, Ok(Vec::new())));
    assert!(
        host.frame(FRAME_NS),
        "the second reply waits for the next frame"
    );
    assert!(!second.get());
    assert!(!host.frame(2 * FRAME_NS), "nothing waits any more");
    assert!(second.get());
}

#[test]
fn plugin_replies_are_delivered_without_a_surface() {
    let (mut host, _) = host();
    let got = Rc::new(Cell::new(false));
    let sink = Rc::clone(&got);
    host.core.app.update(|| {
        PING.call(1, Vec::new(), move |r| sink.set(r.is_ok()));
    });
    assert!(host.plugin_native().bridge().reply(1, Ok(Vec::new())));
    assert!(!host.frame(0), "no surface, no frame");
    assert!(!got.get(), "and no delivery in it");
    assert!(host.deliver_plugin(), "a callback ran");
    assert!(got.get());
    assert!(!host.deliver_plugin(), "nothing left");
}

#[test]
fn destroying_the_host_closes_the_native_side() {
    let (mut host, _) = host();
    let native = host.plugin_native();
    host.core.app.update(|| {
        PING.call(1, vec![1], |_| {});
    });
    drop(host);
    assert_eq!(native.wait(), None, "the queued call went with the host");
    assert!(
        !native.bridge().reply(1, Ok(Vec::new())),
        "a late reply finds no call"
    );
}

#[test]
fn input_handler_plugin_work_wants_a_frame() {
    // A payload over the channel's limit is refused at call time, and the refusal is
    // answered through the UI thread's inbox.
    const SMALL: Channel = Channel::plain("t").max_message(4);
    let got = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&got);
    let id = Rc::new(Cell::new(None));
    let made = Rc::clone(&id);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let e = button(|| "Call".to_owned())
                .on_tap(move || {
                    let sink = Rc::clone(&sink);
                    SMALL.call(1, vec![0; 5], move |r| {
                        *sink.borrow_mut() = Some(r.map(|p| p.to_vec()));
                    });
                })
                .build(cx);
            made.set(Some(e));
            e
        }
    });
    let (mut host, probe, _) = attached_with(config);
    assert!(!draw(&mut host, &probe, 0).0);
    assert_eq!(host.next_deadline_ns(), None, "idle");
    let b = host
        .core
        .app
        .layout_of(id.get().expect("built"))
        .expect("laid out");
    let (x, y) = ((b.x + b.w / 2.0) * DENSITY, (b.y + b.h / 2.0) * DENSITY);
    touch(&mut host, ACTION_DOWN, 0, x, y);
    touch(&mut host, ACTION_UP, 0, x, y);
    assert!(
        got.borrow().is_none(),
        "answered on delivery, not in the call"
    );
    // Kotlin asks for the deadline after any call that wanted no frame: "now" (a time
    // already past) schedules one at once.
    let deadline = host.next_deadline_ns().expect("a frame is wanted");
    assert!(deadline <= host.core.last_frame_ns.max(host.core.last_touch_ns));
    host.frame(FRAME_NS);
    assert_eq!(
        *got.borrow(),
        Some(Err(framebind_core::plugin::PluginError::TooLarge)),
        "the frame ran the callback"
    );
    assert_eq!(host.next_deadline_ns(), None, "nothing waits any more");
}
