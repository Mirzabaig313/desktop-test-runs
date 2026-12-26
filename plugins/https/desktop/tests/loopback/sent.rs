//! What the server receives: the headers of each method, a large body with no wait, and each
//! request once.

use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_plugin_https_desktop::HttpsHalf;

use super::anchored::trusting;
use super::call::Running;
use super::server::Server;
use super::wire::Wire;
use super::{TIMEOUT, TLS};

const POST: u8 = 1;
const DELETE: u8 = 4;
const REFUSED: i32 = 6;

/// The names of the headers the server got for `wire`, in alphabetical order.
fn names_sent(half: &Arc<HttpsHalf>, wire: &Wire) -> Vec<String> {
    let reply = Running::send(half, 1, wire).reply();
    let text = String::from_utf8(reply.body).expect("JSON");
    // [["name","value"],...]: the first text of each pair.
    let mut names: Vec<String> = text
        .trim_matches(|c| "[]".contains(c))
        .split("],[")
        .filter_map(|pair| Some(pair.split('"').nth(1)?.to_ascii_lowercase()))
        .collect();
    names.sort();
    names
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn libcurl_adds_only_the_headers_the_docs_name() {
    let server = Server::start();
    let half = trusting(&server);
    let to = || Wire::get(server.port, "/headers");
    let get = names_sent(&half, &to());
    assert_eq!(get, ["accept-encoding", "host"]);
    // The answer before set a cookie, and this request holds none.
    assert_eq!(names_sent(&half, &to()), get);
    for method in POST..=DELETE {
        let names = names_sent(&half, &to().method(method));
        let want = ["accept-encoding", "content-length", "host"];
        assert_eq!(names, want, "method {method}");
    }
    let named = to()
        .header("X-Empty", b"")
        .header("Accept", b"a/b")
        .header("Accept-Encoding", b"identity");
    let want = ["accept", "accept-encoding", "host", "x-empty"];
    assert_eq!(names_sent(&half, &named), want);
    // One call's headers do not reach the next.
    assert_eq!(names_sent(&half, &to()), get);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_large_body_is_sent_with_no_expect_header() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::post(server.port, "/upload", vec![0x61; 3_000_000]);
    let reply = Running::send(&half, 1, &wire).reply();
    assert_eq!(reply.body, b"3000000 null");
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_request_that_changes_something_is_sent_once() {
    let server = Server::run("dying", &[]);
    let half = trusting(&server);
    let get = Wire::get(server.port, "/first");
    assert_eq!(Running::send(&half, 1, &get).reply().status, 200);
    assert_eq!(server.next_line(), "seen GET /first fresh");
    let names = ["POST", "PUT", "PATCH", "DELETE"];
    for (method, name) in (POST..=DELETE).zip(names) {
        // The kept connection would die under this request, and libcurl would send it again.
        let wire = Wire::post(server.port, "/write", b"once".to_vec()).method(method);
        assert_eq!(Running::send(&half, 2, &wire).reply().status, 200);
        assert_eq!(server.next_line(), format!("seen {name} /write fresh"));
    }
    // The server does close a kept connection: the next `GET` meets that, and is sent again. Its
    // lines come right after the last write's, which was sent once.
    let get = Wire::get(server.port, "/again");
    assert_eq!(Running::send(&half, 3, &get).reply().status, 200);
    assert_eq!(server.next_line(), "seen GET /again reused");
    assert_eq!(server.next_line(), "seen GET /again fresh");
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_417_is_the_answer_and_the_request_is_not_sent_again() {
    let server = Server::start();
    let half = trusting(&server);
    let count = || {
        let wire = Wire::get(server.port, "/count?path=/417");
        Running::send(&half, 9, &wire).reply().body
    };
    for (sent, length) in [(1, 4), (2, 3_000_000)] {
        let wire = Wire::post(server.port, "/417", vec![0x61; length]);
        assert_eq!(Running::send(&half, 1, &wire).reply().status, 417);
        assert_eq!(count(), sent.to_string().as_bytes(), "a body of {length}");
    }
    // The header that makes libcurl repeat a request never reaches it.
    let wire = Wire::post(server.port, "/417", b"body".to_vec()).header("Expect", b"100-continue");
    assert_eq!(Running::send(&half, 2, &wire).code(), REFUSED);
    assert_eq!(count(), b"2");
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_certificate_for_another_name_answers_tls() {
    let server = Server::start();
    // libcurl takes every name under `localhost` as the loopback; the certificate names
    // `localhost` alone.
    let entry = format!("other.localhost:{}", server.port);
    let half = HttpsHalf::new(&[&entry], 1)
        .expect("an entry")
        .with_lab_anchor(&entry, server.anchor());
    let wire = Wire::get(server.port, "/hello").at_host("other.localhost");
    assert_eq!(Running::send(&Arc::new(half), 1, &wire).code(), TLS);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn the_deadline_ends_a_body_that_stalls() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::get(server.port, "/slow").deadline_ms(700);
    let start = Instant::now();
    assert_eq!(Running::send(&half, 1, &wire).code(), TIMEOUT);
    assert!(start.elapsed() >= Duration::from_millis(500));
}
