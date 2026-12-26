//! No block that held a secret of a request or a reply is freed before it is wiped.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use framebind_core::plugin::{HalfAnswer, HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_plugin_https::platform::{ErrorCode, SEND};
use framebind_test::free_spy::watch;
use zeroize::Zeroize;

use super::{Fake, MARKER, POST, VECTOR_HOSTS, Wire, feed, half_over, lock, task_of};
use crate::curl_rules::settings::header_lines;
use crate::engine::{Exchange, Stop};
use crate::winhttp_rules::head::read_head;
use crate::winhttp_rules::text::{header_text, target};

type Answer = Result<Vec<u8>, PluginError>;

/// SEND call `id` on the sensitive channel, run on the test's own thread, which watches its
/// frees.
pub(super) fn direct_call(id: u64, payload: Vec<u8>) -> (HalfCall, Receiver<Answer>) {
    let (call, _, answers) = cancellable_call(id, payload);
    (call, answers)
}

/// [`direct_call`] with the flag a host sets when Rust cancels it.
pub(super) fn cancellable_call(
    id: u64,
    payload: Vec<u8>,
) -> (HalfCall, Arc<AtomicBool>, Receiver<Answer>) {
    let (to, answers) = channel();
    let to = Mutex::new(to);
    let answer: HalfAnswer = Arc::new(move |_, result| {
        let _ = lock(&to).send(result);
    });
    let cancelled = Arc::new(AtomicBool::new(false));
    let reply = HalfReply::new(id, true, Arc::clone(&cancelled), answer);
    let call = HalfCall::new(id, SEND, true, payload, reply);
    (call, cancelled, answers)
}

/// A `POST` whose path, `Authorization` value and body hold the marker, and which keeps `ETag`.
fn marked_post() -> Wire {
    let mut wire = Wire::new(POST)
        .header("Authorization", format!("Bearer {MARKER}").as_bytes())
        .header("Content-Type", b"text/plain")
        .keep("ETag");
    wire.path = format!("/{MARKER}");
    wire.body = Some(MARKER.as_bytes().to_vec());
    wire
}

/// Runs `wire` over `fake` and checks that no block the call freed held the marker.
fn assert_wiped(fake: &Arc<Fake>, wire: &Wire, name: &str) {
    let half = half_over(fake, &VECTOR_HOSTS);
    let (call, answers) = direct_call(1, wire.encode());
    let ((), freed) = watch(MARKER, || half.call(call));
    assert_eq!(freed, 0, "{name}");
    if let Ok(mut reply) = answers.try_recv().expect("one answer") {
        reply.zeroize();
    }
}

#[test]
fn a_requests_copies_and_a_replys_are_wiped() {
    let etag: &'static [u8] = Vec::leak(format!("ETag: {MARKER}\r\n").into_bytes());
    let marked_reply = |end: Result<(), ErrorCode>| {
        Fake::new(move |task, exchange| {
            // libcurl's own strings of the request, made and dropped as the transfer makes them.
            drop(header_lines(task));
            feed(exchange, &["HTTP/1.1 200 OK"]);
            let _ = exchange.header(etag);
            feed(exchange, &[""]);
            // Many chunks, so the reply's buffer grows.
            for _ in 0..200 {
                let _ = exchange.body(MARKER.as_bytes());
            }
            end
        })
    };
    assert_wiped(&marked_reply(Ok(())), &marked_post(), "a reply");
    let failed = marked_reply(Err(ErrorCode::Tls));
    assert_wiped(&failed, &marked_post(), "a failed transfer");
    let capped = marked_reply(Ok(()));
    assert_wiped(&capped, &marked_post().cap(100), "a body past the cap");
    let mut refused = marked_post();
    refused.headers.pop();
    assert_wiped(&marked_reply(Ok(())), &refused, "a refused request");
}

/// The marker as it stands in UTF-16, low byte first: each letter with a NUL after it.
fn wide_marker() -> &'static str {
    String::leak(MARKER.chars().flat_map(|letter| [letter, '\0']).collect())
}

#[test]
fn the_text_winhttp_takes_and_gives_is_wiped() {
    let mut wire = marked_post().header("X-Last", b"a");
    wire.path = format!("/{MARKER}?{MARKER}");
    let task = task_of(&wire);
    let mut bad = task_of(&wire);
    bad.headers[2].1.push(0);
    let head = format!("HTTP/1.1 200 OK\r\nX-Kept: {MARKER}\r\nX-A: \u{ff41}{MARKER}\r\n\r\n");
    let head: Vec<u16> = head.encode_utf16().collect();
    let wide = wide_marker();
    let ((), freed) = watch(wide, || drop(head.clone()));
    assert_eq!(freed, 1, "the watch sees UTF-16");
    for marker in [wide, MARKER] {
        let ((), freed) = watch(marker, || {
            drop(target(&task));
            drop(header_text(&task));
            assert!(header_text(&bad).is_err(), "refused at its last header");
            let (names, stop) = (["X-Kept".to_owned()], Stop::default());
            let mut exchange = Exchange::new(&names, 1_000, &stop);
            assert!(read_head(&head, true, &mut exchange).is_ok());
        });
        assert_eq!(freed, 0, "{} bytes", marker.len());
    }
}
