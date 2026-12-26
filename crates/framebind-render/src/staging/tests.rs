use super::*;

const KEEP: u64 = KEEP_STAGING_BYTES;

#[test]
fn staging_size_follows_one_rule() {
    // No buffer: a new one, never below the kept size, rounded up to a power of two.
    assert_eq!(staging_size(10, None, false), Some(KEEP));
    assert_eq!(staging_size(KEEP, None, false), Some(KEEP));
    assert_eq!(staging_size(KEEP + 1, None, false), Some(2 * KEEP));
    // A buffer that holds the upload is kept, at the kept size and above it.
    assert_eq!(staging_size(10, Some(KEEP), false), None);
    assert_eq!(staging_size(KEEP, Some(KEEP), false), None);
    assert_eq!(staging_size(10, Some(4 * KEEP), false), None);
    // Growth from a smaller buffer.
    assert_eq!(staging_size(KEEP + 1, Some(KEEP), false), Some(2 * KEEP));
    assert_eq!(staging_size(3 * KEEP, Some(KEEP), true), Some(4 * KEEP));
    // Shrink: a buffer above the new size is replaced, one at it is kept.
    assert_eq!(staging_size(10, Some(4 * KEEP), true), Some(KEEP));
    assert_eq!(staging_size(10, Some(KEEP), true), None);
    assert_eq!(staging_size(2 * KEEP, Some(2 * KEEP), true), None);
}
