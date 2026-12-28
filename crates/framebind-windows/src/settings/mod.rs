//! The system's settings for the app's `Env`: theme, transparency, contrast, animations, text size
//! and energy saver.
//!
//! Other processes can change what is read here, so every value is checked and a wrong one keeps
//! the default. On `WM_SETTINGCHANGE` everything is read again: the text that names the change is
//! behind a pointer any process may have sent.

use framebind_host::driver::{Driver, ShellInput};
use framebind_host::host::AccessibilitySync;
use framebind_host::surface::SurfaceWindow;

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "SystemParametersInfoW's records")]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// `lparam` points to the name of the setting, which is not read.
pub(crate) const WM_SETTINGCHANGE: u32 = 0x001A;

/// `WM_APP + 0x30`: the text size changed. It carries nothing, since any process of the session can
/// post it.
pub(crate) const WM_TEXT_SCALE: u32 = 0x8030;

/// `WM_POWERBROADCAST`'s `wparam` for a power setting the window registered for.
pub(crate) const PBT_POWERSETTINGCHANGE: usize = 0x8013;

/// A `POWERBROADCAST_SETTING` with a `DWORD`: the GUID (16 bytes), the data's length (4) and the
/// data (4).
pub(crate) const POWER_SETTING_BYTES: usize = 24;

/// `GUID_POWER_SAVING_STATUS` (`winnt.h`) as it is in memory: the first three parts little-endian,
/// the last as written.
pub(crate) const POWER_SAVING_STATUS_BYTES: [u8; 16] = [
    0xc0, 0x58, 0x09, 0xe0, 0x13, 0xc2, 0xce, 0x4a, 0xac, 0x77, 0xfe, 0xcc, 0xed, 0x2e, 0xee, 0xa5,
];

/// The energy saver's state, or `None` for any other setting and a value that is not 0 or 1.
pub(crate) fn energy_saver_of(bytes: &[u8; POWER_SETTING_BYTES]) -> Option<bool> {
    if bytes[..16] != POWER_SAVING_STATUS_BYTES {
        return None;
    }
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    if word(16) != 4 {
        return None;
    }
    registry_flag(word(20))
}

/// The last state of the energy saver. Windows sends the current one right after the registration,
/// which is no change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EnergySaver {
    last: Option<bool>,
}

impl EnergySaver {
    /// True when the state has changed. The first notice only records it.
    pub(crate) fn notice(&mut self, on: bool) -> bool {
        let changed = self.last.is_some_and(|last| last != on);
        self.last = Some(on);
        changed
    }
}

/// Windows refused the energy saver's notification, so it is read at start and on
/// `WM_SETTINGCHANGE` only.
pub(crate) const POWER_LIMIT_LINE: &str = "limit=energy_saver";

/// Drops the watches that post to a window before `destroy` runs. Windows may give the window's
/// handle to another window afterwards.
pub(crate) fn end_watches_then<W>(watches: &std::cell::RefCell<Option<W>>, destroy: impl FnOnce()) {
    drop(watches.take());
    destroy();
}

/// `UISettings` or its event was refused, so the text size is read at start and on
/// `WM_SETTINGCHANGE` only.
pub(crate) const TEXT_SCALE_LIMIT_LINE: &str = "limit=text_scale";

/// Windows' "Text size" setting goes from 100 % to 225 %.
pub(crate) const MIN_TEXT_SCALE: f32 = 1.0;
/// The upper end of [`MIN_TEXT_SCALE`]'s setting.
pub(crate) const MAX_TEXT_SCALE: f32 = 2.25;

/// Set in `HIGHCONTRASTW`'s flags while high contrast is on.
pub(crate) const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;

/// The values as read, not checked. `None` when a read failed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Readings {
    /// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
    pub(crate) apps_use_light_theme: Option<u32>,
    /// `EnableTransparency` in the same key.
    pub(crate) enable_transparency: Option<u32>,
    /// `SPI_GETHIGHCONTRAST`'s flags.
    pub(crate) high_contrast_flags: Option<u32>,
    /// `SPI_GETCLIENTAREAANIMATION`.
    pub(crate) client_area_animation: Option<bool>,
    /// `UISettings.TextScaleFactor`.
    pub(crate) text_scale: Option<f64>,
    /// `SYSTEM_POWER_STATUS.SystemStatusFlag`: 1 while the energy saver is on.
    pub(crate) system_status_flag: Option<u8>,
}

/// The checked settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowsSettings {
    pub(crate) dark: bool,
    pub(crate) reduce_transparency: bool,
    pub(crate) high_contrast: bool,
    pub(crate) reduce_motion: bool,
    pub(crate) text_scale: f32,
    pub(crate) power_saving: bool,
}

impl Default for WindowsSettings {
    fn default() -> WindowsSettings {
        WindowsSettings {
            dark: false,
            reduce_transparency: false,
            high_contrast: false,
            reduce_motion: false,
            text_scale: 1.0,
            power_saving: false,
        }
    }
}

impl WindowsSettings {
    /// Uses the default for a value that is missing or wrong.
    pub(crate) fn of(readings: Readings) -> WindowsSettings {
        let default = WindowsSettings::default();
        WindowsSettings {
            dark: readings
                .apps_use_light_theme
                .and_then(registry_flag)
                .map_or(default.dark, |light| !light),
            reduce_transparency: readings
                .enable_transparency
                .and_then(registry_flag)
                .map_or(default.reduce_transparency, |on| !on),
            high_contrast: readings
                .high_contrast_flags
                .map_or(default.high_contrast, |flags| {
                    flags & HCF_HIGHCONTRASTON != 0
                }),
            reduce_motion: readings
                .client_area_animation
                .map_or(default.reduce_motion, |animate| !animate),
            text_scale: readings
                .text_scale
                .and_then(text_scale)
                .unwrap_or(default.text_scale),
            power_saving: readings
                .system_status_flag
                .and_then(|flag| registry_flag(u32::from(flag)))
                .unwrap_or(default.power_saving),
        }
    }

    /// Writes the settings into the app. The text scale and the theme go through the driver, which
    /// needs them again at a new display scale. True when one changed.
    pub(crate) fn apply<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync>(
        &self,
        driver: &mut Driver<W, I, A>,
    ) -> bool {
        let mut changed = driver.set_text_settings(self.text_scale, self.dark);
        let core = &mut driver.core;
        changed |= core.increase_contrast(self.high_contrast);
        changed |= core.reduce_motion(self.reduce_motion);
        changed |= core.reduce_transparency(self.reduce_transparency);
        changed |= core.power_saving(self.power_saving);
        changed
    }
}

/// Refuses any number but 0 and 1.
fn registry_flag(value: u32) -> Option<bool> {
    match value {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Clamps the scale to its range. `None` when it is not finite.
fn text_scale(value: f64) -> Option<f32> {
    value
        .is_finite()
        .then(|| (value as f32).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE))
}
