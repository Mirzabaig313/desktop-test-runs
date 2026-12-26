//! The reply built from a transfer's events: the reply vectors, the header lines, the caps and
//! the error codes.

use std::sync::Arc;

use framebind_plugin_https::platform::ErrorCode;

use super::{Fake, GET, IO, TOO_LARGE, Wire, answer_to, code_of, feed, vector, vectors_of};
use crate::engine::{Flow, MAX_RESPONSE_HEADER_BYTES};

/// A fake that answers with `lines` and then `body`.
fn answering(lines: &'static [&'static str], body: &'static [u8]) -> Arc<Fake> {
    Fake::new(move |_, exchange| {
        feed(exchange, lines);
        let _ = exchange.body(body);
        Ok(())
    })
}

/// The kept value of `ETag` in the reply to `lines`: `None` when the reply holds none.
fn etag(lines: &'static [&'static str]) -> Option<String> {
    let reply =
        answer_to(&answering(lines, b""), Wire::new(GET).keep("ETag").encode()).expect("a reply");
    // Version, status, count, then the entry's tag, length and bytes.
    match reply[9] {
        0 => None,
        _ => {
            let len = usize::from(reply[10]) + 256 * usize::from(reply[11]);
            Some(String::from_utf8(reply[14..14 + len].to_vec()).expect("ASCII"))
        }
    }
}

/// The error code of the answer to `lines` for a request that keeps `ETag`.
fn refused(lines: &'static [&'static str]) -> i32 {
    let payload = Wire::new(GET).keep("ETag").encode();
    code_of(answer_to(&answering(lines, b""), payload))
}

#[test]
fn each_reply_vector_is_written_from_the_transfers_events() {
    const AT_CAP: [u8; 1024] = [b'a'; 1024];
    let both = || Wire::new(GET).keep("Retry-After").keep("ETag");
    let etag = || Wire::new(GET).keep("ETag");
    let long: &'static str = Box::leak(format!("ETag: {}", "a".repeat(1024)).into_boxed_str());
    let long: &'static [&'static str] = Vec::leak(vec!["HTTP/1.1 200 OK", long, ""]);
    let cases: [(&str, Wire, &'static [&'static str], &'static [u8]); 8] = [
        (
            "reply-ok-json",
            Wire::new(GET),
            &["HTTP/1.1 200 OK", "ETag: x", ""],
            b"{\"ok\":true}",
        ),
        (
            "reply-kept-headers",
            both(),
            &["HTTP/2 429 ", "retry-after: 120", "x-other: y", ""],
            b"",
        ),
        (
            "reply-kept-empty-value",
            etag(),
            &["HTTP/1.1 304 Not Modified", "ETag:", ""],
            b"",
        ),
        ("reply-kept-value-at-cap", etag(), long, b""),
        (
            "reply-status-100",
            Wire::new(GET),
            &["HTTP/1.1 100", ""],
            b"",
        ),
        (
            "reply-status-599",
            Wire::new(GET),
            &["HTTP/1.1 599 x", ""],
            b"",
        ),
        (
            "reply-body-at-cap-filled",
            Wire::new(GET).cap(1024),
            &["HTTP/1.1 200 OK", ""],
            &AT_CAP,
        ),
        (
            "reply-kept-value-with-tab",
            etag(),
            &["HTTP/1.1 200 OK", "ETag: \ta\tb ~ \t", ""],
            b"",
        ),
    ];
    let names: Vec<String> = vectors_of("reply-")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let covered: Vec<&str> = cases.iter().map(|(name, ..)| *name).collect();
    assert_eq!(names, covered, "every reply line, in order");
    for (name, wire, lines, body) in cases {
        let mut want = vector(name);
        if name.ends_with("-filled") {
            want.extend_from_slice(body);
        }
        let got = answer_to(&answering(lines, body), wire.encode()).expect(name);
        assert!(got == want, "{name}");
    }
}

#[test]
fn the_last_response_and_the_last_value_are_kept() {
    // An informational response, or a proxy's answer to CONNECT, comes before the server's.
    let two = &[
        "HTTP/1.1 103 Early Hints",
        "ETag: early",
        "",
        "HTTP/1.1 200 OK",
        "",
    ];
    assert_eq!(
        etag(two),
        None,
        "an earlier response's value is not the server's"
    );
    let twice = &["HTTP/1.1 200 OK", "ETag: one", "etag: two", ""];
    assert_eq!(etag(twice).as_deref(), Some("two"));
    // An earlier bad value is not the one kept.
    let bad_first = &["HTTP/1.1 200 OK", "ETag: \u{e9}", "ETag: two", ""];
    assert_eq!(etag(bad_first).as_deref(), Some("two"));
}

#[test]
fn a_trailer_changes_nothing() {
    let trailer = &["HTTP/1.1 200 OK", "ETag: head", "", "ETag: trailer", ""];
    assert_eq!(etag(trailer).as_deref(), Some("head"));
    let fake = Fake::new(|_, exchange| {
        feed(exchange, &["HTTP/1.1 200 OK", ""]);
        assert_eq!(exchange.body(b"ok"), Flow::Continue);
        feed(exchange, &["HTTP/1.1 500 no", ""]);
        Ok(())
    });
    let reply = answer_to(&fake, Wire::new(GET).encode()).expect("a reply");
    assert_eq!(reply[1..5], 200u32.to_le_bytes());
}

#[test]
fn a_bad_response_answers_io() {
    assert_eq!(refused(&[]), IO, "no response");
    assert_eq!(refused(&["HTTP/1.1 200 OK"]), IO, "headers that never end");
    assert_eq!(refused(&["HTTP/1.1 099 x", ""]), IO, "status 99");
    assert_eq!(refused(&["HTTP/1.1 600 x", ""]), IO, "status 600");
    assert_eq!(refused(&["HTTP/1.1 2000 x", ""]), IO, "four digits");
    assert_eq!(refused(&["HTTP/1.1 +20 x", ""]), IO, "a sign");
    assert_eq!(refused(&["HTTP/1.1", ""]), IO, "no status");
    assert_eq!(refused(&["HTTP/1.1 200 OK", "ETag: \u{e9}", ""]), IO);
    assert_eq!(refused(&["HTTP/1.1 200 OK", "ETag: a\0b", ""]), IO);
    let folded = &["HTTP/1.1 200 OK", "ETag: a", " b", ""];
    assert_eq!(refused(folded), IO, "a kept value folded over two lines");
    let long: &'static str = Box::leak(format!("ETag: {}", "a".repeat(1025)).into_boxed_str());
    let long = Vec::leak(vec!["HTTP/1.1 200 OK", long, ""]);
    assert_eq!(refused(long), IO, "a kept value over its cap");
}

#[test]
fn a_body_with_no_response_answers_io() {
    let fake = Fake::new(|_, exchange| {
        assert_eq!(exchange.body(b"HTTP/0.9"), Flow::Abort);
        Ok(())
    });
    assert_eq!(code_of(answer_to(&fake, Wire::new(GET).encode())), IO);
}

#[test]
fn a_body_past_the_cap_stops_the_transfer_while_it_is_read() {
    let fake = Fake::new(|_, exchange| {
        // The length the response names is not what is counted.
        feed(exchange, &["HTTP/1.1 200 OK", "Content-Length: 1", ""]);
        assert_eq!(exchange.body(&[b'a'; 6]), Flow::Continue);
        assert_eq!(exchange.body(&[b'a'; 4]), Flow::Continue);
        assert_eq!(exchange.body(b"a"), Flow::Abort);
        assert_eq!(exchange.body(b""), Flow::Abort, "and it stays stopped");
        Err(ErrorCode::Io)
    });
    let payload = Wire::new(GET).cap(10).encode();
    assert_eq!(code_of(answer_to(&fake, payload)), TOO_LARGE);
}

#[test]
fn a_length_that_lies_reserves_no_more_than_the_cap() {
    let fake = answering(
        &[
            "HTTP/1.1 200 OK",
            "Content-Length: 99999999999999999999999",
            "",
        ],
        b"ok",
    );
    let reply = answer_to(&fake, Wire::new(GET).cap(10).encode()).expect("a reply");
    assert!(reply.capacity() < 64, "{}", reply.capacity());
}

#[test]
fn the_header_cap_counts_every_response_and_every_trailer() {
    fn run(extra: usize) -> i32 {
        let fake = Fake::new(move |_, exchange| {
            // An informational response takes up all but one line of the cap.
            let status = b"HTTP/1.1 103 Early Hints\r\n";
            let mut left = MAX_RESPONSE_HEADER_BYTES - status.len();
            assert_eq!(exchange.header(status), Flow::Continue);
            while left > 0 {
                let line = vec![b'a'; left.min(50_000)];
                assert_eq!(exchange.header(&line), Flow::Continue);
                left -= line.len();
            }
            for _ in 0..extra {
                assert_eq!(exchange.header(b"\n"), Flow::Abort);
            }
            Err(ErrorCode::Timeout)
        });
        code_of(answer_to(&fake, Wire::new(GET).encode()))
    }
    assert_eq!(run(0), 2, "at the cap the transfer's own error is answered");
    assert_eq!(run(1), IO, "one byte past it the half's is");
}

#[test]
fn a_failed_transfer_answers_its_code_and_no_reply() {
    for error in [
        ErrorCode::Connect,
        ErrorCode::Timeout,
        ErrorCode::Tls,
        ErrorCode::Io,
    ] {
        let fake = Fake::new(move |_, exchange| {
            feed(exchange, &["HTTP/1.1 200 OK", ""]);
            let _ = exchange.body(b"half a body");
            Err(error)
        });
        let code = code_of(answer_to(&fake, Wire::new(GET).encode()));
        assert_eq!(code, error.code());
    }
}

#[test]
fn a_panic_in_an_entry_point_is_caught_and_answers_io() {
    let fake = Fake::new(|_, exchange| {
        feed(exchange, &["HTTP/1.1 200 OK", ""]);
        exchange.panic_next = true;
        assert_eq!(exchange.body(b"x"), Flow::Abort);
        assert_eq!(exchange.body(b"x"), Flow::Abort);
        Ok(())
    });
    assert_eq!(code_of(answer_to(&fake, Wire::new(GET).encode())), IO);
}
