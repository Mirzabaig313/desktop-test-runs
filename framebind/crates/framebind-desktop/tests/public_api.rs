//! Compares the crate's public API with the recorded list in `docs/public-api`.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path that an app or `app!` names. A removed or renamed item fails to compile here.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    #[cfg(feature = "lab")]
    use framebind_desktop::LabScreen;
    use framebind_desktop::{
        AppConfig, BackendPreference, CLOSED_EXIT_CODE, MAX_ZERO_ON_FREE_REASON_CHARS,
        RendererConfig, RendererStage, START_REFUSED_EXIT_CODE, StageChoice,
        UNSUPPORTED_PLATFORM_EXIT_CODE, WindowIdentity, ZeroOnFree, ZeroOnFreeChoice, app,
        require_zero_on_free_reason, run,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-desktop");
}
