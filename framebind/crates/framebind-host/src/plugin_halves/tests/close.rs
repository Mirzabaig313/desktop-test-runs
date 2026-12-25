//! The host's drop with calls queued, running and kept: nothing waits, nothing is stranded.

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
