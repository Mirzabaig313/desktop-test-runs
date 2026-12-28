//! Compares the crate's public API with its recorded list. The scan reads the sources as text, so
//! it is the same on every host.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// A removed or renamed item does not compile here. `surface` records the signatures.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    #[cfg(feature = "lab")]
    use framebind_apple::LabScreen;
    use framebind_apple::{
        ABI_VERSION, AppConfig, BackendPreference, RendererConfig, RendererStage, StageChoice,
        ZeroOnFree, ZeroOnFreeChoice, app, codes,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-apple");
}
