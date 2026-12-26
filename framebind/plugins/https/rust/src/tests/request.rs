//! The strict checks of a request, each with its refusal, and what a request shows in `Debug`.

use std::time::Duration;

use zeroize::Zeroizing;

use super::{allowing, checked, encoded, request_to, vector_config};
use crate::config::CheckedConfig;
use crate::limits::MAX_KEPT_NAME_BYTES;
use crate::{
    HttpsConfig, MAX_DEADLINE_MS, MAX_HEADER_BYTES, MAX_HEADERS, MAX_KEPT_HEADERS, MAX_URL_BYTES,
    Method, Request, RequestFault, wire,
};

/// Asserts that `request` is refused with `fault` and nothing is encoded.
fn assert_refused(request: &Request, config: &CheckedConfig, fault: RequestFault, case: &str) {
    assert_eq!(encoded(request, config), Err(fault), "{case} is refused");
}

/// Asserts that `request` passes the checks and encodes.
fn assert_passes(request: &Request, config: &CheckedConfig, case: &str) {
    let result = encoded(request, config);
    assert!(result.is_ok(), "{case} passes: {result:?}");
}

/// Asserts that a GET of each URL is refused with `fault` under the vectors' configuration.
fn assert_urls_refused(urls: &[&str], fault: RequestFault) {
    let config = vector_config();
    for url in urls {
        assert_refused(&request_to(Method::Get, url), &config, fault, url);
    }
}

/// A GET of `https://api.example.com/` with each header added.
fn with_headers(headers: &[(&str, &str)]) -> Request {
    headers.iter().fold(
        request_to(Method::Get, "https://api.example.com/"),
        |r, (n, v)| r.header(n, Zeroizing::new((*v).to_owned())),
    )
}

/// A GET of `https://api.example.com/` that keeps each name.
fn keeping(names: &[&str]) -> Request {
    names.iter().fold(
        request_to(Method::Get, "https://api.example.com/"),
        |r, n| r.keep_header(n),
    )
}

/// A POST of `https://api.example.com/` with a JSON `Content-Type` and `body`.
fn posting(body: &[u8]) -> Request {
    request_to(Method::Post, "https://api.example.com/")
        .header(
            "Content-Type",
            Zeroizing::new("application/json".to_owned()),
        )
        .body(Zeroizing::new(body.to_vec()))
}

/// A URL of exactly `bytes` bytes: the host, then a path of `a`s.
fn url_of(bytes: usize) -> String {
    let mut url = "https://api.example.com/".to_owned();
    url.push_str(&"a".repeat(bytes - url.len()));
    url
}

#[test]
fn a_url_over_the_cap_is_refused() {
    let config = vector_config();
    let at_cap = request_to(Method::Get, &url_of(MAX_URL_BYTES));
    assert_passes(&at_cap, &config, "a URL at the cap");
    let over = request_to(Method::Get, &url_of(MAX_URL_BYTES + 1));
    assert_refused(&over, &config, RequestFault::Url, "a URL over the cap");
}

#[test]
fn a_scheme_other_than_https_is_refused() {
    assert_urls_refused(
        &[
            "http://api.example.com/",
            "HTTPS://api.example.com/",
            "Https://api.example.com/",
            "https:/api.example.com/",
            "https:api.example.com/",
            " https://api.example.com/",
            "ftp://api.example.com/",
            "api.example.com/",
            "",
        ],
        RequestFault::Url,
    );
}

#[test]
fn user_info_in_the_url_is_refused() {
    assert_urls_refused(
        &[
            "https://user@api.example.com/",
            "https://user:pass@api.example.com/",
            "https://@api.example.com/",
            "https://api.example.com@api.example.com/",
            "https://api.example.com\\@evil.example/",
        ],
        RequestFault::Url,
    );
}

#[test]
fn a_fragment_is_refused() {
    assert_urls_refused(
        &[
            "https://api.example.com/a#b",
            "https://api.example.com/#",
            "https://api.example.com/a?b#c",
            "https://api.example.com#/a",
        ],
        RequestFault::Url,
    );
}

#[test]
fn a_host_outside_the_allowed_list_is_refused() {
    assert_urls_refused(
        &[
            "https://other.example.com/",
            "https://sub.api.example.com/",
            "https://example.com/",
            "https://api.example.com./",
            "https://api.example.co/",
            "https:///a",
            "https://:443/a",
        ],
        RequestFault::Host,
    );
}

#[test]
fn an_unlisted_port_is_refused() {
    assert_urls_refused(
        &[
            "https://api.example.com:8080/",
            "https://api.example.com:444/",
        ],
        RequestFault::Host,
    );
    let port_only = checked(allowing(&["api.example.com:8443"]));
    let default_port = request_to(Method::Get, "https://api.example.com/");
    assert_refused(&default_port, &port_only, RequestFault::Host, "port 443");
    assert_passes(
        &request_to(Method::Get, "https://api.example.com:8443/"),
        &port_only,
        "the named port",
    );
}

#[test]
fn a_malformed_port_is_refused() {
    assert_urls_refused(
        &[
            "https://api.example.com:/",
            "https://api.example.com:0/",
            "https://api.example.com:65536/",
            "https://api.example.com:08443/",
            "https://api.example.com:+8443/",
            "https://api.example.com:8443:1/",
            "https://api.example.com:84a3/",
            "https://api.example.com:123456/",
        ],
        RequestFault::Host,
    );
}

#[test]
fn an_ip_literal_host_is_refused() {
    assert_urls_refused(
        &[
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://[::1]:443/",
            "https://0x7f.0.0.1/",
            "https://2130706433/",
        ],
        RequestFault::Host,
    );
}

#[test]
fn a_host_that_breaks_the_grammar_is_refused() {
    assert_urls_refused(
        &[
            "https://api_example.com/",
            "https://-api.example.com/",
            "https://api..example.com/",
            "https://api.exämple.com/",
            "https://api.example.com\\x/",
            "https://api example.com/",
        ],
        RequestFault::Host,
    );
}

#[test]
fn a_host_matches_its_entry_in_any_case() {
    let config = vector_config();
    for url in [
        "https://API.EXAMPLE.COM/",
        "https://Api.Example.Com:8443/",
        "https://api.example.com:443/",
    ] {
        assert_passes(&request_to(Method::Get, url), &config, url);
    }
}

#[test]
fn a_url_without_a_path_is_refused() {
    assert_urls_refused(
        &[
            "https://api.example.com",
            "https://api.example.com:8443",
            "https://api.example.com?x=1",
            "https://api.example.com?x=/y",
        ],
        RequestFault::Path,
    );
}

#[test]
fn a_path_starting_with_two_slashes_is_refused() {
    assert_urls_refused(
        &[
            "https://api.example.com//",
            "https://api.example.com//evil.example/a",
        ],
        RequestFault::Path,
    );
}

#[test]
fn a_path_with_a_forbidden_byte_is_refused() {
    assert_urls_refused(
        &[
            "https://api.example.com/a b",
            "https://api.example.com/a\tb",
            "https://api.example.com/a\nb",
            "https://api.example.com/a\rb",
            "https://api.example.com/a\u{0}b",
            "https://api.example.com/a\u{1}b",
            "https://api.example.com/a\u{7f}b",
            "https://api.example.com/a\\b",
            "https://api.example.com/caf\u{e9}",
            "https://api.example.com/a\u{a0}b",
            "https://api.example.com/?q=\u{2028}",
        ],
        RequestFault::Path,
    );
}

#[test]
fn a_path_of_printable_ascii_is_accepted() {
    let config = vector_config();
    for url in [
        "https://api.example.com/",
        "https://api.example.com/?",
        "https://api.example.com/a/b?c=d&e=%20f",
        "https://api.example.com/~!$&'()*+,;=:@-._?/[]{}|^`\"<>",
    ] {
        assert_passes(&request_to(Method::Get, url), &config, url);
    }
}

#[test]
fn a_dot_segment_in_the_path_is_refused() {
    assert_urls_refused(
        &[
            "https://api.example.com/.",
            "https://api.example.com/..",
            "https://api.example.com/a/..",
            "https://api.example.com/a/../b",
            "https://api.example.com/a/./b",
            "https://api.example.com/a/.?x=1",
            "https://api.example.com/..?x=1",
            "https://api.example.com/%2e/b",
            "https://api.example.com/%2E/b",
            "https://api.example.com/%2e%2e/b",
            "https://api.example.com/%2E%2E/b",
            "https://api.example.com/%2e%2E/b",
            "https://api.example.com/.%2e/b",
            "https://api.example.com/.%2E/b",
            "https://api.example.com/%2e./b",
            "https://api.example.com/%2E./b",
            "https://api.example.com/a/%2e",
            "https://api.example.com:8443/a/../b",
        ],
        RequestFault::Path,
    );
}

#[test]
fn dots_inside_a_segment_or_query_are_accepted() {
    let config = vector_config();
    for url in [
        "https://api.example.com/.well-known/a",
        "https://api.example.com/a..b/",
        "https://api.example.com/.../a",
        "https://api.example.com/a./.b/..c/c../",
        "https://api.example.com/%2e%2e%2e/a",
        "https://api.example.com/.%2e./a",
        "https://api.example.com/%2ea/a%2e",
        "https://api.example.com/%2f../a",
        "https://api.example.com/a?next=/../b",
        "https://api.example.com/?..",
    ] {
        assert_passes(&request_to(Method::Get, url), &config, url);
    }
}

#[test]
fn a_header_name_not_a_token_is_refused() {
    let config = vector_config();
    for name in [
        "",
        "Bad Name",
        "Bad:Name",
        "Bad\tName",
        "B\u{e1}d",
        "a\n",
        "(x)",
        "a/b",
    ] {
        assert_refused(
            &with_headers(&[(name, "v")]),
            &config,
            RequestFault::Header,
            name,
        );
    }
    let tokens = "!#$%&'*+-.^_`|~09AZaz";
    assert_passes(&with_headers(&[(tokens, "v")]), &config, tokens);
}

#[test]
fn a_header_value_outside_printable_ascii_is_refused() {
    let config = vector_config();
    for value in [
        "a\r\nb",
        "a\nb",
        "a\rb",
        "\u{0}",
        "\u{7f}",
        "caf\u{e9}",
        "a\u{1f}",
    ] {
        assert_refused(
            &with_headers(&[("X-Value", value)]),
            &config,
            RequestFault::Header,
            value,
        );
    }
    let printable: String = (0x20u8..=0x7e).map(char::from).collect();
    for value in [printable.as_str(), "a\tb", ""] {
        assert_passes(&with_headers(&[("X-Value", value)]), &config, value);
    }
}

#[test]
fn a_duplicate_header_name_is_refused() {
    let request = with_headers(&[("Accept", "a"), ("x-other", "b"), ("ACCEPT", "c")]);
    assert_refused(
        &request,
        &vector_config(),
        RequestFault::Header,
        "Accept twice",
    );
}

#[test]
fn the_framing_headers_are_refused() {
    let config = vector_config();
    for name in [
        "Host",
        "content-length",
        "Transfer-Encoding",
        "CONNECTION",
        "eXpect",
    ] {
        assert_refused(
            &with_headers(&[(name, "x")]),
            &config,
            RequestFault::Header,
            name,
        );
    }
}

#[test]
fn more_headers_than_the_cap_are_refused() {
    let config = vector_config();
    let names: Vec<String> = (0..=MAX_HEADERS).map(|i| format!("X-H{i}")).collect();
    let pairs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "v")).collect();
    assert_passes(&with_headers(&pairs[..MAX_HEADERS]), &config, "the cap");
    assert_refused(
        &with_headers(&pairs),
        &config,
        RequestFault::Header,
        "one over",
    );
}

#[test]
fn header_bytes_over_the_cap_are_refused() {
    let config = vector_config();
    // Two headers whose names and values add up to exactly the cap.
    let first = "a".repeat(MAX_HEADER_BYTES / 2 - "X-A".len());
    let second = "b".repeat(MAX_HEADER_BYTES - MAX_HEADER_BYTES / 2 - "X-B".len());
    let at_cap = with_headers(&[("X-A", &first), ("X-B", &second)]);
    assert_passes(&at_cap, &config, "header bytes at the cap");
    let longer = format!("{second}b");
    let over = with_headers(&[("X-A", &first), ("X-B", &longer)]);
    assert_refused(&over, &config, RequestFault::Header, "a byte over");
}

#[test]
fn a_body_without_a_content_type_is_refused() {
    let config = vector_config();
    for body in [&b""[..], &b"{}"[..]] {
        let bare = request_to(Method::Post, "https://api.example.com/")
            .body(Zeroizing::new(body.to_vec()));
        assert_refused(&bare, &config, RequestFault::Header, "no Content-Type");
        let typed = request_to(Method::Put, "https://api.example.com/")
            .header("content-TYPE", Zeroizing::new("text/plain".to_owned()))
            .body(Zeroizing::new(body.to_vec()));
        assert_passes(&typed, &config, "a Content-Type in any case");
    }
    let no_body = request_to(Method::Delete, "https://api.example.com/");
    assert_passes(&no_body, &config, "no body needs no Content-Type");
}

#[test]
fn a_kept_name_not_a_token_is_refused() {
    let config = vector_config();
    for name in ["", "Retry After", "Retry:After", "R\u{e9}try", "a\r\n"] {
        assert_refused(&keeping(&[name]), &config, RequestFault::KeptHeader, name);
    }
}

#[test]
fn a_kept_name_over_64_bytes_is_refused() {
    let config = vector_config();
    assert_eq!(MAX_KEPT_NAME_BYTES, 64);
    let at_cap = "k".repeat(MAX_KEPT_NAME_BYTES);
    assert_passes(&keeping(&[&at_cap]), &config, "a name at the cap");
    let over = "k".repeat(MAX_KEPT_NAME_BYTES + 1);
    assert_refused(
        &keeping(&[&over]),
        &config,
        RequestFault::KeptHeader,
        "one over",
    );
}

#[test]
fn more_kept_names_than_the_cap_are_refused() {
    let config = vector_config();
    let names: Vec<String> = (0..=MAX_KEPT_HEADERS).map(|i| format!("X-K{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_passes(&keeping(&names[..MAX_KEPT_HEADERS]), &config, "the cap");
    assert_refused(
        &keeping(&names),
        &config,
        RequestFault::KeptHeader,
        "one over",
    );
}

#[test]
fn a_duplicate_kept_name_is_refused() {
    let request = keeping(&["ETag", "Retry-After", "etag"]);
    assert_refused(
        &request,
        &vector_config(),
        RequestFault::KeptHeader,
        "ETag twice",
    );
}

#[test]
fn a_body_over_the_configured_cap_is_refused() {
    let config = checked(HttpsConfig {
        max_body_bytes: 16,
        ..allowing(&["api.example.com"])
    });
    assert_passes(&posting(&[7; 16]), &config, "a body at the cap");
    assert_refused(
        &posting(&[7; 17]),
        &config,
        RequestFault::Body,
        "a byte over",
    );
}

#[test]
fn a_body_on_a_get_is_refused() {
    let config = vector_config();
    for body in [&b""[..], &b"x"[..]] {
        let request = request_to(Method::Get, "https://api.example.com/")
            .header("Content-Type", Zeroizing::new("text/plain".to_owned()))
            .body(Zeroizing::new(body.to_vec()));
        assert_refused(&request, &config, RequestFault::Body, "a GET with a body");
    }
}

#[test]
fn a_request_deadline_of_zero_is_refused() {
    let config = vector_config();
    for deadline in [
        Duration::ZERO,
        Duration::from_nanos(1),
        Duration::from_micros(999),
    ] {
        let request = request_to(Method::Get, "https://api.example.com/").deadline(deadline);
        assert_refused(&request, &config, RequestFault::Limits, "under 1 ms");
    }
    let one =
        request_to(Method::Get, "https://api.example.com/").deadline(Duration::from_millis(1));
    assert_passes(&one, &config, "1 ms");
}

#[test]
fn a_request_deadline_over_the_cap_is_refused() {
    let config = vector_config();
    let cap = u64::from(MAX_DEADLINE_MS);
    let at_cap = request_to(Method::Get, "https://api.example.com/")
        .deadline(Duration::from_millis(cap) + Duration::from_micros(999));
    assert_passes(&at_cap, &config, "the cap and a fraction of a ms");
    for deadline in [
        Duration::from_millis(cap + 1),
        Duration::from_millis(u64::from(u32::MAX) + 1),
        Duration::from_millis(u64::from(u32::MAX) + 1 + 5_000),
        Duration::MAX,
    ] {
        let request = request_to(Method::Get, "https://api.example.com/").deadline(deadline);
        assert_refused(&request, &config, RequestFault::Limits, "over the cap");
    }
}

#[test]
fn debug_of_a_request_shows_no_secret() {
    let request = request_to(
        Method::Post,
        "https://API.example.com/v1/SecretPath?token=SecretQuery",
    )
    .header(
        "Authorization",
        Zeroizing::new("Bearer SecretToken".to_owned()),
    )
    .header(
        "Content-Type",
        Zeroizing::new("application/json".to_owned()),
    )
    .keep_header("ETag")
    .body(Zeroizing::new(b"SecretBody".to_vec()));
    let debug = format!("{request:?}");
    assert!(!debug.contains("Secret"), "{debug}");
    assert!(debug.contains("Post"), "{debug}");
    assert!(debug.contains("api.example.com"), "{debug}");
    let path_len = "/v1/SecretPath?token=SecretQuery".len();
    assert!(
        debug.contains(&format!("path_len: Some({path_len})")),
        "{debug}"
    );
    assert!(debug.contains("headers: 2"), "{debug}");
    assert!(debug.contains("body_len: Some(10)"), "{debug}");
    for url in [
        "https://user:SecretPass@api.example.com/",
        "https://api.example.com?token=SecretQuery",
        "https://api.example.com#SecretFragment",
        "http://SecretHost/SecretPath",
        "SecretText",
        "https://secret_host/a",
        "https://127.0.0.1/a",
    ] {
        let debug = format!("{:?}", request_to(Method::Get, url));
        assert!(!debug.contains("Secret"), "{debug}");
        assert!(debug.contains("host: None"), "{debug}");
        assert!(debug.contains("path_len: None"), "{debug}");
    }
}

#[test]
fn the_encoded_request_is_sensitive() {
    let config = vector_config();
    let request = posting(b"SecretBody").header(
        "Authorization",
        Zeroizing::new("Bearer SecretToken".to_owned()),
    );
    let checked = crate::request::check(&request, &config).expect("a valid request");
    let debug = format!("{:?}", wire::encode(&checked));
    assert!(debug.contains("sensitive: true"), "{debug}");
    assert!(!debug.contains("Secret"), "{debug}");
}

#[test]
fn request_faults_say_fixed_sentences() {
    let faults = [
        (
            RequestFault::Url,
            "the URL is not an https URL of the accepted form",
        ),
        (
            RequestFault::Host,
            "the URL's host or port is not in the allowed list",
        ),
        (RequestFault::Path, "the URL's path is refused"),
        (
            RequestFault::Header,
            "a request header is refused, or a body has no Content-Type",
        ),
        (RequestFault::KeptHeader, "a kept header name is refused"),
        (RequestFault::Body, "the body is over its cap or on a GET"),
        (RequestFault::Limits, "the deadline is 0 or over its cap"),
        (
            RequestFault::PlatformHalf,
            "the platform half refused the request",
        ),
    ];
    for (fault, sentence) in faults {
        assert_eq!(fault.to_string(), sentence);
    }
}
