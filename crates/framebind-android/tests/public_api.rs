//! The recorded public API, read from the source text by `framebind-core`'s test support.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path an app or `app!` names, so a removed or renamed item fails to compile here.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    #[cfg(feature = "lab")]
    use framebind_android::LabScreen;
    use framebind_android::{
        AppConfig, BackendPreference, RendererConfig, RendererStage, StageChoice, ZeroOnFree,
        ZeroOnFreeChoice, app,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-android");
}
