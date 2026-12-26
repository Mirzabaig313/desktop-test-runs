//! The recorded public API of our fork of `accesskit_android`, as `framebind-core`'s `public_api` test records
//! that crate's: a later change to it is a conscious one. The list is a scan of the source text, so
//! it is the same on every host.

#[path = "../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-accesskit-android");
}
