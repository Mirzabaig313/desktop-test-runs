//! The recorded public surface of `framebind-motion`, as `framebind-core`'s `public_api` test
//! records that crate's: a later change to it is a conscious one.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-motion");
}
