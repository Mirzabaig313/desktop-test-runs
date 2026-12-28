//! Frames whose pixels depend on the compiler backend. The path rasteriser calls `f32::sin_cos`,
//! whose precision the standard library leaves open. LLVM and forge call different functions for
//! it, and one mask byte of an icon differs by one level. The golden file has LLVM's hashes, and
//! the ones that forge gives are here.

use super::lines::host_triple;

/// The frame, the hash in the golden file, and the hash that forge gives.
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

/// The host that has these variants.
const VARIANT_TRIPLE: &str = "aarch64-apple-darwin";

/// The golden file's hash for `key` when `hash` is the one that forge gives, or `hash` itself.
pub(super) fn as_recorded(key: &str, hash: String) -> String {
    if host_triple() != VARIANT_TRIPLE {
        return hash;
    }
    FORGE_VARIANTS
        .iter()
        .find(|(frame, _, forge)| *frame == key && *forge == hash)
        .map_or(hash, |(_, recorded, _)| (*recorded).to_owned())
}
