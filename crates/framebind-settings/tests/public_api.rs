//! Compares the crate's public API with the recorded list.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// A removed or renamed export fails to compile here. `surface` also covers methods and variants.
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
