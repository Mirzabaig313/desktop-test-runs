//! `platform::RunningCalls`, the table of the calls a half runs, and the concurrency's check.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock, Weak};

use framebind_core::plugin::PluginError;

use crate::ConfigError;
use crate::platform::{
    DEFAULT_CONCURRENCY, ErrorCode, MAX_CONCURRENCY, RunningCalls, check_concurrency,
};

#[test]
fn an_entry_lives_until_it_drops() {
    let calls = RunningCalls::new();
    let state = Arc::new("first");
    let entry = calls.register(7, &state).expect("open");
    let other = calls.register(8, &Arc::new("second")).expect("open");
    assert!(
        calls
            .get(7)
            .is_some_and(|found| Arc::ptr_eq(&found, &state))
    );
    assert!(calls.get(9).is_none(), "a call that does not run");
    assert_eq!(format!("{calls:?}"), "2");
    drop(entry);
    assert!(calls.get(7).is_none());
    assert_eq!(calls.get(8).as_deref(), Some(&"second"), "the other stays");
    drop(other);
    assert_eq!(format!("{calls:?}"), "0");
}

#[test]
fn an_id_that_runs_is_not_taken_again() {
    let calls = RunningCalls::new();
    let first = Arc::new("first");
    let entry = calls.register(7, &first).expect("open");
    assert!(calls.register(7, &Arc::new("second")).is_none());
    assert_eq!(calls.get(7).as_deref(), Some(&"first"), "the first stays");
    assert_eq!(calls.close().len(), 1);
    drop(entry);
    assert!(calls.get(7).is_none());
}

#[test]
fn an_entry_goes_when_its_call_unwinds() {
    let calls = RunningCalls::new();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _entry = calls.register(1, &Arc::new(())).expect("open");
        std::panic::resume_unwind(Box::new(()));
    }));
    assert!(unwound.is_err());
    assert!(calls.get(1).is_none());
}

#[test]
fn a_close_gives_the_running_calls_and_takes_no_more() {
    let calls = RunningCalls::new();
    let state = Arc::new(());
    let entry = calls.register(1, &state).expect("open");
    let running = calls.close();
    assert_eq!(running.len(), 1);
    assert!(Arc::ptr_eq(&running[0], &state));
    assert!(calls.register(2, &state).is_none(), "the host closed");
    assert!(calls.get(2).is_none());
    drop(entry);
    assert!(calls.close().is_empty());
}

/// A state whose drop reads the table it was in.
struct ReadsItsTable(OnceLock<Weak<RunningCalls<ReadsItsTable>>>);

impl Drop for ReadsItsTable {
    fn drop(&mut self) {
        let table = self
            .0
            .get()
            .and_then(Weak::upgrade)
            .expect("the table lives");
        assert!(
            table.calls_are_unlocked(),
            "the state drops with no lock held"
        );
    }
}

#[test]
fn a_state_drops_with_no_lock_held() {
    let calls = Arc::new(RunningCalls::new());
    let state = Arc::new(ReadsItsTable(OnceLock::new()));
    let _ = state.0.set(Arc::downgrade(&calls));
    let entry = calls.register(1, &state).expect("open");
    drop(state);
    drop(entry);
    assert_eq!(format!("{calls:?}"), "0");
}

#[test]
fn a_concurrency_outside_one_to_eight_is_refused() {
    for concurrency in [1, DEFAULT_CONCURRENCY, MAX_CONCURRENCY] {
        assert_eq!(check_concurrency(concurrency), Ok(()), "{concurrency}");
    }
    for concurrency in [0, MAX_CONCURRENCY + 1, usize::MAX] {
        let refused = check_concurrency(concurrency);
        assert_eq!(refused, Err(ConfigError::Concurrency), "{concurrency}");
    }
    assert_eq!((DEFAULT_CONCURRENCY, MAX_CONCURRENCY), (2, 8));
}

#[test]
fn a_code_is_answered_with_its_number_and_sentence() {
    let answered = PluginError::from(ErrorCode::Refused);
    let want = PluginError::Plugin {
        code: 6,
        message: "request refused".to_owned(),
    };
    assert_eq!(answered, want);
}
