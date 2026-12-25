/// The FNV-1a hash, 64 bits (offset basis `0xcbf29ce484222325`, prime `0x100000001b3`), of
/// `bytes`. A golden image is kept as the hash of its `pixels`, and the damage computation
/// hashes each instance with it. It detects a change and protects nothing.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    fnv1a_64_from(0xcbf2_9ce4_8422_2325, bytes)
}

/// The hash of what gave `hash` followed by `bytes`.
pub(crate) fn fnv1a_64_from(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
