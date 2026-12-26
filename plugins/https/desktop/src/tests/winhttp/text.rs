//! The server, the path and the headers WinHTTP is given, and the URL it gives back.

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};
use zeroize::Zeroizing;

use super::super::{DELETE, GET, PATCH, POST, PUT, Wire, task_of};
use crate::winhttp_rules::text::{header_text, is_the_checked_url, target, verb};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn narrow(text: &[u16]) -> String {
    String::from_utf16(text).expect("UTF-16")
}

fn at_port(port: u32, path: &str) -> TaskSpec {
    task_of(&Wire {
        port,
        path: path.to_owned(),
        ..Wire::new(GET)
    })
}

/// The task of a checked request, then given `url`.
fn with_url(url: &str) -> TaskSpec {
    let mut task = at_port(443, "/a");
    task.url = Zeroizing::new(url.to_owned());
    task
}

#[test]
fn the_target_is_cut_from_the_checked_url() {
    // Every byte that a URL parser may escape, unescape or shorten.
    let path = "/a%2F%7e/..;/b?q=\"<>{}|^`'[]%zz&u=http://x/../y??";
    for (port, sent) in [(443, 443), (8443, 8443)] {
        let target = target(&at_port(port, path)).expect("a checked task");
        assert_eq!(narrow(&target.host), "api.example.com\0");
        assert_eq!(target.port, sent);
        assert_eq!(narrow(&target.path), format!("{path}\0"));
    }
}

#[test]
fn a_url_of_another_server_has_no_target() {
    for url in [
        "http://api.example.com/a",
        "https://api.example.com",
        "https://api.example.com.evil/a",
        "https://api.example.com@evil/a",
        "https://api.example.com:444/a",
        "https://evil/api.example.com/a",
        "https://api.example.com/a b",
        "https://api.example.com/a\0b",
        "https://api.example.com/\u{e9}",
        "",
    ] {
        let refused = target(&with_url(url)).err();
        assert_eq!(refused, Some(ErrorCode::Refused), "{url:?}");
    }
    for url in [
        "https://api.example.com:8444/a",
        "https://api.example.com/a",
    ] {
        let mut task = with_url(url);
        task.port = 8443;
        assert_eq!(target(&task).err(), Some(ErrorCode::Refused), "{url}");
    }
    for port in [0, 65_536, 65_536 + 443] {
        let mut task = with_url(&format!("https://api.example.com:{port}/a"));
        task.port = port;
        assert_eq!(target(&task).err(), Some(ErrorCode::Refused), "{port}");
    }
}

#[test]
fn the_url_winhttp_made_must_be_the_checked_one() {
    let task = at_port(443, "/a%2F?b=|");
    for same in [
        "https://api.example.com/a%2F?b=|",
        "https://api.example.com/a%2F?b=|\0\0",
        // Microsoft's page allows WinHTTP to leave the query out here.
        "https://api.example.com/a%2F",
        "https://api.example.com:443/a%2F\0",
        "https://api.example.com:443/a%2F?b=|\0",
    ] {
        assert!(is_the_checked_url(&task, &wide(same)), "{same:?}");
    }
    for other in [
        "",
        "\0",
        "https://api.example.com/a%2F?b=%7C",
        "https://api.example.com/a/?b=|",
        "https://api.example.com/a",
        "https://api.example.com/a%2F?",
        "https://api.example.com/a%2F?b=",
        "https://api.example.com/a%2F?b=|x",
        "https://api.example.com:444/a%2F?b=|",
        "http://api.example.com/a%2F?b=|",
        "https://api.example.com/a%2F?b=|\0x",
    ] {
        assert!(!is_the_checked_url(&task, &wide(other)), "{other:?}");
    }
    let named = at_port(8443, "/a");
    let is_named = |url: &str| is_the_checked_url(&named, &wide(url));
    assert!(is_named("https://api.example.com:8443/a"));
    assert!(!is_named("https://api.example.com/a"));
    assert!(!is_named("https://api.example.com:443/a"));
}

#[test]
fn the_header_text_holds_each_header_once() {
    let none = header_text(&task_of(&Wire::new(GET))).expect("a checked task");
    assert!(none.is_empty());
    let mut wire = Wire::new(POST)
        .header("Content-Type", b"a/b")
        .header("X-A", b"a:\tb ~")
        .header("X-Empty", b"");
    wire.body = Some(b"a".to_vec());
    let text = header_text(&task_of(&wire)).expect("a checked task");
    assert_eq!(
        narrow(&text),
        "Content-Type: a/b\r\nX-A: a:\tb ~\r\nX-Empty: \r\n"
    );
    assert_eq!(text.capacity(), text.len(), "no block was left behind");
}

#[test]
fn a_write_with_no_body_says_so() {
    for method in [POST, PUT, PATCH, DELETE] {
        let mut wire = Wire::new(method).header("Content-Type", b"a/b");
        for body in [None, Some(Vec::new())] {
            wire.body = body;
            let text = header_text(&task_of(&wire)).expect("a checked task");
            let want = "Content-Type: a/b\r\nContent-Length: 0\r\n";
            assert_eq!(narrow(&text), want, "method {method}");
            assert_eq!(text.capacity(), text.len());
        }
    }
}

#[test]
fn no_byte_ends_a_header_line_early() {
    for byte in (0..=u8::MAX).filter(|byte| !matches!(byte, b'\t' | b' '..=b'~')) {
        let mut task = task_of(&Wire::new(GET));
        let value = Zeroizing::new(vec![b'a', byte, b'b']);
        task.headers.push(("X-A".to_owned(), value));
        let refused = header_text(&task).err();
        assert_eq!(refused, Some(ErrorCode::Refused), "byte {byte}");
    }
    for name in ["", "X:", "X A", "X\r\nHost", "X\0", "X\u{e9}"] {
        let mut task = task_of(&Wire::new(GET));
        task.headers
            .push((name.to_owned(), Zeroizing::new(b"a".to_vec())));
        let refused = header_text(&task).err();
        assert_eq!(refused, Some(ErrorCode::Refused), "{name:?}");
    }
}

#[test]
fn the_verb_is_terminated() {
    assert_eq!(narrow(&verb(c"PATCH")), "PATCH\0");
}
