//! Compares the crate's public API with its recorded list.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-image-decoder");
}
