use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use framebind_text::{Font, TextPainter};

use super::bridge::wiped_by;
use super::channel::plugin_ui;
use super::*;
use crate::reactive::CallScopes;
use crate::{App, BuildCx, Scope, create_scope};

mod blocking;
mod bounds;
mod half;
mod listen;
mod outside_text;
mod permission;
mod testing;

const FONT: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const ECHO: Channel = Channel::plain("test.echo");
const SECRET: Channel = Channel::secret("test.secret");

/// A real app with a bare root.
fn app() -> App {
    let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
    App::new(TextPainter::new(font), || |cx: &mut BuildCx| cx.element())
}

/// What a reply callback saw, shared with the test.
type Seen = Rc<RefCell<Vec<Result<Payload, PluginError>>>>;

/// A reply as a callback sees it (`Payload` compares bytes only).
fn ok(bytes: &[u8]) -> Result<Payload, PluginError> {
    Ok(Payload::new(bytes.to_vec(), false))
}

fn seen() -> Seen {
    Rc::default()
}

fn record(seen: &Seen) -> impl FnOnce(Result<Payload, PluginError>) + 'static {
    let seen = Rc::clone(seen);
    move |r| seen.borrow_mut().push(r)
}

/// A scope below the app's top level, for calls and listeners that should end with it.
fn scope(app: &mut App) -> Scope {
    app.update(|| create_scope(None))
}

fn call(id: u64, channel: &'static str, method: u32, sensitive: bool, payload: &[u8]) -> Outgoing {
    Outgoing::Call {
        id,
        channel,
        method,
        sensitive,
        payload: payload.to_vec(),
    }
}

#[test]
fn a_call_is_sent_and_its_reply_runs_the_callback_once() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let seen = seen();
    let s = record(&seen);
    app.update(|| ECHO.call(7, vec![1, 2], s));
    assert_eq!(native.take(), [call(1, "test.echo", 7, false, &[1, 2])]);
    assert!(!app.plugin_work_pending());
    assert!(bridge.reply(1, Ok(vec![9])));
    assert!(seen.borrow().is_empty(), "not before delivery");
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [ok(&[9])]);
    assert!(!bridge.reply(1, Ok(vec![9])), "a second reply is ignored");
    assert!(!app.deliver_plugin());
    assert_eq!(seen.borrow().len(), 1, "the callback ran once");
}

#[test]
fn a_call_without_a_native_side_fails_with_missing_on_delivery() {
    let mut app = app();
    let seen = seen();
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![1], s));
    assert!(seen.borrow().is_empty(), "never inside `call`");
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [Err(PluginError::Missing)]);
}

#[test]
fn an_oversized_payload_is_refused_and_not_sent() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let small = Channel::plain("t").max_message(4);
    let seen = seen();
    let (s, s4) = (record(&seen), record(&seen));
    app.update(|| {
        small.call(1, vec![0; 5], s);
        small.call(1, vec![0; 4], s4);
    });
    let sent = native.take();
    assert_eq!(sent.len(), 1, "only the call within the limit");
    assert!(matches!(sent[0], Outgoing::Call { id: 2, .. }));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [Err(PluginError::TooLarge)]);
}

#[test]
fn an_oversized_reply_becomes_too_large() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let small = Channel::plain("t").max_message(4);
    let seen = seen();
    let s = record(&seen);
    app.update(|| small.call(1, vec![], s));
    assert!(bridge.reply(1, Ok(vec![0; 5])));
    app.deliver_plugin();
    assert_eq!(*seen.borrow(), [Err(PluginError::TooLarge)]);
    // At the limit is fine.
    let s = record(&seen);
    app.update(|| small.call(1, vec![], s));
    assert!(bridge.reply(2, Ok(vec![0; 4])));
    app.deliver_plugin();
    assert_eq!(seen.borrow()[1], ok(&[0; 4]));
}

#[test]
fn ending_the_scope_cancels_the_call_and_tells_the_native_side() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let ran = Rc::new(Cell::new(false));
    let r = Rc::clone(&ran);
    let sc = scope(&mut app);
    app.update(|| sc.run(|| ECHO.call(3, vec![1], move |_| r.set(true))));
    app.update(|| sc.dispose());
    let sent = native.take();
    assert!(matches!(sent[0], Outgoing::Call { id: 1, .. }));
    assert!(
        matches!(
            sent.last(),
            Some(Outgoing::Cancel {
                id: 1,
                channel: "test.echo"
            })
        ),
        "{sent:?}"
    );
    assert!(!bridge.reply(1, Ok(vec![2])), "a late reply is ignored");
    assert!(!app.deliver_plugin());
    assert!(!ran.get(), "the callback never ran");
}

#[test]
fn call_handle_cancel_does_the_same() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let ran = Rc::new(Cell::new(false));
    let r = Rc::clone(&ran);
    let handle = app.update(|| ECHO.call(3, vec![1], move |_| r.set(true)));
    app.update(|| handle.cancel());
    let sent = native.take();
    assert_eq!(sent.len(), 2);
    assert!(matches!(
        sent[1],
        Outgoing::Cancel {
            id: 1,
            channel: "test.echo"
        }
    ));
    assert!(!bridge.reply(1, Ok(vec![2])));
    assert!(!app.deliver_plugin());
    assert!(!ran.get());

    // Cancelled after the reply arrived but before delivery: nothing to tell the native side,
    // and the queued reply goes.
    let r = Rc::clone(&ran);
    let handle = app.update(|| ECHO.call(3, vec![1], move |_| r.set(true)));
    assert!(bridge.reply(2, Ok(vec![2])));
    native.take();
    app.update(|| handle.cancel());
    assert_eq!(native.take(), []);
    assert!(!app.plugin_work_pending());
    assert!(!app.deliver_plugin());
    assert!(!ran.get());
}

#[test]
fn call_signal_goes_from_none_to_the_result() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let result = app.update(|| ECHO.call_signal(2, vec![5]));
    assert_eq!(app.update(|| result.get()), None);
    assert!(bridge.reply(1, Ok(vec![6])));
    assert_eq!(app.update(|| result.get()), None, "until delivery");
    app.deliver_plugin();
    assert_eq!(app.update(|| result.get()), Some(ok(&[6])));
}

#[test]
fn the_first_listener_sends_listen_and_the_last_leaving_sends_unlisten() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let (a, b) = (scope(&mut app), scope(&mut app));
    app.update(|| {
        a.run(|| ECHO.listen(|_, _| {}));
        b.run(|| ECHO.listen(|_, _| {}));
    });
    assert_eq!(
        native.take(),
        [Outgoing::Listen {
            channel: "test.echo"
        }]
    );
    app.update(|| a.dispose());
    assert_eq!(native.take(), [], "one listener left");
    app.update(|| b.dispose());
    assert_eq!(
        native.take(),
        [Outgoing::Unlisten {
            channel: "test.echo"
        }]
    );
}

#[test]
fn set_native_tells_a_new_native_side_who_listens() {
    // The root view's listeners exist before the host sets the native side.
    let mut app = app();
    app.update(|| ECHO.listen(|_, _| {}));
    let native = TestNative::install(&mut app);
    assert_eq!(
        native.take(),
        [Outgoing::Listen {
            channel: "test.echo"
        }]
    );
}

#[test]
fn events_reach_every_listener_in_order_and_none_without_listeners() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    assert!(!bridge.event("test.echo", 1, vec![1]), "nobody listens");
    assert!(!app.plugin_work_pending());
    let log = Rc::new(RefCell::new(Vec::new()));
    let sc = scope(&mut app);
    let (l1, l2) = (Rc::clone(&log), Rc::clone(&log));
    app.update(|| {
        sc.run(|| {
            ECHO.listen(move |e, p| {
                // What a run makes lives until the next run, or until the listener goes.
                let _made = crate::signal(e);
                l1.borrow_mut().push(("a", e, p.to_vec()));
            });
            ECHO.listen(move |e, p| l2.borrow_mut().push(("b", e, p.to_vec())));
        });
    });
    assert!(bridge.event("test.echo", 1, vec![10]));
    assert!(bridge.event("test.echo", 2, vec![20]));
    assert!(!bridge.event("test.other", 3, vec![30]), "another channel");
    assert!(app.deliver_plugin());
    assert_eq!(
        *log.borrow(),
        [
            ("a", 1, vec![10]),
            ("b", 1, vec![10]),
            ("a", 2, vec![20]),
            ("b", 2, vec![20]),
        ]
    );
    app.update(|| sc.dispose());
    assert!(
        !bridge.event("test.echo", 4, vec![40]),
        "the listeners left"
    );
    assert!(!app.deliver_plugin());
    assert_eq!(log.borrow().len(), 4);
}

#[test]
fn a_reply_for_an_unknown_id_is_ignored() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    assert!(!bridge.reply(42, Ok(vec![1, 2, 3])));
    assert!(!bridge.reply(0, Err(PluginError::BadMessage)));
    assert!(!bridge.reply(u64::MAX, Ok(vec![])));
    assert!(!app.plugin_work_pending());
    assert!(!app.deliver_plugin());
    // Forged replies are wiped, whatever the channel: Rust cannot tell which it was.
    assert_eq!(wiped_by(|| assert!(!bridge.reply(7, Ok(vec![1; 9])))), 9);
}

#[test]
fn more_than_1024_pending_events_drop_the_oldest_and_warn_once() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let got = Rc::new(RefCell::new(Vec::new()));
    let g = Rc::clone(&got);
    app.update(|| ECHO.listen(move |e, _| g.borrow_mut().push(e)));
    for e in 0..1030 {
        assert!(bridge.event("test.echo", e, vec![]));
    }
    assert!(app.deliver_plugin());
    assert_eq!(*got.borrow(), (6..1030).collect::<Vec<u32>>());
    assert_eq!(MAX_PENDING_EVENTS, 1024);
    let warnings = app.take_warnings();
    let dropped: Vec<_> = warnings
        .iter()
        .filter(|w| w.kind == crate::warnings::PLUGIN_EVENTS_DROPPED)
        .collect();
    assert_eq!(dropped.len(), 1, "{warnings:?}");
    assert_eq!(dropped[0].count, 6, "six events dropped");
    assert_eq!(app.take_warnings(), [], "warned once");
}

#[test]
fn close_ends_ui_and_blocking_calls_with_host_gone() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let seen = seen();
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![], s));
    let blocking = app.update(|| ECHO.blocking());
    let (parked_tx, parked_rx) = mpsc::channel();
    let caller = thread::spawn(move || {
        parked_tx.send(()).expect("test alive");
        blocking.call(2, vec![], Duration::from_secs(30))
    });
    parked_rx.recv().expect("the caller started");
    // Its call is pending (sent) before close, so close is what wakes it.
    while !native
        .take()
        .iter()
        .any(|m| matches!(m, Outgoing::Call { method: 2, .. }))
    {
        thread::yield_now();
    }
    bridge.close();
    assert_eq!(caller.join().expect("woken"), Err(PluginError::HostGone));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [Err(PluginError::HostGone)]);
    // After close: new calls fail the same way, nothing is sent or queued.
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![], s));
    assert!(app.deliver_plugin());
    assert_eq!(seen.borrow()[1], Err(PluginError::HostGone));
    assert_eq!(native.take(), []);
    assert!(!bridge.event("test.echo", 1, vec![]));
    let blocking = app.update(|| ECHO.blocking());
    let late = thread::spawn(move || blocking.call(2, vec![], Duration::from_secs(30)));
    assert_eq!(late.join().expect("returns"), Err(PluginError::HostGone));
}

#[test]
fn dropping_the_app_closes_the_bridge() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| ECHO.blocking());
    let (parked_tx, parked_rx) = mpsc::channel();
    let caller = thread::spawn(move || {
        parked_tx.send(()).expect("test alive");
        blocking.call(2, vec![], Duration::from_secs(30))
    });
    parked_rx.recv().expect("the caller started");
    while native.take().is_empty() {
        thread::yield_now();
    }
    drop(app);
    assert_eq!(caller.join().expect("woken"), Err(PluginError::HostGone));
    assert!(!bridge.reply(1, Ok(vec![])));
    assert!(!bridge.event("test.echo", 1, vec![]));
    assert_eq!(
        Arc::strong_count(&native),
        1,
        "the bridge let go of the native side"
    );
}

#[test]
fn dropping_the_app_wipes_undelivered_sensitive_work_while_a_bridge_clone_lives() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    // Another holder of the bridge, as a core thread's blocking channel or a JNI handle Kotlin
    // leaked would be: the bridge's state outlives the app.
    let bridge = app.plugin_bridge();
    app.update(|| SECRET.call(1, vec![], |_| {}));
    app.update(|| SECRET.listen(|_, _| {}));
    drop(native.take());
    assert!(bridge.reply(1, Ok(vec![1; 6])));
    assert!(bridge.event("test.secret", 1, vec![2; 4]));
    assert_eq!(
        wiped_by(|| drop(app)),
        10,
        "the queued reply and event are wiped with the app"
    );
    assert!(!bridge.reply(1, Ok(vec![])), "closed");
}

#[test]
fn sensitive_payloads_are_wiped_after_delivery_and_after_cancel() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();

    // An event: wiped once every listener has seen it.
    let heard = Rc::new(RefCell::new(Vec::new()));
    let h = Rc::clone(&heard);
    let listening = scope(&mut app);
    app.update(|| listening.run(|| SECRET.listen(move |_, p| h.borrow_mut().push(p.to_vec()))));
    assert!(bridge.event("test.secret", 1, b"hunter2".to_vec()));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 7);
    assert_eq!(*heard.borrow(), [b"hunter2".to_vec()]);
    // An event dropped from a full inbox (the oldest, at the 1,025th), and the ones queued
    // when their listeners leave.
    assert_eq!(
        wiped_by(|| {
            for _ in 0..=MAX_PENDING_EVENTS {
                bridge.event("test.secret", 1, vec![1; 3]);
            }
        }),
        3
    );
    assert_eq!(wiped_by(|| app.update(|| listening.dispose())), 0);
    assert_eq!(
        wiped_by(|| assert!(!app.deliver_plugin())),
        3 * MAX_PENDING_EVENTS
    );
    assert_eq!(
        wiped_by(|| assert!(!bridge.event("test.secret", 1, vec![1; 3]))),
        3
    );
    drop(app.take_warnings());
    drop(native.take());

    // The sent call: whoever consumes it wipes it, `Drop` for a sensitive one.
    app.update(|| SECRET.call(1, b"pin".to_vec(), |r| assert_eq!(r, ok(b"secret"))));
    let sent = native.take();
    assert_eq!(sent, [call(1, "test.secret", 1, true, b"pin")]);
    assert_eq!(wiped_by(|| drop(sent)), 3);

    // A delivered reply is the callback's: wiped once the callback has dropped it.
    assert!(bridge.reply(1, Ok(b"secret".to_vec())));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 6);
    let seen = seen();

    // Cancelled with the reply queued: the queued reply is wiped.
    let sc = scope(&mut app);
    let s = record(&seen);
    app.update(|| sc.run(|| SECRET.call(1, vec![], s)));
    assert!(bridge.reply(2, Ok(vec![2; 5])));
    assert_eq!(wiped_by(|| app.update(|| sc.dispose())), 5);
    // Cancelled first: the late reply is wiped.
    let sc = scope(&mut app);
    let s = record(&seen);
    app.update(|| sc.run(|| SECRET.call(1, vec![], s)));
    app.update(|| sc.dispose());
    assert_eq!(wiped_by(|| assert!(!bridge.reply(3, Ok(vec![2; 4])))), 4);
    // Refused for size, and failed for a missing side: the unsent payload is wiped.
    let tiny = Channel::secret("test.secret").max_message(1);
    assert_eq!(
        wiped_by(|| app.update(|| {
            tiny.call(1, vec![3; 2], |_| {});
        })),
        2
    );
    // An oversized reply is wiped before it becomes `TooLarge`.
    app.update(|| tiny.call(1, vec![], |_| {}));
    assert_eq!(wiped_by(|| assert!(bridge.reply(5, Ok(vec![4; 6])))), 6);
    app.deliver_plugin();
    assert!(seen.borrow().is_empty(), "no cancelled callback ran");

    // A `call_signal` result is wiped when the calling scope ends.
    let sc = scope(&mut app);
    let result = app.update(|| sc.run(|| SECRET.call_signal(1, vec![])));
    assert!(bridge.reply(6, Ok(vec![5; 8])));
    app.deliver_plugin();
    assert_eq!(app.update(|| result.get()), Some(ok(&[5; 8])));
    assert_eq!(wiped_by(|| app.update(|| sc.dispose())), 8);
}

#[test]
fn debug_output_never_shows_a_payload() {
    // Never the bytes; a length only for a value that knows it is not sensitive.
    for sensitive in [false, true] {
        let m = call(3, "test.echo", 2, sensitive, b"hunter2");
        let p = Payload::new(b"hunter2".to_vec(), sensitive);
        let mut w = if sensitive {
            Writer::sensitive()
        } else {
            Writer::new()
        };
        w.str("hunter2");
        let shown = [
            format!("{m:?}"),
            format!("{p:?}"),
            format!("{:?}", Ok::<_, PluginError>(p.clone())),
            format!("{w:?}"),
        ];
        assert!(
            shown[0].contains("test.echo") && shown[0].contains("method: 2"),
            "{}",
            shown[0]
        );
        let bytes = format!("{:?}", b"hunter2".to_vec());
        for shown in &shown {
            assert!(
                !shown.contains("hunter2") && !shown.contains("104"),
                "{shown}"
            );
            assert!(!shown.contains(&bytes[1..bytes.len() - 1]), "{shown}");
            assert_eq!(shown.contains("len"), !sensitive, "{shown}");
            assert!(
                shown.contains(&format!("sensitive: {sensitive}")),
                "{shown}"
            );
        }
    }
}

#[test]
fn answer_replies_through_the_normal_path() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer("test.echo", |method, payload| {
        if method == 0 {
            return Err(PluginError::UnknownMethod);
        }
        Ok(payload.iter().map(|b| b * 2).collect())
    });
    let seen = seen();
    let (s, s0) = (record(&seen), record(&seen));
    app.update(|| {
        ECHO.call(1, vec![1, 2], s);
        ECHO.call(0, vec![], s0);
    });
    assert!(seen.borrow().is_empty(), "delivered later, as any reply");
    assert_eq!(native.take().len(), 2, "answered calls are recorded too");
    assert!(app.deliver_plugin());
    assert_eq!(
        *seen.borrow(),
        [ok(&[2, 4]), Err(PluginError::UnknownMethod)]
    );
    // Other channels are not answered.
    let s = record(&seen);
    app.update(|| SECRET.call(1, vec![], s));
    assert!(!app.deliver_plugin());
    // From another thread too.
    let blocking = app.update(|| ECHO.blocking());
    let caller = thread::spawn(move || blocking.call(1, vec![3], Duration::from_secs(30)));
    assert_eq!(caller.join().expect("returns"), ok(&[6]));
}

#[test]
fn a_frame_delivers_replies() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let seen = seen();
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![], s));
    bridge.reply(1, Ok(vec![1]));
    app.set_viewport(10, 10, 1.0);
    let _ = app.frame(0);
    assert_eq!(*seen.borrow(), [ok(&[1])]);
}

#[test]
fn a_call_or_listener_made_by_a_handler_outlives_that_handler_call() {
    // A handler's call scope goes at once (it made nothing) or at the next call: a call and a
    // listener belong to the scope the handler was made in instead, as `after` timers do.
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let seen = seen();
    let s = record(&seen);
    let element = scope(&mut app);
    let heard = Rc::new(Cell::new(0));
    let h = Rc::clone(&heard);
    let mut handler = app.update(|| element.run(CallScopes::new));
    app.update(|| {
        handler.run(|| {
            ECHO.call(1, vec![], s);
            ECHO.listen(move |_, _| h.set(h.get() + 1));
        });
        handler.run(|| {});
    });
    assert_eq!(native.take().len(), 2, "a call and a listen, no cancel");
    assert!(bridge.reply(1, Ok(vec![1])));
    assert!(bridge.event("test.echo", 1, vec![]));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [ok(&[1])]);
    assert_eq!(heard.get(), 1);
    // They end with the handler's own scope.
    let s = record(&seen);
    app.update(|| {
        handler.run(|| {
            ECHO.call(1, vec![], s);
        })
    });
    native.take();
    app.update(|| element.dispose());
    assert!(matches!(
        native.take()[..],
        [Outgoing::Cancel { id: 2, .. }, Outgoing::Unlisten { .. }]
            | [Outgoing::Unlisten { .. }, Outgoing::Cancel { id: 2, .. }]
    ));
    drop(handler);
}

#[test]
fn sensitive_replies_are_wiped_wherever_they_drop() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();

    // In a callback that panics.
    app.update(|| {
        SECRET.call(1, vec![], |r| {
            let _kept = r;
            panic!("the callback fails");
        });
    });
    assert!(bridge.reply(1, Ok(vec![1; 4])));
    let wiped = wiped_by(|| {
        let failed =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.deliver_plugin()));
        assert!(failed.is_err(), "the panic propagates");
    });
    assert_eq!(wiped, 4);

    // Kept by a callback, then dropped: a clone too.
    let seen = seen();
    let s = record(&seen);
    app.update(|| SECRET.call(1, vec![], s));
    assert!(bridge.reply(2, Ok(vec![2; 3])));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 0, "kept");
    let copy = seen.borrow()[0].clone();
    assert_eq!(copy.as_ref().map(|p| p.is_sensitive()), Ok(true));
    assert_eq!(wiped_by(|| drop(copy)), 3, "the clone");
    assert_eq!(wiped_by(|| seen.borrow_mut().clear()), 3, "the original");
    // `into_vec` hands the buffer on unwiped, in the wrapper that wipes it.
    let kept = Payload::new(vec![9; 2], true);
    let mut bytes = Zeroizing::new(Vec::new());
    assert_eq!(wiped_by(|| bytes = kept.into_vec()), 0);
    assert_eq!(*bytes, [9, 9]);

    // A `call_signal` made by a handler: the call and the value end with that handler call.
    let element = scope(&mut app);
    let mut handler = app.update(|| element.run(CallScopes::new));
    let result = app.update(|| handler.run(|| SECRET.call_signal(1, vec![])).expect("ran"));
    assert!(bridge.reply(3, Ok(vec![3; 8])));
    app.deliver_plugin();
    assert_eq!(app.update(|| result.get()), Some(ok(&[3; 8])));
    assert_eq!(
        wiped_by(|| drop(app.update(|| result.get()))),
        8,
        "a value read out"
    );
    assert_eq!(
        wiped_by(|| {
            app.update(|| handler.run(|| {}));
        }),
        8,
        "the next call"
    );
    // Still pending at the next handler call: cancelled, and its late reply is wiped.
    native.take();
    app.update(|| {
        handler.run(|| {
            let _pending = SECRET.call_signal(1, vec![]);
        })
    });
    app.update(|| handler.run(|| {}));
    assert_eq!(
        native.take().last(),
        Some(&Outgoing::Cancel {
            id: 4,
            channel: "test.secret"
        })
    );
    assert_eq!(wiped_by(|| assert!(!bridge.reply(4, Ok(vec![4; 5])))), 5);
    drop(handler);

    // A blocking caller's result.
    native.answer("test.secret", |_, _| Ok(vec![7; 5]));
    let blocking = app.update(|| SECRET.blocking());
    let caller = thread::spawn(move || {
        let r = blocking.call(1, vec![], Duration::from_secs(30));
        assert_eq!(r, ok(&[7; 5]));
        wiped_by(|| drop(r))
    });
    assert_eq!(caller.join().expect("returns"), 5);

    // Still held when the app goes: a top-level `call_signal`, which no scope ends.
    let result = app.update(|| SECRET.call_signal(1, vec![]));
    app.deliver_plugin();
    assert_eq!(app.update(|| result.get()), Some(ok(&[7; 5])));
    assert_eq!(wiped_by(|| drop(app)), 5);
}

#[test]
fn replacing_the_native_side_ends_its_calls_with_host_gone() {
    let mut app = app();
    let old = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let seen = seen();
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![], s));
    let blocking = app.update(|| ECHO.blocking());
    let caller = thread::spawn(move || blocking.call(2, vec![], Duration::from_secs(30)));
    while !old
        .take()
        .iter()
        .any(|m| matches!(m, Outgoing::Call { method: 2, .. }))
    {
        thread::yield_now();
    }
    let new = TestNative::install(&mut app);
    assert_eq!(caller.join().expect("woken"), Err(PluginError::HostGone));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [Err(PluginError::HostGone)]);
    assert!(!bridge.reply(1, Ok(vec![1])), "the old side's late reply");
    assert_eq!(new.take(), [], "the new side never heard of them");
    // The new side carries new calls.
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![], s));
    assert!(matches!(new.take()[..], [Outgoing::Call { id: 3, .. }]));
}

#[test]
fn a_callback_may_cancel_a_call_whose_reply_waits_in_the_same_delivery() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let second: Rc<RefCell<Option<CallHandle>>> = Rc::default();
    let ran = Rc::new(Cell::new(false));
    let (sc, r) = (Rc::clone(&second), Rc::clone(&ran));
    app.update(|| {
        SECRET.call(1, vec![], move |_| {
            if let Some(h) = sc.borrow_mut().take() {
                h.cancel();
            }
        });
        *second.borrow_mut() = Some(SECRET.call(1, vec![], move |_| r.set(true)));
    });
    assert!(bridge.reply(1, Ok(vec![])));
    assert!(bridge.reply(2, Ok(vec![5; 6])));
    assert_eq!(
        wiped_by(|| assert!(app.deliver_plugin())),
        6,
        "its reply is wiped"
    );
    assert!(!ran.get(), "the cancelled callback never ran");
}

#[test]
fn a_callback_may_make_another_call() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer("test.echo", |method, _| Ok(vec![method as u8]));
    let seen = seen();
    let inner = Rc::clone(&seen);
    app.update(|| {
        ECHO.call(1, vec![], move |r| {
            inner.borrow_mut().push(r);
            let s = record(&inner);
            ECHO.call(2, vec![], s);
        });
    });
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [ok(&[1])], "the nested reply waits");
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [ok(&[1]), ok(&[2])]);
}

#[test]
fn a_listener_may_end_its_own_scope() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let own: Rc<Cell<Option<Scope>>> = Rc::default();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let sc = scope(&mut app);
    own.set(Some(sc));
    let (o, h) = (Rc::clone(&own), Rc::clone(&heard));
    app.update(|| {
        sc.run(|| {
            SECRET.listen(move |e, _| {
                h.borrow_mut().push(e);
                if let Some(sc) = o.take() {
                    sc.dispose();
                }
            });
        });
    });
    native.take();
    assert!(bridge.event("test.secret", 1, vec![1; 2]));
    assert!(bridge.event("test.secret", 2, vec![1; 2]));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 4, "both wiped");
    assert_eq!(*heard.borrow(), [1], "nothing after it left");
    assert_eq!(
        native.take(),
        [Outgoing::Unlisten {
            channel: "test.secret"
        }]
    );
}

#[test]
fn a_listener_hears_only_events_from_after_it_started() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let log = Rc::new(RefCell::new(Vec::new()));
    let (la, lb) = (Rc::clone(&log), Rc::clone(&log));
    let added = Rc::new(Cell::new(false));
    app.update(|| {
        ECHO.listen(move |e, _| {
            la.borrow_mut().push(("a", e));
            if !added.replace(true) {
                // Added during a delivery: not for this delivery's events.
                let lb = Rc::clone(&lb);
                ECHO.listen(move |e, _| lb.borrow_mut().push(("b", e)));
            }
        });
    });
    assert!(bridge.event("test.echo", 1, vec![]));
    assert!(bridge.event("test.echo", 2, vec![]));
    app.deliver_plugin();
    assert_eq!(*log.borrow(), [("a", 1), ("a", 2)]);
    // Queued before a listener was added outside a delivery: not for it either.
    assert!(bridge.event("test.echo", 3, vec![]));
    let lc = Rc::clone(&log);
    app.update(|| ECHO.listen(move |e, _| lc.borrow_mut().push(("c", e))));
    assert!(bridge.event("test.echo", 4, vec![]));
    log.borrow_mut().clear();
    app.deliver_plugin();
    assert_eq!(
        *log.borrow(),
        [("a", 3), ("b", 3), ("a", 4), ("b", 4), ("c", 4)]
    );
}

#[test]
fn a_listener_hears_only_events_within_its_own_limit() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let small = Channel::plain("test.echo").max_message(2);
    let log = Rc::new(RefCell::new(Vec::new()));
    let (ls, lb) = (Rc::clone(&log), Rc::clone(&log));
    app.update(|| {
        small.listen(move |_, p| ls.borrow_mut().push(("small", p.len())));
        ECHO.listen(move |_, p| lb.borrow_mut().push(("big", p.len())));
    });
    assert!(bridge.event("test.echo", 1, vec![0; 3]));
    assert!(bridge.event("test.echo", 1, vec![0; 2]));
    app.deliver_plugin();
    assert_eq!(*log.borrow(), [("big", 3), ("small", 2), ("big", 2)]);
}

/// A real app whose root view's build runs `build` (before any host could set a native side).
fn app_building(build: impl FnOnce() + 'static) -> App {
    let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
    App::new(TextPainter::new(font), move || {
        build();
        |cx: &mut BuildCx| cx.element()
    })
}

#[test]
fn a_call_made_before_the_native_side_is_set_is_sent_when_it_arrives() {
    let seen = seen();
    let s = record(&seen);
    let mut app = app_building(move || {
        ECHO.listen(|_, _| {});
        ECHO.call(1, vec![1], s);
    });
    let s = record(&seen);
    app.update(|| ECHO.call(2, vec![2], s));
    assert!(app.plugin_work_pending(), "held calls wait");
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    // The replayed `Listen` first, then the held calls in call order, with their ids.
    assert_eq!(
        native.take(),
        [
            Outgoing::Listen {
                channel: "test.echo"
            },
            call(1, "test.echo", 1, false, &[1]),
            call(2, "test.echo", 2, false, &[2]),
        ]
    );
    assert!(!app.plugin_work_pending(), "nothing held any more");
    assert!(bridge.reply(2, Ok(vec![20])));
    assert!(bridge.reply(1, Ok(vec![10])));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [ok(&[20]), ok(&[10])]);
}

#[test]
fn a_held_call_cancelled_before_the_native_side_is_set_is_never_sent() {
    let mut app = app();
    let bridge = app.plugin_bridge();
    let ran = Rc::new(Cell::new(0));
    let (r1, r2, r3) = (Rc::clone(&ran), Rc::clone(&ran), Rc::clone(&ran));
    let sc = scope(&mut app);
    app.update(|| sc.run(|| ECHO.call(1, vec![], move |_| r1.set(r1.get() + 1))));
    let handle = app.update(|| ECHO.call(2, vec![], move |_| r2.set(r2.get() + 1)));
    app.update(|| ECHO.call(3, vec![], move |_| r3.set(r3.get() + 1)));
    app.update(|| {
        sc.dispose();
        handle.cancel();
    });
    let native = TestNative::install(&mut app);
    assert_eq!(
        native.take(),
        [call(3, "test.echo", 3, false, &[])],
        "no Cancel either"
    );
    assert!(
        !bridge.reply(1, Ok(vec![])),
        "a cancelled id was never pending"
    );
    assert!(bridge.reply(3, Ok(vec![])));
    assert!(app.deliver_plugin());
    assert_eq!(ran.get(), 1, "only the call that was sent");
}

#[test]
fn held_calls_are_answered_missing_by_a_delivery_with_no_native_side() {
    let mut app = app();
    let seen = seen();
    let (s1, s2) = (record(&seen), record(&seen));
    app.update(|| {
        ECHO.call(1, vec![], s1);
        ECHO.call(2, vec![], s2);
    });
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(
        *seen.borrow(),
        [Err(PluginError::Missing), Err(PluginError::Missing)]
    );
    assert!(!app.plugin_work_pending());
    let native = TestNative::install(&mut app);
    assert_eq!(native.take(), [], "nothing left to send");
    // A frame delivers the same way.
    let mut app = self::app();
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![], s));
    app.set_viewport(10, 10, 1.0);
    let _ = app.frame(0);
    assert_eq!(seen.borrow().len(), 3);
    assert_eq!(seen.borrow()[2], Err(PluginError::Missing));
}

#[test]
fn more_than_256_held_calls_are_answered_missing() {
    assert_eq!(MAX_HELD_CALLS, 256);
    let mut app = app();
    let answers = Rc::new(RefCell::new(Vec::new()));
    app.update(|| {
        for i in 0..=MAX_HELD_CALLS {
            let a = Rc::clone(&answers);
            ECHO.call(1, vec![], move |r| a.borrow_mut().push((i, r)));
        }
    });
    let native = TestNative::install(&mut app);
    let sent = native.take();
    assert_eq!(sent.len(), MAX_HELD_CALLS);
    assert!(matches!(sent.last(), Some(Outgoing::Call { id: 256, .. })));
    assert!(app.deliver_plugin());
    assert_eq!(
        *answers.borrow(),
        [(MAX_HELD_CALLS, Err(PluginError::Missing))],
        "only the one past the limit"
    );
}

#[test]
fn held_sensitive_payloads_are_wiped_when_not_sent() {
    // Cancelled.
    let mut app = app();
    let sc = scope(&mut app);
    app.update(|| sc.run(|| SECRET.call(1, vec![1; 3], |_| {})));
    assert_eq!(wiped_by(|| app.update(|| sc.dispose())), 3);
    // Answered `Missing`.
    app.update(|| SECRET.call(1, vec![1; 4], |_| {}));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 4);
    // Closed: ended with `HostGone`.
    let mut app = self::app();
    let seen = seen();
    let s = record(&seen);
    app.update(|| SECRET.call(1, vec![1; 5], s));
    assert_eq!(wiped_by(|| app.plugin_bridge().close()), 5);
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [Err(PluginError::HostGone)]);
    // The app dropped.
    let mut app = self::app();
    app.update(|| SECRET.call(1, vec![1; 6], |_| {}));
    assert_eq!(wiped_by(|| drop(app)), 6);
    // Sent at last: the message is the native side's, wiped as it drops.
    let mut app = self::app();
    app.update(|| SECRET.call(1, vec![1; 7], |_| {}));
    let native = TestNative::install(&mut app);
    assert_eq!(wiped_by(|| drop(native.take())), 7);
}

/// A native side that records calls and panics on the call with method `panic_on`.
struct Flaky {
    calls: std::sync::Mutex<Vec<u64>>,
    panic_on: u32,
}

impl NativeSide for Flaky {
    fn send(&self, message: Outgoing) {
        if let Outgoing::Call { id, method, .. } = message {
            self.calls.lock().expect("not poisoned").push(id);
            assert_ne!(method, self.panic_on, "the native side fails");
        }
    }
}

#[test]
fn a_native_side_panicking_while_held_calls_are_sent_ends_the_unsent_ones() {
    let mut app = app();
    let seen = seen();
    for method in 1..=3 {
        let s = record(&seen);
        app.update(|| SECRET.call(method, vec![method as u8; 4], s));
    }
    let flaky = Arc::new(Flaky {
        calls: std::sync::Mutex::default(),
        panic_on: 2,
    });
    let bridge = app.plugin_bridge();
    let wiped = wiped_by(|| {
        let set = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            bridge.set_native(Arc::clone(&flaky) as Arc<dyn NativeSide>);
        }));
        assert!(set.is_err(), "the panic propagates");
    });
    assert_eq!(*flaky.calls.lock().expect("not poisoned"), [1, 2]);
    // Both messages the native side dropped (the one it took, the one it panicked on) and the
    // unsent third payload are wiped.
    assert_eq!(wiped, 3 * 4);
    assert!(
        bridge.reply(1, Ok(vec![1])),
        "the call that went out is pending"
    );
    assert!(app.deliver_plugin());
    assert_eq!(
        *seen.borrow(),
        [
            Err(PluginError::HostGone),
            Err(PluginError::HostGone),
            ok(&[1])
        ]
    );
}

#[cfg(debug_assertions)]
#[test]
fn set_native_off_the_ui_thread_panics_in_debug() {
    let app = app();
    let bridge = app.plugin_bridge();
    let flaky: Arc<dyn NativeSide> = Arc::new(Flaky {
        calls: std::sync::Mutex::default(),
        panic_on: 0,
    });
    let set = thread::spawn(move || bridge.set_native(flaky)).join();
    let message = set
        .expect_err("asserted")
        .downcast::<String>()
        .expect("text");
    assert!(message.contains("UI thread"), "{message}");
}

/// A plugin from outside fills the message, so what an app prints of the error says its length only.
#[test]
fn an_errors_debug_prints_no_message() {
    let error = PluginError::Plugin {
        code: 7,
        message: "hunter2".to_owned(),
    };
    assert_eq!(format!("{error:?}"), "Plugin { code: 7, message_len: 7 }");
    assert_eq!(format!("{:?}", PluginError::Busy), "Busy");
}
