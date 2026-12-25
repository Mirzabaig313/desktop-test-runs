//! What reaches the transfer: each request vector as sent, and nothing of a request the half
//! refuses.

use std::sync::{Arc, Mutex};

use framebind_plugin_https::platform::{SEND, TaskSpec};
use framebind_test::plugin::half::HalfDriver;

use super::{
    Fake, GET, POST, REFUSED, VECTOR_HOSTS, Wire, code, driver_over, feed, half_over, lock, vector,
    vectors_of,
};

/// A request in one line: the method, the URL, each header, the body, the connect bound and the
/// deadline.
fn line_of(task: &TaskSpec) -> String {
    let headers: Vec<String> = task
        .headers
        .iter()
        .map(|(name, value)| format!("{name}={}", String::from_utf8_lossy(value)))
        .collect();
    let body = task
        .body
        .as_ref()
        .map(|body| String::from_utf8_lossy(body.bytes()).into_owned());
    format!(
        "{} {} {headers:?} {body:?} {} {}",
        task.method.to_str().expect("ASCII"),
        task.url.as_str(),
        task.connect_timeout_ms,
        task.deadline_ms
    )
}

/// Every request vector, as its comment states it.
const EXPECTED: [(&str, &str); 12] = [
    (
        "request-get-no-body",
        "GET https://api.example.com/v1/items?limit=10 [] None 10000 30000",
    ),
    (
        "request-post-json-bearer",
        "POST https://api.example.com/v1/items [\"Authorization=Bearer abc123\", \
         \"Content-Type=application/json\"] Some(\"{\\\"a\\\":1}\") 10000 30000",
    ),
    (
        "request-put",
        "PUT https://api.example.com/v1/items/7 [] None 10000 30000",
    ),
    (
        "request-patch",
        "PATCH https://api.example.com/v1/items/7 [] None 10000 30000",
    ),
    (
        "request-delete",
        "DELETE https://api.example.com/v1/items/7 [] None 10000 30000",
    ),
    (
        "request-port",
        "GET https://api.example.com:8443/health [] None 10000 30000",
    ),
    (
        "request-kept-names",
        "GET https://api.example.com/v1/sync [] None 10000 30000",
    ),
    (
        "request-empty-body",
        "POST https://api.example.com/v1/ping [\"Content-Type=text/plain\"] Some(\"\") 10000 30000",
    ),
    (
        "request-upper-case-host",
        "GET https://api.example.com/a [] None 10000 30000",
    ),
    (
        "request-deadline",
        "GET https://api.example.com/a [] None 10000 2500",
    ),
    (
        "request-configured-limits",
        "GET https://api.example.com/a [] None 5000 20000",
    ),
    (
        "request-dots-inside-names",
        "GET https://api.example.com/.well-known/a..b/...?next=/../ [] None 10000 30000",
    ),
];

#[test]
fn a_vector_request_reaches_the_transfer_as_sent() {
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let to = Arc::clone(&sent);
    let fake = Fake::new(move |task, exchange| {
        lock(&to).push(line_of(task));
        feed(exchange, &["HTTP/1.1 204 No Content", ""]);
        Ok(())
    });
    let half = half_over(&fake, &VECTOR_HOSTS);
    let driver = HalfDriver::new(half.clone());
    let mut names = Vec::new();
    for (name, payload) in vectors_of("request-") {
        assert!(driver.call(SEND, payload).answer().is_ok(), "{name}");
        names.push(name);
    }
    let expected_names: Vec<&str> = EXPECTED.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, expected_names, "every request line, in order");
    let expected: Vec<&str> = EXPECTED.iter().map(|(_, line)| *line).collect();
    assert_eq!(*lock(&sent), expected);
    driver.wait_for_calls();
    let shown = format!("{half:?}");
    assert!(shown.contains("running: 0"), "every call left the table");
}

/// One request per check the half makes, each of which it refuses; with every unsent vector.
fn refused_requests() -> Vec<(String, Vec<u8>)> {
    let get = || Wire::new(GET);
    let post = || Wire {
        body: Some(b"{}".to_vec()),
        ..Wire::new(POST).header("Content-Type", b"application/json")
    };
    let path = |path: &str| Wire {
        path: path.to_owned(),
        ..get()
    };
    let cases = [
        (
            "version 0",
            Wire {
                version: 0,
                ..get()
            },
        ),
        (
            "version 2",
            Wire {
                version: 2,
                ..get()
            },
        ),
        ("method byte 5", Wire { method: 5, ..get() }),
        (
            "another host",
            Wire {
                host: "evil.example",
                ..get()
            },
        ),
        (
            "a host's prefix",
            Wire {
                host: "api.example.com.evil.example",
                ..get()
            },
        ),
        (
            "userinfo before the host",
            Wire {
                host: "a@api.example.com",
                ..get()
            },
        ),
        ("port 0", Wire { port: 0, ..get() }),
        ("a port the half does not list", Wire { port: 444, ..get() }),
        (
            "port 443 plus 65536",
            Wire {
                port: 443 + 65_536,
                ..get()
            },
        ),
        ("no leading slash", path("a")),
        ("a fragment", path("/a#b")),
        ("a space", path("/a b")),
        ("a CR and LF", path("/a\r\nX: y")),
        ("a NUL", path("/a\0")),
        (
            "a URL over its cap",
            path(&format!("/{}", "a".repeat(8_200))),
        ),
        ("a bad header name", get().header("Bad Name", b"x")),
        ("a CR in a value", get().header("X-A", b"a\rb")),
        ("a NUL in a value", get().header("X-A", b"a\0b")),
        ("a Host header", get().header("Host", b"evil.example")),
        (
            "a Content-Length header",
            get().header("Content-Length", b"1"),
        ),
        ("an Expect header", get().header("eXpect", b"100-continue")),
        (
            "a repeated header",
            get().header("X-A", b"1").header("x-a", b"2"),
        ),
        ("a bad kept name", get().keep("Bad Name")),
        (
            "connect bound 0",
            Wire {
                connect_timeout_ms: 0,
                ..get()
            },
        ),
        (
            "connect bound over",
            Wire {
                connect_timeout_ms: 30_001,
                ..get()
            },
        ),
        (
            "deadline 0",
            Wire {
                deadline_ms: 0,
                ..get()
            },
        ),
        (
            "deadline over",
            Wire {
                deadline_ms: 300_001,
                ..get()
            },
        ),
        ("body cap 0", get().cap(0)),
        ("body cap over", get().cap(33_554_433)),
        (
            "a body on GET",
            Wire {
                body: Some(Vec::new()),
                ..get()
            },
        ),
        ("a body over its cap", post().cap(1)),
        (
            "a body with no Content-Type",
            Wire {
                headers: Vec::new(),
                ..post()
            },
        ),
    ];
    let mut refused = vectors_of("unsent-");
    assert_eq!(refused.len(), 7, "every unsent vector");
    refused.extend(
        cases
            .into_iter()
            .map(|(name, wire)| (name.to_owned(), wire.encode())),
    );
    let mut trailing = get().encode();
    trailing.push(0);
    refused.push(("a trailing byte".to_owned(), trailing));
    refused.push(("no byte".to_owned(), Vec::new()));
    refused
}

#[test]
fn a_refused_request_never_reaches_the_transfer() {
    let fake = Fake::no_content();
    let driver = driver_over(&fake);
    for (name, payload) in refused_requests() {
        assert_eq!(code(&driver.call(SEND, payload)), REFUSED, "{name}");
    }
    assert_eq!(fake.started(), 0, "nothing was sent");
    assert!(driver.call(SEND, Wire::new(GET).encode()).answer().is_ok());
    assert_eq!(fake.started(), 1, "a good request is");
}

#[test]
fn the_check_reads_the_halfs_own_hosts() {
    let fake = Fake::no_content();
    let other = HalfDriver::new(half_over(&fake, &["other.example.com"]));
    assert_eq!(
        code(&other.call(SEND, vector("request-get-no-body"))),
        REFUSED
    );
    let no_8443 = HalfDriver::new(half_over(&fake, &VECTOR_HOSTS[..1]));
    assert_eq!(code(&no_8443.call(SEND, vector("request-port"))), REFUSED);
    assert_eq!(fake.started(), 0, "nothing was sent");
}
