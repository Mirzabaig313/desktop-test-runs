//! The entries for the `file_picker_reply` and `file_picker_request` fuzz targets in `fuzz/`: thin
//! functions that take bytes and run the crate-private reply decoder, the reader of a platform
//! half's reply, and the platform half's request reader, both readers of outside input. The
//! module exists only when cargo-fuzz builds with `--cfg fuzzing`, so the public-API list and the
//! stable build never see it.

use zeroize::Zeroizing;

use crate::limits::{MAX_FILE_NAME_BYTES, MAX_PICKED_FILE_BYTES, MAX_TYPE_BYTES, MAX_TYPES};
use crate::platform::decode_request;
use crate::{PickOptions, wire};

/// The bytes before the reply: the file cap as a little-endian `u32`.
const HEADER_BYTES: usize = 4;

/// Reads `bytes` as `[file cap, u32 LE][reply]` and decodes the reply with the cap held to
/// `MAX_PICKED_FILE_BYTES`, as `FilePicker::pick` passes it; a small cap lets the fuzzer reach
/// the cap's refusal with a small input. `fuzz/seed-file-picker-vectors.sh` writes seeds in this
/// layout.
///
/// A reply that decodes to a file has a name of at most `MAX_FILE_NAME_BYTES`, a type of
/// lower-case type characters around one `/` with no `*` of at most `MAX_TYPE_BYTES`, and
/// bytes no longer than the cap that are the reply's last bytes.
pub fn file_picker_reply(bytes: &[u8]) {
    let Some((header, reply)) = bytes.split_at_checked(HEADER_BYTES) else {
        return;
    };
    let cap = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let max_file_bytes =
        usize::try_from(cap).map_or(MAX_PICKED_FILE_BYTES, |c| c.min(MAX_PICKED_FILE_BYTES));
    let Ok(Some(file)) = wire::decode_bytes(Zeroizing::new(reply.to_vec()), max_file_bytes) else {
        return;
    };
    assert!(file.name().len() <= MAX_FILE_NAME_BYTES);
    let mime_type = file.mime_type();
    assert!(mime_type.len() <= MAX_TYPE_BYTES);
    // Checked byte by byte here, not with the decoder's own predicate, so a fault in it shows.
    assert_eq!(mime_type.bytes().filter(|&b| b == b'/').count(), 1);
    assert!(!mime_type.starts_with('/') && !mime_type.ends_with('/'));
    assert!(mime_type.bytes().all(|b| b == b'/'
        || b.is_ascii_lowercase()
        || b.is_ascii_digit()
        || b"!#$%&'+-.^_`|~".contains(&b)));
    let data = file.bytes();
    assert!(data.len() <= max_file_bytes);
    assert_eq!(data, &reply[reply.len() - data.len()..]);
}

/// Reads `bytes` as a `PICK` request, as a platform half written in Rust reads one.
/// `fuzz/seed-file-picker-vectors.sh` writes the seeds from the `pick` lines.
///
/// A request that decodes has at most `MAX_TYPES` types of at most `MAX_TYPE_BYTES`, each of
/// lower-case type characters around one `/` with a `*` only alone as a part, and the request the
/// Rust half writes for the same types is the same bytes.
pub fn file_picker_request(bytes: &[u8]) {
    let Ok(types) = decode_request(bytes) else {
        return;
    };
    assert!(types.len() <= MAX_TYPES);
    for offered in &types {
        assert!(offered.len() <= MAX_TYPE_BYTES);
        // Checked byte by byte here, not with the reader's own predicate, so a fault in it shows.
        let parts: Vec<&str> = offered.split('/').collect();
        assert_eq!(parts.len(), 2);
        assert!(parts[0] != "*" || parts[1] == "*");
        for part in parts {
            assert!(!part.is_empty());
            assert!(
                part == "*"
                    || part.bytes().all(|b| b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || b"!#$%&'+-.^_`|~".contains(&b))
            );
        }
    }
    let options = PickOptions::new()
        .with_types(&types)
        .expect("the request side takes every type the half does");
    assert_eq!(wire::encode_request(&options), bytes);
}
