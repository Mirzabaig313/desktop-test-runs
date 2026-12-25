//! Cancel and close: a cancelled call's task is cancelled and the call answers nothing, a cancel
//! before or during the start sends nothing or cancels the task at once, close ends every task,
//! and a call blocks its thread until its task ends, so the pool's threads bound the tasks.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};

use framebind_core::plugin::{HalfAnswer, HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_plugin_https::platform::{ErrorCode, SEND};
use framebind_test::free_spy::watch;
use zeroize::Zeroizing;

use super::fake::Step;
use super::{LONG, MARKER, Running, Wire, half_call, lock, vector, vector_half};
use crate::DEFAULT_CONCURRENCY;
use crate::engine::{Disposition, Flow, TaskEnd};

#[test]
fn a_cancel_ends_the_task_and_answers_nothing() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 7, Wire::marked_post().encode());
    let task = fake.wait_started(1);
    let chunk = Zeroizing::new(MARKER.as_bytes().to_vec());
    assert_eq!(fake.respond(task, 200, &[], -1), Disposition::Allow);
    fake.data(task, &chunk);
    let ((), freed) = watch(MARKER, || call.cancel(&half));
    assert_eq!(
        freed, 0,
        "the body the session kept is wiped as the task ends"
    );
    assert_eq!(fake.cancels(), vec![task], "the task is cancelled");
    call.answers_nothing();
}

#[test]
fn a_cancel_before_the_start_sends_nothing() {
    let (fake, half) = vector_half();
    let (answer_to, answers) = mpsc::channel();
    let (call, cancelled) = half_call(3, SEND, Wire::marked_post().encode(), answer_to);
    // The host sets the flag, then runs the half's cancel, which finds no task.
    cancelled.store(true, Ordering::SeqCst);
    half.cancel(3);
    let (returned_to, returned) = mpsc::channel();
    let runs = Arc::clone(&half);
    thread::spawn(move || {
        let ((), freed) = watch(MARKER, || runs.call(call));
        let _ = returned_to.send(freed);
    });
    let freed = returned.recv_timeout(LONG).expect("the call returned");
    assert_eq!(freed, 0, "the request is wiped");
    assert_eq!(fake.started(), 0, "no task started");
    assert_eq!(fake.opens(), Vec::<usize>::new(), "no session was opened");
    assert!(answers.try_recv().is_err(), "the call answered nothing");
}

#[test]
fn a_cancel_during_the_start_cancels_the_task() {
    let (fake, half) = vector_half();
    let (parked_to, parked) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    fake.park_start(parked_to, go_from);
    let call = Running::send(&half, 5, vector("request-get-no-body"));
    parked.recv_timeout(LONG).expect("the start is parked");
    // The task exists, but its start has not returned: the half holds no handle.
    call.cancel(&half);
    assert_eq!(
        fake.cancels(),
        Vec::new(),
        "nothing to cancel before the handle"
    );
    go.send(()).expect("the start waits");
    call.answers_nothing();
    let task = fake.wait_started(1);
    assert_eq!(
        fake.cancels(),
        vec![task],
        "the task is cancelled once it is known"
    );
}

#[test]
fn a_cancel_before_the_handle_is_kept_cancels_later() {
    // The response and a chunk come before the start returned, as the platform's delegate may
    // deliver them: the cancel finds no handle, and the pool thread cancels once it keeps it.
    let (fake, half) = vector_half();
    let (parked_to, parked) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    fake.park_start(parked_to, go_from);
    let call = Running::send(&half, 7, Wire::marked_post().encode());
    parked.recv_timeout(LONG).expect("the start is parked");
    let task = fake.with_sent(|sent| sent[0].handle);
    let chunk = Zeroizing::new(MARKER.as_bytes().to_vec());
    assert_eq!(fake.respond(task, 200, &[], -1), Disposition::Allow);
    assert_eq!(fake.data(task, &chunk), Flow::Continue);
    call.cancel(&half);
    assert_eq!(
        fake.cancels(),
        Vec::new(),
        "nothing to cancel before the handle"
    );
    go.send(()).expect("the start waits");
    // The body the session kept and the reply are wiped on the call's thread.
    call.answers_nothing();
    assert_eq!(
        fake.cancels(),
        vec![task],
        "the task is cancelled once it is known"
    );
}

#[test]
fn close_cancels_every_task_and_wipes() {
    let (fake, half) = vector_half();
    let chunk = Zeroizing::new(MARKER.as_bytes().to_vec());
    let calls: Vec<Running> = (0..2)
        .map(|id| {
            let call = Running::send(&half, id, Wire::marked_post().encode());
            let task = fake.wait_started(id as usize + 1);
            fake.respond(task, 200, &[], -1);
            fake.data(task, &chunk);
            call
        })
        .collect();
    // The host's close sets each running call's flag, then runs the half's close.
    for call in &calls {
        call.cancelled.store(true, Ordering::SeqCst);
    }
    let ((), freed) = watch(MARKER, || half.close());
    assert_eq!(freed, 0, "each body the session kept is wiped");
    assert_eq!(fake.closes(), 1, "the session is closed");
    for call in &calls {
        call.answers_nothing();
    }
    let late = Running::send(&half, 9, vector("request-get-no-body"));
    assert_eq!(
        late.code(),
        ErrorCode::Io.code(),
        "a call after close starts nothing"
    );
    assert_eq!(fake.started(), 2);
}

#[test]
fn two_calls_run_and_a_third_waits() {
    // A stand-in for the host's pool: `DEFAULT_CONCURRENCY` threads take calls from one FIFO
    // queue, each running one call at a time, and note while they are inside `call`.
    let (fake, half) = vector_half();
    let inside: Arc<Mutex<HashSet<ThreadId>>> = Arc::default();
    let (queue_to, queue) = mpsc::channel::<HalfCall>();
    let queue = Arc::new(Mutex::new(queue));
    for _ in 0..DEFAULT_CONCURRENCY {
        let (half, queue, inside) = (Arc::clone(&half), Arc::clone(&queue), Arc::clone(&inside));
        thread::spawn(move || {
            loop {
                // The queue's lock is let go before the call runs.
                let next = lock(&queue).recv();
                let Ok(call) = next else { break };
                lock(&inside).insert(thread::current().id());
                half.call(call);
                lock(&inside).remove(&thread::current().id());
            }
        });
    }
    // Each answer notes whether the thread that sent it is inside its `call`: a call that
    // returned before its task ended would answer from another thread, or after it returned.
    let (answer_to, answers) = mpsc::channel();
    let answer_to = Mutex::new(answer_to);
    let noted = Arc::clone(&inside);
    let answer: HalfAnswer = Arc::new(move |_, result: Result<Vec<u8>, PluginError>| {
        let in_call = lock(&noted).contains(&thread::current().id());
        let _ = lock(&answer_to).send((in_call, result.is_ok()));
    });
    for id in 0..3 {
        let reply = HalfReply::new(id, true, Arc::default(), Arc::clone(&answer));
        let call = HalfCall::new(id, SEND, true, vector("request-get-no-body"), reply);
        queue_to.send(call).expect("the pool runs");
    }
    fake.wait_started(2);
    assert_eq!(fake.started(), 2, "the third call waits");
    let first = fake.with_sent(|sent| sent[0].handle);
    fake.respond(first, 200, &[], 0);
    fake.end(first, TaskEnd::Finished);
    let third = fake.wait_started(3);
    assert_eq!(
        answers.recv_timeout(LONG).expect("an answer"),
        (true, true),
        "the first call answers from inside its own call, with its reply"
    );
    assert_eq!(fake.most_live(), 2, "at most two tasks at once");
    let steps = fake.steps();
    assert!(
        matches!(
            steps[..4],
            [Step::Start(_), Step::Start(_), Step::End(ended), Step::Start(started)]
                if ended == first && started == third
        ),
        "the third starts only after the first ended: {steps:?}"
    );
    drop(queue_to);
    half.close();
}
