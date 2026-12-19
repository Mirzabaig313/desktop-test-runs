//! The UI channel, driven through a real [`App`]: order, exactly once, the plain-thread use,
//! a sender that outlives its receiver or the app, panics, what `Debug` shows, the receiver's
//! owner and call scopes, and a focus request made in `on_value`.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::Duration;

use framebind_layout::{Dimension, Direction, LayoutStyle};
use framebind_render::color::Rgba;
use framebind_text::{EditBuffer, Font, TextPainter, TextStyle};

use super::{UI_CHANNEL_CAPACITY, UiSendError, UiSender, ui_channel};
use crate::plugin::{Channel, TestNative};
use crate::test_support::Bomb;
use crate::{
    App, BuildCx, Capitalize, EditColors, ElementId, EnterAction, FocusHandle, InputConfig,
    InputKind, PlatformRequest, PointerEvent, PointerPhase, Scope, Signal, TextInputConfig,
    create_scope, effect, signal,
};

mod drops;
mod pool;
mod spawn;
mod wake;

const FONT: &[u8] =
    include_bytes!("../../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

/// A guard against a hang only; no test waits on it.
const WAIT: Duration = Duration::from_secs(10);

const ECHO: Channel = Channel::new("test.echo");

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// An app whose root view runs `make` (in the view scope) and draws one empty element. The
/// first frame, at time 0, is drawn.
fn app_with<T: 'static>(make: impl FnOnce() -> T + 'static) -> (App, T) {
    let slot = Rc::new(RefCell::new(None));
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        *s.borrow_mut() = Some(make());
        |cx: &mut BuildCx| cx.element()
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let made = slot.borrow_mut().take().expect("built");
    (app, made)
}

type Seen<T> = Rc<RefCell<Vec<T>>>;

/// A sender and the values its receiver saw.
type Recorder<T> = (UiSender<T>, Seen<T>);

/// A channel whose values are recorded in order, made in the current scope.
fn recorder<T: Send + 'static>() -> Recorder<T> {
    let seen: Seen<T> = Rc::default();
    let s = seen.clone();
    (ui_channel(move |v| s.borrow_mut().push(v)), seen)
}

/// A recorder made in a scope of its own, which the test may dispose.
fn scoped_recorder<T: Send + 'static>() -> (Scope, UiSender<T>, Seen<T>) {
    let scope = create_scope(Scope::current());
    let (tx, seen) = scope.run(recorder);
    (scope, tx, seen)
}

/// Runs `f` on a new thread and waits for it to end.
fn on_a_thread<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    thread::spawn(f).join().expect("the thread ends")
}

#[test]
fn values_from_one_sender_arrive_in_order() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    on_a_thread(move || (0..100).for_each(|n| tx.send(n).unwrap()));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), (0..100).collect::<Vec<_>>());
}

#[test]
fn several_senders_each_keep_their_order() {
    let (mut app, (tx, seen)) = app_with(recorder::<(usize, u32)>);
    let start = Arc::new(Barrier::new(4));
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let (tx, start) = (tx.clone(), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                (0..50).for_each(|n| tx.send((t, n)).unwrap());
            })
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    assert!(app.deliver_plugin());
    let seen = seen.borrow();
    assert_eq!(seen.len(), 200, "each value once");
    for t in 0..4 {
        let mine: Vec<u32> = seen.iter().filter(|v| v.0 == t).map(|v| v.1).collect();
        assert_eq!(
            mine,
            (0..50).collect::<Vec<_>>(),
            "thread {t}'s values in order"
        );
    }
}

#[test]
fn a_worker_that_owns_no_scope_sends_from_a_plain_thread() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    let (commands, inbox) = mpsc::sync_channel::<u32>(8);
    let (sent, was_sent) = mpsc::channel();
    let worker = thread::spawn(move || {
        for command in inbox {
            tx.send(command * 10).unwrap();
            sent.send(()).unwrap();
        }
    });
    for command in 1..=3 {
        commands.send(command).unwrap();
        was_sent.recv_timeout(WAIT).expect("the worker answers");
        assert!(app.deliver_plugin());
    }
    assert_eq!(*seen.borrow(), [10, 20, 30]);
    drop(commands);
    worker
        .join()
        .expect("the worker ends with its command channel");
}

#[test]
fn a_value_waits_for_a_delivery() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    assert!(!app.plugin_work_pending());
    on_a_thread(move || tx.send(7).unwrap());
    assert!(seen.borrow().is_empty(), "never inside `send`");
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [7]);
    assert!(!app.plugin_work_pending());
}

#[test]
fn a_send_from_the_ui_thread_waits_for_the_next_delivery() {
    let (mut app, (tx, seen)) = app_with(|| {
        let again: Rc<RefCell<Option<UiSender<u32>>>> = Rc::default();
        let seen: Seen<u32> = Rc::default();
        let (a, s) = (again.clone(), seen.clone());
        let tx = ui_channel(move |v: u32| {
            s.borrow_mut().push(v);
            if v == 1 {
                a.borrow().as_ref().unwrap().send(2).unwrap();
            }
        });
        *again.borrow_mut() = Some(tx.clone());
        (tx, seen)
    });
    tx.send(1).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [1], "the second waits");
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [1, 2]);
}

#[test]
fn a_send_after_the_scope_ends_is_closed_and_returns_the_value() {
    let (mut app, (scope, tx, seen)) = app_with(scoped_recorder::<Vec<u8>>);
    assert!(!tx.is_closed());
    app.update(|| scope.dispose());
    let probe = tx.clone();
    let back = on_a_thread(move || tx.send(b"secret".to_vec()));
    let Err(UiSendError::Closed(value)) = back else {
        panic!("a closed send hands the value back");
    };
    assert_eq!(value, b"secret");
    assert!(probe.is_closed());
    assert!(!app.deliver_plugin());
    assert!(seen.borrow().is_empty());
}

#[test]
fn a_send_after_the_app_is_gone_is_closed_and_returns_the_value() {
    let (app, (tx, _seen)) = app_with(recorder::<Vec<u8>>);
    drop(app);
    let probe = tx.clone();
    let back = on_a_thread(move || tx.send(vec![1, 2, 3]));
    let Err(UiSendError::Closed(value)) = back else {
        panic!("a send after the app hands the value back");
    };
    assert_eq!(value, [1, 2, 3]);
    assert!(probe.is_closed());
    // It held a `Weak` only.
    drop(probe);
}

#[test]
fn values_for_an_ended_scope_are_dropped_and_nothing_waits_after() {
    let (mut app, (scope, tx, seen)) = app_with(scoped_recorder::<u32>);
    on_a_thread(move || {
        tx.send(1).unwrap();
        tx.send(2).unwrap();
    });
    app.update(|| scope.dispose());
    assert!(!app.deliver_plugin(), "nothing ran");
    assert!(seen.borrow().is_empty());
    assert!(
        !app.plugin_work_pending(),
        "nothing waits after the values dropped"
    );
}

#[test]
fn a_panicking_on_value_does_not_stop_the_others() {
    let mirror = Rc::new(Cell::new(0));
    let m = mirror.clone();
    let (mut app, tx) = app_with(move || {
        let value = signal(0);
        effect(move || m.set(value.get()));
        ui_channel(move |v: u32| {
            assert!(v != 0, "the first value panics");
            value.set(v);
        })
    });
    tx.send(0).unwrap();
    tx.send(5).unwrap();
    let ran = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    assert!(ran.is_err(), "the first panic is re-raised");
    assert_eq!(
        mirror.get(),
        5,
        "the second value ran and its write was flushed"
    );
    assert!(!app.plugin_work_pending());
}

#[test]
fn plugin_replies_run_before_values() {
    let log: Rc<RefCell<Vec<&str>>> = Rc::default();
    let l = log.clone();
    let (mut app, tx) = app_with(move || ui_channel(move |_: u8| l.borrow_mut().push("value")));
    let _native = TestNative::install(&mut app);
    let l = log.clone();
    app.update(|| ECHO.call(7, vec![], move |_| l.borrow_mut().push("reply")));
    // The value is sent first: the order is the delivery's, not arrival's.
    tx.send(1).unwrap();
    assert!(app.plugin_bridge().reply(1, Ok(vec![])));
    assert!(app.deliver_plugin());
    assert_eq!(*log.borrow(), ["reply", "value"]);
}

#[test]
fn a_reply_panic_wins_over_a_value_panic_whose_payload_panics_on_drop() {
    let (mut app, tx) = app_with(|| ui_channel(|_: u8| std::panic::panic_any(Bomb::new())));
    let _native = TestNative::install(&mut app);
    app.update(|| ECHO.call(7, vec![], |_| panic!("the reply panics")));
    tx.send(1).unwrap();
    assert!(app.plugin_bridge().reply(1, Ok(vec![])));
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("the reply's panic is re-raised");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the reply panics"));
}

#[test]
fn a_second_reply_panic_whose_payload_panics_on_drop_does_not_stop_the_delivery() {
    let log: Rc<RefCell<Vec<&str>>> = Rc::default();
    let l = log.clone();
    let (mut app, tx) = app_with(move || ui_channel(move |_: u8| l.borrow_mut().push("value")));
    let _native = TestNative::install(&mut app);
    let l = log.clone();
    app.update(|| {
        ECHO.call(7, vec![], |_| panic!("the first reply panics"));
        ECHO.call(7, vec![], |_| std::panic::panic_any(Bomb::new()));
        ECHO.call(7, vec![], move |_| l.borrow_mut().push("third reply"));
    });
    tx.send(1).unwrap();
    for id in 1..=3 {
        assert!(app.plugin_bridge().reply(id, Ok(vec![])));
    }
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("the first reply's panic is re-raised");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the first reply panics")
    );
    assert_eq!(
        *log.borrow(),
        ["third reply", "value"],
        "the reply after them and the value ran in the same delivery"
    );
    assert!(!app.plugin_work_pending());
}

#[test]
fn a_second_listener_panic_whose_payload_panics_on_drop_does_not_stop_the_delivery() {
    let log: Rc<RefCell<Vec<&str>>> = Rc::default();
    let l = log.clone();
    let (mut app, tx) = app_with(move || ui_channel(move |_: u8| l.borrow_mut().push("value")));
    let _native = TestNative::install(&mut app);
    let l = log.clone();
    app.update(|| {
        ECHO.listen(|_, _| panic!("the first listener panics"));
        ECHO.listen(|_, _| std::panic::panic_any(Bomb::new()));
        ECHO.listen(move |_, _| l.borrow_mut().push("third listener"));
    });
    assert!(app.plugin_bridge().event("test.echo", 1, vec![]));
    tx.send(1).unwrap();
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("the first listener's panic is re-raised");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the first listener panics")
    );
    assert_eq!(
        *log.borrow(),
        ["third listener", "value"],
        "the listener after them and the value ran in the same delivery"
    );
}

/// An app whose channel's values write a signal that an effect reads: the effect panics with
/// `panic_any(make_effect_panic())` whenever the value is not 0; the value 1 panics in
/// `on_value` too, after the write, with `make_value_panic()`.
fn app_whose_value_and_effect_panic<V, E>(
    make_value_panic: fn() -> V,
    make_effect_panic: fn() -> E,
) -> (App, UiSender<u8>)
where
    V: Send + 'static,
    E: Send + 'static,
{
    app_with(move || {
        let written = signal(0u8);
        effect(move || {
            if written.get() != 0 {
                std::panic::panic_any(make_effect_panic());
            }
        });
        ui_channel(move |v: u8| {
            written.set(v);
            if v == 1 {
                std::panic::panic_any(make_value_panic());
            }
        })
    })
}

#[test]
fn a_value_panic_wins_over_a_later_panic_of_an_effect_in_the_same_flush() {
    let (mut app, tx) = app_whose_value_and_effect_panic(|| "the value panics", || "the effect");
    tx.send(1).unwrap();
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("a panic is re-raised");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the value panics"),
        "the first panic in time"
    );
}

#[test]
fn a_value_panic_whose_payload_panics_on_drop_survives_an_effect_panic_in_the_flush() {
    let (mut app, tx) = app_whose_value_and_effect_panic(Bomb::new, || "the effect panics");
    tx.send(1).unwrap();
    // Dropped during the flush's unwind, the payload would panic while panicking: an abort.
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("a panic is re-raised");
    assert!(payload.is::<Bomb>(), "the value's panic, the first");
    // Its drop panics by design; the test has seen what it needs.
    std::mem::forget(payload);
}

#[test]
fn a_value_panic_wins_over_an_effect_panic_whose_payload_panics_on_drop() {
    let (mut app, tx) = app_whose_value_and_effect_panic(|| "the value panics", Bomb::new);
    tx.send(1).unwrap();
    // The effect's payload is the later one: dropped by a plain drop, its panic would unwind
    // in place of the value's.
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("a panic is re-raised");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the value panics"),
        "the value's panic, the first"
    );
}

#[test]
fn queued_values_and_a_wake_hook_whose_drops_panic_with_bombs_drop_with_the_app() {
    let (mut app, tx) = app_with(|| ui_channel(|_: Bomb| {}));
    let held = Bomb::nested();
    app.set_wake(Arc::new(move || {
        let _ = &held;
    }));
    for _ in 0..2 {
        assert!(tx.send(Bomb::nested()).is_ok());
    }
    // Each drop panics with a payload that panics again when dropped: the second value's and
    // the hook's, dropped by a plain drop while the first is kept, would abort the process.
    let dropped = catch_unwind(AssertUnwindSafe(move || drop(app)));
    let payload = dropped.expect_err("the first panic is re-raised");
    assert!(payload.is::<Bomb>(), "the first value's panic");
    // Its drop panics by design.
    std::mem::forget(payload);
}

#[test]
fn debug_shows_no_value() {
    let (_app, (tx, _seen)) = app_with(recorder::<Vec<u8>>);
    assert_eq!(format!("{tx:?}"), "UiSender { id: 1 }");
    let closed = UiSendError::Closed(b"secret".to_vec());
    assert_eq!(format!("{closed:?}"), "Closed(..)");
    let full = UiSendError::Full(b"secret".to_vec());
    assert_eq!(format!("{full:?}"), "Full(..)");
}

// A sender crosses threads and is cloned per worker: checked at compile time.
const _: fn() = || {
    fn send_sync<S: Send + Sync>() {}
    fn cloneable<C: Clone>() {}
    struct NotClone;
    send_sync::<UiSender<Vec<u8>>>();
    // A value that is not `Sync`: the sender only moves values in.
    send_sync::<UiSender<Cell<u8>>>();
    send_sync::<UiSendError<Vec<u8>>>();
    // No `T: Clone` bound.
    cloneable::<UiSender<NotClone>>();
};

/// The checks are the `const` above; this names them among the tests.
#[test]
fn ui_sender_is_send_and_sync() {}

#[test]
fn a_value_sent_in_the_build_waits_for_the_first_delivery() {
    let seen: Seen<u32> = Rc::default();
    let s = seen.clone();
    let mut app = App::new(painter(), move || {
        let tx = ui_channel(move |v| s.borrow_mut().push(v));
        tx.send(3).unwrap();
        |cx: &mut BuildCx| cx.element()
    });
    assert!(seen.borrow().is_empty());
    assert!(app.plugin_work_pending());
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    assert_eq!(*seen.borrow(), [3], "the first frame delivers it");
    assert!(!app.plugin_work_pending());
}

#[test]
fn a_value_sent_in_the_background_runs_once() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    app.set_foreground(false);
    on_a_thread(move || tx.send(4).unwrap());
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin(), "a delivery runs it, surface or not");
    app.set_foreground(true);
    assert!(!app.deliver_plugin(), "and only once");
    assert_eq!(*seen.borrow(), [4]);
}

#[test]
fn a_live_channel_at_rest_asks_for_nothing() {
    let (mut app, _channel) = app_with(recorder::<u32>);
    for n in 1..=10 {
        assert!(app.frame(n * 16_000_000).is_none(), "no frame at rest");
    }
    assert_eq!(app.next_deadline_ns(), None);
    assert!(!app.plugin_work_pending());
    assert!(!app.deliver_plugin());
}

#[test]
fn a_channel_made_in_on_value_gets_its_value_at_the_next_delivery() {
    let inner: Seen<u32> = Rc::default();
    let i = inner.clone();
    let (mut app, tx) = app_with(move || {
        ui_channel(move |v: u32| {
            let i = i.clone();
            let made = ui_channel(move |v| i.borrow_mut().push(v));
            made.send(v).unwrap();
        })
    });
    tx.send(8).unwrap();
    assert!(app.deliver_plugin());
    assert!(
        inner.borrow().is_empty(),
        "not in the delivery that made it"
    );
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(*inner.borrow(), [8]);
}

fn sized(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// An app whose root is one 100 × 100 dp box that runs `on_tap` when tapped; painted once.
fn tappable_app(on_tap: impl FnMut() + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || sized(100.0, 100.0));
            cx.on_tap(e, on_tap);
            e
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    app
}

fn tap(app: &mut App) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 50.0, 50.0, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 50.0, 50.0, 0));
}

#[test]
fn a_channel_made_in_a_handler_outlives_the_next_call() {
    let made: Rc<RefCell<Option<Recorder<u32>>>> = Rc::default();
    let m = made.clone();
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app = tappable_app(move || {
        t.set(t.get() + 1);
        if m.borrow().is_none() {
            *m.borrow_mut() = Some(recorder());
        }
    });
    tap(&mut app);
    tap(&mut app);
    assert_eq!(taps.get(), 2, "both taps ran the handler");
    let (tx, seen) = made.borrow_mut().take().expect("made by the first tap");
    on_a_thread(move || tx.send(6).unwrap());
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [6]);
}

#[test]
fn what_on_value_makes_lives_until_its_next_run() {
    let (mut app, tx) = app_with(|| {
        ui_channel(|v: u32| {
            signal(v);
        })
    });
    tx.send(0).unwrap();
    assert!(app.deliver_plugin());
    let live = app.live_reactive_nodes();
    for v in 1..=10 {
        tx.send(v).unwrap();
        assert!(app.deliver_plugin());
        assert_eq!(
            app.live_reactive_nodes(),
            live,
            "value {v}: the last run's signal only"
        );
    }
}

#[test]
fn made_in_a_disposed_scope_the_sender_is_closed() {
    let (mut app, ()) = app_with(|| ());
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    let tx = app.update(move || {
        let scope = create_scope(None);
        scope.run(|| {
            scope.dispose();
            ui_channel(move |_: Vec<u8>| r.set(true))
        })
    });
    assert!(tx.is_closed());
    let Err(UiSendError::Closed(value)) = tx.send(b"secret".to_vec()) else {
        panic!("a send on a sender closed from the start hands the value back");
    };
    assert_eq!(value, b"secret");
    assert!(!app.plugin_work_pending());
    assert!(!app.deliver_plugin());
    assert!(!ran.get());
    // Nothing was registered: the next channel takes the first id.
    let next = app.update(|| ui_channel(|_: u8| {}));
    assert_eq!(format!("{next:?}"), "UiSender { id: 1 }");
}

/// The text configuration of a plain one-line field.
fn config() -> InputConfig {
    InputConfig {
        kind: InputKind::Text,
        action: EnterAction::Next,
        suggestions: true,
        capitalize: Capitalize::Sentences,
        read_only: false,
        copy_allowed: true,
    }
}

/// A 100 × 40 dp one-line field holding `text`, with no tap handler, bound to a new focus
/// handle.
fn bound_field(cx: &mut BuildCx, text: &str) -> (ElementId, FocusHandle) {
    const INK: Rgba = Rgba(20, 20, 20, 255);
    let buffer: Signal<EditBuffer> = signal(EditBuffer::new(text));
    let text = cx.text(String::new, || {
        (TextStyle::new(16.0).with_line_height(1.25), INK)
    });
    cx.bind_layout(text, || sized(100.0, 40.0));
    let editable = cx.editable(
        text,
        buffer,
        || false,
        || true,
        || EditColors {
            caret: INK,
            selection: INK,
            composing: INK,
        },
    );
    let config = TextInputConfig {
        editable,
        buffer,
        input_config: Box::new(config),
        on_action: None,
        on_menu: None,
    };
    cx.text_input(text, config);
    let handle = FocusHandle::new();
    cx.bind_focus_handle(text, &handle);
    (text, handle)
}

/// What the focus test reads: the channel, the two fields, the app's focus signal, and how
/// many times an effect reading the focus ran.
struct TwoFields {
    tx: UiSender<u8>,
    fields: [ElementId; 2],
    focus: Signal<Option<ElementId>>,
    focus_runs: Rc<Cell<usize>>,
}

/// Two fields in a column (the root), holding "a" and "bb" (so a `StartInput` names its field
/// by its length), and a channel whose value 1 focuses the first and any other value the
/// second.
fn two_fields_and_a_channel(cx: &mut BuildCx) -> (ElementId, TwoFields) {
    let (a, ha) = bound_field(cx, "a");
    let (b, hb) = bound_field(cx, "bb");
    let tx = ui_channel(move |v: u8| match v {
        1 => ha.focus(),
        _ => hb.focus(),
    });
    let column = cx.element();
    cx.bind_layout(column, || LayoutStyle {
        direction: Direction::Column,
        ..LayoutStyle::default()
    });
    cx.set_children(column, &[a, b]);
    let focus = cx.env().focus;
    let focus_runs = Rc::new(Cell::new(0));
    let runs = focus_runs.clone();
    effect(move || {
        focus.with(|_| ());
        runs.set(runs.get() + 1);
    });
    let made = TwoFields {
        tx,
        fields: [a, b],
        focus,
        focus_runs,
    };
    (column, made)
}

#[test]
fn a_focus_request_made_in_on_value_is_applied_in_the_same_delivery() {
    let out = Rc::new(RefCell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (root, made) = two_fields_and_a_channel(cx);
            *o.borrow_mut() = Some(made);
            root
        }
    });
    app.set_viewport(200, 200, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let TwoFields {
        tx,
        fields: [a, b],
        focus,
        focus_runs,
    } = out.borrow_mut().take().expect("built");
    app.take_requests();
    tx.send(2).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(
        app.update(|| focus.get_untracked()),
        Some(b),
        "applied in that delivery"
    );
    assert_eq!(
        started_lengths(&mut app),
        [2],
        "the keyboard starts for the second field"
    );
    let runs = focus_runs.get();
    // Two requests in one delivery, the last for the field that has the focus: one flush
    // applies only the last, so the focus never moves. A flush per value would move it away
    // and back, and start the keyboard twice.
    tx.send(1).unwrap();
    tx.send(2).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(app.update(|| focus.get_untracked()), Some(b));
    assert_eq!(focus_runs.get(), runs, "the focus did not move");
    assert_eq!(started_lengths(&mut app), [0usize; 0]);
    // Both values ran before the flush, and the last one wins.
    tx.send(2).unwrap();
    tx.send(1).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(app.update(|| focus.get_untracked()), Some(a));
    assert_eq!(focus_runs.get(), runs + 1, "it moved once");
    assert_eq!(
        started_lengths(&mut app),
        [1],
        "the keyboard starts once, for the first field"
    );
}

/// The field lengths of the `StartInput` requests the app made since the last call.
fn started_lengths(app: &mut App) -> Vec<usize> {
    let requests = app.take_requests();
    requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::StartInput { len_utf16, .. } => Some(*len_utf16),
            _ => None,
        })
        .collect()
}

#[test]
fn a_receivers_queue_is_full_at_capacity_and_frees_at_delivery() {
    let (mut app, (tx, seen)) = app_with(recorder::<Vec<u8>>);
    let filler = tx.clone();
    on_a_thread(move || {
        for _ in 0..UI_CHANNEL_CAPACITY {
            filler.send(vec![1]).unwrap();
        }
        let secret = b"secret".to_vec();
        let at = secret.as_ptr();
        let Err(UiSendError::Full(value)) = filler.send(secret) else {
            panic!("a send past the capacity is refused as full");
        };
        assert_eq!(value, b"secret", "the value is handed back");
        assert_eq!(value.as_ptr(), at, "the very same allocation, not a copy");
    });
    assert!(app.deliver_plugin());
    assert_eq!(
        seen.borrow().len(),
        UI_CHANNEL_CAPACITY,
        "the refused value was not queued"
    );
    tx.send(vec![2]).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(
        seen.borrow().last(),
        Some(&vec![2]),
        "the delivery freed the queue"
    );
}

#[test]
fn the_inbox_is_full_at_its_total() {
    let (mut app, channels) = app_with(|| (0..17).map(|_| recorder::<u8>()).collect::<Vec<_>>());
    for (tx, _) in &channels[..16] {
        for _ in 0..UI_CHANNEL_CAPACITY {
            tx.send(1).unwrap();
        }
    }
    let seventeenth = &channels[16].0;
    assert!(matches!(seventeenth.send(7), Err(UiSendError::Full(7))));
    assert!(app.deliver_plugin());
    seventeenth.send(7).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(*channels[16].1.borrow(), [7]);
}

#[test]
fn display_is_a_fixed_sentence() {
    let closed = UiSendError::Closed(b"secret".to_vec());
    assert_eq!(closed.to_string(), "the receiving scope or the app is gone");
    let full = UiSendError::Full(b"secret".to_vec());
    assert_eq!(
        full.to_string(),
        "the UI thread's queue for this receiver or for the app is full"
    );
    let error: Box<dyn std::error::Error> = Box::new(full);
    assert_eq!(
        error.to_string(),
        "the UI thread's queue for this receiver or for the app is full"
    );
}

/// The senders a test keeps.
type Senders = Rc<RefCell<Vec<UiSender<u8>>>>;

/// A channel whose every value makes a new channel, kept in the returned list; with `per_run`
/// each one is made inside a scope of its own below the run's.
fn channel_making_channels(per_run: bool) -> (UiSender<u8>, Senders) {
    let made: Senders = Rc::default();
    let m = made.clone();
    let tx = ui_channel(move |_: u8| {
        let inner = if per_run {
            create_scope(None).run(|| ui_channel(|_: u8| {}))
        } else {
            ui_channel(|_: u8| {})
        };
        m.borrow_mut().push(inner);
    });
    (tx, made)
}

#[test]
fn a_channel_made_per_value_piles_up_unless_tied_to_the_run() {
    let (mut app, [(piling, piled), (tied, kept)]) = app_with(|| {
        [
            channel_making_channels(false),
            channel_making_channels(true),
        ]
    });
    for v in 0..3 {
        piling.send(v).unwrap();
        tied.send(v).unwrap();
        assert!(app.deliver_plugin());
    }
    let open = |list: &Senders| {
        list.borrow()
            .iter()
            .map(|tx| !tx.is_closed())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        open(&piled),
        [true, true, true],
        "each lives with the receiver"
    );
    assert_eq!(
        open(&kept),
        [false, false, true],
        "each ends at the next run"
    );
}
