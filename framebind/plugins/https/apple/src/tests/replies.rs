//! The reply built from the session's events: each reply vector, the body cap, a refused
//! response, a panicking callback, and the wipes on each way a call ends.

use framebind_plugin_https::platform::ErrorCode;
use framebind_test::free_spy::watch;
use zeroize::Zeroizing;

use super::{GET, MARKER, Running, Wire, vector, vector_half, vector_names};
use crate::engine::fault::{EntryPoint, panic_at};
use crate::engine::{Disposition, Flow, TaskEnd};

/// One reply vector: the request's kept names and body cap, then what the session delivers.
struct ReplyCase {
    name: &'static str,
    kept: &'static [&'static str],
    cap: u32,
    status: i64,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

const DEFAULT_CAP: u32 = 33_554_432;

fn case(name: &'static str, kept: &'static [&'static str], status: i64) -> ReplyCase {
    ReplyCase {
        name,
        kept,
        cap: DEFAULT_CAP,
        status,
        headers: Vec::new(),
        body: Vec::new(),
    }
}

/// The reply lines, each written from its comment.
fn reply_cases() -> Vec<ReplyCase> {
    vec![
        ReplyCase {
            body: b"{\"ok\":true}".to_vec(),
            ..case("reply-ok-json", &[], 200)
        },
        ReplyCase {
            headers: vec![("Retry-After", "120".to_owned())],
            ..case("reply-kept-headers", &["Retry-After", "ETag"], 429)
        },
        ReplyCase {
            headers: vec![("ETag", String::new())],
            ..case("reply-kept-empty-value", &["ETag"], 304)
        },
        ReplyCase {
            headers: vec![("ETag", "a".repeat(1024))],
            ..case("reply-kept-value-at-cap", &["ETag"], 200)
        },
        case("reply-status-100", &[], 100),
        case("reply-status-599", &[], 599),
        ReplyCase {
            cap: 1024,
            body: vec![b'a'; 1024],
            ..case("reply-body-at-cap-filled", &[], 200)
        },
        ReplyCase {
            headers: vec![("ETag", "a\tb ~".to_owned())],
            ..case("reply-kept-value-with-tab", &["ETag"], 200)
        },
    ]
}

/// The vector's message: its hex, and for a `-filled` line its body of `a`s.
fn reply_message(name: &str) -> Vec<u8> {
    let mut bytes = vector(name);
    if name.ends_with("-filled") {
        let at = bytes.len() - 4;
        let len = u32::from_le_bytes(bytes[at..].try_into().expect("four bytes"));
        bytes.extend(std::iter::repeat_n(b'a', len as usize));
    }
    bytes
}

#[test]
fn each_reply_vector_is_written_as_listed() {
    let cases = reply_cases();
    let names: Vec<&str> = cases.iter().map(|c| c.name).collect();
    let mut listed = vector_names("reply-");
    listed.sort();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(listed, sorted, "every reply line");
    let (fake, half) = vector_half();
    for (at, case) in cases.iter().enumerate() {
        let request = Wire {
            kept: case.kept.iter().map(|k| (*k).to_owned()).collect(),
            max_body_bytes: case.cap,
            ..Wire::to(GET, "/a")
        };
        let call = Running::send(&half, at as u64, request.encode());
        let task = fake.wait_started(at + 1);
        let headers: Vec<(&str, &str)> =
            case.headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        assert_eq!(
            fake.respond(task, case.status, &headers, -1),
            Disposition::Allow
        );
        // Two chunks, so a reply of unknown length grows.
        let (first, second) = case.body.split_at(case.body.len() / 2);
        assert_eq!(fake.data(task, first), Flow::Continue, "{}", case.name);
        assert_eq!(fake.data(task, second), Flow::Continue, "{}", case.name);
        fake.end(task, TaskEnd::Finished);
        let reply = call.answer().expect("a reply");
        assert_eq!(
            reply.as_slice(),
            reply_message(case.name).as_slice(),
            "{}",
            case.name
        );
    }
}

#[test]
fn a_body_past_the_cap_answers_too_large() {
    let (fake, half) = vector_half();
    let request = Wire {
        max_body_bytes: 64,
        ..Wire::marked_post()
    };
    let call = Running::send(&half, 1, request.encode());
    let task = fake.wait_started(1);
    let chunk = Zeroizing::new(MARKER.as_bytes().to_vec());
    let (flows, freed) = watch(MARKER, || {
        assert_eq!(fake.respond(task, 200, &[], 1_000_000), Disposition::Allow);
        [
            fake.data(task, &chunk),
            fake.data(task, &chunk),
            fake.data(task, &chunk),
        ]
    });
    assert_eq!(flows, [Flow::Continue, Flow::Continue, Flow::Cancel]);
    assert_eq!(
        freed, 0,
        "the reply past its cap is wiped before it is freed"
    );
    assert_eq!(fake.cancels(), vec![task], "the task is cancelled");
    assert_eq!(call.code(), ErrorCode::TooLarge.code());
}

#[test]
fn a_refused_response_answers_io() {
    let long = "v".repeat(1025);
    let responses: [(i64, Vec<(&str, &str)>); 4] = [
        (99, Vec::new()),
        (600, Vec::new()),
        (200, vec![("ETag", long.as_str())]),
        (200, vec![("ETag", "a\rb")]),
    ];
    let (fake, half) = vector_half();
    for (at, (status, headers)) in responses.iter().enumerate() {
        let request = Wire {
            kept: vec!["ETag".to_owned()],
            ..Wire::to(GET, "/a")
        };
        let call = Running::send(&half, at as u64, request.encode());
        let task = fake.wait_started(at + 1);
        assert_eq!(
            fake.respond(task, *status, headers, 0),
            Disposition::Cancel,
            "{status}"
        );
        assert_eq!(call.code(), ErrorCode::Io.code(), "{status}");
    }
}

#[test]
fn data_before_a_response_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, vector("request-get-no-body"));
    let task = fake.wait_started(1);
    assert_eq!(fake.data(task, b"early"), Flow::Cancel);
    assert_eq!(call.code(), ErrorCode::Io.code());
}

#[test]
fn a_panicking_callback_answers_io_then_calls_run() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, vector("request-kept-names"));
    let task = fake.wait_started(1);
    assert_eq!(fake.respond_panicking(task), Disposition::Cancel);
    assert_eq!(call.code(), ErrorCode::Io.code(), "the panic ends the call");
    let next = Running::send(&half, 2, vector("request-get-no-body"));
    let task = fake.wait_started(2);
    assert_eq!(fake.respond(task, 200, &[], 0), Disposition::Allow);
    fake.end(task, TaskEnd::Finished);
    assert!(next.answer().is_ok(), "the next call runs");
}

#[test]
fn a_reply_and_a_failure_wipe_every_copy() {
    let (fake, half) = vector_half();
    let marked = || Wire {
        kept: vec!["X-Token".to_owned()],
        ..Wire::marked_post()
    };
    let chunk = Zeroizing::new(MARKER.as_bytes().to_vec());
    let headers = [("X-Token", MARKER)];
    let call = Running::send(&half, 1, marked().encode());
    let task = fake.wait_started(1);
    let ((), freed) = watch(MARKER, || {
        fake.respond(task, 200, &headers, -1);
        fake.data(task, &chunk);
        fake.end(task, TaskEnd::Finished);
    });
    assert_eq!(freed, 0, "the session's side of a reply");
    let reply = call.answer().expect("a reply");
    assert!(reply.windows(MARKER.len()).any(|w| w == MARKER.as_bytes()));
    let call = Running::send(&half, 2, marked().encode());
    let task = fake.wait_started(2);
    let ((), freed) = watch(MARKER, || {
        fake.respond(task, 200, &headers, -1);
        fake.data(task, &chunk);
        fake.end(task, TaskEnd::UrlError(-1005));
    });
    assert_eq!(freed, 0, "the session's side of a failure");
    assert_eq!(call.code(), ErrorCode::Io.code(), "connection lost");
}

#[test]
fn a_second_response_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, vector("request-get-no-body"));
    let task = fake.wait_started(1);
    assert_eq!(fake.respond(task, 200, &[], 0), Disposition::Allow);
    assert_eq!(fake.respond(task, 200, &[], 0), Disposition::Cancel);
    assert_eq!(
        fake.cancels(),
        Vec::new(),
        "the response's own cancel ends the task"
    );
    assert_eq!(call.code(), ErrorCode::Io.code());
}

#[test]
fn an_end_with_no_response_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, vector("request-get-no-body"));
    let task = fake.wait_started(1);
    fake.end(task, TaskEnd::Finished);
    assert_eq!(call.code(), ErrorCode::Io.code());
}

#[test]
fn a_panicking_body_callback_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, vector("request-get-no-body"));
    let task = fake.wait_started(1);
    assert_eq!(fake.respond(task, 200, &[], -1), Disposition::Allow);
    panic_at(EntryPoint::Body);
    assert_eq!(fake.data(task, b"chunk"), Flow::Cancel);
    assert_eq!(call.code(), ErrorCode::Io.code(), "the panic ends the call");
}

#[test]
fn a_panicking_end_callback_answers_io() {
    let (fake, half) = vector_half();
    let call = Running::send(&half, 1, vector("request-get-no-body"));
    let task = fake.wait_started(1);
    assert_eq!(fake.respond(task, 200, &[], -1), Disposition::Allow);
    panic_at(EntryPoint::Complete);
    fake.end(task, TaskEnd::Finished);
    assert_eq!(
        call.code(),
        ErrorCode::Io.code(),
        "the call still ends, with code 4"
    );
}
