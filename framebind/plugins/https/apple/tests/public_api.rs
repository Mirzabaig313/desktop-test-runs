//! The recorded public surface of the HTTPS plugin's Apple half, as `framebind-plugin-https`'s
//! `public_api` test records that crate's: a later change to it is a conscious one. The list is
//! a scan of the source text, so it is the same on every host and with every feature: it lists
//! `HttpsHalf::with_lab_anchor`, which exists only with the feature `lab-anchor`.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate root exports, on Apple systems (elsewhere it exports nothing). A removed
/// or renamed item fails to compile here; `surface` records the methods too.
#[cfg(target_vendor = "apple")]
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
