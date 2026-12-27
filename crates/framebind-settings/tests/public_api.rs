//! The recorded public surface of the settings crate, as `framebind-core`'s `public_api` test
//! records that crate's: a later change to it is a conscious one.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate root exports. A removed or renamed item fails to compile here;
/// `surface` records the methods and variants too.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_settings::{
        MAX_SETTING_KEY_BYTES, MAX_SETTING_TEXT_BYTES, MAX_SETTINGS, MAX_SETTINGS_FILE_BYTES,
        Settings, SettingsError,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-settings");
}
