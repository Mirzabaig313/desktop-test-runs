//! The recorded public surface of `framebind-look-glass`, as `framebind-core`'s `public_api` test
//! records that crate's: a later change to it is a conscious one.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate root exports. A removed or renamed item fails to compile here.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_look_glass::GLASS;
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-look-glass");
}
