//! Records the crate's public API, so that a change to it is a deliberate one. The list is a scan
//! of the source text and the same on every host.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_connectivity_desktop::ConnectivityHalf;
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(
        env!("CARGO_MANIFEST_DIR"),
        "framebind-plugin-connectivity-desktop",
    );
}
