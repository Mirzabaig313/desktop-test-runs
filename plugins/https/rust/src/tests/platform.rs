//! The `platform` module, which a platform half written in Rust uses: the request reader and its
//! check against the half's own allowed hosts, against the request and unsent lines of
//! `plugins/https/wire-vectors.txt` and one refusal per rule; the reply writer against the reply
//! lines; the error codes.

use framebind_core::plugin::Writer;
use framebind_test::free_spy::watch;

use super::decode::{REPLY_PREFIX, asked_by, expected_by, vector};
use super::vectors::{
    REQUEST_PREFIX, UNSENT_EXPECT, UNSENT_PREFIX, from_hex, limits_config, lines, request_named,
};
use super::{checked, encoded, vector_config};
use crate::platform::{
    AllowedHosts, ErrorCode, ReplyError, ReplyWriter, SEND, WireRequest, WireRequestError,
    decode_request,
};
use crate::{
    ConfigError, MAX_BODY_BYTES, MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS, MAX_HEADER_BYTES,
    MAX_HEADERS, MAX_KEPT_HEADERS, MAX_KEPT_NAME_BYTES, MAX_KEPT_VALUE_BYTES, MAX_URL_BYTES,
    Method,
};

/// The marker text of the wipe tests; a `'static` literal, so the test holds no heap copy of it.
const MARKER: &str = "framebind-https-platform-secret";

/// The byte a test writes where it then puts a byte that is not UTF-8; no other field holds it.
const PLACEHOLDER: u8 = b'~';

/// The body cap of the default configuration, as the wire carries it.
const DEFAULT_CAP: u32 = MAX_BODY_BYTES as u32;

/// The fields of a SEND request, owned, in the order of the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fields {
    pub(super) host: String,
    pub(super) port: u32,
    pub(super) method: Method,
    pub(super) path: String,
    pub(super) headers: Vec<(String, Vec<u8>)>,
    pub(super) kept: Vec<String>,
    pub(super) connect_timeout_ms: u32,
    pub(super) deadline_ms: u32,
    pub(super) max_body_bytes: u32,
    pub(super) body: Option<Vec<u8>>,
}

/// A `method` request to `api.example.com` on port 443 for `path`, with the default
/// configuration's limits and nothing else.
pub(super) fn to(method: Method, path: &str) -> Fields {
    Fields {
        host: "api.example.com".to_owned(),
        port: 443,
        method,
        path: path.to_owned(),
        headers: Vec::new(),
        kept: Vec::new(),
        connect_timeout_ms: 10_000,
        deadline_ms: 30_000,
        max_body_bytes: DEFAULT_CAP,
        body: None,
    }
}

/// `fields` with the headers `headers`.
pub(super) fn with_headers(fields: Fields, headers: &[(&str, &[u8])]) -> Fields {
    Fields {
        headers: headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.to_vec()))
            .collect(),
        ..fields
    }
}

/// The request each request line's comment states, field by field, written from the comment and
/// not from the encoder.
pub(super) fn stated(name: &str) -> Option<Fields> {
    let items = "/v1/items/7";
    Some(match name {
        "request-get-no-body" => to(Method::Get, "/v1/items?limit=10"),
        "request-post-json-bearer" => Fields {
            body: Some(b"{\"a\":1}".to_vec()),
            ..with_headers(
                to(Method::Post, "/v1/items"),
                &[
                    ("Authorization", b"Bearer abc123"),
                    ("Content-Type", b"application/json"),
                ],
            )
        },
        "request-put" => to(Method::Put, items),
        "request-patch" => to(Method::Patch, items),
        "request-delete" => to(Method::Delete, items),
        "request-port" => Fields {
            port: 8_443,
            ..to(Method::Get, "/health")
        },
        "request-kept-names" => Fields {
            kept: vec!["Retry-After".to_owned(), "ETag".to_owned()],
            ..to(Method::Get, "/v1/sync")
        },
        "request-empty-body" => Fields {
            body: Some(Vec::new()),
            ..with_headers(
                to(Method::Post, "/v1/ping"),
                &[("Content-Type", b"text/plain")],
            )
        },
        "request-upper-case-host" => to(Method::Get, "/a"),
        "request-deadline" => Fields {
            deadline_ms: 2_500,
            ..to(Method::Get, "/a")
        },
        "request-configured-limits" => Fields {
            connect_timeout_ms: 5_000,
            deadline_ms: 20_000,
            max_body_bytes: 1_024,
            ..to(Method::Get, "/a")
        },
        "request-dots-inside-names" => to(Method::Get, "/.well-known/a..b/...?next=/../"),
        _ => return None,
    })
}

/// The fields `request` holds.
fn fields_of(request: &WireRequest<'_>) -> Fields {
    Fields {
        host: request.host().to_owned(),
        port: request.port(),
        method: request.method(),
        path: request.path().to_owned(),
        headers: request
            .headers()
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.to_vec()))
            .collect(),
        kept: request
            .kept()
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        connect_timeout_ms: request.connect_timeout_ms(),
        deadline_ms: request.deadline_ms(),
        max_body_bytes: request.max_body_bytes(),
        body: request.body().map(<[u8]>::to_vec),
    }
}

/// The method's byte on the wire, from the file's header, not from the crate's encoder.
fn method_byte(method: Method) -> u8 {
    match method {
        Method::Get => 0,
        Method::Post => 1,
        Method::Put => 2,
        Method::Patch => 3,
        Method::Delete => 4,
    }
}

/// `fields` in the request layout, with the version byte `version` and the method byte `method`.
fn write_raw(version: u8, method: u8, fields: &Fields) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(version)
        .str(&fields.host)
        .u32(fields.port)
        .u8(method)
        .str(&fields.path);
    w.list_len(u32::try_from(fields.headers.len()).expect("a few headers"));
    for (name, value) in &fields.headers {
        w.str(name).bytes(value);
    }
    w.list_len(u32::try_from(fields.kept.len()).expect("a few kept names"));
    for name in &fields.kept {
        w.str(name);
    }
    w.u32(fields.connect_timeout_ms)
        .u32(fields.deadline_ms)
        .u32(fields.max_body_bytes);
    match &fields.body {
        None => w.none(),
        Some(body) => w.some().bytes(body),
    };
    w.finish()
}

/// `fields` in the request layout, version 1.
pub(super) fn write(fields: &Fields) -> Vec<u8> {
    write_raw(1, method_byte(fields.method), fields)
}

/// `bytes` with its one `PLACEHOLDER` byte replaced by 0xff, which no UTF-8 text holds.
fn not_utf8(mut bytes: Vec<u8>) -> Vec<u8> {
    let at: Vec<usize> = (0..bytes.len())
        .filter(|&i| bytes[i] == PLACEHOLDER)
        .collect();
    assert_eq!(at.len(), 1, "one placeholder byte");
    bytes[at[0]] = 0xff;
    bytes
}

/// Where the header count of `fields`' message starts: after the version, the host, the port,
/// the method and the path.
fn header_count_at(fields: &Fields) -> usize {
    1 + 4 + fields.host.len() + 4 + 1 + 4 + fields.path.len()
}

/// The allowed hosts of the file's default configuration.
pub(super) fn vector_hosts() -> AllowedHosts {
    AllowedHosts::new(&["api.example.com", "api.example.com:8443"]).expect("valid entries")
}

/// What the reader says of `bytes`, with the request dropped.
fn decoded(bytes: &[u8]) -> Result<(), WireRequestError> {
    decode_request(bytes).map(drop)
}

/// What the check against the vector hosts says of `fields`, which must decode.
fn check_of(fields: &Fields) -> Result<(), WireRequestError> {
    let bytes = write(fields);
    let request = decode_request(&bytes).unwrap_or_else(|r| panic!("{fields:?}: {r:?}"));
    request.check(&vector_hosts())
}

/// The `name => hex` lines whose name starts with `prefix`.
pub(super) fn lines_starting(prefix: &str) -> Vec<(&'static str, &'static str)> {
    let found: Vec<_> = lines()
        .into_iter()
        .filter(|(name, _)| name.starts_with(prefix))
        .collect();
    assert!(!found.is_empty(), "{prefix}");
    found
}

#[test]
fn every_request_vector_decodes_to_its_fields() {
    let hosts = vector_hosts();
    for (name, hex) in lines_starting(REQUEST_PREFIX) {
        let expected = stated(name).unwrap_or_else(|| panic!("no fields for {name}"));
        let bytes = from_hex(hex);
        let request = decode_request(&bytes).unwrap_or_else(|r| panic!("{name}: {r:?}"));
        assert_eq!(fields_of(&request), expected, "{name}");
        assert_eq!(request.check(&hosts), Ok(()), "{name}");
    }
}

#[test]
fn every_request_vector_is_written_from_its_fields() {
    for (name, hex) in lines_starting(REQUEST_PREFIX) {
        let expected = stated(name).unwrap_or_else(|| panic!("no fields for {name}"));
        assert_eq!(write(&expected), from_hex(hex), "{name}");
    }
}

#[test]
fn the_encoders_output_decodes_to_the_same_fields() {
    let default = vector_config();
    let limits = checked(limits_config());
    for (name, _) in lines_starting(REQUEST_PREFIX) {
        let request = request_named(name).unwrap_or_else(|| panic!("no request for {name}"));
        let config = if name == "request-configured-limits" {
            &limits
        } else {
            &default
        };
        let bytes = encoded(&request, config).unwrap_or_else(|f| panic!("{name}: {f:?}"));
        let read = decode_request(&bytes).unwrap_or_else(|r| panic!("{name}: {r:?}"));
        assert_eq!(Some(fields_of(&read)), stated(name), "{name}");
    }
}

#[test]
fn every_unsent_vector_is_refused_by_its_fault() {
    let hosts = vector_hosts();
    let unsent = lines_starting(UNSENT_PREFIX);
    assert_eq!(unsent.len(), 7);
    for (name, hex) in unsent {
        let bytes = from_hex(hex);
        let request = decode_request(&bytes).unwrap_or_else(|r| panic!("{name}: {r:?}"));
        let refusal = if name == UNSENT_EXPECT {
            WireRequestError::Header
        } else {
            WireRequestError::Path
        };
        assert_eq!(request.check(&hosts), Err(refusal), "{name}");
    }
}

#[test]
fn the_url_is_rebuilt_from_the_fields() {
    let cases = [
        (
            "request-get-no-body",
            "https://api.example.com/v1/items?limit=10",
        ),
        ("request-port", "https://api.example.com:8443/health"),
        ("request-upper-case-host", "https://api.example.com/a"),
    ];
    for (name, url) in cases {
        let bytes = vector(name);
        let request = decode_request(&bytes).expect("a request line");
        assert_eq!(request.url().as_str(), url, "{name}");
    }
}

#[test]
fn a_version_other_than_1_is_refused() {
    let fields = to(Method::Get, "/a");
    assert_eq!(decoded(&write_raw(1, 0, &fields)), Ok(()));
    for version in [0, 2, 255] {
        let bytes = write_raw(version, 0, &fields);
        assert_eq!(
            decoded(&bytes),
            Err(WireRequestError::Malformed),
            "version {version}"
        );
    }
}

#[test]
fn a_method_byte_over_4_is_refused() {
    let fields = to(Method::Get, "/a");
    for method in [5, 6, 255] {
        let bytes = write_raw(1, method, &fields);
        assert_eq!(
            decoded(&bytes),
            Err(WireRequestError::Malformed),
            "method {method}"
        );
    }
}

#[test]
fn a_forged_count_is_refused() {
    let fields = to(Method::Get, "/a");
    let at = header_count_at(&fields);
    for count_at in [at, at + 4] {
        for count in [1, 2, u32::MAX] {
            let mut bytes = write(&fields);
            bytes[count_at..count_at + 4].copy_from_slice(&count.to_le_bytes());
            assert_eq!(
                decoded(&bytes),
                Err(WireRequestError::Malformed),
                "{count_at} {count}"
            );
        }
    }
}

#[test]
fn counts_over_their_caps_are_refused_early() {
    let names: Vec<String> = (0..=MAX_HEADERS).map(|i| format!("H{i}")).collect();
    let headers: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"v"[..])).collect();
    let at_cap = with_headers(to(Method::Get, "/a"), &headers[..MAX_HEADERS]);
    assert_eq!(check_of(&at_cap), Ok(()));
    let over = with_headers(to(Method::Get, "/a"), &headers);
    assert_eq!(decoded(&write(&over)), Err(WireRequestError::Header));
    let kept: Vec<String> = (0..=MAX_KEPT_HEADERS).map(|i| format!("K{i}")).collect();
    let at_cap = Fields {
        kept: kept[..MAX_KEPT_HEADERS].to_vec(),
        ..to(Method::Get, "/a")
    };
    assert_eq!(check_of(&at_cap), Ok(()));
    let over = Fields {
        kept,
        ..to(Method::Get, "/a")
    };
    assert_eq!(decoded(&write(&over)), Err(WireRequestError::KeptHeader));
}

#[test]
fn a_trailing_byte_is_refused() {
    let mut bytes = vector("request-post-json-bearer");
    bytes.push(0);
    assert_eq!(decoded(&bytes), Err(WireRequestError::Malformed));
}

#[test]
fn every_truncated_request_is_refused() {
    let bytes = vector("request-post-json-bearer");
    for len in 0..bytes.len() {
        assert_eq!(
            decoded(&bytes[..len]),
            Err(WireRequestError::Malformed),
            "{len}"
        );
    }
}

#[test]
fn text_that_is_not_utf8_is_refused() {
    let host = Fields {
        host: "api.example.co~".to_owned(),
        ..to(Method::Get, "/a")
    };
    let path = to(Method::Get, "/a~");
    let header = with_headers(to(Method::Get, "/a"), &[("X-A~", b"v")]);
    let kept = Fields {
        kept: vec!["K~".to_owned()],
        ..to(Method::Get, "/a")
    };
    for fields in [host, path, header, kept] {
        assert_eq!(decoded(&write(&fields)), Ok(()), "{fields:?}");
        let bytes = not_utf8(write(&fields));
        assert_eq!(
            decoded(&bytes),
            Err(WireRequestError::Malformed),
            "{fields:?}"
        );
    }
}

#[test]
fn a_bad_body_option_tag_is_refused() {
    let mut bytes = write(&to(Method::Get, "/a"));
    let last = bytes.len() - 1;
    bytes[last] = 2;
    assert_eq!(decoded(&bytes), Err(WireRequestError::Malformed));
}

#[test]
fn an_unlisted_host_or_port_is_refused() {
    let at = |host: &str, port: u32| Fields {
        host: host.to_owned(),
        port,
        ..to(Method::Get, "/a")
    };
    assert_eq!(check_of(&at("API.Example.COM", 443)), Ok(()));
    assert_eq!(check_of(&at("api.example.com", 8_443)), Ok(()));
    for (host, port) in [
        ("other.example.com", 443),
        ("api.example.com", 444),
        ("api.example.com", 0),
        // 65,979 is 443 once cut to 16 bits; compared as the u32 it is.
        ("api.example.com", 65_979),
        ("api.example.com", u32::MAX),
        ("api.example.com.", 443),
        ("", 443),
        ("api.exampl\u{e9}.com", 443),
        // The Kelvin sign is not `k`: only ASCII letters are lower-cased.
        ("api.example.\u{212a}om", 443),
    ] {
        assert_eq!(
            check_of(&at(host, port)),
            Err(WireRequestError::Host),
            "{host}:{port}"
        );
    }
}

#[test]
fn each_path_rule_is_checked() {
    assert_eq!(check_of(&to(Method::Get, "/a/.b/c..?x=/../")), Ok(()));
    for path in [
        "", "a", "?x", "//a", "/a b", "/a\tb", "/a\\b", "/a#b", "/a\u{7f}", "/\u{e9}", "/a/..",
        "/a/%2E/b",
    ] {
        assert_eq!(
            check_of(&to(Method::Get, path)),
            Err(WireRequestError::Path),
            "{path:?}"
        );
    }
}

#[test]
fn a_rebuilt_url_over_its_cap_is_refused() {
    // `https://api.example.com` is 23 bytes, and `:8443` adds 5.
    let path = |len: usize| format!("/{}", "a".repeat(len - 1));
    let at_cap = to(Method::Get, &path(MAX_URL_BYTES - 23));
    assert_eq!(check_of(&at_cap), Ok(()));
    let over = to(Method::Get, &path(MAX_URL_BYTES - 22));
    assert_eq!(check_of(&over), Err(WireRequestError::Url));
    let on_port = |len| Fields {
        port: 8_443,
        ..to(Method::Get, &path(len))
    };
    assert_eq!(check_of(&on_port(MAX_URL_BYTES - 28)), Ok(()));
    assert_eq!(
        check_of(&on_port(MAX_URL_BYTES - 27)),
        Err(WireRequestError::Url)
    );
}

#[test]
fn each_header_rule_is_checked() {
    let get = |headers: &[(&str, &[u8])]| with_headers(to(Method::Get, "/a"), headers);
    assert_eq!(check_of(&get(&[("X-A", b"a\tb ~"), ("x-b", b"")])), Ok(()));
    let long = vec![b'v'; MAX_HEADER_BYTES - 3];
    assert_eq!(check_of(&get(&[("X-A", &long)])), Ok(()));
    let over = vec![b'v'; MAX_HEADER_BYTES - 2];
    let cases: [&[(&str, &[u8])]; 16] = [
        &[("", b"v")],
        &[("X A", b"v")],
        &[("X:A", b"v")],
        &[("X-\u{e9}", b"v")],
        &[("X-A", b"a\rb")],
        &[("X-A", b"a\nb")],
        &[("X-A", b"a\0b")],
        &[("X-A", b"a\x7fb")],
        &[("X-A", b"a\xc3\xa9")],
        &[("Host", b"v")],
        &[("content-length", b"1")],
        &[("Transfer-Encoding", b"chunked")],
        &[("CONNECTION", b"close")],
        &[("eXpect", b"100-continue")],
        &[("X-A", b"1"), ("x-a", b"2")],
        &[("X-A", &over)],
    ];
    for headers in cases {
        let fields = get(headers);
        assert_eq!(
            check_of(&fields),
            Err(WireRequestError::Header),
            "{fields:?}"
        );
    }
}

#[test]
fn each_kept_name_rule_is_checked() {
    let keeping = |kept: &[&str]| Fields {
        kept: kept.iter().map(|name| (*name).to_owned()).collect(),
        ..to(Method::Get, "/a")
    };
    let at_cap = "k".repeat(MAX_KEPT_NAME_BYTES);
    assert_eq!(check_of(&keeping(&["ETag", &at_cap])), Ok(()));
    let over = "k".repeat(MAX_KEPT_NAME_BYTES + 1);
    for kept in [
        &["" as &str][..],
        &["E Tag"],
        &["E\u{e9}"],
        &[&over],
        &["ETag", "etag"],
    ] {
        assert_eq!(
            check_of(&keeping(kept)),
            Err(WireRequestError::KeptHeader),
            "{kept:?}"
        );
    }
}

#[test]
fn each_limit_outside_its_range_is_refused() {
    let limits = |connect: u32, deadline: u32, cap: u32| Fields {
        connect_timeout_ms: connect,
        deadline_ms: deadline,
        max_body_bytes: cap,
        ..to(Method::Get, "/a")
    };
    let (connect, deadline, cap) = (MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS, DEFAULT_CAP);
    assert_eq!(check_of(&limits(connect, deadline, cap)), Ok(()));
    assert_eq!(check_of(&limits(1, 1, 1)), Ok(()));
    for (c, d, b) in [
        (0, deadline, cap),
        (connect + 1, deadline, cap),
        (u32::MAX, deadline, cap),
        (connect, 0, cap),
        (connect, deadline + 1, cap),
        (connect, u32::MAX, cap),
        (connect, deadline, 0),
        (connect, deadline, cap + 1),
        (connect, deadline, u32::MAX),
    ] {
        assert_eq!(
            check_of(&limits(c, d, b)),
            Err(WireRequestError::Limits),
            "{c} {d} {b}"
        );
    }
}

#[test]
fn a_get_body_or_oversized_body_is_refused() {
    let typed = |method, body: &[u8], cap| Fields {
        body: Some(body.to_vec()),
        max_body_bytes: cap,
        ..with_headers(to(method, "/a"), &[("Content-Type", b"text/plain")])
    };
    assert_eq!(check_of(&typed(Method::Post, b"abcd", 4)), Ok(()));
    assert_eq!(check_of(&typed(Method::Delete, b"", 4)), Ok(()));
    assert_eq!(
        check_of(&typed(Method::Get, b"", 4)),
        Err(WireRequestError::Body)
    );
    assert_eq!(
        check_of(&typed(Method::Get, b"a", 4)),
        Err(WireRequestError::Body)
    );
    assert_eq!(
        check_of(&typed(Method::Put, b"abcde", 4)),
        Err(WireRequestError::Body)
    );
}

#[test]
fn a_body_without_content_type_is_refused() {
    let untyped = Fields {
        body: Some(b"a".to_vec()),
        ..with_headers(to(Method::Post, "/a"), &[("X-Type", b"text/plain")])
    };
    assert_eq!(check_of(&untyped), Err(WireRequestError::Header));
    let lower_case = with_headers(untyped.clone(), &[("content-type", b"a/b")]);
    assert_eq!(check_of(&lower_case), Ok(()));
    let empty_body = Fields {
        body: Some(Vec::new()),
        ..untyped
    };
    assert_eq!(check_of(&empty_body), Err(WireRequestError::Header));
}

#[test]
fn allowed_hosts_take_the_configurations_grammar() {
    assert!(AllowedHosts::new(&["a.example", "b.example:8443"]).is_ok());
    assert_eq!(AllowedHosts::new(&[]).map(drop), Err(ConfigError::NoHost));
    let many: Vec<String> = (0..17).map(|i| format!("h{i}.example")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(
        AllowedHosts::new(&many).map(drop),
        Err(ConfigError::TooManyHosts)
    );
    assert!(AllowedHosts::new(&many[..16]).is_ok());
    for entries in [
        &["API.example.com"][..],
        &["10.0.0.1"],
        &["a.example:0"],
        &["a.example:08443"],
        &["a.example", "a.example:443"],
    ] {
        assert_eq!(
            AllowedHosts::new(entries).map(drop),
            Err(ConfigError::BadHost),
            "{entries:?}"
        );
    }
}

#[test]
fn a_pair_is_allowed_by_its_exact_host_and_port() {
    let hosts = AllowedHosts::new(&["a.example", "b.example:8443"]).expect("valid entries");
    assert!(hosts.allows("a.example", 443) && hosts.allows("b.example", 8_443));
    for (host, port) in [
        ("a.example", 8_443),
        ("b.example", 443),
        ("b.example", 8_443 + 65_536),
        ("A.example", 443),
        ("a.example.", 443),
        ("x.a.example", 443),
        ("", 443),
    ] {
        assert!(!hosts.allows(host, port), "{host} {port}");
    }
}

#[test]
fn debug_of_the_platform_types_shows_no_secret() {
    let secret = Fields {
        body: Some(MARKER.as_bytes().to_vec()),
        kept: vec!["ETag".to_owned()],
        ..with_headers(
            to(Method::Post, "/a?token=framebind-https-platform-secret"),
            &[
                ("Authorization", MARKER.as_bytes()),
                ("Content-Type", b"a/b"),
            ],
        )
    };
    let bytes = write(&secret);
    let request = decode_request(&bytes).expect("decodes");
    let shown = format!("{request:?}");
    for hidden in [MARKER, "api.example.com", "Authorization", "ETag", "token"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
    assert!(shown.contains("headers: 2"), "{shown}");
    let hosts = format!("{:?}", vector_hosts());
    assert!(!hosts.contains("example"), "{hosts}");
    let writer = ReplyWriter::new(200, &[Some(MARKER)], 0, 64).expect("a valid reply");
    let shown = format!("{writer:?}");
    assert!(!shown.contains(MARKER), "{shown}");
}

#[test]
fn a_decoded_request_is_wiped_on_every_path() {
    let host = |trailing: bool| {
        let fields = Fields {
            host: MARKER.to_owned(),
            ..to(Method::Get, "/a")
        };
        let mut bytes = write(&fields);
        if trailing {
            bytes.push(0);
        }
        bytes
    };
    let (good, refused) = (host(false), host(true));
    let ((), freed) = watch(MARKER, || {
        let request = decode_request(&good).expect("decodes");
        assert_eq!(request.check(&vector_hosts()), Err(WireRequestError::Host));
        drop(request);
    });
    assert_eq!(freed, 0, "the lower-case host is wiped on drop");
    let (result, freed) = watch(MARKER, || decoded(&refused));
    assert_eq!(result, Err(WireRequestError::Malformed));
    assert_eq!(freed, 0, "the lower-case host is wiped on a refusal");
}

#[test]
fn a_refused_header_list_leaves_nothing_unwiped() {
    let with = |headers: &[(&str, &[u8])]| {
        let fields = Fields {
            host: MARKER.to_owned(),
            ..with_headers(to(Method::Get, "/a"), headers)
        };
        write(&fields)
    };
    let names: Vec<String> = (0..=MAX_HEADERS).map(|i| format!("H{i}")).collect();
    let over: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), MARKER.as_bytes()))
        .collect();
    // The second header's name is not UTF-8, so the list fails after one header was read.
    let broken = not_utf8(with(&[("X-A", MARKER.as_bytes()), ("X-~", b"v")]));
    let framing = with(&[("X-A", MARKER.as_bytes()), ("Connection", b"close")]);
    let cases = [
        (with(&over), Err(WireRequestError::Header)),
        (broken, Err(WireRequestError::Malformed)),
    ];
    for (i, (bytes, expected)) in cases.into_iter().enumerate() {
        let (result, freed) = watch(MARKER, || decoded(&bytes));
        assert_eq!(result, expected, "case {i}");
        assert_eq!(
            freed, 0,
            "case {i}: the reader frees no block holding the request"
        );
    }
    let (result, freed) = watch(MARKER, || {
        let request = decode_request(&framing).expect("decodes");
        request.check(&vector_hosts())
    });
    assert_eq!(
        result,
        Err(WireRequestError::Host),
        "the host is checked first"
    );
    assert_eq!(freed, 0, "a request dropped after its check is wiped");
    let listed = with_headers(to(Method::Get, "/a"), &[("Connection", b"close")]);
    assert_eq!(check_of(&listed), Err(WireRequestError::Header));
}

#[test]
fn the_url_is_built_without_an_unwiped_copy() {
    // The marker in the host too: a buffer that grew after the host was written would free a
    // copy holding it. `url` does not check the host, so any host serves.
    let path = format!("/v1/{MARKER}?q={MARKER}");
    let bytes = write(&Fields {
        host: MARKER.to_owned(),
        port: 8_443,
        ..to(Method::Get, &path)
    });
    let request = decode_request(&bytes).expect("decodes");
    let (len, freed) = watch(MARKER, || request.url().len());
    assert_eq!(
        len,
        "https://".len() + MARKER.len() + ":8443".len() + path.len()
    );
    assert_eq!(freed, 0, "every buffer that held the URL is wiped");
}

/// What `ReplyWriter` writes for `status`, `kept` and `body` with the cap `cap`, the body pushed
/// in chunks of `chunk` bytes.
fn written(
    status: i64,
    kept: &[Option<&str>],
    body: &[u8],
    cap: u32,
    chunk: usize,
) -> Result<Vec<u8>, ReplyError> {
    let mut writer = ReplyWriter::new(status, kept, 0, cap)?;
    for part in body.chunks(chunk.max(1)) {
        writer.push_body(part)?;
    }
    Ok(writer.finish())
}

#[test]
fn every_reply_vector_is_what_the_writer_writes() {
    for (name, _) in lines_starting(REPLY_PREFIX) {
        let expected = expected_by(name).unwrap_or_else(|| panic!("no reply for {name}"));
        let asked = asked_by(name).unwrap_or_else(|| panic!("no request for {name}"));
        assert_eq!(asked.kept.len(), expected.headers.len(), "{name}");
        let kept: Vec<Option<&str>> = expected
            .headers
            .iter()
            .map(|(_, value)| value.as_deref())
            .collect();
        let status = i64::from(expected.status);
        for chunk in [1, 7, usize::MAX] {
            let cap = u32::try_from(asked.max_body_bytes).expect("a cap of the file");
            let reply = written(status, &kept, &expected.body, cap, chunk);
            let reply = reply.unwrap_or_else(|f| panic!("{name}: {f:?}"));
            assert_eq!(reply, vector(name), "{name}, chunks of {chunk}");
        }
    }
}

#[test]
fn a_status_outside_100_to_599_is_refused() {
    assert!(written(100, &[], b"", 4, 1).is_ok());
    assert!(written(599, &[], b"", 4, 1).is_ok());
    for status in [99, 600, 0, -1, 65_736, i64::MIN, i64::MAX] {
        let result = ReplyWriter::new(status, &[], 0, 4).map(drop);
        assert_eq!(result, Err(ReplyError::Status), "{status}");
    }
}

#[test]
fn a_kept_value_outside_its_rule_is_refused() {
    let at_cap = "a".repeat(MAX_KEPT_VALUE_BYTES);
    assert!(written(200, &[Some(&at_cap), None, Some("\t ~")], b"", 4, 1).is_ok());
    let over = "a".repeat(MAX_KEPT_VALUE_BYTES + 1);
    for value in [over.as_str(), "a\rb", "a\nb", "a\0b", "a\x7fb", "\u{e9}"] {
        let result = ReplyWriter::new(200, &[None, Some(value)], 0, 4).map(drop);
        assert_eq!(result, Err(ReplyError::KeptValue), "{value:?}");
    }
}

#[test]
fn a_body_past_the_cap_is_refused() {
    assert!(written(200, &[], b"abcd", 4, 1).is_ok());
    assert_eq!(written(200, &[], b"abcde", 4, 1), Err(ReplyError::TooLarge));
    assert_eq!(written(200, &[], b"abcde", 4, 5), Err(ReplyError::TooLarge));
    assert_eq!(written(200, &[], b"a", 0, 1), Err(ReplyError::TooLarge));
    let mut writer = ReplyWriter::new(200, &[], 0, 4).expect("a valid reply");
    writer.push_body(b"abc").expect("within the cap");
    assert_eq!(writer.push_body(b"de"), Err(ReplyError::TooLarge));
    // A refused chunk adds nothing: the reply holds the body read before it.
    writer.push_body(b"d").expect("within the cap");
    assert_eq!(
        writer.finish(),
        written(200, &[], b"abcd", 4, 4).expect("valid")
    );
}

#[test]
fn a_size_hint_reserves_at_most_the_cap() {
    // The prefix of a reply with no kept name is 13 bytes.
    for hint in [1 << 30, usize::MAX] {
        let reply = ReplyWriter::new(200, &[], hint, 16)
            .expect("a valid reply")
            .finish();
        assert_eq!(reply.len(), 13);
        assert!(reply.capacity() <= 13 + 16, "{hint}: {}", reply.capacity());
    }
}

#[test]
#[should_panic(expected = "over MAX_BODY_BYTES")]
fn a_cap_over_max_body_bytes_panics() {
    drop(ReplyWriter::new(200, &[], 0, DEFAULT_CAP + 1));
}

#[test]
#[should_panic(expected = "over MAX_BODY_BYTES")]
fn the_largest_wire_cap_panics() {
    drop(ReplyWriter::new(200, &[], 0, u32::MAX));
}

#[test]
#[should_panic(expected = "more than MAX_KEPT_HEADERS")]
fn more_kept_values_than_the_cap_panic() {
    let kept = [None; MAX_KEPT_HEADERS + 1];
    drop(ReplyWriter::new(200, &kept, 0, 16));
}

#[test]
fn a_kept_value_is_wiped_when_the_writer_drops() {
    let chunk = [b'x'; 1_000];
    let ((), freed) = watch(MARKER, || {
        let mut writer = ReplyWriter::new(200, &[Some(MARKER)], 0, 1 << 20).expect("valid");
        for _ in 0..100 {
            writer.push_body(&chunk).expect("within the cap");
        }
        drop(writer);
    });
    assert_eq!(freed, 0, "a writer dropped with a body in pieces is wiped");
    let ((), freed) = watch(MARKER, || {
        let mut writer = ReplyWriter::new(200, &[Some(MARKER)], 0, 1_000).expect("valid");
        assert_eq!(writer.push_body(&[0; 1_001]), Err(ReplyError::TooLarge));
        drop(writer);
    });
    assert_eq!(freed, 0, "a writer dropped after a refusal is wiped");
}

/// The room of one of the writer's pieces, `PIECE_BYTES` of `platform/pieces.rs`.
const PIECE: usize = 64 * 1024;

/// A reply with `kept` and `body` as the wire's layout has it, written without the writer.
fn laid_out(kept: &[Option<&str>], body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![1];
    let len = |len: usize| u32::try_from(len).expect("a test's length").to_le_bytes();
    bytes.extend_from_slice(&200_u32.to_le_bytes());
    bytes.extend_from_slice(&len(kept.len()));
    for value in kept {
        bytes.push(u8::from(value.is_some()));
        if let Some(value) = value {
            bytes.extend_from_slice(&len(value.len()));
            bytes.extend_from_slice(value.as_bytes());
        }
    }
    bytes.extend_from_slice(&len(body.len()));
    bytes.extend_from_slice(body);
    bytes
}

#[test]
fn a_reply_is_the_same_however_its_body_comes() {
    let kept = [Some("tag"), None];
    // 251 is prime, so no two pieces hold the same bytes.
    let whole: Vec<u8> = (0..=250).cycle().take(3 * PIECE).collect();
    let lens = [
        0,
        1,
        PIECE - 1,
        PIECE,
        PIECE + 1,
        2 * PIECE,
        2 * PIECE + 1,
        3 * PIECE,
    ];
    for len in lens {
        let expected = laid_out(&kept, &whole[..len]);
        // No length named, one too small, the right one, one too large, and one over the cap.
        for hint in [0, len / 2, len.saturating_sub(1), len, len + 1, usize::MAX] {
            for chunk in [1_000, PIECE - 1, PIECE, PIECE + 1, usize::MAX] {
                // The last length is the cap.
                let cap = u32::try_from(3 * PIECE).expect("a cap of the wire");
                let mut writer = ReplyWriter::new(200, &kept, hint, cap).expect("valid");
                for part in whole[..len].chunks(chunk) {
                    writer.push_body(part).expect("within the cap");
                }
                // An empty chunk adds nothing.
                writer.push_body(&[]).expect("within the cap");
                assert!(
                    writer.finish() == expected,
                    "{len} bytes, named {hint}, in chunks of {chunk}"
                );
            }
        }
    }
}

#[test]
fn the_cap_holds_across_pieces() {
    let cap = 2 * PIECE + 10;
    let body = vec![b'b'; cap + 1];
    let wire_cap = u32::try_from(cap).expect("a cap of the wire");
    for hint in [0, 1, PIECE, cap, cap + 1, usize::MAX] {
        for chunk in [999, PIECE, cap] {
            let mut writer = ReplyWriter::new(200, &[], hint, wire_cap).expect("valid");
            for part in body[..cap].chunks(chunk) {
                writer.push_body(part).expect("a body of the cap");
            }
            assert_eq!(writer.push_body(b"b"), Err(ReplyError::TooLarge), "{hint}");
            assert!(writer.finish() == laid_out(&[], &body[..cap]), "{hint}");
        }
        let mut writer = ReplyWriter::new(200, &[], hint, wire_cap).expect("valid");
        assert_eq!(writer.push_body(&body), Err(ReplyError::TooLarge));
        assert!(writer.finish() == laid_out(&[], b""), "a refused chunk");
    }
}

/// How a writer ends in the wipe test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Finished,
    /// A chunk past the cap is refused, then the writer drops.
    Refused,
    /// A cancel: the writer drops with the body in part.
    Dropped,
    /// It drops while its thread unwinds.
    Panicked,
}

#[test]
fn every_buffer_of_a_body_is_wiped_before_it_is_freed() {
    let line = MARKER.as_bytes();
    // Lines up to, across and past the borders of three pieces.
    let lens = [line.len(), PIECE - 5, PIECE, PIECE + 40, 3 * PIECE - 1];
    // Wiped as it drops: a block another test makes there must not hold the marker.
    let body: Vec<u8> = line.iter().copied().cycle().take(3 * PIECE).collect();
    let body = zeroize::Zeroizing::new(body);
    for len in lens {
        for hint in [0, 100, PIECE + 1, len, usize::MAX] {
            for end in [End::Finished, End::Refused, End::Dropped, End::Panicked] {
                let cap = u32::try_from(len).expect("a cap of the wire");
                let ((), freed) = watch(MARKER, || {
                    let run = std::panic::AssertUnwindSafe(|| {
                        let mut writer =
                            ReplyWriter::new(200, &[Some(MARKER)], hint, cap).expect("valid");
                        for part in body[..len].chunks(7_000) {
                            writer.push_body(part).expect("within the cap");
                        }
                        match end {
                            End::Finished => {
                                let mut reply = writer.finish();
                                assert!(reply.ends_with(&body[..len]));
                                zeroize::Zeroize::zeroize(&mut reply);
                            }
                            End::Refused => {
                                assert_eq!(writer.push_body(line), Err(ReplyError::TooLarge));
                            }
                            End::Dropped => drop(writer),
                            // Without the panic hook, whose message is not this test's.
                            End::Panicked => std::panic::resume_unwind(Box::new(())),
                        }
                    });
                    let ended = std::panic::catch_unwind(run);
                    assert_eq!(ended.is_err(), end == End::Panicked);
                });
                assert_eq!(freed, 0, "{len} bytes, named {hint}, {end:?}");
            }
        }
    }
}

#[test]
fn debug_of_a_writer_shows_lengths_only() {
    let mut writer = ReplyWriter::new(200, &[], 10, 1 << 20).expect("valid");
    let body = "a".repeat(PIECE + 1);
    writer.push_body(body.as_bytes()).expect("within the cap");
    let expected = format!(
        "ReplyWriter {{ len: {}, body_len: {} }}",
        13 + body.len(),
        body.len()
    );
    assert_eq!(format!("{writer:?}"), expected);
}

#[test]
fn the_crates_decoder_reads_the_writers_reply() {
    let body = vec![b'b'; 70_000];
    let reply = written(200, &[Some("tag")], &body, DEFAULT_CAP, 4_096).expect("valid");
    let response = crate::wire::decode_bytes(
        zeroize::Zeroizing::new(reply),
        &["ETag".to_owned()],
        MAX_BODY_BYTES,
    )
    .expect("the writer's reply decodes");
    assert_eq!(response.status(), 200);
    assert_eq!(response.header("etag"), Some("tag"));
    assert_eq!(response.body(), body.as_slice());
}

#[test]
fn each_error_code_has_its_number_and_sentence() {
    let codes = [
        (ErrorCode::Connect, 1, "connect failed"),
        (ErrorCode::Timeout, 2, "timed out"),
        (ErrorCode::Tls, 3, "TLS failed"),
        (ErrorCode::Io, 4, "I/O failed"),
        (ErrorCode::TooLarge, 5, "response too large"),
        (ErrorCode::Refused, 6, "request refused"),
        (
            ErrorCode::PlatformStores,
            7,
            "the platform stores cookies or responses",
        ),
    ];
    for (code, number, message) in codes {
        assert_eq!(code.code(), number, "{code:?}");
        assert_eq!(code.message(), message, "{code:?}");
    }
    assert_eq!(SEND, 0);
}

#[test]
fn every_refusal_and_fault_maps_to_one_code() {
    let refusals = [
        WireRequestError::Malformed,
        WireRequestError::Host,
        WireRequestError::Path,
        WireRequestError::Url,
        WireRequestError::Header,
        WireRequestError::KeptHeader,
        WireRequestError::Limits,
        WireRequestError::Body,
    ];
    let sentences: Vec<String> = refusals.iter().map(ToString::to_string).collect();
    for (i, refusal) in refusals.iter().enumerate() {
        assert_eq!(refusal.error_code(), ErrorCode::Refused, "{refusal:?}");
        assert!(!sentences[..i].contains(&sentences[i]), "{refusal:?}");
    }
    assert_eq!(ReplyError::Status.error_code(), ErrorCode::Io);
    assert_eq!(ReplyError::KeptValue.error_code(), ErrorCode::Io);
    assert_eq!(ReplyError::TooLarge.error_code(), ErrorCode::TooLarge);
    let faults = [
        ReplyError::Status,
        ReplyError::KeptValue,
        ReplyError::TooLarge,
    ];
    let sentences: Vec<String> = faults.iter().map(ToString::to_string).collect();
    assert_ne!(sentences[0], sentences[1]);
    assert_ne!(sentences[1], sentences[2]);
}
