//! Compares the public API with its recorded list, so it does not change by accident. The list comes
//! from the source text and is the same on every host.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// A removed or renamed item fails to compile here. `surface` records the signatures.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_windows::run;
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-windows");
}
