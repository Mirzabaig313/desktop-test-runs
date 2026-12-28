//! Checks the crate's public API against its recorded copy.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-motion");
}
