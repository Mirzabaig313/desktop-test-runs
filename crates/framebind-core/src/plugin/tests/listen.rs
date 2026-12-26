//! `ListenHandle::stop`: from outside, from inside the listener, by another listener or a reply, and after the
//! scope went.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::on_cleanup;

/// A handle kept in state that the listener and its owner share.
type Kept = Rc<RefCell<Option<ListenHandle>>>;

const LISTEN: Outgoing = Outgoing::Listen {
    channel: "test.secret",
};
const UNLISTEN: Outgoing = Outgoing::Unlisten {
    channel: "test.secret",
};

/// Stops what `kept` holds, if anything, with no borrow of it held meanwhile.
fn stop_kept(kept: &Kept) {
    let handle = kept.borrow_mut().take();
    if let Some(handle) = handle {
        handle.stop();
    }
}

/// How many listeners the UI side keeps, on every channel.
fn kept_listeners(app: &mut App) -> usize {
    app.update(|| plugin_ui().listener_count())
}

#[test]
fn stop_tells_the_native_side_as_a_scope_end_does() {
    let ends: [fn(ListenHandle, Scope); 2] = [|h, _| h.stop(), |_, sc| sc.dispose()];
    for end in ends {
        let mut app = app();
        let native = TestNative::install(&mut app);
        let bridge = app.plugin_bridge();
        let heard = Rc::new(Cell::new(0));
        let h = Rc::clone(&heard);
        let sc = scope(&mut app);
        let handle = app.update(|| sc.run(|| SECRET.listen(move |_, _| h.set(h.get() + 1))));
        // One event waits for the delivery when the listener goes.
        assert!(bridge.event("test.secret", 1, vec![1; 4]));
        app.update(|| end(handle, sc));
        assert_eq!(native.take(), [LISTEN, UNLISTEN]);
        assert!(
            !bridge.event("test.secret", 2, vec![2; 4]),
            "nobody listens"
        );
        assert_eq!(wiped_by(|| assert!(!app.deliver_plugin())), 4);
        assert_eq!(heard.get(), 0, "the waiting event is not heard");
        assert_eq!(Rc::strong_count(&heard), 1, "the listener was dropped");
        assert_eq!(kept_listeners(&mut app), 0);
    }
}

#[test]
fn dropping_the_handle_stops_nothing() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let heard = Rc::new(Cell::new(0));
    let h = Rc::clone(&heard);
    {
        let _dropped = app.update(|| SECRET.listen(move |_, _| h.set(h.get() + 1)));
    }
    assert!(bridge.event("test.secret", 1, vec![1]));
    assert!(app.deliver_plugin());
    assert_eq!(heard.get(), 1);
    assert_eq!(native.take(), [LISTEN]);
}

#[test]
fn a_listener_may_stop_itself() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let kept = Kept::default();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (k, h) = (Rc::clone(&kept), Rc::clone(&heard));
    let sc = scope(&mut app);
    let handle = app.update(|| {
        sc.run(|| {
            SECRET.listen(move |e, _| {
                stop_kept(&k);
                h.borrow_mut().push(e);
            })
        })
    });
    *kept.borrow_mut() = Some(handle);
    assert!(bridge.event("test.secret", 1, vec![1; 2]));
    assert!(bridge.event("test.secret", 2, vec![2; 2]));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 4, "both wiped");
    assert_eq!(
        *heard.borrow(),
        [1],
        "its run finished, and it hears no more"
    );
    assert_eq!(native.take(), [LISTEN, UNLISTEN]);
    assert_eq!(Rc::strong_count(&heard), 1, "the listener was dropped");
    assert_eq!(kept_listeners(&mut app), 0);
    // Its scope ends after the stop: nothing more is sent.
    app.update(|| sc.dispose());
    assert_eq!(native.take(), []);
}

#[test]
fn stop_after_the_scope_ended_does_nothing() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let sc = scope(&mut app);
    let handle = app.update(|| sc.run(|| SECRET.listen(|_, _| {})));
    let heard = Rc::new(Cell::new(0));
    let h = Rc::clone(&heard);
    app.update(|| SECRET.listen(move |_, _| h.set(h.get() + 1)));
    app.update(|| sc.dispose());
    app.update(|| handle.stop());
    assert_eq!(native.take(), [LISTEN], "the other listener stays");
    assert!(bridge.event("test.secret", 1, vec![1]));
    assert!(app.deliver_plugin());
    assert_eq!(heard.get(), 1);
    // One never made, in a scope that is gone already.
    let sc = scope(&mut app);
    app.update(|| {
        sc.run(|| {
            sc.dispose();
            SECRET.listen(|_, _| {}).stop();
        })
    });
    assert_eq!(native.take(), []);
    assert_eq!(kept_listeners(&mut app), 1);
}

#[test]
fn what_a_run_makes_after_its_stop_lives() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer("test.echo", |_, _| Ok(vec![7]));
    let bridge = app.plugin_bridge();
    let kept = Kept::default();
    let (seen, heard) = (seen(), Rc::new(RefCell::new(Vec::new())));
    let (k, s, h) = (Rc::clone(&kept), Rc::clone(&seen), Rc::clone(&heard));
    let handle = app.update(|| {
        SECRET.listen(move |_, _| {
            stop_kept(&k);
            ECHO.call(1, vec![], record(&s));
            let h = Rc::clone(&h);
            SECRET.listen(move |e, _| h.borrow_mut().push(e));
        })
    });
    *kept.borrow_mut() = Some(handle);
    assert!(bridge.event("test.secret", 1, vec![1]));
    assert!(app.deliver_plugin());
    assert!(bridge.event("test.secret", 2, vec![2]));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [ok(&[7])], "the call was not cancelled");
    assert_eq!(*heard.borrow(), [2], "the new listener hears");
    assert_eq!(kept_listeners(&mut app), 1);
}

#[test]
fn listening_and_stopping_again_keeps_nothing() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let sc = scope(&mut app);
    let nodes = app.live_reactive_nodes();
    for _ in 0..20 {
        let handle = app.update(|| {
            sc.run(|| {
                SECRET.listen(|e, _| {
                    let _made = crate::signal(e);
                })
            })
        });
        assert!(bridge.event("test.secret", 1, vec![1]));
        assert!(app.deliver_plugin());
        app.update(|| handle.stop());
    }
    assert_eq!(app.live_reactive_nodes(), nodes);
    assert_eq!(
        native.take().len(),
        40,
        "a Listen and an Unlisten each time"
    );
    assert_eq!(kept_listeners(&mut app), 0);
}

#[test]
fn a_listener_may_stop_another_during_a_delivery() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let kept = Kept::default();
    let heard = Rc::new(Cell::new(0));
    let (k, h) = (Rc::clone(&kept), Rc::clone(&heard));
    app.update(|| SECRET.listen(move |_, _| stop_kept(&k)));
    let handle = app.update(|| SECRET.listen(move |_, _| h.set(h.get() + 1)));
    *kept.borrow_mut() = Some(handle);
    assert!(bridge.event("test.secret", 1, vec![1; 2]));
    assert!(app.deliver_plugin());
    assert_eq!(heard.get(), 0, "stopped before its turn came");
    assert_eq!(Rc::strong_count(&heard), 1, "the listener was dropped");
    assert_eq!(native.take(), [LISTEN], "the first one still listens");
    assert_eq!(kept_listeners(&mut app), 1);
}

#[test]
fn a_reply_may_stop_a_listener_before_the_events_of_its_delivery() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let heard = Rc::new(Cell::new(0));
    let h = Rc::clone(&heard);
    let handle = app.update(|| SECRET.listen(move |_, _| h.set(h.get() + 1)));
    app.update(|| ECHO.call(1, vec![], move |_| handle.stop()));
    assert!(bridge.event("test.secret", 1, vec![1; 2]));
    assert!(bridge.reply(1, Ok(vec![])));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 2);
    assert_eq!(heard.get(), 0, "the reply ran first");
    assert_eq!(
        native.take(),
        [LISTEN, call(1, "test.echo", 1, false, &[]), UNLISTEN]
    );
}

#[test]
fn a_stopped_listeners_panicking_cleanup_does_not_end_the_delivery() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let kept = Kept::default();
    let k = Rc::clone(&kept);
    let handle = app.update(|| {
        SECRET.listen(move |_, _| {
            stop_kept(&k);
            on_cleanup(|| panic!("the run's cleanup fails"));
        })
    });
    *kept.borrow_mut() = Some(handle);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let h = Rc::clone(&heard);
    app.update(|| SECRET.listen(move |e, _| h.borrow_mut().push(e)));
    assert!(bridge.event("test.secret", 1, vec![1; 2]));
    assert!(bridge.event("test.secret", 2, vec![2; 2]));
    let ran = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    assert!(ran.is_err(), "the panic goes on after the delivery");
    assert_eq!(*heard.borrow(), [1, 2], "the other listener heard both");
}

#[test]
fn an_event_on_a_plain_channel_is_wiped_too() {
    let mut app = app();
    let _native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    app.update(|| ECHO.listen(|_, payload| assert_eq!(payload, b"hunter2")));
    assert!(bridge.event("test.echo", 1, b"hunter2".to_vec()));
    assert_eq!(wiped_by(|| assert!(app.deliver_plugin())), 7);
}
