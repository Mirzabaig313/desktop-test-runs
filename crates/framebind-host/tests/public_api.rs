//! The recorded public API of `framebind-host`, as `framebind-core`'s `public_api` test records
//! that crate's: a later change to it is a conscious one. The list is a scan of the source text, so
//! it is the same on every host.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path an app or `app!` names. A removed or renamed item fails to compile here; `surface`
/// records the signatures.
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
