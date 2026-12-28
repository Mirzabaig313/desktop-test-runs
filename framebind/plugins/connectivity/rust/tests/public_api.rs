//! Records the crate's public API, so that a change to it is a deliberate one.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_connectivity::platform::{
        CHANGED, ConnectivityEngine, NetworkSource, OnChange, STATE, read_state_request,
        write_state,
    };
    use framebind_plugin_connectivity::{
        CHANNEL, Connectivity, MAX_MESSAGE_BYTES, NetworkKind, connectivity, watch,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-plugin-connectivity");
}
