//! The recorded public surface of the connectivity plugin crate, as `framebind-core`'s
//! `public_api` test records that crate's: a later change to it is a conscious one.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate root exports. A removed or renamed item fails to compile here;
/// `surface` records the methods, fields and variants too.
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
