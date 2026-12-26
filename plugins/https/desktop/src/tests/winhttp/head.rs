//! The response's head: what reaches the reply, what is refused, and the body length it promises.

use framebind_plugin_https::platform::{ErrorCode, ReplyWriter};

use crate::engine::{Exchange, MAX_RESPONSE_HEADER_BYTES, Stop};
use crate::winhttp_rules::head::read_head;

const OK: &str = "HTTP/1.1 200 OK\r\n";

/// The reply to a request that keeps `X-Kept`, after the head `text` and `body`; `is_decoded` as
/// for [`read_head`].
fn reply_to(text: &[u16], is_decoded: bool, body: &[u8]) -> Result<Vec<u8>, ErrorCode> {
    let (names, stop) = (["x-kept".to_owned()], Stop::default());
    let mut exchange = Exchange::new(&names, 1_000, &stop);
    let ended = read_head(text, is_decoded, &mut exchange).and_then(|mut length| {
        if !body.is_empty() {
            let _ = exchange.body(body);
            length.add(body.len());
        }
        length.finish()
    });
    exchange.finish(ended).map(ReplyWriter::finish)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn text_reply(text: &str, body: &[u8]) -> Result<Vec<u8>, ErrorCode> {
    reply_to(&wide(text), true, body)
}

fn expected(status: i64, kept: Option<&str>, body: &[u8]) -> Result<Vec<u8>, ErrorCode> {
    let mut writer = ReplyWriter::new(status, &[kept], 0, 1_000).expect("a reply");
    writer.push_body(body).expect("under the cap");
    Ok(writer.finish())
}

#[test]
fn the_head_becomes_the_reply() {
    let text = format!("{OK}Content-Length: 2\r\nX-Kept: a, b\r\n\r\n");
    assert_eq!(text_reply(&text, b"ok"), expected(200, Some("a, b"), b"ok"));
    // With no blank line at its end, and with text after it.
    let open = format!("{OK}X-Kept: a\r\n");
    assert_eq!(text_reply(&open, b""), expected(200, Some("a"), b""));
    let more = format!("{OK}\r\nX-Kept: a\r\n");
    assert_eq!(text_reply(&more, b""), expected(200, None, b""));
    let redirect = "HTTP/1.1 302 Found\r\n\r\n";
    assert_eq!(text_reply(redirect, b"x"), expected(302, None, b"x"));
}

#[test]
fn a_head_with_no_status_line_is_refused() {
    for text in [
        "",
        "\r\n",
        "X-Kept: a\r\n\r\n",
        "HTTP/1.1\r\n\r\n",
        "HTTP/1.1 2x0\r\n",
    ] {
        assert_eq!(text_reply(text, b""), Err(ErrorCode::Io), "{text:?}");
    }
    let mut broken = wide(&format!("{OK}X-Kept: "));
    broken.push(0xD800);
    assert_eq!(reply_to(&broken, true, b""), Err(ErrorCode::Io));
}

#[test]
fn a_kept_value_outside_ascii_is_refused() {
    for value in ["\u{e9}", "a\0b", "a\rb", "\u{ff41}"] {
        let text = format!("{OK}X-Kept: {value}\r\n\r\n");
        assert_eq!(text_reply(&text, b""), Err(ErrorCode::Io), "{value:?}");
    }
}

#[test]
fn a_head_past_the_cap_is_refused() {
    let head = |len: usize| format!("{OK}X-Long: {}\r\n\r\n", "a".repeat(len));
    assert!(text_reply(&head(1_000), b"").is_ok());
    let past = head(MAX_RESPONSE_HEADER_BYTES);
    assert_eq!(text_reply(&past, b""), Err(ErrorCode::Io));
}

#[test]
fn a_body_cut_short_is_no_answer() {
    let head = |more: &str| format!("{OK}content-length: 3\r\n{more}\r\n");
    assert_eq!(text_reply(&head(""), b"ab"), Err(ErrorCode::Io));
    assert!(text_reply(&head(""), b"abc").is_ok());
    // The length counts other bytes than the ones that come.
    for coding in ["gzip", "GZIP", "x-gzip", "deflate", "br, gzip"] {
        let encoded = head(&format!("Content-Encoding: {coding}\r\n"));
        assert!(text_reply(&encoded, b"ab").is_ok(), "{coding}");
    }
    // WinHTTP undoes no other coding, so the bytes are the ones sent.
    for coding in ["br", "zstd", "identity", "gzipped"] {
        let encoded = head(&format!("Content-Encoding: {coding}\r\n"));
        assert_eq!(text_reply(&encoded, b"ab"), Err(ErrorCode::Io), "{coding}");
    }
    assert!(text_reply(&head("Transfer-Encoding: chunked\r\n"), b"ab").is_ok());
    let encoded = wide(&head("Content-Encoding: br\r\n"));
    assert_eq!(reply_to(&encoded, false, b"ab"), Err(ErrorCode::Io));
}

#[test]
fn a_status_with_no_body_promises_none() {
    for status in [204, 304] {
        let text = format!("HTTP/1.1 {status} x\r\nContent-Length: 3\r\n\r\n");
        assert_eq!(text_reply(&text, b""), expected(status, None, b""));
    }
}
