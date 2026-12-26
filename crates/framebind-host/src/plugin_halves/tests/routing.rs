//! Where each message goes: the half's pool, the plugin queue, or a `Missing` answer.

use std::time::Duration;

use framebind_core::App;
use framebind_core::plugin::Outgoing;
use framebind_text::TextPainter;

use super::*;
use crate::app_config::PlatformHalves;
use crate::plugin_halves::pool::PoolStep;

#[test]
fn a_call_reaches_its_half_on_a_plugin_thread() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(HALF, ECHO, &[1, 2]);
    let Seen::Call { method, thread, .. } = fake.next() else {
        panic!("a call first");
    };
    assert_eq!((method, thread.as_str()), (ECHO, "framebind-plugin"));
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&replies), [Ok(vec![1, 2])]);
    assert_eq!(host.log(), ["plugin_halves=1"]);
}

#[test]
fn a_reply_queues_a_ui_callback_and_one_wake() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(HALF, KEEP, &[]);
    fake.next();
    assert_eq!(host.wakes(), 0, "nothing waits yet");
    fake.take_kept().send(Ok(vec![9]));
    assert_eq!(
        host.halves().pool(HALF.name()).running(),
        0,
        "it left the table"
    );
    assert_eq!(
        host.wakes(),
        1,
        "asked on the replying thread, before `send` returns"
    );
    assert!(replies.borrow().is_empty(), "not before the delivery");
    assert!(host.core.deliver_plugin());
    assert_eq!(bytes(&replies), [Ok(vec![9])]);
}

#[test]
fn no_half_with_none_answers_missing_at_once() {
    let mut host = host(bare(), ShellPlugins::None);
    let replies = host.call(OTHER, 0, b"x");
    assert_eq!(host.wakes(), 1, "answered inside the call");
    assert!(host.core.deliver_plugin());
    assert_eq!(bytes(&replies), [Err(PluginError::Missing)]);
    let blocking = host.core.app_mut().update(|| OTHER.blocking());
    let result = thread::spawn(move || blocking.call(0, vec![1], WAIT).map(|p| p.to_vec()))
        .join()
        .expect("the caller ends");
    assert_eq!(
        result,
        Err(PluginError::Missing),
        "at once, not at the timeout"
    );
    assert!(host.log().is_empty(), "nothing registered, nothing to say");
}

#[test]
fn no_half_with_queue_reaches_the_plugin_queue() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::Queue);
    let queue = host.core.plugin_native();
    let _other = host.call(OTHER, 3, &[4]);
    let queued = queue.wait().expect("the call is queued");
    assert_eq!(
        crate::plugin_native::call_id(&queued),
        Some(1),
        "the other channel's call reached the queue"
    );
    let _own = host.call(HALF, ECHO, &[5]);
    assert!(matches!(fake.next(), Seen::Call { id: 2, .. }));
    queue.close();
}

#[test]
fn queue_mode_without_halves_sets_the_queue_itself() {
    let (recorded, log) = recording_log();
    let mut core = HostCore::new(FontCollection::single(font()), Arc::new(log), bare());
    assert!(core.halves.is_none(), "no router in front of the queue");
    let queue = core.plugin_native();
    core.app_mut().update(|| HALF.call(ECHO, vec![1], |_| {}));
    let queued = queue.wait().expect("the call is queued");
    assert_eq!(crate::plugin_native::call_id(&queued), Some(1));
    assert!(
        lines(&recorded).is_empty(),
        "no line: the sequence of before"
    );
}

#[test]
fn held_calls_go_through_the_router() {
    let (half, fake) = fake(HALF, 1);
    let replies = Replies::default();
    let sink = Rc::clone(&replies);
    let config = AppConfig::new(move || {
        let sink = Rc::clone(&sink);
        HALF.call(ECHO, vec![6], move |r| sink.borrow_mut().push(r));
        OTHER.call(0, vec![7], |_| {});
        |cx: &mut BuildCx| cx.element()
    })
    .platform_half(half);
    let mut host = host_without_wake(config, ShellPlugins::None);
    assert!(
        matches!(fake.next(), Seen::Call { id: 1, .. }),
        "sent by the router"
    );
    host.set_counting_wake();
    // The first wake can be for the other channel's answer alone.
    while replies.borrow().is_empty() {
        host.deliver_after_wake();
    }
    assert_eq!(bytes(&replies), [Ok(vec![6])]);
}

#[test]
fn concurrency_one_keeps_arrival_order() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    for n in 0..6u8 {
        host.call(HALF, ECHO, &[n]);
    }
    let ids: Vec<u64> = fake
        .calls(6)
        .into_iter()
        .map(|seen| match seen {
            Seen::Call { id, .. } => id,
            other => panic!("a call, not {other:?}"),
        })
        .collect();
    assert_eq!(ids, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn no_more_calls_run_than_the_concurrency() {
    let (half, fake) = fake(HALF, 2);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies: Vec<Replies> = (0..4).map(|_| host.call(HALF, PARK, &[])).collect();
    fake.calls(2);
    let pool = host.halves().pool(HALF.name());
    assert_eq!((pool.live(), pool.waiting()), (2, 2), "two run, two wait");
    fake.open();
    fake.calls(2);
    for _ in 0..4 {
        host.deliver_after_wake();
        if replies.iter().all(|r| r.borrow().len() == 1) {
            break;
        }
    }
    assert!(replies.iter().all(|r| r.borrow().len() == 1));
    assert_eq!(host.halves().pool(HALF.name()).live(), 2, "no third thread");
}

/// An app and a router of `half` whose idle threads end at once, with no host around them.
fn app_with_quick_pool(half: FakeHalf) -> (App, Arc<Halves>) {
    let app = App::new(
        TextPainter::with_collection(FontCollection::single(font())),
        || |cx: &mut BuildCx| cx.element(),
    );
    let log: crate::host::Log = Arc::new(|_: &str| {});
    let registered = PlatformHalves {
        halves: vec![Arc::new(half)],
        past_bound: 0,
    };
    let halves = Arc::new(Halves::new(
        app.plugin_bridge(),
        None,
        registered,
        &log,
        Duration::ZERO,
    ));
    app.plugin_bridge()
        .set_native(Arc::clone(&halves) as Arc<dyn NativeSide>);
    (app, halves)
}

#[test]
fn a_call_pushed_as_a_thread_retires_runs() {
    let (half, fake) = fake(HALF, 1);
    let (mut app, halves) = app_with_quick_pool(half);
    let (at_step, stepped) = mpsc::channel();
    let (go, release) = mpsc::channel::<()>();
    let release = Mutex::new(release);
    halves.pool(HALF.name()).park_threads(move |step| {
        if step == PoolStep::TimedOut {
            let _ = at_step.send(step);
            let _ = release.lock().expect("release lock").recv_timeout(WAIT);
        }
    });
    app.update(|| HALF.call(ECHO, vec![1], |_| {}));
    fake.next();
    stepped
        .recv_timeout(WAIT)
        .expect("the idle thread timed out");
    app.update(|| HALF.call(ECHO, vec![2], |_| {}));
    go.send(()).expect("the thread waits");
    assert!(
        matches!(fake.next(), Seen::Call { id: 2, .. }),
        "the call pushed while its thread retired runs"
    );
    halves.close();
}

#[test]
fn a_listen_reaches_the_half_and_its_events_the_app() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&heard);
    let scope = host.core.app_mut().update(|| {
        let scope = framebind_core::create_scope(None);
        scope.run(|| {
            HALF.listen(move |event, payload| sink.borrow_mut().push((event, payload.to_vec())))
        });
        scope
    });
    assert_eq!(
        fake.next(),
        Seen::Listen {
            thread: "framebind-plugin-control".into()
        }
    );
    fake.events().emit(3, vec![8]);
    assert!(host.deliver_after_wake());
    assert_eq!(*heard.borrow(), [(3, vec![8])]);
    host.core.app_mut().update(|| scope.dispose());
    assert_eq!(fake.next(), Seen::Unlisten);
}

#[test]
fn a_plugin_error_message_is_cut() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(HALF, LONG_ERROR, &[]);
    fake.next();
    host.deliver_after_wake();
    let replies = bytes(&replies);
    let [Err(PluginError::Plugin { code: 9, message })] = replies.as_slice() else {
        panic!("a plugin error, not {replies:?}");
    };
    assert_eq!(
        message.chars().count(),
        crate::plugin_native::MAX_ERROR_MESSAGE_CHARS
    );
}

#[test]
fn a_cancel_of_an_unknown_id_runs_no_hook() {
    let (half, fake) = fake(HALF, 1);
    let host = host(with_half(half), ShellPlugins::None);
    host.halves().send(Outgoing::Cancel {
        id: 99,
        channel: HALF.name(),
    });
    let mut host = host;
    host.call(HALF, ECHO, &[]);
    assert!(
        matches!(fake.next(), Seen::Call { .. }),
        "no cancel ran first"
    );
}
