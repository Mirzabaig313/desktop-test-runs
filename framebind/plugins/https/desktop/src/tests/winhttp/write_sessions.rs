//! Which write goes through which session, with numbers in place of sessions.

use std::cell::Cell;
use std::sync::Arc;

use framebind_plugin_https::platform::{ErrorCode, MAX_CONCURRENCY};

use crate::winhttp_rules::write_sessions::WriteSessions;

/// A session that is closed when the last count of it drops.
type Session = Arc<u32>;

/// The sessions of a half that opened one, and what opens the next, numbered from 1 on.
fn opened() -> (
    WriteSessions<Session>,
    impl Fn() -> Result<Session, ErrorCode>,
) {
    let last = Cell::new(0);
    let open = move || {
        last.set(last.get() + 1);
        Ok(Arc::new(last.get()))
    };
    (WriteSessions::new(Arc::new(0)), open)
}

#[test]
fn a_whole_response_hands_its_session_on() {
    let (sessions, open) = opened();
    for _ in 0..3 {
        let session = sessions.take(&open).expect("a session");
        assert_eq!(*session, 0);
        sessions.end(Some(session), Ok(()));
    }
    assert_eq!(sessions.spares(), 1);
}

#[test]
fn any_other_end_closes_its_session() {
    use ErrorCode::{Connect, Io, Refused, Timeout, Tls, TooLarge};
    let (sessions, open) = opened();
    for (number, code) in (0..).zip([Connect, Timeout, Tls, Io, TooLarge, Refused]) {
        let session = sessions.take(&open).expect("a session");
        assert_eq!(*session, number, "a new one before {code:?}");
        let open_yet = Arc::downgrade(&session);
        sessions.end(Some(session), Err(code));
        assert_eq!(open_yet.strong_count(), 0, "{code:?}");
        assert_eq!(sessions.spares(), 0);
    }
}

#[test]
fn no_two_calls_share_a_session() {
    let (sessions, open) = opened();
    let calls: Vec<Session> = (0..MAX_CONCURRENCY)
        .map(|_| sessions.take(&open).expect("a session"))
        .collect();
    let mut numbers: Vec<u32> = calls.iter().map(|session| **session).collect();
    numbers.dedup();
    assert_eq!(numbers.len(), MAX_CONCURRENCY);
    calls
        .into_iter()
        .for_each(|session| sessions.end(Some(session), Ok(())));
    assert_eq!(sessions.spares(), MAX_CONCURRENCY);
    // One more than there are calls at once.
    let late = Arc::new(99);
    let open_yet = Arc::downgrade(&late);
    sessions.end(Some(late), Ok(()));
    assert_eq!(sessions.spares(), MAX_CONCURRENCY);
    assert_eq!(open_yet.strong_count(), 0);
}

#[test]
fn a_session_that_does_not_open_is_an_error() {
    let (sessions, open) = opened();
    let _first = sessions.take(&open).expect("a session");
    let refused = sessions.take(|| Err(ErrorCode::Io));
    assert_eq!(refused, Err(ErrorCode::Io));
}

#[test]
fn a_call_with_no_such_session_changes_nothing() {
    let (sessions, _) = opened();
    sessions.end(None, Err(ErrorCode::Timeout));
    sessions.end(None, Ok(()));
    assert_eq!(sessions.spares(), 1);
}
