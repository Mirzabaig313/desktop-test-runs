/// The 64-bit FNV-1a hash of `bytes`. It detects changes and gives no security.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    fnv1a_64_from(0xcbf2_9ce4_8422_2325, bytes)
}

/// Continues `hash` with `bytes`.
pub(crate) fn fnv1a_64_from(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
