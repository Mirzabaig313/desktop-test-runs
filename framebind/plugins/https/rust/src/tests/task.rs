//! `platform::accept`, the step from a call's payload to the task a half hands its platform's
//! client: each request line's task, the code of a refused one, and the wipes.

use framebind_test::free_spy::watch;

use super::platform::{Fields, lines_starting, stated, to, vector_hosts, with_headers, write};
use super::vectors::{REQUEST_PREFIX, UNSENT_PREFIX, from_hex};
use crate::Method;
use crate::platform::{Accepted, ErrorCode, accept};

/// The marker text of the wipe tests; a `'static` literal, so the test holds no heap copy of it.
const MARKER: &str = "framebind-https-task-secret";

/// The method's name on an HTTP request line.
fn name_of(method: Method) -> &'static str {
    match method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
        Method::Delete => "DELETE",
    }
}

/// A `POST` whose path, `Authorization` value and body hold the marker.
fn marked_post() -> Fields {
    let authorization = format!("Bearer {MARKER}");
    let headers: [(&str, &[u8]); 2] = [
        ("Authorization", authorization.as_bytes()),
        ("Content-Type", b"text/plain"),
    ];
    Fields {
        body: Some(MARKER.as_bytes().to_vec()),
        ..with_headers(to(Method::Post, &format!("/{MARKER}")), &headers)
    }
}

#[test]
fn every_request_vector_becomes_the_task_it_states() {
    for (name, hex) in lines_starting(REQUEST_PREFIX) {
        let want = stated(name).unwrap_or_else(|| panic!("{name} is stated"));
        let accepted = accept(from_hex(hex).into(), &vector_hosts());
        let Accepted { task, kept, cap } = accepted.unwrap_or_else(|c| panic!("{name}: {c:?}"));
        assert_eq!(task.method.to_str(), Ok(name_of(want.method)), "{name}");
        assert_eq!(
            (task.host.as_str(), task.port),
            ("api.example.com", want.port),
            "{name}"
        );
        let authority = match want.port {
            443 => want.host.clone(),
            port => format!("{}:{port}", want.host),
        };
        let url = format!("https://{authority}{}", want.path);
        assert_eq!(task.url.as_str(), url, "{name}");
        let headers: Vec<(String, Vec<u8>)> = task
            .headers
            .iter()
            .map(|(name, value)| (name.clone(), value.to_vec()))
            .collect();
        assert_eq!(headers, want.headers, "{name}");
        assert_eq!(kept, want.kept, "{name}");
        let limits = (task.connect_timeout_ms, task.deadline_ms, cap);
        let stated = (
            want.connect_timeout_ms,
            want.deadline_ms,
            want.max_body_bytes,
        );
        assert_eq!(limits, stated, "{name}");
        let body = task.body.as_ref().map(|body| body.bytes().to_vec());
        assert_eq!(body, want.body, "{name}");
    }
}

#[test]
fn a_request_that_does_not_decode_or_pass_is_refused() {
    let refused = |payload: Vec<u8>| accept(payload.into(), &vector_hosts()).err();
    assert_eq!(refused(Vec::new()), Some(ErrorCode::Refused));
    let mut trailing = write(&to(Method::Get, "/a"));
    trailing.push(0);
    assert_eq!(refused(trailing), Some(ErrorCode::Refused));
    let unlisted = Fields {
        host: "evil.example".to_owned(),
        ..to(Method::Get, "/a")
    };
    assert_eq!(refused(write(&unlisted)), Some(ErrorCode::Refused));
    for (name, hex) in lines_starting(UNSENT_PREFIX) {
        assert_eq!(refused(from_hex(hex)), Some(ErrorCode::Refused), "{name}");
    }
}

#[test]
fn the_body_has_nothing_else_of_the_request_before_it() {
    let accepted = accept(write(&marked_post()).into(), &vector_hosts()).expect("it passes");
    let body = accepted.task.body.as_ref().expect("a body");
    assert_eq!(body.bytes(), MARKER.as_bytes());
    let (before, tail) = body.lent().split_at(body.lent().len() - MARKER.len());
    assert_eq!(tail, MARKER.as_bytes(), "the body is the buffer's tail");
    assert!(!before.is_empty());
    assert!(before.iter().all(|&byte| byte == 0), "wiped at once");
}

#[test]
fn the_body_is_the_payloads_own_bytes() {
    let payload = write(&marked_post());
    let body_at = payload[payload.len() - MARKER.len()..].as_ptr();
    let accepted = accept(payload.into(), &vector_hosts()).expect("it passes");
    let body = accepted.task.body.expect("a body");
    assert_eq!(body.bytes().as_ptr(), body_at, "no copy is made");
}

#[test]
fn a_task_and_a_refused_payload_are_wiped() {
    let hosts = vector_hosts();
    let mut unlisted = marked_post();
    unlisted.host = "evil.example".to_owned();
    let mut trailing = write(&marked_post());
    trailing.push(0);
    let mut in_the_host = marked_post();
    in_the_host.host = MARKER.to_owned();
    let cases = [
        ("a task", write(&marked_post()), true),
        ("an unlisted host", write(&unlisted), false),
        ("the marker as the host", write(&in_the_host), false),
        ("a request that does not decode", trailing, false),
    ];
    for (name, payload, passes) in cases {
        let (passed, freed) = watch(MARKER, || accept(payload.into(), &hosts).is_ok());
        assert_eq!(passed, passes, "{name}");
        assert_eq!(freed, 0, "{name}");
    }
}

#[test]
fn debug_of_a_task_shows_no_secret() {
    let accepted = accept(write(&marked_post()).into(), &vector_hosts()).expect("it passes");
    let shown = format!("{accepted:?}");
    for hidden in [MARKER, "api.example.com", "Authorization"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
    assert!(shown.contains("headers: 2"), "{shown}");
}
