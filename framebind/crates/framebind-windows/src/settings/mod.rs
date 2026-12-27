//! The system's settings into the app's `Env` on Windows: which values are
//! read, how each is checked, and the settings they make, written through the driver and
//! `HostCore`'s setters.
//!
//! Every value comes from the registry or a system call another process can change, so it is
//! hostile input (rule 38): a registry number other than the two it documents keeps the default,
//! and the text scale is held to the range Windows' own setting has. No value is logged.
//!
//! They are read at start and again on each `WM_SETTINGCHANGE`, whose text names what changed
//! (`ImmersiveColorSet` for the theme): the host reads everything again in place of reading the
//! text, which is an address another process gave.

use framebind_host::driver::{Driver, ShellInput};
use framebind_host::host::AccessibilitySync;
use framebind_host::surface::SurfaceWindow;

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "SystemParametersInfoW's records")]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// A system setting changed; `lparam` names which, as text (not read).
pub(crate) const WM_SETTINGCHANGE: u32 = 0x001A;

/// The window's own message (`WM_APP + 0x30`): the text size changed. It carries nothing, and
/// any process of the session can post it: it only has the settings read again.
pub(crate) const WM_TEXT_SCALE: u32 = 0x8030;

/// `WM_POWERBROADCAST`'s `wparam` (`crate::clipboard::WM_POWERBROADCAST`) for a power setting
/// the window registered for: here the energy saver (`GUID_POWER_SAVING_STATUS`). Its `lparam`
/// points to the new value, which is not read: every setting is read again.
pub(crate) const PBT_POWERSETTINGCHANGE: usize = 0x8013;

/// The bytes of a `POWERBROADCAST_SETTING` for a `DWORD` value: the setting's GUID (16), the
/// data's length (4) and the data (4).
pub(crate) const POWER_SETTING_BYTES: usize = 24;

/// `GUID_POWER_SAVING_STATUS` (`winnt.h`) as the bytes a `GUID` has in memory (little-endian
/// `Data1`, `Data2`, `Data3`, then `Data4` as it is).
pub(crate) const POWER_SAVING_STATUS_BYTES: [u8; 16] = [
    0xc0, 0x58, 0x09, 0xe0, 0x13, 0xc2, 0xce, 0x4a, 0xac, 0x77, 0xfe, 0xcc, 0xed, 0x2e, 0xee, 0xa5,
];

/// The energy saver's state in a `POWERBROADCAST_SETTING`'s bytes: its GUID must be
/// `GUID_POWER_SAVING_STATUS`, its length 4 and its `DWORD` 0 or 1; anything else is refused.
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

/// The energy saver's last state the window was told, so a notice that changes nothing is
/// silent: Windows sends one with the current value right after the registration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EnergySaver {
    last: Option<bool>,
}

impl EnergySaver {
    /// Takes one notice's state; true when the app must read the settings again: the state
    /// changed since a notice before. The first notice only records.
    pub(crate) fn notice(&mut self, on: bool) -> bool {
        let changed = self.last.is_some_and(|last| last != on);
        self.last = Some(on);
        changed
    }
}

/// The line when the energy saver's notification is refused: it is read at start and on
/// `WM_SETTINGCHANGE` only.
pub(crate) const POWER_LIMIT_LINE: &str = "limit=energy_saver";

/// Ends the watches that post to a window (the text size's, the energy saver's), then runs
/// `destroy`: a watch must never post to a window number Windows may give another window.
pub(crate) fn end_watches_then<W>(watches: &std::cell::RefCell<Option<W>>, destroy: impl FnOnce()) {
    drop(watches.take());
    destroy();
}

/// The line when `UISettings` or its event is refused: the text size stays at what was read.
pub(crate) const TEXT_SCALE_LIMIT_LINE: &str = "limit=text_scale";

/// The smallest text scale: Windows' "Text size" setting starts at 100 %.
pub(crate) const MIN_TEXT_SCALE: f32 = 1.0;
/// The largest text scale: the setting ends at 225 %.
pub(crate) const MAX_TEXT_SCALE: f32 = 2.25;

/// `HIGHCONTRASTW`'s flag that says high contrast is on (`winuser.h`).
pub(crate) const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;

/// What was read, each `None` when it could not be: the raw values, before any check.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Readings {
    /// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
    pub(crate) apps_use_light_theme: Option<u32>,
    /// `...\Themes\Personalize\EnableTransparency`.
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

/// The settings the app is told, each at its default until a value passes its check: light,
/// transparency on, normal contrast, animations on, a text scale of 1, no energy saver.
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
    /// The settings `readings` make: each checked, an unread or refused one at its default.
    pub(crate) fn of(readings: Readings) -> WindowsSettings {
        let default = WindowsSettings::default();
        WindowsSettings {
            // 0 is dark, 1 light (the value's name).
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
                .and_then(status_flag)
                .unwrap_or(default.power_saving),
        }
    }

    /// Writes these settings into the app: the text scale and the dark setting through the
    /// driver, which repeats them at a new display scale, the rest through `HostCore`'s setters.
    /// True when one changed, so the caller asks for a frame.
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

/// A registry `DWORD` that is a switch: 0 or 1; any other number is refused.
fn registry_flag(value: u32) -> Option<bool> {
    match value {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// The energy saver's flag: 0 or 1; any other number is refused.
fn status_flag(value: u8) -> Option<bool> {
    registry_flag(u32::from(value))
}

/// A text scale held to [`MIN_TEXT_SCALE`]..=[`MAX_TEXT_SCALE`]; one that is not a number is
/// refused.
fn text_scale(value: f64) -> Option<f32> {
    value
        .is_finite()
        .then(|| (value as f32).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE))
}
