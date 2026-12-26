//! Checks the request and unsent lines of `plugins/https/wire-vectors.txt`: each request the
//! file's comment states, written by `wire::encode`, gives exactly its hex, and each unsent
//! line's request is refused as a path.

use std::time::Duration;

use framebind_core::plugin::Reader;
use framebind_test::wire_vectors::hex_bytes;
use zeroize::Zeroizing;

use super::{allowing, checked, encoded, request_to, vector_config};
use crate::request::Checked;
use crate::{HttpsConfig, Method, Request, RequestFault, wire};

pub(super) const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// The prefix of a request line's name.
pub(super) const REQUEST_PREFIX: &str = "request-";

/// The unsent request line whose fault is a header; every other one's is its path.
pub(super) const UNSENT_EXPECT: &str = "unsent-expect";

/// The prefix of an unsent request line's name.
pub(super) const UNSENT_PREFIX: &str = "unsent-";

/// The `name => hex` lines of the file, in file order.
pub(super) fn lines() -> Vec<(&'static str, &'static str)> {
    VECTORS
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let parts: Vec<&str> = line.split(" => ").collect();
            assert_eq!(parts.len(), 2, "{line}");
            (parts[0], parts[1])
        })
        .collect()
}

/// `text` as bytes, from lowercase hex with two digits a byte.
pub(super) fn from_hex(text: &str) -> Vec<u8> {
    hex_bytes(text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

fn header(request: Request, name: &str, value: &str) -> Request {
    request.header(name, Zeroizing::new(value.to_owned()))
}

fn body(request: Request, bytes: &[u8]) -> Request {
    request.body(Zeroizing::new(bytes.to_vec()))
}

/// The request each line's comment states, under the default configuration.
pub(super) fn request_named(name: &str) -> Option<Request> {
    let items = "https://api.example.com/v1/items/7";
    Some(match name {
        "request-get-no-body" => {
            request_to(Method::Get, "https://api.example.com/v1/items?limit=10")
        }
        "request-post-json-bearer" => {
            let r = request_to(Method::Post, "https://api.example.com/v1/items");
            let r = header(r, "Authorization", "Bearer abc123");
            body(header(r, "Content-Type", "application/json"), b"{\"a\":1}")
        }
        "request-put" => request_to(Method::Put, items),
        "request-patch" => request_to(Method::Patch, items),
        "request-delete" => request_to(Method::Delete, items),
        "request-port" => request_to(Method::Get, "https://api.example.com:8443/health"),
        "request-kept-names" => request_to(Method::Get, "https://api.example.com/v1/sync")
            .keep_header("Retry-After")
            .keep_header("ETag"),
        "request-empty-body" => {
            let r = request_to(Method::Post, "https://api.example.com/v1/ping");
            body(header(r, "Content-Type", "text/plain"), b"")
        }
        "request-upper-case-host" => request_to(Method::Get, "https://API.Example.COM/a"),
        "request-deadline" => request_to(Method::Get, "https://api.example.com/a")
            .deadline(Duration::from_millis(2_500)),
        "request-configured-limits" => request_to(Method::Get, "https://api.example.com/a"),
        "request-dots-inside-names" => request_to(
            Method::Get,
            "https://api.example.com/.well-known/a..b/...?next=/../",
        ),
        _ => return None,
    })
}

/// The file's `limits` configuration.
pub(super) fn limits_config() -> HttpsConfig {
    HttpsConfig {
        connect_timeout_ms: 5_000,
        deadline_ms: 20_000,
        max_body_bytes: 1_024,
        ..allowing(&["api.example.com"])
    }
}

#[test]
fn every_request_vector_encodes_to_its_hex() {
    let default = vector_config();
    let limits = checked(limits_config());
    let requests: Vec<_> = lines()
        .into_iter()
        .filter(|(name, _)| name.starts_with(REQUEST_PREFIX))
        .collect();
    assert!(!requests.is_empty());
    for (name, hex) in requests {
        let request = request_named(name).unwrap_or_else(|| panic!("no request for {name}"));
        let config = if name == "request-configured-limits" {
            &limits
        } else {
            &default
        };
        let bytes = encoded(&request, config).unwrap_or_else(|f| panic!("{name}: {f:?}"));
        assert_eq!(bytes, from_hex(hex), "{name}");
    }
}

#[test]
fn every_request_case_has_a_vector() {
    let names: Vec<&str> = lines().into_iter().map(|(name, _)| name).collect();
    for name in [
        "request-get-no-body",
        "request-post-json-bearer",
        "request-put",
        "request-patch",
        "request-delete",
        "request-port",
        "request-kept-names",
        "request-empty-body",
        "request-upper-case-host",
        "request-deadline",
        "request-configured-limits",
        "request-dots-inside-names",
    ] {
        assert!(request_named(name).is_some(), "{name}");
        assert_eq!(names.iter().filter(|n| **n == name).count(), 1, "{name}");
    }
}

/// The method byte, the host, the port and the path at the head of a request's bytes, read with
/// the codec.
fn head_of(bytes: &[u8]) -> (u8, String, u16, String) {
    let mut reader = Reader::new(bytes);
    assert_eq!(reader.u8().expect("a version"), 1);
    let host = reader.str().expect("a host").to_owned();
    let port = u16::try_from(reader.u32().expect("a port")).expect("a 16-bit port");
    let method = reader.u8().expect("a method");
    let path = reader.str().expect("a path").to_owned();
    (method, host, port, path)
}

#[test]
fn every_unsent_vector_is_refused_by_its_fault() {
    let config = vector_config();
    let unsent: Vec<_> = lines()
        .into_iter()
        .filter(|(name, _)| name.starts_with(UNSENT_PREFIX))
        .collect();
    assert_eq!(unsent.len(), 7);
    for (name, hex) in unsent {
        let bytes = from_hex(hex);
        let (method, host, port, path) = head_of(&bytes);
        assert_eq!(method, 0, "{name} is a GET");
        let expect = [(
            "Expect".to_owned(),
            Zeroizing::new("100-continue".to_owned()),
        )];
        let (headers, fault) = if name == UNSENT_EXPECT {
            (&expect[..], RequestFault::Header)
        } else {
            (&[][..], RequestFault::Path)
        };
        // The whole line is that GET under the default configuration and nothing more, written
        // as if no check ran.
        let unchecked = Checked {
            method: Method::Get,
            host: &host,
            port,
            path: &path,
            headers,
            kept: &[],
            body: None,
            connect_timeout_ms: config.connect_timeout_ms,
            deadline_ms: config.deadline_ms,
            max_body_bytes: config.max_body_bytes,
        };
        assert_eq!(wire::encode(&unchecked).finish(), bytes, "{name}");
        let url = if port == 443 {
            format!("https://{host}{path}")
        } else {
            format!("https://{host}:{port}{path}")
        };
        let request = headers
            .iter()
            .fold(request_to(Method::Get, &url), |request, (name, value)| {
                header(request, name, value)
            });
        assert_eq!(encoded(&request, &config), Err(fault), "{name}");
    }
}

#[test]
fn the_send_method_number_matches_the_file() {
    let line = VECTORS
        .lines()
        .find(|line| line.contains("one method, SEND ("))
        .expect("the file names its method");
    let number = line
        .split("SEND (")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .expect("a number in parentheses");
    assert_eq!(number, wire::SEND.to_string());
}

#[test]
fn an_empty_body_differs_from_none() {
    let config = vector_config();
    let none = request_to(Method::Post, "https://api.example.com/");
    let none = encoded(&none, &config).expect("no body");
    let empty = header(
        request_to(Method::Post, "https://api.example.com/"),
        "Content-Type",
        "a/b",
    );
    let empty = encoded(&body(empty, b""), &config).expect("an empty body");
    // None ends in the option byte 0; an empty body in the option byte 1 and a length of 0.
    assert_eq!(none.last(), Some(&0));
    assert_eq!(empty[empty.len() - 5..], [1, 0, 0, 0, 0]);
}
