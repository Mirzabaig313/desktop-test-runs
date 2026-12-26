//! The cases that reach the server through the test-only trust (`with_lab_anchor`), the same for
//! every half: built only under `cfg(framebind_lab)`.

use std::sync::Arc;

use framebind_core::plugin::PlatformHalf;

#[cfg(not(target_os = "windows"))]
use super::TLS;
use super::call::Running;
use super::server::Server;
#[cfg(not(target_os = "windows"))]
use super::server::{Folder, certificate};
use super::wire::Wire;
use super::{CHALLENGED_BODY, DEFAULT_CONCURRENCY, HttpsHalf, TIMEOUT};

const IO: i32 = 4;
const TOO_LARGE: i32 = 5;
const REFUSED: i32 = 6;

/// A half allowing `server` that trusts its certificate. On Windows, whose half takes no root of a
/// test's, the certificate goes among the machine's or the user's trusted roots until `server`
/// drops.
pub fn trusting(server: &Server) -> Arc<HttpsHalf> {
    #[cfg(target_os = "windows")]
    server.trust();
    anchored(server, &server.host_port(), server.anchor())
}

/// A half allowing `server` that trusts `der` for `host_port`.
fn anchored(server: &Server, host_port: &str, der: &'static [u8]) -> Arc<HttpsHalf> {
    let half = HttpsHalf::new(&[&server.host_port()], DEFAULT_CONCURRENCY)
        .expect("the server's entry passes the grammar")
        .with_lab_anchor(host_port, der);
    Arc::new(half)
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_get_answers_200_with_its_kept_headers() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::get(server.port, "/hello")
        .keep("X-Kept")
        .keep("X-Absent");
    let reply = Running::send(&half, 1, &wire).reply();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.kept, vec![Some("kept-value".to_owned()), None]);
    assert_eq!(reply.body, b"hello");
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_post_arrives_with_its_body_and_authorization() {
    let server = Server::start();
    let half = trusting(&server);
    // Larger than one chunk of the platform's, with every byte value.
    let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let wire = Wire::post(server.port, "/echo", body.clone())
        .header("Authorization", b"Bearer loopback-token")
        .keep("X-Auth");
    let reply = Running::send(&half, 1, &wire).reply();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.kept, vec![Some("Bearer loopback-token".to_owned())]);
    assert!(reply.body == body, "the body arrived byte for byte");
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn no_request_that_names_expect_leaves() {
    let server = Server::start();
    let half = trusting(&server);
    let count = || {
        let wire = Wire::get(server.port, "/count?path=/417");
        Running::send(&half, 9, &wire).reply().body
    };
    for (id, name) in (1..).zip(["Expect", "expect", "EXPECT"]) {
        let get = Wire::get(server.port, "/417").header(name, b"100-continue");
        assert_eq!(Running::send(&half, id, &get).code(), REFUSED, "{name}");
        let post = Wire::post(server.port, "/417", b"body".to_vec()).header(name, b"100-continue");
        assert_eq!(Running::send(&half, id, &post).code(), REFUSED, "{name}");
    }
    assert_eq!(count(), b"0", "the server got none of them");
    // The same request without the header does reach it.
    let sent = Wire::post(server.port, "/417", b"body".to_vec());
    assert_eq!(Running::send(&half, 1, &sent).reply().status, 417);
    assert_eq!(count(), b"1");
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_redirect_answers_the_3xx() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::get(server.port, "/redirect").keep("Location");
    let reply = Running::send(&half, 1, &wire).reply();
    assert_eq!(reply.status, 302);
    assert_eq!(reply.kept, vec![Some("/hello".to_owned())]);
    assert_eq!(reply.body, b"redirect-body");
    let count = Running::send(&half, 2, &Wire::get(server.port, "/count?path=/hello")).reply();
    assert_eq!(count.body, b"0", "the redirect was not followed");
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_401_answers_once_with_no_retry() {
    let server = Server::start();
    let half = trusting(&server);
    // A body, so a second request would carry it again.
    let wire = Wire::post(server.port, "/auth", b"sent once".to_vec()).keep("WWW-Authenticate");
    let reply = Running::send(&half, 1, &wire).reply();
    assert_eq!(reply.status, 401);
    assert_eq!(
        reply.kept,
        vec![Some("Basic realm=\"loopback\"".to_owned())]
    );
    assert_eq!(reply.body, CHALLENGED_BODY, "the server sent `denied`");
    let count = Running::send(&half, 2, &Wire::get(server.port, "/count?path=/auth")).reply();
    assert_eq!(count.body, b"1", "no second request reached the server");
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_bearer_401_is_delivered_with_its_body() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::post(server.port, "/bearer", b"sent once".to_vec()).keep("WWW-Authenticate");
    let reply = Running::send(&half, 1, &wire).reply();
    assert_eq!(reply.status, 401);
    assert_eq!(
        reply.kept,
        vec![Some("Bearer realm=\"loopback\"".to_owned())]
    );
    // No platform handles this scheme: the response and its body come as any other.
    assert_eq!(reply.body, b"denied");
    let count = Running::send(&half, 2, &Wire::get(server.port, "/count?path=/bearer")).reply();
    assert_eq!(count.body, b"1", "no second request reached the server");
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_gzip_body_counts_its_decoded_bytes() {
    let server = Server::start();
    let half = trusting(&server);
    let whole = Wire::get(server.port, "/gzip").cap(65_536);
    let reply = Running::send(&half, 1, &whole).reply();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, vec![0x61; 65_536]);
    // The compressed body is a few hundred bytes: the cap counts the decoded ones.
    let short = Wire::get(server.port, "/gzip").cap(65_535);
    assert_eq!(Running::send(&half, 2, &short).code(), TOO_LARGE);
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_body_past_the_cap_answers_too_large() {
    let server = Server::start();
    let half = trusting(&server);
    // With its length named, and with none.
    for query in ["", "&chunked=1"] {
        let get = |n: u32| {
            Wire::get(server.port, &format!("/big?n={n}{query}"))
                .keep("Content-Length")
                .cap(100_000)
        };
        let at_cap = Running::send(&half, 1, &get(100_000)).reply();
        assert_eq!(at_cap.kept[0].is_some(), query.is_empty());
        assert_eq!(at_cap.body, vec![0x61; 100_000], "{query}");
        assert_eq!(Running::send(&half, 2, &get(100_001)).code(), TOO_LARGE);
    }
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_stalled_server_ends_at_the_deadline() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::get(server.port, "/stall").deadline_ms(1_500);
    assert_eq!(Running::send(&half, 1, &wire).code(), TIMEOUT);
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_cancel_mid_body_ends_the_task() {
    let server = Server::start();
    let half = trusting(&server);
    // A deadline past the hang guard: only the cancel ends the task in time.
    let wire = Wire::get(server.port, "/slow").deadline_ms(60_000);
    let call = Running::send(&half, 1, &wire);
    assert_eq!(server.next_line(), "slow-sent");
    call.cancel(&half);
    assert!(
        call.finished().is_none(),
        "a cancelled call answers nothing"
    );
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_cancel_before_the_response_ends_the_task() {
    let server = Server::start();
    let half = trusting(&server);
    // No data comes, so only the half's own signal to its client ends it in time.
    let wire = Wire::get(server.port, "/stall").deadline_ms(60_000);
    let call = Running::send(&half, 1, &wire);
    assert_eq!(server.next_line(), "stall-seen");
    call.cancel(&half);
    assert!(
        call.finished().is_none(),
        "a cancelled call answers nothing"
    );
    half.close();
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn close_ends_a_running_task_and_later_calls() {
    let server = Server::start();
    let half = trusting(&server);
    // No data comes, so only the half's own signal to its client ends it in time.
    let wire = Wire::get(server.port, "/stall").deadline_ms(60_000);
    let call = Running::send(&half, 1, &wire);
    assert_eq!(server.next_line(), "stall-seen");
    half.close();
    // The host sets no flag in this test, so the half answers 4, which the host drops.
    assert_eq!(call.code(), IO);
    let later = Running::send(&half, 2, &Wire::get(server.port, "/hello"));
    assert_eq!(later.code(), IO);
}

#[cfg(not(target_os = "windows"))]
#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn the_anchor_of_another_host_is_not_used() {
    let server = Server::start();
    let other_port = format!("localhost:{}", server.port.wrapping_add(1));
    let half = anchored(&server, &other_port, server.anchor());
    let call = Running::send(&half, 1, &Wire::get(server.port, "/hello"));
    assert_eq!(call.code(), TLS);
    half.close();
}

#[cfg(not(target_os = "windows"))]
#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn an_anchor_of_another_certificate_answers_tls() {
    let server = Server::start();
    let folder = Folder::new();
    let other: &'static [u8] = Vec::leak(certificate(&folder, "other"));
    let half = anchored(&server, &server.host_port(), other);
    let call = Running::send(&half, 1, &Wire::get(server.port, "/hello"));
    assert_eq!(call.code(), TLS);
    half.close();
}

#[cfg(not(target_os = "windows"))]
#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn an_unreadable_anchor_answers_tls() {
    let server = Server::start();
    let half = anchored(&server, &server.host_port(), b"not a certificate");
    let call = Running::send(&half, 1, &Wire::get(server.port, "/hello"));
    assert_eq!(call.code(), TLS);
    half.close();
}
