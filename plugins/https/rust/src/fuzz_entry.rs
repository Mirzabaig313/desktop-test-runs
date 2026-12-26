//! The entries for the `https_reply` and `https_request` fuzz targets in `fuzz/`: thin functions
//! that take bytes and run the crate-private reply decoder, the reader of a platform half's
//! reply, and the platform half's request reader and check, both readers of outside input. The
//! module exists only when cargo-fuzz builds with `--cfg fuzzing`, so the public-API list and
//! the stable build never see it.

use zeroize::Zeroizing;

use crate::limits::{
    MAX_BODY_BYTES, MAX_HEADERS, MAX_KEPT_HEADERS, MAX_KEPT_VALUE_BYTES, MAX_URL_BYTES,
};
use crate::platform::{AllowedHosts, RequestBody, accept, decode_request};
use crate::{Method, wire};

/// The kept names a request may carry, as many as `MAX_KEPT_HEADERS`; an input keeps the first
/// few of them.
const KEPT_NAMES: [&str; MAX_KEPT_HEADERS] = [
    "ETag",
    "Retry-After",
    "Content-Type",
    "Location",
    "Cache-Control",
    "Date",
    "Last-Modified",
    "X-Request-Id",
];

/// The bytes before the reply: the count of kept names, then the body cap as a little-endian
/// `u32`.
const HEADER_BYTES: usize = 5;

/// Reads `bytes` as `[kept count][body cap, u32 LE][reply]` and decodes the reply as the answer
/// to a request that kept the first `count % (MAX_KEPT_HEADERS + 1)` names of `KEPT_NAMES`, with
/// the cap held to `MAX_BODY_BYTES` as the configuration's check holds it.
/// `fuzz/seed-https-vectors.sh` writes seeds in this layout.
///
/// A reply that decodes has a status from 100 to 599, a body no longer than the cap that is the
/// reply's last bytes, and kept values of printable ASCII and tab of at most
/// `MAX_KEPT_VALUE_BYTES`.
pub fn https_reply(bytes: &[u8]) {
    let Some((header, reply)) = bytes.split_at_checked(HEADER_BYTES) else {
        return;
    };
    let count = usize::from(header[0]) % (MAX_KEPT_HEADERS + 1);
    let cap = u32::from_le_bytes([header[1], header[2], header[3], header[4]]);
    let max_body_bytes = usize::try_from(cap).map_or(MAX_BODY_BYTES, |c| c.min(MAX_BODY_BYTES));
    let kept: Vec<String> = KEPT_NAMES[..count]
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let Ok(response) = wire::decode_bytes(Zeroizing::new(reply.to_vec()), &kept, max_body_bytes)
    else {
        return;
    };
    assert!((100..=599).contains(&response.status()));
    let body = response.body();
    assert!(body.len() <= max_body_bytes);
    assert_eq!(body, &reply[reply.len() - body.len()..]);
    for name in &kept {
        if let Some(value) = response.header(name) {
            // Checked byte by byte here, not with the decoder's own `is_header_value`, so a
            // fault in that check shows.
            assert!(value.len() <= MAX_KEPT_VALUE_BYTES);
            assert!(
                value
                    .bytes()
                    .all(|b| b == b'\t' || (0x20..=0x7e).contains(&b))
            );
        }
    }
}

/// The allowed hosts of the request check: the default configuration of
/// `plugins/https/wire-vectors.txt`, so the seeds of the request lines pass it.
const ALLOWED: [&str; 2] = ["api.example.com", "api.example.com:8443"];

/// Reads `bytes` as a SEND request, as a platform half written in Rust reads one, and checks
/// what decodes against `ALLOWED`. `fuzz/seed-https-vectors.sh` writes the seeds from the
/// `request-` and `unsent-` lines.
///
/// A request that decodes has at most `MAX_HEADERS` headers and `MAX_KEPT_HEADERS` kept names
/// and a host with no ASCII upper-case letter; one that also passes the check has an allowed
/// host and port, a URL of at most `MAX_URL_BYTES`, no body on a `GET`, a body within a cap of
/// at most `MAX_BODY_BYTES`, no `Expect` header, and header values of printable ASCII and tab; and
/// the task `accept` makes of it has the same body.
pub fn https_request(bytes: &[u8]) {
    let Ok(request) = decode_request(bytes) else {
        return;
    };
    assert!(request.headers().len() <= MAX_HEADERS);
    assert!(request.kept().len() <= MAX_KEPT_HEADERS);
    assert!(!request.host().bytes().any(|b| b.is_ascii_uppercase()));
    let hosts = AllowedHosts::new(&ALLOWED).expect("valid entries");
    if request.check(&hosts).is_err() {
        return;
    }
    assert_eq!(request.host(), "api.example.com");
    assert!(request.port() == 443 || request.port() == 8_443);
    let url = request.url();
    assert!(url.len() <= MAX_URL_BYTES);
    assert!(url.starts_with("https://api.example.com"));
    let cap = usize::try_from(request.max_body_bytes()).expect("a u32 fits a usize");
    assert!((1..=MAX_BODY_BYTES).contains(&cap));
    if let Some(body) = request.body() {
        assert!(request.method() != Method::Get);
        assert!(body.len() <= cap);
    }
    for (name, value) in request.headers() {
        assert!(!name.eq_ignore_ascii_case("expect"));
        // Checked byte by byte here, not with the check's own predicate, so a fault in it
        // shows.
        assert!(
            value
                .iter()
                .all(|&b| b == b'\t' || (0x20..=0x7e).contains(&b))
        );
    }
    let accepted = accept(bytes.to_vec().into(), &hosts).expect("the check passed");
    let body = accepted.task.body.as_ref().map(RequestBody::bytes);
    assert_eq!(body, request.body());
}
