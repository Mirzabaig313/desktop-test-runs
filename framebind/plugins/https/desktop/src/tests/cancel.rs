//! Cancel and close: both reach a running transfer through its progress check, return while it
//! blocks, and let nothing start after them.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use framebind_plugin_https::platform::{ErrorCode, SEND};

use super::{Fake, GET, IO, Wire, code_of, driver_over, feed, lock};
use crate::engine::Flow;

/// A hang guard only.
const LONG: Duration = Duration::from_secs(10);

/// A fake that says when it runs, waits for `go`, then ends as a transfer whose progress check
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
    let half = super::half_over(&fake, &super::VECTOR_HOSTS);
    let (call, answers) = super::wipes::direct_call(7, Wire::new(GET).encode());
    let runner = Arc::clone(&half);
    let thread = std::thread::spawn(move || {
        use framebind_core::plugin::PlatformHalf as _;
        runner.call(call);
    });
    running.recv_timeout(LONG).expect("the transfer runs");
    framebind_core::plugin::PlatformHalf::close(half.as_ref());
    assert!(fake.closed.load(Ordering::SeqCst), "the stack is let go");
    go.send(()).expect("the transfer waits");
    thread.join().expect("the call returned");
    // A host drops this answer; no reply leaves the half.
    assert_eq!(code_of(answers.try_recv().expect("one answer")), IO);

    let (late, answers) = super::wipes::direct_call(8, Wire::new(GET).encode());
    framebind_core::plugin::PlatformHalf::call(half.as_ref(), late);
    assert_eq!(code_of(answers.try_recv().expect("one answer")), IO);
    assert_eq!(fake.started(), 1, "nothing starts after the close");
}

#[test]
fn a_call_cancelled_before_it_starts_sends_nothing() {
    let fake = Fake::no_content();
    let half = super::half_over(&fake, &super::VECTOR_HOSTS);
    let (call, cancelled, answers) = super::wipes::cancellable_call(1, Wire::new(GET).encode());
    cancelled.store(true, Ordering::SeqCst);
    framebind_core::plugin::PlatformHalf::call(half.as_ref(), call);
    assert_eq!(fake.started(), 0);
    assert!(answers.try_recv().is_err(), "and answers nothing");
}
