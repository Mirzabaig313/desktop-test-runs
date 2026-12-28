//! Records the crate's public surface, so that a change to it is deliberate.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

/// `surface` records the methods, fields and variants too.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_notifications::platform::testing::{
        LateEnd, TestSystem, check_random_orders, engine_with_held_clock, late_post, pass_time,
        run_until_idle,
    };
    use framebind_plugin_notifications::platform::{
        ABILITIES, ACCESS, CLEAR, LatePost, MAX_CLOSE_REMOVAL_MS, MAX_SURFACE_CALL_MS,
        NoticeEngine, NoticeSurface, OPEN_SETTINGS, OnAccess, PostAnswer, PostedChannel,
        PostedLockScreen, PostedNotification, REMOVE, REQUEST_ACCESS, Removal, SCHEDULE, SHOW,
        SurfaceError, SystemAbilities, TAPPED, TapSink,
    };
    use framebind_plugin_notifications::{
        Abilities, CHANNEL, ContentError, Field, Importance, LockScreen, MAX_CHANNEL_ID_BYTES,
        MAX_CHANNELS, MAX_MESSAGE_BYTES, MAX_NOTIFICATIONS, MAX_SCHEDULE_AHEAD_MS, MAX_TEXT_BYTES,
        MAX_TITLE_BYTES, MAX_WAITING_SHOWS, MIN_SHOW_INTERVAL_MS, Notification,
        NotificationChannel, NotificationError, NotificationId, PermissionState, Place, Tap,
        abilities, access, clear, on_tap, open_settings, remove, request_access, schedule, show,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-plugin-notifications");
}
