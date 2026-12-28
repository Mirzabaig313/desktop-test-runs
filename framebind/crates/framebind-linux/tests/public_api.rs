//! Compares the crate's public API with its recorded list.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path an app or `app!` names, so a removed or renamed item fails to compile.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_linux::run;
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-linux");
}
