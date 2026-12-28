//! The recorded public API of `framebind-render`. `framebind-core` re-exports some of its types, so
//! their fields, variants and methods are part of the framework's API.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-render");
}
