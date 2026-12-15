//! The entry for the `https_reply` fuzz target in `fuzz/`: a thin function that takes bytes and
//! runs the crate-private reply decoder, the reader of a platform half's reply, which is outside
//! input. The module exists only when cargo-fuzz builds with `--cfg fuzzing`, so the public-API
//! list and the stable build never see it.

use zeroize::Zeroizing;

use crate::limits::{MAX_BODY_BYTES, MAX_KEPT_HEADERS, MAX_KEPT_VALUE_BYTES};
use crate::wire;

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
