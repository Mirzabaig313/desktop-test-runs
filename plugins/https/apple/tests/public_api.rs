//! Records the crate's public API, so that a change to it is a deliberate one. The list is a scan
//! of the source text and the same on every host and with every flag, so it holds
//! `HttpsHalf::with_lab_anchor` too.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_https_apple::{
        ALLOWED_HOSTS_INFO_KEY, DEFAULT_CONCURRENCY, HttpsHalf, MAX_CONCURRENCY,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-plugin-https-apple");
}
