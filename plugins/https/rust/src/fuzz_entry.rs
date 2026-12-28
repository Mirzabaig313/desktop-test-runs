//! Entry points for the fuzz targets `https_reply` and `https_request`. Built only with `--cfg
//! fuzzing`.

use zeroize::Zeroizing;

use crate::limits::{
    MAX_BODY_BYTES, MAX_HEADERS, MAX_KEPT_HEADERS, MAX_KEPT_VALUE_BYTES, MAX_URL_BYTES,
};
use crate::platform::{AllowedHosts, RequestBody, accept, decode_request};
use crate::{Method, wire};

/// An input keeps the first few of them.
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

/// The count of kept names, then the body cap as a little-endian `u32`.
const HEADER_BYTES: usize = 5;

/// Decodes `[kept count][body cap, u32 LE][reply]` as the answer to a request that kept the first
/// `count % (MAX_KEPT_HEADERS + 1)` names of `KEPT_NAMES`, with the cap held to `MAX_BODY_BYTES`.
/// `fuzz/seed-https-vectors.sh` writes seeds in this layout.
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
            // Checked byte by byte here, not with the decoder's own `is_header_value`, so that a
            // fault in it shows.
            assert!(value.len() <= MAX_KEPT_VALUE_BYTES);
            assert!(
                value
                    .bytes()
                    .all(|b| b == b'\t' || (0x20..=0x7e).contains(&b))
            );
        }
    }
}

/// The default configuration of `plugins/https/wire-vectors.txt`, so that the seeds pass the check.
const ALLOWED: [&str; 2] = ["api.example.com", "api.example.com:8443"];

/// Reads `bytes` as a SEND request and checks what decodes against `ALLOWED`.
/// `fuzz/seed-https-vectors.sh` writes the seeds.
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
        // Checked byte by byte here, not with the check's own predicate, so that a fault in it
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
