//! The host's drop with calls queued, running and kept: nothing waits, nothing is stranded. And
//! the close that waits a bounded time for the halves' `close`.

use super::*;

/// The control thread's and every pool's join handles.
fn every_thread(halves: &Halves) -> Vec<thread::JoinHandle<()>> {
    let mut handles = halves.control().take_handles();
    for entry in &halves.entries {
        handles.extend(entry.pool.take_handles());
    }
    handles
}

/// What the half sees until it drops.
fn until_dropped(fake: &Fake) -> Vec<Seen> {
    let mut seen = Vec::new();
    while seen.last() != Some(&Seen::Dropped) {
        seen.push(fake.next());
    }
    seen
}

fn router(host: &Host) -> Arc<Halves> {
    Arc::clone(host.core.halves.as_ref().expect("the router is set"))
}

#[test]
fn close_ends_queued_calls_without_the_half() {
    let (half, fake) = fake(HALF, 2);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, PARK, &[]);
    let blocking = host.core.app_mut().update(|| HALF.blocking());
    let caller = thread::spawn(move || blocking.call(PARK, vec![1], WAIT).map(|p| p.to_vec()));
    fake.calls(2);
    host.call(HALF, ECHO, &[]);
    assert_eq!(host.halves().pool(HALF.name()).waiting(), 1);
    drop(host.core);
    assert_eq!(
        caller.join().expect("the caller ends"),
        Err(PluginError::HostGone),
        "at once, its call still running"
    );
    fake.open();
    let seen = until_dropped(&fake);
    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Call { .. })),
        "the queued call never reached the half: {seen:?}"
    );
}

/// A half that has call 1 on its thread and `queued` calls behind it.
fn with_queued(half: FakeHalf, fake: &Fake, queued: &[&[u8]]) -> (Host, Vec<Replies>) {
    let channel = half.channel;
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(channel, PARK, &[]);
    fake.next();
    let replies = queued
        .iter()
        .map(|payload| host.call(channel, ECHO, payload));
    let replies = replies.collect();
    (host, replies)
}

fn unrun(id: u64, payload: &[u8]) -> Seen {
    Seen::Unrun {
        id,
        method: ECHO,
        payload: payload.to_vec(),
        thread: "framebind-plugin-control".to_owned(),
    }
}

fn is_close(seen: &Seen) -> bool {
    matches!(seen, Seen::Close { .. })
}

#[test]
fn queued_calls_are_handed_over_before_the_close() {
    let (half, fake) = fake(HALF, 1);
    let (mut host, replies) = with_queued(half, &fake, &[&[1], &[2, 3]]);
    host.core.close_plugins();
    assert!(matches!(fake.next(), Seen::Cancel { id: 1, .. }));
    assert_eq!(
        [fake.next(), fake.next()],
        [unrun(2, &[1]), unrun(3, &[2, 3])]
    );
    assert!(is_close(&fake.next()));
    host.core.deliver_plugin();
    for replies in &replies {
        assert_eq!(bytes(replies), [Err(PluginError::HostGone)], "one answer");
    }
    fake.open();
}

#[test]
fn every_queued_call_comes_before_any_close() {
    const SECOND: Channel = Channel::plain("test.second");
    let (first, first_fake) = fake(HALF, 1);
    let (second, second_fake) = fake(SECOND, 1);
    first_fake.state.park_in_close.store(true, Ordering::SeqCst);
    let config = with_half(first).platform_half(second);
    let mut host = host(config, ShellPlugins::None);
    host.call(SECOND, PARK, &[]);
    second_fake.next();
    host.call(SECOND, ECHO, &[7]);
    host.halves().close();
    assert!(matches!(second_fake.next(), Seen::Cancel { .. }));
    assert_eq!(
        second_fake.next(),
        unrun(2, &[7]),
        "the first half's close waits"
    );
    first_fake.open();
    assert!(is_close(&second_fake.next()));
    second_fake.open();
}

#[test]
fn a_panicking_unrun_stops_nothing() {
    let (half, fake) = fake(HALF, 1);
    fake.state.panic_in_unrun.store(true, Ordering::SeqCst);
    let (mut host, _replies) = with_queued(half, &fake, &[&[1], &[2]]);
    host.core.close_plugins();
    assert!(matches!(fake.next(), Seen::Cancel { .. }));
    assert_eq!([fake.next(), fake.next()], [unrun(2, &[1]), unrun(3, &[2])]);
    assert!(is_close(&fake.next()));
    fake.open();
}

#[test]
fn a_cancelled_queued_call_is_not_handed_over() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, PARK, &[]);
    fake.next();
    let (handle, _replies) = host.call_handle(HALF, ECHO, &[1]);
    host.cancel(handle);
    host.core.close_plugins();
    assert!(matches!(fake.next(), Seen::Cancel { id: 1, .. }));
    assert!(is_close(&fake.next()));
    fake.open();
}

#[test]
fn close_runs_cancel_then_close_once() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, KEEP, &[]);
    fake.next();
    let halves = router(&host);
    drop(host.core);
    let control = "framebind-plugin-control".to_owned();
    assert_eq!(
        fake.next(),
        Seen::Cancel {
            id: 1,
            thread: control.clone()
        }
    );
    assert_eq!(fake.next(), Seen::Close { thread: control });
    halves.close();
    drop(halves);
    assert_eq!(fake.next(), Seen::Dropped, "and no second close");
}

#[test]
fn a_reply_after_close_is_dropped_and_asks_no_wake() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, KEEP, &[]);
    host.call(HALF, KEEP, &[]);
    fake.calls(2);
    let wakes = Arc::clone(&host.wakes);
    drop(host.core);
    fake.take_kept().send(Ok(vec![1]));
    drop(fake.take_kept());
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "sent or dropped, no wake");
}

#[test]
fn every_thread_ends_after_close() {
    const SECOND: Channel = Channel::plain("test.second");
    let (second, second_fake) = fake(SECOND, 1);
    let (half, fake) = fake(HALF, 2);
    let mut host = host(with_half(half).platform_half(second), ShellPlugins::None);
    host.call(HALF, PARK, &[]);
    host.call(HALF, KEEP, &[]);
    host.call(SECOND, ECHO, &[]);
    fake.calls(2);
    second_fake.next();
    // Kept by the test across the close: a reply must not keep its half alive.
    let kept_reply = fake.take_kept();
    let halves = router(&host);
    drop(host.core);
    let handles = every_thread(&halves);
    drop(halves);
    assert_eq!(
        handles.len(),
        4,
        "two pools' three threads and the control thread"
    );
    fake.open();
    join_all(handles);
    assert!(until_dropped(&fake).contains(&Seen::Close {
        thread: "framebind-plugin-control".into()
    }));
    assert!(until_dropped(&second_fake).contains(&Seen::Close {
        thread: "framebind-plugin-control".into()
    }));
    drop(kept_reply);
}

#[test]
fn close_waits_for_no_thread() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, PARK, &[]);
    fake.next();
    drop(host.core);
    assert!(matches!(fake.next(), Seen::Cancel { id: 1, .. }));
    assert!(matches!(fake.next(), Seen::Close { .. }));
    assert!(
        fake.seen.try_recv().is_err(),
        "the drop returned with the call parked on its thread, which holds the half"
    );
    fake.open();
    assert_eq!(fake.next(), Seen::Dropped);
}

#[test]
fn a_reply_after_the_router_closed_is_dropped() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(HALF, KEEP, &[]);
    fake.next();
    host.halves().close();
    // The bridge is still open and still has the call pending.
    host.halves()
        .link
        .answer(1, Ok(vec![1]), HALF.message_limit());
    assert!(!host.core.deliver_plugin());
    assert!(replies.borrow().is_empty());
}

#[test]
fn an_event_after_the_router_closed_is_dropped() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let heard = Rc::new(RefCell::new(0));
    let sink = Rc::clone(&heard);
    host.core
        .app_mut()
        .update(|| HALF.listen(move |_, _| *sink.borrow_mut() += 1));
    assert!(matches!(fake.next(), Seen::Listen { .. }));
    let events = fake.events();
    host.halves().close();
    events.emit(1, vec![2]);
    assert!(!host.core.deliver_plugin());
    assert_eq!(
        *heard.borrow(),
        0,
        "the bridge still listens: only the router drops it"
    );
}

#[test]
fn a_half_whose_drop_panics_ends_its_thread() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    fake.state.panic_in_drop.store(true, Ordering::SeqCst);
    host.call(HALF, PARK, &[]);
    fake.next();
    let halves = router(&host);
    drop(host.core);
    assert!(matches!(fake.next(), Seen::Cancel { id: 1, .. }));
    assert!(matches!(fake.next(), Seen::Close { .. }));
    join_all(halves.control().take_handles());
    let pool_threads = halves.pool(HALF.name()).take_handles();
    drop(halves);
    // The parked call's thread now holds the half's last reference.
    fake.open();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let ended: Vec<bool> = pool_threads.into_iter().map(|h| h.join().is_ok()).collect();
        let _ = tx.send(ended);
    });
    let ended = rx
        .recv_timeout(WAIT)
        .expect("the pool thread ends within WAIT");
    assert_eq!(
        ended,
        [true],
        "the half's panicking drop was caught on its thread"
    );
    assert_eq!(fake.next(), Seen::Dropped);
}

/// `close_and_wait` on a thread of its own with a bound past the hang guard: what it answered.
/// Fails when only the bound would end it.
fn close_ends_before_its_bound(halves: Arc<Halves>) -> CloseEnd {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(halves.close_and_wait(WAIT * 2));
    });
    rx.recv_timeout(WAIT)
        .expect("the thread's end ends the wait, not the bound")
}

/// Counts the closes of `halves` that waited.
fn count_waits(halves: &Halves) -> Arc<AtomicUsize> {
    let waits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&waits);
    halves.seam_in_close_wait(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    waits
}

#[test]
fn a_slow_close_has_run_when_the_wait_ends() {
    let (half, fake) = fake(HALF, 1);
    let host = host(with_half(half), ShellPlugins::None);
    fake.state.park_in_close.store(true, Ordering::SeqCst);
    let state = Arc::clone(&fake.state);
    // The half's `close` cannot return before the closing thread reached its wait.
    host.halves().seam_in_close_wait(move || state.gate.open());
    assert_eq!(close_ends_before_its_bound(router(&host)), CloseEnd::Ran);
    assert!(fake.state.closed.load(Ordering::SeqCst));
}

#[test]
fn a_close_that_never_returns_is_left() {
    let (half, fake) = fake(HALF, 1);
    let host = host(with_half(half), ShellPlugins::None);
    fake.state.park_in_close.store(true, Ordering::SeqCst);
    let end = host.halves().close_and_wait(Duration::from_millis(1));
    assert_eq!(end, CloseEnd::Late);
    assert!(!fake.state.closed.load(Ordering::SeqCst));
    assert_eq!(
        fake.next(),
        Seen::Close {
            thread: "framebind-plugin-control".into()
        }
    );
    fake.open();
    let handles = host.halves().control().take_handles();
    join_all(handles);
    assert!(fake.state.closed.load(Ordering::SeqCst), "it ran on");
}

#[test]
fn a_panicking_close_ends_the_wait() {
    let (half, fake) = fake(HALF, 1);
    let host = host(with_half(half), ShellPlugins::None);
    fake.state.park_in_close.store(true, Ordering::SeqCst);
    fake.state.panic_in_close.store(true, Ordering::SeqCst);
    let state = Arc::clone(&fake.state);
    host.halves().seam_in_close_wait(move || state.gate.open());
    assert_eq!(close_ends_before_its_bound(router(&host)), CloseEnd::Ran);
    assert!(!fake.state.closed.load(Ordering::SeqCst), "it panicked");
}

#[test]
fn with_no_half_the_close_waits_for_nothing() {
    let host = host(bare(), ShellPlugins::None);
    let waits = count_waits(host.halves());
    assert_eq!(close_ends_before_its_bound(router(&host)), CloseEnd::Ran);
    assert_eq!(waits.load(Ordering::SeqCst), 0);
}

#[test]
fn a_refused_thread_costs_the_close_no_wait() {
    let (half, fake) = fake(HALF, 1);
    let host = host(with_half(half), ShellPlugins::None);
    let waits = count_waits(host.halves());
    host.halves().control().refuse_thread_starts(true);
    assert_eq!(
        close_ends_before_its_bound(router(&host)),
        CloseEnd::Refused
    );
    assert_eq!(waits.load(Ordering::SeqCst), 0);
    assert!(
        !fake.state.closed.load(Ordering::SeqCst),
        "no thread, no hook"
    );
}

/// Another thread's push is starting the control thread while the host closes, and the OS then
/// refuses it.
#[test]
fn a_refusal_during_the_wait_ends_it() {
    let (half, fake) = fake(HALF, 1);
    let host = host(with_half(half), ShellPlugins::None);
    let control = host.halves().control();
    control.refuse_thread_starts(true);
    let (starting_tx, starting) = mpsc::channel();
    let state = Arc::clone(&fake.state);
    control.seam_before_start(move || {
        let _ = starting_tx.send(());
        state.gate.wait();
    });
    let state = Arc::clone(&fake.state);
    control.seam_in_close_wait(move || state.gate.open());
    let halves = router(&host);
    let pushing = thread::spawn(move || {
        halves.send(Outgoing::Listen {
            channel: HALF.name(),
        });
    });
    starting
        .recv_timeout(WAIT)
        .expect("the push starts a thread");
    assert_eq!(
        close_ends_before_its_bound(router(&host)),
        CloseEnd::Refused
    );
    pushing.join().expect("the push returns");
}

#[test]
fn a_second_close_waits_for_nothing() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    fake.state.park_in_close.store(true, Ordering::SeqCst);
    let waits = count_waits(host.halves());
    host.core.close_plugins();
    host.core.close_plugins();
    drop(host.core);
    assert_eq!(waits.load(Ordering::SeqCst), 1);
    let late = lines(&host.lines);
    assert_eq!(
        late.iter().filter(|line| *line == CLOSE_LATE_LINE).count(),
        1
    );
    fake.open();
}

#[test]
fn a_refused_thread_is_logged() {
    let (half, _fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.halves().control().refuse_thread_starts(true);
    host.core.close_plugins();
    assert_eq!(host.log(), ["plugin_halves=1", "plugin_half_close=refused"]);
}

#[test]
fn a_host_that_drops_waits_for_no_half() {
    let (half, fake) = fake(HALF, 1);
    let host = host(with_half(half), ShellPlugins::None);
    fake.state.park_in_close.store(true, Ordering::SeqCst);
    let waits = count_waits(host.halves());
    drop(host.core);
    assert_eq!(waits.load(Ordering::SeqCst), 0);
    assert!(!fake.state.closed.load(Ordering::SeqCst));
    fake.open();
}
