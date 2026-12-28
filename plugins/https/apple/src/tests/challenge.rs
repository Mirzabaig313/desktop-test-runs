use std::sync::atomic::Ordering;

use framebind_core::plugin::PlatformHalf;
use framebind_plugin_https::platform::{ErrorCode, ReplyWriter};

use super::fake::CANCELLED;
use super::{GET, Running, Wire, vector_half};
use crate::engine::{Flow, TaskEnd};

const KEPT: &str = "WWW-Authenticate";

const BASIC: &str = "Basic realm=\"api\"";

fn keeping() -> Vec<u8> {
    let mut wire = Wire::to(GET, "/auth");
    wire.kept = vec![KEPT.to_owned()];
    wire.encode()
}

fn empty_reply(status: i64, value: &str) -> Vec<u8> {
    let writer = ReplyWriter::new(status, &[Some(value)], 0, Wire::to(GET, "/").max_body_bytes)
        .expect("a valid status and kept value");
    writer.finish()
}

#[test]
fn a_challenged_401_answers_with_an_empty_body() {
    for status in [401, 407] {
        let (fake, half) = vector_half();
        let call = Running::send(&half, 1, keeping());
        let task = fake.wait_started(1);
        fake.challenge(task, status, &[(KEPT, BASIC)]);
        fake.end(task, TaskEnd::UrlError(CANCELLED));
        let answer = call.answer().expect("a reply");
        assert_eq!(*answer, empty_reply(status, BASIC), "{status}");
    }
}

#[test]
fn a_cancel_after_a_challenge_answers_nothing() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, keeping());
    let task = fake.wait_started(1);
    fake.challenge(task, 401, &[(KEPT, BASIC)]);
    // The host's cancel ends the task with the cancel code before the delegate's does.
    call.cancel(&half);
    call.answers_nothing();
}

#[test]
fn a_close_after_a_challenge_answers_nothing() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, keeping());
    let task = fake.wait_started(1);
    fake.challenge(task, 401, &[(KEPT, BASIC)]);
    // The host's close sets the call's flag, then runs the half's close.
    call.cancelled.store(true, Ordering::SeqCst);
    half.close();
    call.answers_nothing();
}

#[test]
fn a_close_reaches_a_challenged_call() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, keeping());
    let task = fake.wait_started(1);
    fake.challenge(task, 401, &[(KEPT, BASIC)]);
    // With no flag set, only the reason the close records keeps the challenge's reply back: the
    // task ends with the same cancel code either way.
    half.close();
    assert_eq!(call.code(), ErrorCode::Io.code());
}

#[test]
fn a_challenge_with_a_refused_value_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, keeping());
    let task = fake.wait_started(1);
    fake.challenge(task, 401, &[(KEPT, "Basic\rrealm")]);
    fake.end(task, TaskEnd::UrlError(CANCELLED));
    assert_eq!(call.code(), ErrorCode::Io.code());
}

#[test]
fn a_body_after_a_challenge_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, keeping());
    let task = fake.wait_started(1);
    fake.challenge(task, 401, &[(KEPT, BASIC)]);
    assert_eq!(fake.data(task, b"denied"), Flow::Cancel);
    assert_eq!(call.code(), ErrorCode::Io.code());
}

#[test]
fn a_timeout_after_a_challenge_answers_timeout() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, keeping());
    let task = fake.wait_started(1);
    fake.challenge(task, 401, &[(KEPT, BASIC)]);
    fake.end(task, TaskEnd::UrlError(-1001));
    assert_eq!(call.code(), ErrorCode::Timeout.code());
}

#[test]
fn a_cancel_code_with_no_challenge_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, keeping());
    let task = fake.wait_started(1);
    fake.end(task, TaskEnd::UrlError(CANCELLED));
    assert_eq!(call.code(), ErrorCode::Io.code());
}
