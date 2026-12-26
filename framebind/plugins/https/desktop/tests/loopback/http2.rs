//! The half against a server that speaks HTTP/2 and HTTP/1.1 and takes HTTP/2 where it is offered.

use std::time::Instant;

use framebind_core::plugin::PlatformHalf;

use super::anchored::trusting;
use super::call::Running;
use super::server::Server;
use super::wire::Wire;
use super::{LONG, TIMEOUT};

const POST: u8 = 1;
const DELETE: u8 = 4;
const TOO_LARGE: i32 = 5;

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn two_gets_share_one_http2_connection() {
    let server = Server::run("http2", &[]);
    let half = trusting(&server);
    for id in 1..3 {
        let wire = Wire::get(server.port, "/hello").keep("X-Kept").keep("X-No");
        let reply = Running::send(&half, id, &wire).reply();
        assert_eq!((reply.status, reply.body.as_slice()), (200, &b"aaaaa"[..]));
        assert_eq!(reply.kept, [Some("kept-value".to_owned()), None]);
        assert_eq!(server.next_line(), "h2 GET /hello 1", "the one connection");
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_request_that_changes_something_never_meets_http2() {
    let server = Server::run("http2", &[]);
    let half = trusting(&server);
    let get = Wire::get(server.port, "/hello");
    assert_eq!(Running::send(&half, 1, &get).reply().status, 200);
    assert_eq!(server.next_line(), "h2 GET /hello 1");
    for (method, name) in (POST..=DELETE).zip(["POST", "PUT", "PATCH", "DELETE"]) {
        // Over HTTP/2 the server would read it, reset it and be sent it again over HTTP/1.1.
        let wire = Wire::post(server.port, "/write", b"once".to_vec()).method(method);
        assert_eq!(Running::send(&half, 2, &wire).reply().body, b"one");
        assert_eq!(server.next_line(), format!("h1 {name} /write 4"));
    }
    // Its line comes right after the last write's, on the connection the first one opened.
    assert_eq!(Running::send(&half, 3, &get).reply().status, 200);
    assert_eq!(server.next_line(), "h2 GET /hello 1");
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn the_body_cap_and_the_deadline_hold_over_http2() {
    let server = Server::run("http2", &[]);
    let half = trusting(&server);
    let at = |path: &str| Wire::get(server.port, path).cap(100_000);
    let whole = Running::send(&half, 1, &at("/big?n=100000")).reply();
    assert_eq!(whole.body.len(), 100_000);
    let past = Running::send(&half, 2, &at("/big?n=100001"));
    assert_eq!(past.code(), TOO_LARGE);
    for path in ["/stall", "/slow"] {
        let stalled = at(path).deadline_ms(700);
        assert_eq!(Running::send(&half, 3, &stalled).code(), TIMEOUT, "{path}");
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_cancel_ends_a_stalled_http2_request() {
    let server = Server::run("http2", &[]);
    let half = trusting(&server);
    let wire = Wire::get(server.port, "/stall").deadline_ms(60_000);
    let call = Running::send(&half, 1, &wire);
    assert_eq!(server.next_line(), "h2 GET /stall 1");
    let start = Instant::now();
    call.cancel(&half);
    assert!(
        call.finished().is_none(),
        "a cancelled call answers nothing"
    );
    assert!(start.elapsed() < LONG);
    half.close();
}
