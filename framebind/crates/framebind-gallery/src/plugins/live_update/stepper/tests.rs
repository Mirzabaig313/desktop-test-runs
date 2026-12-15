//! The step thread's loop and its sends, with no clock: a zero period makes `recv_timeout`
//! answer at once, which stands for a period that ran out.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use framebind_core::{Runtime, UI_CHANNEL_CAPACITY, create_scope, ui_channel};

use super::seam::HANG_GUARD;
use super::{Command, MAX_QUEUED_COMMANDS, StepEvent, guarded, run_steps, send_step};

/// A panic payload whose own drop panics: with a `Bomb` inside, the payload that drop panics
/// with panics on drop in turn.
struct Bomb {
    inner: Option<Box<Bomb>>,
}

impl Drop for Bomb {
    fn drop(&mut self) {
        match self.inner.take() {
            Some(inner) => std::panic::panic_any(*inner),
            None => panic!("the payload's own drop"),
        }
    }
}

impl Bomb {
    fn nested() -> Bomb {
        Bomb {
            inner: Some(Box::new(Bomb { inner: None })),
        }
    }
}

#[test]
fn a_period_that_runs_out_is_a_step() {
    let (commands, queue) = mpsc::sync_channel(MAX_QUEUED_COMMANDS);
    let (made, steps) = mpsc::channel();
    let looping = thread::spawn(move || {
        run_steps(&queue, Duration::ZERO, || made.send(()).is_ok());
    });
    // A bounded wait: a loop that makes no step on a timeout never answers.
    let mut received = 0;
    while received < 3 && steps.recv_timeout(HANG_GUARD).is_ok() {
        received += 1;
    }
    commands.send(Command::Stop).expect("the loop is running");
    looping.join().expect("the loop ends on Stop");
    assert_eq!(received, 3, "each period that runs out sends a step");
}

#[test]
fn a_stop_ends_the_loop_before_a_step() {
    let (commands, queue) = mpsc::sync_channel(MAX_QUEUED_COMMANDS);
    commands.send(Command::Stop).expect("room for one command");
    run_steps(&queue, Duration::ZERO, || panic!("no step after a stop"));
}

#[test]
fn a_dropped_owner_ends_the_loop() {
    let (commands, queue) = mpsc::sync_channel::<Command>(MAX_QUEUED_COMMANDS);
    drop(commands);
    run_steps(&queue, Duration::ZERO, || {
        panic!("no step without an owner")
    });
}

#[test]
fn a_closed_receiver_ends_the_sends() {
    Runtime::new().enter(|| {
        let scope = create_scope(None);
        let steps = scope.run(|| ui_channel(|_: StepEvent| {}));
        assert!(send_step(&steps, 1), "a live receiver takes the step");
        scope.dispose();
        assert!(!send_step(&steps, 1), "a gone receiver ends the thread");
    });
}

#[test]
fn a_full_queue_skips_a_step_and_continues() {
    Runtime::new().enter(|| {
        let steps = ui_channel(|_: StepEvent| {});
        for _ in 0..UI_CHANNEL_CAPACITY {
            assert!(send_step(&steps, 1));
        }
        assert!(
            send_step(&steps, 1),
            "the 257th is refused as full, not closed"
        );
    });
}

#[test]
fn a_panic_in_the_thread_stays_in_it() {
    assert!(!guarded(|| panic!("the wake hook broke")));
    assert!(guarded(|| {}), "a body that finishes says so");
}

#[test]
fn a_payload_that_panics_on_drop_is_leaked() {
    // The payload's drop panics with a second payload whose drop panics too: dropping that one
    // would unwind out of `guarded`.
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        guarded(|| std::panic::panic_any(Bomb::nested()))
    }));
    assert_eq!(outcome.ok(), Some(false), "no panic leaves `guarded`");
}
