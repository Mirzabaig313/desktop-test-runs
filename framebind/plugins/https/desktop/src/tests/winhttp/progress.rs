//! The record of a request's operations: which report counts, the bounds, and what ends a wait.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use framebind_plugin_https::platform::ErrorCode;

use super::super::{GET, Wire, task_of};
use crate::winhttp_rules::progress::{Bounds, Operation, Progress, Report};

const STATE: u32 = 12_019;

fn bounds(connect_timeout_ms: u32, deadline_ms: u32) -> Bounds {
    Bounds::starting_now(&task_of(&Wire {
        connect_timeout_ms,
        deadline_ms,
        ..Wire::new(GET)
    }))
}

/// Bounds no test reaches.
fn far() -> Bounds {
    bounds(30_000, 60_000)
}

#[test]
fn each_status_reads_as_its_report() {
    let of = |status, len| Report::of(status, len, || Some(12_002));
    assert_eq!(of(0x10, 0), Some(Report::Sending));
    let done = |operation, count| Some(Report::Done(operation, Some(count)));
    assert_eq!(of(0x40_0000, 9), Some(Report::Done(Operation::Send, None)));
    assert_eq!(of(0x10_0000, 4), done(Operation::Write, 12_002));
    assert_eq!(of(0x4, 0), Some(Report::Connecting));
    assert_eq!(of(0x8, 0), Some(Report::Connected));
    let without = |status| Report::of(status, 0, || None);
    let uncounted = Some(Report::Done(Operation::Write, None));
    assert_eq!(without(0x10_0000), uncounted);
    assert_eq!(without(0x20_0000), Some(Report::Failed(12_004)));
    assert_eq!(
        of(0x2_0000, 9),
        Some(Report::Done(Operation::Receive, None))
    );
    assert_eq!(of(0x8_0000, 9), done(Operation::Read, 9));
    assert_eq!(of(0x20_0000, 16), Some(Report::Failed(12_002)));
    // Handle created and closing, a redirect, an informational answer, a certificate's fault.
    for other in [0, 0x400, 0x800, 0x4000, 0x8000, 0x1_0000, u32::MAX] {
        assert_eq!(of(other, 0), None, "{other:#x}");
    }
}

#[test]
fn a_report_inside_the_call_is_kept() {
    let progress = Progress::default();
    let started = progress.start(Operation::Read, || {
        assert!(!progress.is_idle(), "the buffer is WinHTTP's");
        progress.take(Report::Done(Operation::Read, Some(5)));
        Ok(())
    });
    assert_eq!(started, Ok(()));
    assert!(progress.is_idle());
    assert_eq!(progress.wait(&far(), || false), Ok(Some(5)));
}

#[test]
fn one_operation_runs_at_a_time() {
    let progress = Progress::default();
    assert_eq!(progress.start(Operation::Read, || Ok(())), Ok(()));
    let second = progress.start(Operation::Write, || panic!("not called"));
    assert_eq!(second, Err(STATE));
    assert!(!progress.is_idle(), "the first still runs");
}

#[test]
fn a_call_that_fails_leaves_none_running() {
    let progress = Progress::default();
    assert_eq!(progress.start(Operation::Send, || Err(87)), Err(87));
    assert!(progress.is_idle());
}

#[test]
fn a_report_of_another_operation_changes_nothing() {
    let progress = Progress::default();
    progress.take(Report::Failed(12_030));
    progress.take(Report::Done(Operation::Read, Some(7)));
    assert_eq!(progress.start(Operation::Write, || Ok(())), Ok(()));
    progress.take(Report::Done(Operation::Read, Some(7)));
    assert!(!progress.is_idle(), "the write still uses the buffer");
    progress.take(Report::Done(Operation::Write, Some(3)));
    progress.take(Report::Failed(12_030));
    assert_eq!(progress.wait(&far(), || false), Ok(Some(3)));
}

#[test]
fn a_failure_reads_as_its_code() {
    for (error, code) in [
        (12_007, ErrorCode::Connect),
        (12_002, ErrorCode::Timeout),
        (12_175, ErrorCode::Tls),
        (12_032, ErrorCode::Io),
    ] {
        let progress = Progress::default();
        assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
        progress.take(Report::Failed(error));
        assert_eq!(progress.wait(&far(), || false), Err(code), "{error}");
    }
}

#[test]
fn the_connect_bound_ends_with_the_connection() {
    let ms = Duration::from_millis;
    let bounds = bounds(100, 1_000);
    assert_eq!(bounds.left(ms(40), false), Ok(ms(60)));
    assert_eq!(bounds.left(ms(100), false), Err(ErrorCode::Timeout));
    assert_eq!(bounds.left(ms(100), true), Ok(ms(900)));
    assert_eq!(bounds.left(ms(1_000), true), Err(ErrorCode::Timeout));
    assert_eq!(bounds.left(ms(5_000), true), Err(ErrorCode::Timeout));
    // A deadline shorter than the connect bound holds before the connection too.
    assert_eq!(
        self::bounds(900, 50).left(ms(50), false),
        Err(ErrorCode::Timeout)
    );
}

#[test]
fn a_second_try_has_the_connect_bound_anew() {
    let ms = Duration::from_millis;
    let again = bounds(100, 1_000).connecting_anew(ms(400));
    assert_eq!(again.left(ms(450), false), Ok(ms(50)));
    assert_eq!(again.left(ms(500), false), Err(ErrorCode::Timeout));
    // The deadline is the whole call's.
    assert_eq!(again.left(ms(450), true), Ok(ms(550)));
    assert_eq!(again.left(ms(1_000), true), Err(ErrorCode::Timeout));
}

#[test]
fn a_connection_lifts_the_connect_bound() {
    for report in [Report::Sending, Report::Done(Operation::Send, Some(0))] {
        let progress = Progress::default();
        assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
        assert!(!progress.take(report));
        if report == Report::Sending {
            progress.take(Report::Done(Operation::Send, Some(0)));
        }
        // A connect bound of 1 ms is over once the clock is read twice a millisecond apart.
        let short = bounds(1, 60_000);
        while short.left(short.elapsed(), false).is_ok() {
            std::hint::spin_loop();
        }
        assert_eq!(progress.wait(&short, || false), Ok(Some(0)), "{report:?}");
    }
}

#[test]
fn an_operation_with_no_report_sleeps_to_its_bound() {
    let progress = Progress::default();
    assert_eq!(progress.start(Operation::Receive, || Ok(())), Ok(()));
    let looks = Cell::new(0);
    let look = || {
        looks.set(looks.get() + 1);
        false
    };
    let ended = progress.wait(&bounds(30, 30), look);
    assert_eq!(ended, Err(ErrorCode::Timeout));
    assert!(!progress.is_idle(), "WinHTTP still has the buffer");
    // It sleeps and does not spin. The system can wake it early, on a slow machine a few times, which
    // is far from the looks of a loop with no sleep.
    assert!(looks.get() < 1_000, "{} looks", looks.get());
}

#[test]
fn a_wake_ends_a_wait_with_no_report() {
    let progress = Progress::default();
    assert_eq!(progress.start(Operation::Receive, || Ok(())), Ok(()));
    let stop = AtomicBool::new(false);
    let (waiting_to, waiting) = channel();
    std::thread::scope(|scope| {
        let (stop, progress) = (&stop, &progress);
        scope.spawn(move || {
            waiting.recv().expect("the wait began");
            stop.store(true, Ordering::SeqCst);
            progress.wake();
        });
        let should_stop = || {
            // Read first: the look that lets the other thread go on has seen no stop.
            let is_set = stop.load(Ordering::SeqCst);
            let _ = waiting_to.send(());
            is_set
        };
        assert_eq!(progress.wait(&far(), should_stop), Err(ErrorCode::Io));
    });
}

#[test]
fn a_report_from_another_thread_ends_the_wait() {
    let progress = Progress::default();
    std::thread::scope(|scope| {
        assert_eq!(progress.start(Operation::Read, || Ok(())), Ok(()));
        scope.spawn(|| progress.take(Report::Done(Operation::Read, Some(1))));
        assert_eq!(progress.wait(&far(), || false), Ok(Some(1)));
    });
}

/// A write whose headers are out, after a proxy's `CONNECT`.
fn sent_write(has_body: bool) -> Progress {
    let progress = Progress::default();
    progress.send_once(has_body);
    assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
    for report in [
        Report::Connecting,
        Report::Connected,
        Report::Sending,
        Report::Sending,
    ] {
        assert!(!progress.take(report), "{report:?}");
    }
    progress.take(Report::Done(Operation::Send, None));
    progress
}

#[test]
fn a_write_sent_again_is_closed_in_that_report() {
    for sign in [Report::Sending, Report::Connecting] {
        // With a body, all of it is out once the answer is asked for: a 408 is one that WinHTTP can
        // send a request again for.
        let progress = sent_write(true);
        assert_eq!(progress.wait(&far(), || false), Ok(None));
        assert_eq!(progress.start(Operation::Receive, || Ok(())), Ok(()));
        assert!(progress.take(sign), "{sign:?}");
        assert!(!progress.take(sign), "said once");
        // An end that comes after the close.
        assert!(!progress.take(Report::Done(Operation::Receive, None)));
        progress.give_up();
        assert_eq!(progress.wait(&far(), || false), Err(ErrorCode::Io));

        // With none, once its headers are.
        let progress = sent_write(false);
        assert!(progress.take(sign), "{sign:?}");
        progress.give_up();
        assert_eq!(progress.wait(&far(), || false), Err(ErrorCode::Io));
    }
}

#[test]
fn a_get_can_be_sent_again() {
    let progress = Progress::default();
    assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
    let reports = [
        Report::Sending,
        Report::Done(Operation::Send, None),
        Report::Connecting,
        Report::Connected,
        Report::Sending,
    ];
    assert!(reports.iter().all(|report| !progress.take(*report)));
}

#[test]
fn nothing_starts_on_a_closed_request() {
    // Its end was there before the report that closed it, and is read after.
    let progress = sent_write(false);
    assert!(progress.take(Report::Connecting));
    assert_eq!(progress.wait(&far(), || false), Ok(None));
    let started = progress.start(Operation::Receive, || panic!("the handle is closed"));
    assert_eq!(started, Err(STATE));
}

#[test]
fn a_request_is_not_closed_under_a_call_that_may_not_have_begun() {
    let progress = sent_write(true);
    assert_eq!(progress.wait(&far(), || false), Ok(None));
    let started = progress.start(Operation::Receive, || {
        // Another thread's report, before this one is inside WinHTTP.
        std::thread::scope(|scope| {
            let other = scope.spawn(|| progress.take(Report::Connecting));
            assert!(!other.join().expect("no panic"), "it is not closed there");
        });
        Ok(())
    });
    assert_eq!(started, Ok(()));
    assert_eq!(progress.wait(&far(), || false), Err(ErrorCode::Io));
    // The report of the call itself, inside it, closes.
    let progress = sent_write(true);
    let started = progress.start(Operation::Receive, || {
        assert!(progress.take(Report::Connecting));
        Err(12_017)
    });
    assert_eq!(started, Err(12_017));
}

#[test]
fn a_write_that_began_to_go_out_is_no_failed_connection() {
    let fail = |is_write, reports: &[Report]| {
        let progress = Progress::default();
        if is_write {
            progress.send_once(true);
        }
        assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
        for report in reports {
            assert!(!progress.take(*report));
        }
        assert!(!progress.take(Report::Failed(12_029)));
        assert_eq!(progress.code_of(12_175), ErrorCode::Tls, "a proxy's tunnel");
        let ended = progress.wait(&far(), || false).expect_err("it failed");
        assert_eq!(progress.code_of(12_029), ended);
        ended
    };
    let out = [Report::Connecting, Report::Connected, Report::Sending];
    assert_eq!(fail(true, &out[..1]), ErrorCode::Connect);
    assert_eq!(fail(true, &out), ErrorCode::Io);
    assert_eq!(fail(false, &out), ErrorCode::Connect);
}

#[test]
fn a_report_for_each_piece_is_no_second_sending() {
    let progress = sent_write(true);
    assert_eq!(progress.wait(&far(), || false), Ok(None));
    assert_eq!(progress.start(Operation::Write, || Ok(())), Ok(()));
    progress.take(Report::Sending);
    progress.take(Report::Done(Operation::Write, Some(1)));
    // One that comes late, before the answer is asked for.
    progress.take(Report::Sending);
    assert_eq!(progress.wait(&far(), || false), Ok(Some(1)));
    assert_eq!(progress.sendings(), 4);
    assert_eq!(progress.start(Operation::Receive, || Ok(())), Ok(()));
    progress.take(Report::Done(Operation::Receive, None));
    // The answer is there: nothing after it counts.
    assert!(!progress.take(Report::Connecting));
    assert_eq!(progress.wait(&far(), || false), Ok(None));
}

#[test]
fn a_connection_begun_is_no_connection() {
    let progress = Progress::default();
    assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
    progress.take(Report::Connecting);
    let over = bounds(1, 60_000);
    while over.left(over.elapsed(), false).is_ok() {
        std::hint::spin_loop();
    }
    let (looks, is_done) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|scope| {
        let (progress, is_done) = (&progress, &is_done);
        scope.spawn(move || {
            while !is_done.load(Ordering::SeqCst) {
                progress.wake();
                std::thread::yield_now();
            }
        });
        // A wait that went on past the connect bound would look again, and end with `Io`.
        let ended = progress.wait(&over, || looks.swap(true, Ordering::SeqCst));
        is_done.store(true, Ordering::SeqCst);
        assert_eq!(ended, Err(ErrorCode::Timeout));
    });
}

/// A request that needs a new connection, its send running.
fn needing_a_new_connection() -> Progress {
    let progress = Progress::default();
    progress.needs_a_new_connection();
    progress.send_once(false);
    assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
    progress
}

#[test]
fn a_write_on_a_kept_connection_is_closed_before_it_goes_out() {
    // A Windows that reports no sending says it at the end of the send.
    for sign in [Report::Sending, Report::Done(Operation::Send, None)] {
        let progress = needing_a_new_connection();
        assert!(progress.take(sign), "{sign:?}");
        assert!(
            !progress.take(sign) && !progress.take(Report::Connecting),
            "said once"
        );
        // "The operation may complete successfully rather than being cancelled."
        assert!(!progress.take(Report::Done(Operation::Send, None)));
        assert!(!progress.is_idle(), "no end of it counts");
        assert!(!progress.was_given_up(), "not before the close");
        progress.give_up();
        assert!(progress.was_given_up());
        assert_eq!(progress.wait(&far(), || false), Err(ErrorCode::Io));
        assert!(!progress.lost_a_kept_connection(), "it is not sent again");
    }
}

#[test]
fn the_end_of_a_closed_write_is_an_error() {
    let progress = needing_a_new_connection();
    assert!(progress.take(Report::Sending));
    // `ERROR_WINHTTP_OPERATION_CANCELLED`, which the close brings.
    assert!(!progress.take(Report::Failed(12_017)));
    assert_eq!(progress.wait(&far(), || false), Err(ErrorCode::Io));
    assert!(!progress.lost_a_kept_connection());
}

#[test]
fn a_write_on_a_new_connection_goes_on() {
    let progress = needing_a_new_connection();
    // Two addresses, a proxy's `CONNECT`, the request.
    for report in [
        Report::Connecting,
        Report::Connecting,
        Report::Connected,
        Report::Sending,
        Report::Sending,
        Report::Done(Operation::Send, None),
    ] {
        assert!(!progress.take(report), "{report:?}");
    }
    assert_eq!(progress.wait(&far(), || false), Ok(None));
}

#[test]
fn a_request_with_no_such_need_takes_a_kept_connection() {
    let progress = Progress::default();
    assert_eq!(progress.start(Operation::Send, || Ok(())), Ok(()));
    assert!(!progress.take(Report::Sending));
    assert!(!progress.take(Report::Done(Operation::Send, None)));
    assert_eq!(progress.wait(&far(), || false), Ok(None));
}

/// What the machine tests stand on to see a write closed: WinHTTP gives none a kept connection.
#[test]
fn a_hidden_connection_is_none() {
    let progress = needing_a_new_connection();
    progress.hide_new_connections();
    assert!(!progress.take(Report::Connecting));
    assert!(!progress.take(Report::Connected));
    assert!(progress.take(Report::Sending));
}

#[test]
fn a_connection_that_failed_is_none() {
    // The first address's is there and fails in its handshake; the second is not there yet.
    for reports in [
        &[Report::Connecting][..],
        &[Report::Connecting, Report::Connected, Report::Connecting],
    ] {
        let progress = needing_a_new_connection();
        assert!(reports.iter().all(|report| !progress.take(*report)));
        assert!(progress.take(Report::Sending), "{reports:?}");
    }
}
