use super::*;

/// The gallery's energy meter cannot match [`Kind`] exhaustively, since it is `#[non_exhaustive]`.
/// A new kind does not compile here until it is added, and has to be added to the meter
/// (`framebind-gallery/src/tests/gpu_energy.rs`) too.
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
