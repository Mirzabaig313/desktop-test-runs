//! Frames whose pixels depend on the code generator. zeno 0.3.3's arc code (round caps and
//! joins of icon strokes) calls `f32::sin_cos`, whose precision the standard library leaves
//! open: LLVM's optimised build merges it into Apple's `__sincosf_stret`, and forge computes
//! `sinf` and `cosf` apart, as unoptimised LLVM did. One icon mask byte then differs by one
//! level, and with it one pixel of these frames. The golden file keeps LLVM's hashes; a forge
//! build of the same frame gives the hash listed here (the maintainer's choice, 2026-12-18).

use super::lines::host_triple;

/// The frames that differ, each with the hash the golden file records and the hash forge gives.
pub(super) const FORGE_VARIANTS: [(&str, &str, &str); 3] = [
    (
        "S1 List | top | Poco X8 Pro | light",
        "70903c16587f3ac5",
        "6aeac2fda1a5a73d",
    ),
    (
        "S1 List | scrolled | Poco X8 Pro | light",
        "daa6dd62b1bb3476",
        "ec9fa91a62af8692",
    ),
    (
        "S1 List | scrolled 1 px down | Poco X8 Pro | light",
        "8dda7193bbd5e71c",
        "f58d6f8f97e77c5c",
    ),
];

/// The host the variants were found on.
const VARIANT_TRIPLE: &str = "aarch64-apple-darwin";

/// `hash` of frame `key` as the golden file records it: forge's known hash of one of
/// [`FORGE_VARIANTS`] becomes the recorded one; any other hash is returned as it is.
pub(super) fn as_recorded(key: &str, hash: String) -> String {
    if host_triple() != VARIANT_TRIPLE {
        return hash;
    }
    FORGE_VARIANTS
        .iter()
        .find(|(frame, _, forge)| *frame == key && *forge == hash)
        .map_or(hash, |(_, recorded, _)| (*recorded).to_owned())
}
