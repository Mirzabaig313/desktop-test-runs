use super::*;

#[test]
fn decode_is_strict_and_capped() {
    let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    assert_eq!(decode_utf16(&units("hé👍")).as_deref(), Some("hé👍"));
    assert_eq!(decode_utf16(&[]).as_deref(), Some(""));
    for bad in [
        vec![0x61, 0xD800],
        vec![0xDC00, 0x61],
        vec![0xD83D, 0x61, 0xDC4D],
    ] {
        assert_eq!(decode_utf16(&bad), None, "{bad:x?}");
    }
    // 1 MiB of UTF-16: 512 Ki units, and longer is rejected whole.
    let full = vec![0x61; 512 * 1024];
    assert_eq!(decode_utf16(&full).map(|s| s.len()), Some(512 * 1024));
    assert!(decode_utf16(&vec![0x61; 512 * 1024 + 1]).is_none());
}
