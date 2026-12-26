//! What only the Windows half promises, against the loopback server: what WinHTTP sends, once,
//! and what it hands back.

use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_core::plugin::PlatformHalf as _;
use framebind_plugin_https_desktop::HttpsHalf;

use super::anchored::trusting;
use super::call::Running;
use super::server::Server;
use super::wire::{Reply, Wire};
use super::{CONNECT, LONG, TIMEOUT, TLS};

const POST: u8 = 1;
const DELETE: u8 = 4;

/// The names and values of the headers the server got for `wire`, in its order, as JSON.
fn headers_sent(half: &Arc<HttpsHalf>, wire: &Wire) -> String {
    let reply = Running::send(half, 1, wire).reply();
    String::from_utf8(reply.body)
        .expect("JSON")
        .to_ascii_lowercase()
}

/// The names in `headers`, in alphabetical order, but for `connection`, which says whether the
/// connection stays open and depends on the Windows version.
fn names(headers: &str) -> Vec<String> {
    let mut names: Vec<String> = headers
        .trim_matches(|c| "[]".contains(c))
        .split("],[")
        .filter_map(|pair| Some(pair.split('"').nth(1)?.to_owned()))
        .filter(|name| name != "connection")
        .collect();
    names.sort();
    names
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn winhttp_adds_only_the_headers_the_docs_name() {
    let server = Server::start();
    let half = trusting(&server);
    let to = || Wire::get(server.port, "/headers");
    let get = headers_sent(&half, &to());
    println!("a GET's headers: {get}");
    assert_eq!(names(&get), ["accept-encoding", "host"]);
    // The answer before set a cookie, and this request holds none.
    assert_eq!(names(&headers_sent(&half, &to())), names(&get));
    for method in POST..=DELETE {
        let sent = headers_sent(&half, &to().method(method));
        let want = ["accept-encoding", "content-length", "host"];
        assert_eq!(names(&sent), want, "method {method}, no body: {sent}");
        assert!(sent.contains(r#"["content-length","0"]"#), "{sent}");
        let with_body = Wire::post(server.port, "/headers", b"body".to_vec()).method(method);
        let sent = headers_sent(&half, &with_body);
        let want = ["accept-encoding", "content-length", "content-type", "host"];
        assert_eq!(names(&sent), want, "method {method}");
        assert!(sent.contains(r#"["content-length","4"]"#), "{sent}");
    }
    let named = to()
        .header("X-Empty", b"")
        .header("Accept", b"a/b")
        .header("Accept-Encoding", b"identity")
        .header("User-Agent", b"own/1");
    let sent = headers_sent(&half, &named);
    let want = ["accept", "accept-encoding", "host", "user-agent", "x-empty"];
    assert_eq!(names(&sent), want);
    for pair in [
        r#"["accept-encoding","identity"]"#,
        r#"["user-agent","own/1"]"#,
    ] {
        assert!(sent.contains(pair), "{sent}");
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_write_goes_out_once_on_a_new_connection() {
    let server = Server::run("dying", &[]);
    let half = trusting(&server);
    for round in 0..2 {
        // Where the half keeps a `GET`'s connection, it is open and dead to a second request.
        let get = Wire::get(server.port, "/first");
        assert_eq!(Running::send(&half, 1, &get).reply().status, 200);
        let line = server.next_line();
        println!("round {round}: {line}");
        if line == "seen GET /first reused" {
            assert_eq!(server.next_line(), "seen GET /first fresh");
        }
        for (method, name) in (POST..=DELETE).zip(["POST", "PUT", "PATCH", "DELETE"]) {
            for wire in [
                Wire::post(server.port, "/write", b"once".to_vec()).method(method),
                Wire::get(server.port, "/write").method(method),
            ] {
                assert_eq!(Running::send(&half, 2, &wire).reply().status, 200);
                // The next line is the next request's, so each was sent once.
                assert_eq!(server.next_line(), format!("seen {name} /write fresh"));
            }
        }
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_large_body_arrives_whole() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::post(server.port, "/upload", vec![0x61; 3_000_000]);
    assert_eq!(Running::send(&half, 1, &wire).reply().body, b"3000000 null");
    for (sent, length) in [("1", 4), ("2", 3_000_000)] {
        let wire = Wire::post(server.port, "/417", vec![0x61; length]);
        assert_eq!(Running::send(&half, 1, &wire).reply().status, 417);
        let count = Wire::get(server.port, "/count?path=/417");
        let count = Running::send(&half, 2, &count).reply().body;
        assert_eq!(count, sent.as_bytes(), "a body of {length}");
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_servers_407_is_the_answer() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::post(server.port, "/407", b"body".to_vec());
    let reply = Running::send(&half, 1, &wire).reply();
    assert_eq!((reply.status, reply.body.as_slice()), (407, &b"denied"[..]));
    let count = Running::send(&half, 2, &Wire::get(server.port, "/count?path=/407")).reply();
    assert_eq!(count.body, b"1", "the server got it once");
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn an_early_answer_is_a_401_or_an_error() {
    let server = Server::run("raw", &[]);
    let half = trusting(&server);
    let wire = Wire::post(server.port, "/early", vec![0x61; 3_000_000]);
    // The server closes with the body half read, and the system can drop its answer then.
    match Running::send(&half, 1, &wire).finished() {
        Some(Ok(bytes)) => assert_eq!(Reply::decode(&bytes).status, 401),
        Some(Err(error)) => println!("the early answer was lost: {error:?}"),
        None => panic!("no answer"),
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_close_over_a_kept_connection_is_quick() {
    let server = Server::start();
    let half = trusting(&server);
    let get = Wire::get(server.port, "/hello");
    assert_eq!(Running::send(&half, 1, &get).reply().status, 200);
    // The host's control thread runs this for every plugin's half.
    let start = Instant::now();
    half.close();
    let took = start.elapsed();
    println!("the close took {} us", took.as_micros());
    assert!(took < Duration::from_millis(250), "{took:?}");
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_trusted_certificate_for_another_name_answers_tls() {
    let server = Server::run_named("serve", &[], "other.localhost");
    let half = trusting(&server);
    let wire = Wire::get(server.port, "/hello");
    assert_eq!(Running::send(&half, 1, &wire).code(), TLS);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn the_deadline_ends_a_body_that_stalls() {
    let server = Server::start();
    let half = trusting(&server);
    let wire = Wire::get(server.port, "/slow").deadline_ms(4_000);
    let start = Instant::now();
    assert_eq!(Running::send(&half, 1, &wire).code(), TIMEOUT);
    assert!(
        start.elapsed() < LONG,
        "the deadline, not WinHTTP's own bound"
    );
}

#[test]
#[ignore = "uses this machine's loopback"]
fn the_connect_bound_covers_the_handshake() {
    // It takes the connection and never answers the handshake.
    let silent = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = silent.local_addr().expect("bound").port();
    let half = HttpsHalf::new(&[&format!("localhost:{port}")], 1).expect("an entry");
    let half = Arc::new(half);
    // Windows tries `::1` first and takes about 2 s to give a closed port up.
    let wire = Wire::get(port, "/")
        .connect_timeout_ms(4_000)
        .deadline_ms(60_000);
    let start = Instant::now();
    assert_eq!(Running::send(&half, 1, &wire).code(), TIMEOUT);
    assert!(
        start.elapsed() < LONG,
        "the connect bound, not the deadline"
    );
    drop(silent);
    // Nobody listens now.
    let wire = wire.connect_timeout_ms(15_000);
    assert_eq!(Running::send(&half, 2, &wire).code(), CONNECT);
    assert!(start.elapsed() < LONG + Duration::from_secs(5));
}
