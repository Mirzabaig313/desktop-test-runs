//! The kinds the gallery's GPU-energy meter counts, and each kind's index.

use super::*;

/// `Kind` is `#[non_exhaustive]`, so the gallery's GPU-energy meter
/// (`framebind-gallery/src/tests/gpu_energy.rs`) cannot match it exhaustively and ends its
/// `match` on a kind with a panicking wildcard arm. This `match` is inside the crate, so it is
/// exhaustive: a new `Kind` fails to compile here until it is added to the list below, and the
/// meter must be updated at the same time to count it.
#[test]
fn every_kind_is_counted_by_the_energy_meter() {
    let counted = [
        Kind::Shadow,
        Kind::Glass,
        Kind::Quad,
        Kind::Picture,
        Kind::Line,
        Kind::Glyph,
        Kind::ColorGlyph,
    ];
    for kind in counted {
        let name = match kind {
            Kind::Shadow => "Shadow",
            Kind::Glass => "Glass",
            Kind::Quad => "Quad",
            Kind::Picture => "Picture",
            Kind::Line => "Line",
            Kind::Glyph => "Glyph",
            Kind::ColorGlyph => "ColorGlyph",
        };
        assert_eq!(format!("{kind:?}"), name);
    }
    assert_eq!(counted.len(), INSTANCE_KINDS);
}

#[test]
fn each_kind_indexes_its_place_in_the_order() {
    let ordered = [
        Kind::Shadow,
        Kind::Glass,
        Kind::Quad,
        Kind::Picture,
        Kind::Line,
        Kind::Glyph,
        Kind::ColorGlyph,
    ];
    assert!(ordered.is_sorted(), "the list follows `Ord`");
    for (at, kind) in ordered.into_iter().enumerate() {
        assert_eq!(kind.index(), at, "{kind:?}");
        assert_eq!(kind_index(kind), at, "{kind:?}");
    }
    assert_eq!(ordered.len(), INSTANCE_KINDS);
}
