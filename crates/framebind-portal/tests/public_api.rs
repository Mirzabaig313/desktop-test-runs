//! The recorded public surface of the crate, as `framebind-core`'s `public_api` test records that
//! crate's: a later change to it is a conscious one. The list is a scan of the source text, so it
//! is the same on every host.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate root exports, on Linux; elsewhere the crate is empty. A removed or renamed
/// item fails to compile here; `surface` records the methods too.
#[cfg(target_os = "linux")]
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_portal::notification::testing::{Desktop, desktop, lose_connection, notices};
    use framebind_portal::notification::{
        ConnectionLife, DisplayHint, LateAnswer, MAX_NOTIFY_CALL_MS, Notice, Notices, PostedText,
        Priority, RemovalAnswer, SECOND_REMOVAL_MS, SecondRemoval, ShowAnswer, TapAction, plain,
    };
    use framebind_portal::{
        AppIdError, Bus, MAX_ACTIVATION_TOKEN_BYTES, MAX_APP_ID_BYTES, PORTAL, PORTAL_PATH, app_id,
        connect, connect_without_portal, drive, end_connection, keep_activation_token,
        portal_object, register, set_app_id, take_activation_token, wait_for_app_id, within,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-portal");
}
