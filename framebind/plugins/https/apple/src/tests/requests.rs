//! What reaches the session: each request vector as sent, and nothing of a request the half
//! refuses, checked before any connection and before the session is opened.

use framebind_core::plugin::PluginError;
use framebind_plugin_https::platform::ErrorCode;

use super::fake::Fake;
use super::{GET, POST, Running, VECTOR_HOSTS, Wire, half_over, vector, vector_half, vector_names};
use crate::engine::{StartError, TaskEnd};
use crate::half::DEFAULT_CONCURRENCY;

/// The code of a refused request.
const REFUSED: i32 = 6;

/// What the session gets for one request vector, written from the vector's comment.
struct Expected {
    name: &'static str,
    method: &'static str,
    url: &'static str,
    headers: &'static [(&'static str, &'static str)],
    body: Option<&'static str>,
    timeout_ms: u32,
}

const fn get(name: &'static str, url: &'static str) -> Expected {
    Expected {
        name,
        method: "GET",
        url,
        headers: &[],
        body: None,
        timeout_ms: 30_000,
    }
}

const ITEM: &str = "https://api.example.com/v1/items/7";

const EXPECTED: [Expected; 12] = [
    get(
        "request-get-no-body",
        "https://api.example.com/v1/items?limit=10",
    ),
    Expected {
        name: "request-post-json-bearer",
        method: "POST",
        url: "https://api.example.com/v1/items",
        headers: &[
            ("Authorization", "Bearer abc123"),
            ("Content-Type", "application/json"),
        ],
        body: Some("{\"a\":1}"),
        timeout_ms: 30_000,
    },
    Expected {
        method: "PUT",
        ..get("request-put", ITEM)
    },
    Expected {
        method: "PATCH",
        ..get("request-patch", ITEM)
    },
    Expected {
        method: "DELETE",
        ..get("request-delete", ITEM)
    },
    get("request-port", "https://api.example.com:8443/health"),
    get("request-kept-names", "https://api.example.com/v1/sync"),
    Expected {
        name: "request-empty-body",
        method: "POST",
        url: "https://api.example.com/v1/ping",
        headers: &[("Content-Type", "text/plain")],
        body: Some(""),
        timeout_ms: 30_000,
    },
    get("request-upper-case-host", "https://api.example.com/a"),
    Expected {
        timeout_ms: 2_500,
        ..get("request-deadline", "https://api.example.com/a")
    },
    Expected {
        timeout_ms: 20_000,
        ..get("request-configured-limits", "https://api.example.com/a")
    },
    get(
        "request-dots-inside-names",
        "https://api.example.com/.well-known/a..b/...?next=/../",
    ),
];

#[test]
fn a_vector_request_reaches_the_session_as_sent() {
    let names: Vec<&str> = EXPECTED.iter().map(|e| e.name).collect();
    assert_eq!(
        vector_names("request-"),
        names,
        "every request line, in order"
    );
    let (fake, half) = vector_half();
    for (at, expected) in EXPECTED.iter().enumerate() {
        let call = Running::send(&half, at as u64, vector(expected.name));
        let task = fake.wait_started(at + 1);
        fake.respond(task, 204, &[], 0);
        fake.end(task, TaskEnd::Finished);
        assert!(call.answer().is_ok(), "{}", expected.name);
        fake.with_sent(|sent| {
            let sent = &sent[at];
            assert_eq!(sent.method, expected.method, "{}", expected.name);
            assert_eq!(sent.url.as_str(), expected.url, "{}", expected.name);
            let headers: Vec<(&str, &[u8])> = sent
                .headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_slice()))
                .collect();
            let want: Vec<(&str, &[u8])> = expected
                .headers
                .iter()
                .map(|(name, value)| (*name, value.as_bytes()))
                .collect();
            assert_eq!(headers, want, "{}", expected.name);
            assert_eq!(
                sent.body.as_ref().map(|body| body.as_slice()),
                expected.body.map(str::as_bytes),
                "{}",
                expected.name
            );
            assert_eq!(sent.timeout_ms, expected.timeout_ms, "{}", expected.name);
        });
    }
}

/// One request per check the half makes, each of which it refuses; with every unsent vector.
fn refused_requests() -> Vec<(String, Vec<u8>)> {
    let mut refused: Vec<(String, Vec<u8>)> = vector_names("unsent-")
        .into_iter()
        .map(|name| {
            let bytes = vector(&name);
            (name, bytes)
        })
        .collect();
    let base = Wire::to(GET, "/a");
    let post = Wire {
        body: Some(b"{}".to_vec()),
        ..Wire::to(POST, "/a")
    }
    .header("Content-Type", b"application/json");
    let cases: Vec<(&str, Wire)> = vec![
        (
            "version 0",
            Wire {
                version: 0,
                ..base.clone()
            },
        ),
        (
            "version 2",
            Wire {
                version: 2,
                ..base.clone()
            },
        ),
        (
            "method byte 5",
            Wire {
                method: 5,
                ..base.clone()
            },
        ),
        (
            "port 0",
            Wire {
                port: 0,
                ..base.clone()
            },
        ),
        (
            "port 65979",
            Wire {
                port: 443 + 65_536,
                ..base.clone()
            },
        ),
        (
            "no leading slash",
            Wire {
                path: "a".to_owned(),
                ..base.clone()
            },
        ),
        (
            "a fragment",
            Wire {
                path: "/a#b".to_owned(),
                ..base.clone()
            },
        ),
        (
            "a URL over its cap",
            Wire {
                path: format!("/{}", "a".repeat(8_200)),
                ..base.clone()
            },
        ),
        ("a bad header name", base.clone().header("Bad Name", b"x")),
        ("a CR in a value", base.clone().header("X-A", b"a\rb")),
        (
            "a framing header",
            base.clone().header("Host", b"evil.example"),
        ),
        (
            "a repeated header",
            base.clone().header("X-A", b"1").header("x-a", b"2"),
        ),
        (
            "a bad kept name",
            Wire {
                kept: vec!["Bad Name".to_owned()],
                ..base.clone()
            },
        ),
        (
            "connect bound 0",
            Wire {
                connect_timeout_ms: 0,
                ..base.clone()
            },
        ),
        (
            "connect bound over",
            Wire {
                connect_timeout_ms: 30_001,
                ..base.clone()
            },
        ),
        (
            "deadline 0",
            Wire {
                deadline_ms: 0,
                ..base.clone()
            },
        ),
        (
            "deadline over",
            Wire {
                deadline_ms: 300_001,
                ..base.clone()
            },
        ),
        (
            "body cap 0",
            Wire {
                max_body_bytes: 0,
                ..base.clone()
            },
        ),
        (
            "body cap over",
            Wire {
                max_body_bytes: 33_554_433,
                ..base.clone()
            },
        ),
        (
            "a body on GET",
            Wire {
                body: Some(Vec::new()),
                ..base.clone()
            },
        ),
        (
            "a body over its cap",
            Wire {
                max_body_bytes: 1,
                ..post.clone()
            },
        ),
        (
            "a body with no Content-Type",
            Wire {
                headers: Vec::new(),
                ..post.clone()
            },
        ),
    ];
    for (name, wire) in cases {
        refused.push((name.to_owned(), wire.encode()));
    }
    let mut trailing = base.encode();
    trailing.push(0);
    refused.push(("a trailing byte".to_owned(), trailing));
    let mut not_utf8 = Wire {
        path: "/~".to_owned(),
        ..base.clone()
    }
    .encode();
    let at = not_utf8
        .iter()
        .position(|&b| b == b'~')
        .expect("the placeholder");
    not_utf8[at] = 0xff;
    refused.push(("a path that is not UTF-8".to_owned(), not_utf8));
    let mut forged = base.encode();
    // The header count sits after the version, the host, the port, the method and the path.
    let count_at = 1 + 4 + "api.example.com".len() + 4 + 1 + 4 + "/a".len();
    forged[count_at..count_at + 4].copy_from_slice(&65u32.to_le_bytes());
    refused.push(("a forged header count".to_owned(), forged));
    refused
}

#[test]
fn a_refused_request_never_reaches_the_session() {
    let (fake, half) = vector_half();
    for (at, (name, payload)) in refused_requests().into_iter().enumerate() {
        let call = Running::send(&half, at as u64, payload);
        assert_eq!(call.code(), REFUSED, "{name}");
    }
    assert_eq!(fake.started(), 0, "no task started");
    assert_eq!(fake.opens(), Vec::<usize>::new(), "no session was opened");
}

#[test]
fn an_unlisted_host_is_refused_before_the_session() {
    let fake = Fake::new();
    let other = half_over(&fake, &["other.example.com"]);
    let call = Running::send(&other, 1, vector("request-get-no-body"));
    assert_eq!(call.code(), REFUSED, "a host the half does not list");
    let port_443_only = half_over(&fake, &["api.example.com"]);
    let call = Running::send(&port_443_only, 2, vector("request-port"));
    assert_eq!(call.code(), REFUSED, "a port the half does not list");
    assert_eq!(fake.started(), 0, "no task started");
    assert_eq!(fake.opens(), Vec::<usize>::new(), "no session was opened");
}

#[test]
fn an_unknown_method_is_answered_unknown() {
    let (fake, half) = vector_half();
    let call = Running::start(&half, 1, 1, vector("request-get-no-body"));
    assert!(matches!(call.answer(), Err(PluginError::UnknownMethod)));
    assert_eq!(fake.started(), 0);
}

#[test]
fn a_failed_start_answers_its_code_and_wipes() {
    let cases = [
        (StartError::UrlMismatch, ErrorCode::Refused),
        (StartError::PlatformStores, ErrorCode::PlatformStores),
        (StartError::Failed, ErrorCode::Io),
    ];
    for (error, code) in cases {
        let (fake, half) = vector_half();
        fake.fail_start(error);
        let call = Running::send(&half, 1, Wire::marked_post().encode());
        assert_eq!(call.code(), code.code(), "{error:?}");
    }
}

#[test]
fn a_failed_open_answers_then_reopens() {
    for (error, code) in [
        (StartError::PlatformStores, ErrorCode::PlatformStores),
        (StartError::Failed, ErrorCode::Io),
    ] {
        let (fake, half) = vector_half();
        fake.fail_open(error);
        let call = Running::send(&half, 1, Wire::marked_post().encode());
        assert_eq!(call.code(), code.code(), "{error:?}");
        assert_eq!(fake.started(), 0, "no task without a session");
        let call = Running::send(&half, 2, vector("request-get-no-body"));
        assert_eq!(call.code(), code.code(), "the open is tried again");
        assert_eq!(
            fake.opens().len(),
            2,
            "one open per call until one succeeds"
        );
    }
}

#[test]
fn the_session_opens_once_at_the_first_call() {
    let fake = Fake::new();
    let half = half_over(&fake, &VECTOR_HOSTS);
    assert_eq!(
        fake.opens(),
        Vec::<usize>::new(),
        "no session before a call"
    );
    for id in 0..2 {
        let call = Running::send(&half, id, vector("request-get-no-body"));
        let task = fake.wait_started(id as usize + 1);
        fake.respond(task, 200, &[], 0);
        fake.end(task, TaskEnd::Finished);
        assert!(call.answer().is_ok());
    }
    assert_eq!(
        fake.opens(),
        vec![DEFAULT_CONCURRENCY],
        "one session, given the half's concurrency"
    );
}

#[test]
fn the_lent_body_holds_no_other_field() {
    let (fake, half) = vector_half();
    let request = Wire {
        body: Some(b"{}".to_vec()),
        ..Wire::marked_post()
    };
    let call = Running::send(&half, 1, request.encode());
    let task = fake.wait_started(1);
    fake.with_sent(|sent| {
        let lent = sent[0].lent.as_ref().expect("a body");
        assert!(lent.ends_with(b"{}"), "the body is the buffer's tail");
        let before = &lent[..lent.len() - 2];
        assert!(
            before.iter().all(|&b| b == 0),
            "every byte before the body is wiped"
        );
    });
    fake.respond(task, 200, &[], 0);
    fake.end(task, TaskEnd::Finished);
    assert!(call.answer().is_ok());
    assert!(
        format!("{half:?}").contains("running: 0"),
        "the call left the table"
    );
}
