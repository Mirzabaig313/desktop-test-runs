//! Records the crate's public surface, so that a change to it is deliberate. The list is a scan of
//! the source text, so it is the same on every host.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

/// `surface` records the methods too.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_notifications_desktop::{
        ForgetRegistrationError, NotificationsHalf, forget_registration,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(
        env!("CARGO_MANIFEST_DIR"),
        "framebind-plugin-notifications-desktop",
    );
}
