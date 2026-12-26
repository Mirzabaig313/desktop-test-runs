//! The wake of a half's reply: once per delivery cycle, never lost, none for a blocking call;
//! and the host at rest with a half: no heap, no deadline.

use crate::testing::heap;

use super::*;

/// A host with `half`, drawing to a fake backend.
fn attached(half: FakeHalf) -> Host {
    let mut host = host(with_half(half), ShellPlugins::None);
    assert!(host.core.config(2.0, 1.0, 0, false, |_, _| {}));
    let (backend, _probe) = FakeBackend::new();
    host.core.attach(Box::new(backend), SIZE);
    host
}

/// Two `KEEP` calls: the second's reply is sent by the first's callback, during the delivery
/// that runs it, after the app took the bridge's inbox.
fn second_sent_by_first(host: &mut Host, fake: &Fake) -> Replies {
    let state = Arc::clone(&fake.state);
    host.core.app_mut().update(move || {
        HALF.call(KEEP, Vec::new(), move |_| {
            let second = state.kept.lock().expect("kept lock").remove(0);
            second.send(Ok(vec![2]));
        });
    });
    let second = host.call(HALF, KEEP, &[]);
    fake.calls(2);
    fake.take_kept().send(Ok(vec![1]));
    assert_eq!(host.wakes(), 1);
    second
}

#[test]
fn replies_before_a_delivery_make_one_wake() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let first = host.call(HALF, KEEP, &[]);
    let second = host.call(HALF, KEEP, &[]);
    fake.calls(2);
    fake.take_kept().send(Ok(vec![1]));
    fake.take_kept().send(Ok(vec![2]));
    assert_eq!(host.wakes(), 1, "one per delivery cycle");
    assert!(host.core.deliver_plugin());
    assert_eq!(
        (bytes(&first), bytes(&second)),
        (vec![Ok(vec![1])], vec![Ok(vec![2])])
    );
}

#[test]
fn a_delivery_rearms_the_wake() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, KEEP, &[]);
    let later = host.call(HALF, KEEP, &[]);
    fake.calls(2);
    fake.take_kept().send(Ok(vec![1]));
    assert!(host.core.deliver_plugin());
    fake.take_kept().send(Ok(vec![2]));
    assert_eq!(host.wakes(), 2, "a reply after the delivery wakes again");
    assert!(host.core.deliver_plugin());
    assert_eq!(bytes(&later), [Ok(vec![2])]);
}

#[test]
fn a_reply_sent_inside_a_delivery_wakes() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let second = second_sent_by_first(&mut host, &fake);
    assert!(host.core.deliver_plugin());
    assert_eq!(
        host.wakes(),
        2,
        "it landed after the take: a wake is owed again"
    );
    assert!(second.borrow().is_empty());
    assert!(host.core.deliver_plugin());
    assert_eq!(bytes(&second), [Ok(vec![2])]);
}

#[test]
fn a_reply_sent_inside_a_frame_wakes() {
    let (half, fake) = fake(HALF, 1);
    let mut host = attached(half);
    host.core.frame(FRAME_NS, &mut NoAccessibility);
    let second = second_sent_by_first(&mut host, &fake);
    host.core.frame(2 * FRAME_NS, &mut NoAccessibility);
    assert_eq!(
        host.wakes(),
        2,
        "the frame's delivery cleared the flag first"
    );
    assert!(host.core.deliver_plugin());
    assert_eq!(bytes(&second), [Ok(vec![2])]);
}

#[test]
fn a_reply_racing_a_delivery_still_wakes() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, KEEP, &[]);
    let racing = host.call(HALF, KEEP, &[]);
    fake.calls(2);
    fake.take_kept().send(Ok(vec![1]));
    assert_eq!(host.wakes(), 1);
    let (at_seam, reached) = mpsc::channel();
    let (go, release) = mpsc::channel::<()>();
    let release = Mutex::new(release);
    host.halves().seam_after_reply(move || {
        let _ = at_seam.send(());
        let _ = release.lock().expect("release lock").recv_timeout(WAIT);
    });
    let second = fake.take_kept();
    let replier = thread::spawn(move || second.send(Ok(vec![2])));
    reached
        .recv_timeout(WAIT)
        .expect("the reply is queued and parked");
    assert!(host.core.deliver_plugin());
    go.send(()).expect("the replier waits");
    replier.join().expect("the replier ends");
    let delivered = !racing.borrow().is_empty();
    assert!(
        delivered || (host.core.app().plugin_work_pending() && host.wakes() == 2),
        "neither delivered nor woken: the reply is stranded"
    );
}

#[test]
fn a_blocking_reply_asks_no_wake() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let blocking = host.core.app_mut().update(|| HALF.blocking());
    let result = thread::spawn(move || blocking.call(ECHO, vec![3], WAIT).map(|p| p.to_vec()))
        .join()
        .expect("the caller ends");
    fake.next();
    assert_eq!(result, Ok(vec![3]));
    assert_eq!(host.wakes(), 0, "its caller woke on the bridge");
}

#[test]
fn an_owed_wake_runs_the_new_hook_once() {
    let mut host = host_without_wake(bare(), ShellPlugins::None);
    let replies = host.call(OTHER, 0, &[]);
    host.set_counting_wake();
    assert_eq!(host.wakes(), 1, "the `Missing` that came before the hook");
    assert!(host.core.deliver_plugin());
    assert_eq!(bytes(&replies), [Err(PluginError::Missing)]);
}

#[test]
fn steady_frames_with_a_half_allocate_nothing() {
    let (half, fake) = fake(HALF, 1);
    let mut host = attached(half);
    let replies = host.call(HALF, ECHO, &[1]);
    fake.next();
    host.wait_wake();
    let mut now = FRAME_NS;
    while host.core.frame(now, &mut NoAccessibility) {
        now += FRAME_NS;
    }
    assert_eq!(bytes(&replies), [Ok(vec![1])]);
    let mut wanted = false;
    let ops = heap::ops_here(|| {
        for _ in 0..90 {
            now += FRAME_NS;
            wanted |= host.core.frame(now, &mut NoAccessibility);
        }
    });
    assert_eq!(ops, 0, "no UI-thread heap operation at rest");
    assert!(!wanted, "no frame asked at rest");
    assert_eq!(
        host.core.next_deadline_ns(&NoAccessibility),
        None,
        "no deadline at rest"
    );
}

#[test]
fn a_delivery_with_nothing_waiting_allocates_nothing() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, ECHO, &[]);
    fake.next();
    assert!(host.deliver_after_wake());
    let mut ran = true;
    let ops = heap::ops_here(|| ran = host.core.deliver_plugin());
    assert!(!ran);
    assert_eq!(ops, 0);
}
