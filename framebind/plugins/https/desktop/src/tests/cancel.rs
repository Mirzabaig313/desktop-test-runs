use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use framebind_core::plugin::PlatformHalf;
use framebind_plugin_https::platform::{ErrorCode, SEND};

use super::wipes::{cancellable_call, direct_call};
use super::{Fake, GET, IO, VECTOR_HOSTS, Wire, code_of, driver_over, feed, half_over, lock};
use crate::engine::Flow;

/// Only stops a hung test.
const LONG: Duration = Duration::from_secs(10);

/// A fake that reports when it runs, waits for `go`, then ends as a transfer whose progress check
/// says stop, or answers 200 when it does not.
fn parked() -> (Arc<Fake>, Receiver<()>, Sender<()>) {
    let (running_to, running) = channel();
    let (go, wait) = channel::<()>();
    let (running_to, wait) = (Mutex::new(running_to), Mutex::new(wait));
    let fake = Fake::new(move |_, exchange| {
        lock(&running_to).send(()).expect("the test listens");
        lock(&wait).recv_timeout(LONG).expect("the test lets go");
        if exchange.should_stop() {
            assert_eq!(exchange.header(b"HTTP/1.1 200 OK\r\n"), Flow::Abort);
            assert_eq!(exchange.body(b"x"), Flow::Abort);
            return Err(ErrorCode::Io);
        }
        feed(exchange, &["HTTP/1.1 200 OK", ""]);
        Ok(())
    });
    (fake, running, go)
}

#[test]
fn a_cancel_returns_while_the_transfer_blocks_and_stops_it() {
    let (fake, running, go) = parked();
    let driver = driver_over(&fake);
    let call = driver.call(SEND, Wire::new(GET).encode());
    running.recv_timeout(LONG).expect("the transfer runs");
    driver.cancel(&call);
    driver.wait_for_hooks();
    go.send(()).expect("the transfer waits");
    driver.wait_for_calls();
    assert!(
        call.try_answer().is_none(),
        "a cancelled call answers nothing"
    );
}

#[test]
fn a_cancel_of_one_call_leaves_another_running() {
    let (fake, running, go) = parked();
    let driver = driver_over(&fake);
    let calls = [(); 2].map(|()| driver.call(SEND, Wire::new(GET).encode()));
    for _ in &calls {
        running.recv_timeout(LONG).expect("both run at once");
    }
    driver.cancel(&calls[0]);
    driver.wait_for_hooks();
    for _ in &calls {
        go.send(()).expect("the transfers wait");
    }
    assert!(calls[1].answer().is_ok());
    assert!(calls[0].try_answer().is_none());
}

#[test]
fn a_close_returns_while_the_transfer_blocks_and_stops_it() {
    let (fake, running, go) = parked();
    let half = half_over(&fake, &VECTOR_HOSTS);
    let (call, answers) = direct_call(7, Wire::new(GET).encode());
    let runner = Arc::clone(&half);
    let thread = std::thread::spawn(move || runner.call(call));
    running.recv_timeout(LONG).expect("the transfer runs");
    half.close();
    assert!(fake.closed.load(Ordering::SeqCst), "the stack is let go");
    go.send(()).expect("the transfer waits");
    thread.join().expect("the call returned");
    // A host drops this answer. No reply leaves the half.
    assert_eq!(code_of(answers.try_recv().expect("one answer")), IO);

    let (late, answers) = direct_call(8, Wire::new(GET).encode());
    half.call(late);
    assert_eq!(code_of(answers.try_recv().expect("one answer")), IO);
    assert_eq!(fake.started(), 1, "nothing starts after the close");
}

#[test]
fn a_call_cancelled_before_it_starts_sends_nothing() {
    let fake = Fake::no_content();
    let half = half_over(&fake, &VECTOR_HOSTS);
    let (call, cancelled, answers) = cancellable_call(1, Wire::new(GET).encode());
    cancelled.store(true, Ordering::SeqCst);
    half.call(call);
    assert_eq!(fake.started(), 0);
    assert!(answers.try_recv().is_err(), "and answers nothing");
}
