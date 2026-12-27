use std::mem::{offset_of, size_of};

use rustix::event::{EventfdFlags, eventfd};
use rustix::process::{Signal, getpid, kill_process};

use super::*;
use crate::test_support::assert_c_compiles;

#[test]
fn the_declared_struct_matches_the_headers() {
    assert_c_compiles(&format!(
        "#define _GNU_SOURCE\n\
         #include <signal.h>\n\
         #include <stddef.h>\n\
         _Static_assert(sizeof(struct sigaction) == {}, \"size\");\n\
         _Static_assert(offsetof(struct sigaction, sa_handler) == {}, \"handler\");\n\
         _Static_assert(offsetof(struct sigaction, sa_mask) == {}, \"mask\");\n\
         _Static_assert(offsetof(struct sigaction, sa_flags) == {}, \"flags\");\n\
         _Static_assert(offsetof(struct sigaction, sa_restorer) == {}, \"restorer\");\n\
         _Static_assert(SIGINT == {SIGINT} && SIGTERM == {SIGTERM}, \"signals\");\n\
         _Static_assert(SA_RESETHAND == (int){}u, \"SA_RESETHAND\");\n\
         _Static_assert(SA_RESTART == {SA_RESTART}, \"SA_RESTART\");\n",
        size_of::<SigAction>(),
        offset_of!(SigAction, handler),
        offset_of!(SigAction, mask),
        offset_of!(SigAction, flags),
        offset_of!(SigAction, restorer),
        SA_RESETHAND.cast_unsigned(),
    ));
}

fn handler_of(signal: c_int) -> usize {
    action_of(signal).expect("the action is read").handler
}

/// One test, since a signal's action is the process's. Each signal is sent once, while it is
/// handled: a second one would end the tests.
#[test]
fn a_signal_asks_once_and_wakes_the_loop() {
    let wake = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).expect("an eventfd");
    let wake = Arc::new(wake);
    let read = || {
        let mut count = [0u8; 8];
        rustix::io::read(&*wake, &mut count).map(|_| u64::from_ne_bytes(count))
    };
    // A shell starts a background job with `SIGINT` ignored, and the host then leaves it so.
    for signal in SIGNALS {
        assert!(set_action(signal, &SigAction::of(SIG_DFL, 0)));
    }
    let signals = EndSignals::take(Arc::clone(&wake));
    assert!(!signals.asked());
    for (signal, number) in [(Signal::TERM, SIGTERM), (Signal::INT, SIGINT)] {
        assert_ne!(handler_of(number), SIG_DFL, "taken over");
        kill_process(getpid(), signal).expect("sent");
        // The kernel hands it to a thread of its choice before that thread goes on.
        while !ASKED.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        assert!(signals.asked());
        assert!(!signals.asked(), "and only once");
        while read() != Ok(1) {
            std::thread::yield_now();
        }
        assert_eq!(handler_of(number), SIG_DFL, "a second one ends the process");
    }
    drop(signals);

    // A process started with a signal ignored goes on ignoring it.
    assert!(set_action(SIGINT, &SigAction::of(SIG_IGN, 0)));
    let signals = EndSignals::take(Arc::clone(&wake));
    assert_eq!(handler_of(SIGINT), SIG_IGN);
    assert_ne!(handler_of(SIGTERM), SIG_DFL);
    drop(signals);
    assert_eq!(handler_of(SIGINT), SIG_IGN, "not ours to give back");
    assert_eq!(handler_of(SIGTERM), SIG_DFL);
    assert!(set_action(SIGINT, &SigAction::of(SIG_DFL, 0)));
}
