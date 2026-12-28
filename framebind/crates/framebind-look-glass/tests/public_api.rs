//! Compares the crate's public API with the recorded list in `docs/public-api`.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path that the crate exports. A removed or renamed item fails to compile here.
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
