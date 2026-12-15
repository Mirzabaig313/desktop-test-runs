//! The bridge's bound on pending calls ([`MAX_PENDING_CALLS`]), and a native side whose `send`
//! panics: neither leaves a call waiting for ever.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::{ECHO, SECRET, app, record, seen};
use crate::plugin::bridge::wiped_by;
use crate::plugin::{MAX_PENDING_CALLS, NativeSide, Outgoing, PluginError};
use crate::reactive::create_scope;

/// A native side that takes every message and never answers.
struct Silent;

impl NativeSide for Silent {
    fn send(&self, message: Outgoing) {
        drop(message);
    }
}

/// A native side whose `send` panics on every `Call`, as a broken host might.
struct PanicsOnCall;

impl NativeSide for PanicsOnCall {
    fn send(&self, message: Outgoing) {
        if matches!(message, Outgoing::Call { .. }) {
            panic!("the native side failed");
        }
    }
}

/// Longer than any of these tests takes; a call that reaches it has hung.
const LONG: Duration = Duration::from_secs(30);

#[test]
fn a_ui_call_past_the_pending_bound_is_answered_busy() {
    let mut app = app();
    let bridge = app.plugin_bridge();
    bridge.set_native(Arc::new(Silent));
    app.update(|| {
        for n in 0..MAX_PENDING_CALLS {
            ECHO.call(n as u32, vec![1], |_| {});
        }
    });
    assert_eq!(bridge.pending_calls(), MAX_PENDING_CALLS);
    let past = seen();
    let s = record(&past);
    app.update(|| ECHO.call(9, vec![2], s));
    assert_eq!(bridge.pending_calls(), MAX_PENDING_CALLS, "not registered");
    app.deliver_plugin();
    assert_eq!(*past.borrow(), [Err(PluginError::Busy)]);

    // One answer makes room again.
    assert!(bridge.reply(1, Ok(vec![])));
    let next = seen();
    let s = record(&next);
    app.update(|| ECHO.call(10, vec![3], s));
    assert_eq!(bridge.pending_calls(), MAX_PENDING_CALLS);
    app.deliver_plugin();
    assert!(next.borrow().is_empty(), "sent, waiting for its reply");
}

/// A native side that never answers fills the bound only until the app lets go of its calls:
/// disposing the calls' owner scope ends them, and a new call is sent again.
#[test]
fn abandoned_calls_leave_the_pending_bound_when_their_owner_goes() {
    let mut app = app();
    let bridge = app.plugin_bridge();
    bridge.set_native(Arc::new(Silent));
    let owner = app.update(|| create_scope(None));
    app.update(|| {
        owner.run(|| {
            for n in 0..MAX_PENDING_CALLS {
                ECHO.call(n as u32, vec![1], |_| {});
            }
        });
    });
    assert_eq!(bridge.pending_calls(), MAX_PENDING_CALLS);
    app.update(|| owner.dispose());
    assert_eq!(bridge.pending_calls(), 0, "each call left with its owner");
    let next = seen();
    let s = record(&next);
    app.update(|| ECHO.call(1, vec![2], s));
    assert_eq!(bridge.pending_calls(), 1, "a new call is sent");
    app.deliver_plugin();
    assert!(
        next.borrow().is_empty(),
        "not refused: waiting for its reply"
    );
}

#[test]
fn a_blocking_call_past_the_pending_bound_returns_busy_and_wipes_a_sensitive_payload() {
    let mut app = app();
    let bridge = app.plugin_bridge();
    bridge.set_native(Arc::new(Silent));
    app.update(|| {
        for n in 0..MAX_PENDING_CALLS {
            ECHO.call(n as u32, vec![1], |_| {});
        }
    });
    let blocking = app.update(|| SECRET.blocking());
    let caller = thread::spawn(move || {
        let mut result = None;
        let wiped = wiped_by(|| result = Some(blocking.call(1, vec![7; 16], LONG)));
        (result, wiped)
    });
    let (result, wiped) = caller.join().expect("the caller returns");
    assert_eq!(result, Some(Err(PluginError::Busy)));
    assert_eq!(wiped, 16, "the refused payload is wiped");
    assert_eq!(bridge.pending_calls(), MAX_PENDING_CALLS);
}

#[test]
fn a_panicking_send_ends_a_ui_call_with_host_gone() {
    let mut app = app();
    let bridge = app.plugin_bridge();
    bridge.set_native(Arc::new(PanicsOnCall));
    let seen = seen();
    let s = record(&seen);
    let ran = catch_unwind(AssertUnwindSafe(|| app.update(|| ECHO.call(1, vec![1], s))));
    assert!(ran.is_err(), "the native side's panic goes on");
    assert_eq!(bridge.pending_calls(), 0, "no entry left behind");
    app.deliver_plugin();
    assert_eq!(*seen.borrow(), [Err(PluginError::HostGone)]);
}

#[test]
fn a_panicking_send_leaves_no_blocking_call_pending() {
    let mut app = app();
    let bridge = app.plugin_bridge();
    bridge.set_native(Arc::new(PanicsOnCall));
    let blocking = app.update(|| ECHO.blocking());
    let caller = thread::spawn(move || blocking.call(1, vec![1], LONG));
    assert!(
        caller.join().is_err(),
        "the panic reaches the caller's thread"
    );
    assert_eq!(bridge.pending_calls(), 0, "no entry left behind");
}
