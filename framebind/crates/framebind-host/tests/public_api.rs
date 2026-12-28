//! Records the public API of the crate, so that a change to it is deliberate.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path that an app or `app!` names. A removed or renamed item fails to compile here.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    #[cfg(feature = "lab")]
    use framebind_host::LabScreen;
    use framebind_host::app_config::WindowIdentity;
    use framebind_host::{AppConfig, ZeroOnFree, ZeroOnFreeChoice};
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-host");
}
