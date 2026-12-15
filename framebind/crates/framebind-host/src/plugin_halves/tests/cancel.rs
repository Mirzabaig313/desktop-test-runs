//! Cancel before and during a call, and a half that panics or drops its reply.

use framebind_core::plugin::{CancelToken, HALF_FAILED_CODE};

use super::*;

fn failed(message: &str) -> Result<Vec<u8>, PluginError> {
    Err(PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: message.to_owned(),
    })
}

#[test]
fn a_queued_cancelled_call_never_reaches_the_half() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let parked = host.call(HALF, PARK, &[]);
    fake.next();
    let (handle, cancelled) = host.call_handle(HALF, ECHO, &[]);
    host.cancel(handle);
    assert_eq!(host.halves().pool(HALF.name()).waiting(), 0, "taken out");
    host.call(HALF, ECHO, &[]);
    fake.open();
    assert!(
        matches!(fake.next(), Seen::Call { id: 3, .. }),
        "call 2 never ran, and no cancel hook ran for it"
    );
    while parked.borrow().is_empty() {
        host.deliver_after_wake();
    }
    assert!(cancelled.borrow().is_empty(), "its callback never runs");
}

#[test]
fn a_running_call_cancel_runs_on_the_control_thread() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let (handle, replies) = host.call_handle(HALF, PARK, &[]);
    fake.next();
    host.cancel(handle);
    assert_eq!(
        fake.next(),
        Seen::Cancel {
            id: 1,
            thread: "framebind-plugin-control".into()
        },
        "while the call still blocks"
    );
    fake.open();
    host.call(HALF, ECHO, &[]);
    fake.next();
    host.deliver_after_wake();
    assert!(replies.borrow().is_empty(), "its reply is dropped");
}

#[test]
fn a_cancelled_calls_late_reply_is_dropped() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let (handle, replies) = host.call_handle(HALF, KEEP, &[]);
    fake.next();
    assert_eq!(
        host.halves().pool(HALF.name()).running(),
        1,
        "kept, unanswered"
    );
    host.cancel(handle);
    assert_eq!(
        host.halves().pool(HALF.name()).running(),
        0,
        "it left at the cancel"
    );
    fake.next();
    let reply = fake.take_kept();
    assert!(reply.is_cancelled());
    reply.send(Ok(vec![1]));
    assert_eq!(host.wakes(), 0, "nothing waits: no wake");
    assert!(!host.core.deliver_plugin());
    assert!(replies.borrow().is_empty());
}

#[test]
fn a_cancelled_blocking_call_tells_the_half() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let blocking = host.core.app_mut().update(|| HALF.blocking());
    let token = CancelToken::new();
    let caller_token = token.clone();
    let caller = thread::spawn(move || {
        blocking
            .call_with(PARK, vec![1], WAIT, &caller_token)
            .map(|p| p.to_vec())
    });
    let Seen::Call { id, .. } = fake.next() else {
        panic!("the call first");
    };
    token.cancel();
    assert_eq!(
        caller.join().expect("the caller ends"),
        Err(PluginError::Cancelled)
    );
    assert_eq!(
        fake.next(),
        Seen::Cancel {
            id,
            thread: "framebind-plugin-control".into()
        },
        "sent by the caller after its call, run on the control thread"
    );
    fake.open();
}

#[test]
fn a_panicking_call_answers_failed_code() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(HALF, PANIC, &[]);
    fake.next();
    assert!(host.deliver_after_wake(), "the wake ran inside the unwind");
    assert_eq!(bytes(&replies), [failed("panicked")]);
}

#[test]
fn the_pool_runs_the_next_call_after_a_panic() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, PANIC, &[]);
    let after = host.call(HALF, ECHO, &[4]);
    fake.calls(2);
    while after.borrow().is_empty() {
        host.deliver_after_wake();
    }
    assert_eq!(bytes(&after), [Ok(vec![4])]);
    assert_eq!(host.halves().pool(HALF.name()).live(), 1);
}

#[test]
fn a_panicking_cancel_hook_is_ignored() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    fake.state.panic_in_cancel.store(true, Ordering::SeqCst);
    let (first, _) = host.call_handle(HALF, KEEP, &[]);
    let (second, _) = host.call_handle(HALF, KEEP, &[]);
    fake.calls(2);
    host.cancel(first);
    host.cancel(second);
    assert!(matches!(fake.next(), Seen::Cancel { id: 1, .. }));
    assert!(
        matches!(fake.next(), Seen::Cancel { id: 2, .. }),
        "the control thread goes on"
    );
}

#[test]
fn a_dropped_reply_answers_no_reply() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(HALF, DROP, &[]);
    fake.next();
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&replies), [failed("no reply")]);
}

#[test]
fn a_panic_payload_that_panics_keeps_the_thread() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let bombed = host.call(HALF, BOMB, &[]);
    fake.next();
    while bombed.borrow().is_empty() {
        host.deliver_after_wake();
    }
    let after = host.call(HALF, ECHO, &[5]);
    fake.next();
    while after.borrow().is_empty() {
        host.deliver_after_wake();
    }
    assert_eq!(bytes(&bombed), [failed("panicked")]);
    assert_eq!(
        host.halves().pool(HALF.name()).take_handles().len(),
        1,
        "the payload's own panic was caught: no second thread was needed"
    );
}

#[test]
fn a_reply_missing_from_the_table_is_dropped() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(HALF, KEEP, &[]);
    fake.next();
    let pool = host.halves().pool(HALF.name());
    // Out of the table, still pending at the bridge: a reply that raced its cancel.
    assert!(matches!(pool.cancel(1), Cancelled::Running));
    pool.answer_untracked(1, Ok(vec![1]));
    assert_eq!(host.wakes(), 0);
    assert!(!host.core.deliver_plugin());
    assert!(replies.borrow().is_empty());
}

#[test]
fn a_refused_control_thread_drops_its_cancels() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.halves().control().refuse_thread_starts(true);
    let (handle, _) = host.call_handle(HALF, KEEP, &[]);
    fake.next();
    let scope = host.core.app_mut().update(|| {
        let scope = framebind_core::create_scope(None);
        scope.run(|| HALF.listen(|_, _| {}));
        scope
    });
    host.cancel(handle);
    let control = host.halves().control();
    assert_eq!(
        control.queued_jobs(),
        1,
        "the listen waits; the cancel went"
    );
    assert_eq!(control.dropped_cancels(), 1);
    control.refuse_thread_starts(false);
    host.core.app_mut().update(|| scope.dispose());
    assert!(matches!(fake.next(), Seen::Listen { .. }));
    assert_eq!(fake.next(), Seen::Unlisten, "in order, and no cancel ran");
}
