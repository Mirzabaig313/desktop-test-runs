//! The settings the host reads from the portal, and how they are decoded.
//!
//! Values come from another process and are not trusted. [`decode`] checks the type, clamps the
//! text scale, and treats unknown numbers as 0, as the portal's documentation asks.

use framebind_core::ButtonLayout;
use framebind_host::driver::{Driver, ShellInput};
use framebind_host::surface::SurfaceWindow;

/// The portal's desktop-neutral namespace.
pub(crate) const APPEARANCE: &str = "org.freedesktop.appearance";
/// GNOME's interface settings, which the GNOME and GTK portals pass through.
pub(crate) const GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
/// GNOME's accessibility settings. Portals without `contrast` still have `high-contrast` here.
pub(crate) const GNOME_A11Y_INTERFACE: &str = "org.gnome.desktop.a11y.interface";
/// GNOME's window manager settings, for `button-layout`.
pub(crate) const GNOME_WM_PREFERENCES: &str = "org.gnome.desktop.wm.preferences";
/// Says whether `power-profiles-daemon` runs its power-saver profile.
pub(crate) const POWER_PROFILE_MONITOR: &str = "org.freedesktop.portal.PowerProfileMonitor";
pub(crate) const POWER_SAVER_ENABLED: &str = "power-saver-enabled";

/// The keys the host reads, as (namespace, key), in the order they are applied. `contrast` comes
/// after GNOME's `high-contrast` and wins.
pub(crate) const PORTAL_KEYS: [(&str, &str); 8] = [
    (GNOME_A11Y_INTERFACE, "high-contrast"),
    (APPEARANCE, "color-scheme"),
    (APPEARANCE, "contrast"),
    (APPEARANCE, "reduced-motion"),
    (APPEARANCE, "accent-color"),
    (GNOME_INTERFACE, "text-scaling-factor"),
    (GNOME_INTERFACE, "enable-animations"),
    (GNOME_WM_PREFERENCES, "button-layout"),
];

/// The namespaces of [`PORTAL_KEYS`].
#[cfg_attr(
    not(target_os = "linux"),
    expect(dead_code, reason = "read by the Linux bus code")
)]
pub(crate) const PORTAL_NAMESPACES: [&str; 4] = [
    APPEARANCE,
    GNOME_INTERFACE,
    GNOME_A11Y_INTERFACE,
    GNOME_WM_PREFERENCES,
];

/// The portal wraps a value in one variant, and the deprecated `Read` in two.
pub(crate) const MAX_VARIANT_LAYERS: usize = 2;

/// GNOME's lower limit for `text-scaling-factor`, and that of `App::set_font_scale`.
pub(crate) const MIN_TEXT_SCALE: f32 = 0.5;
/// The upper limit of `App::set_font_scale`.
pub(crate) const MAX_TEXT_SCALE: f32 = 3.0;

/// In bytes. Real layouts such as `appmenu:minimize,maximize,close` are far shorter.
pub(crate) const MAX_BUTTON_LAYOUT_BYTES: usize = 256;

/// The portal's number for "prefer dark", "higher contrast" and "reduced motion".
const PREFERRED: u32 = 1;

/// A D-Bus value reduced to the types that matter here, so the decoder can be tested without a bus.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PortalValue {
    U32(u32),
    Bool(bool),
    F64(f64),
    /// `(ddd)`.
    Rgb(f64, f64, f64),
    /// At most [`MAX_BUTTON_LAYOUT_BYTES`] long.
    Str(String),
    Variant(Box<PortalValue>),
    Other,
}

/// A change of one setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Change {
    Dark(bool),
    HighContrast(bool),
    ReducedMotion(bool),
    /// Red, green and blue in 0..=1, or `None` when unset or out of range.
    Accent(Option<[f32; 3]>),
    TextScale(f32),
    Animations(bool),
    PowerSaver(bool),
    /// The window frame's buttons.
    Buttons(ButtonLayout),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Decoded {
    Change(Change),
    /// The host does not read this key.
    Unknown,
    /// Wrong type or nested too deep. The setting keeps its value.
    Refused,
}

pub(crate) fn decode(namespace: &str, key: &str, value: &PortalValue) -> Decoded {
    let Some(value) = unwrapped(value) else {
        return Decoded::Refused;
    };
    let change = match (namespace, key) {
        (APPEARANCE, "color-scheme") => preference(value).map(Change::Dark),
        (APPEARANCE, "contrast") => preference(value).map(Change::HighContrast),
        (GNOME_A11Y_INTERFACE, "high-contrast") => flag(value).map(Change::HighContrast),
        (APPEARANCE, "reduced-motion") => preference(value).map(Change::ReducedMotion),
        (APPEARANCE, "accent-color") => accent(value).map(Change::Accent),
        (GNOME_INTERFACE, "text-scaling-factor") => text_scale(value).map(Change::TextScale),
        (GNOME_INTERFACE, "enable-animations") => flag(value).map(Change::Animations),
        (GNOME_WM_PREFERENCES, "button-layout") => buttons(value).map(Change::Buttons),
        (POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED) => flag(value).map(Change::PowerSaver),
        _ => return Decoded::Unknown,
    };
    change.map_or(Decoded::Refused, Decoded::Change)
}

/// The index of a key the host reads, for [`Client::refused_keys`](super::Client).
pub(crate) fn key_bit(namespace: &str, key: &str) -> Option<u8> {
    if (namespace, key) == (POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED) {
        return Some(PORTAL_KEYS.len() as u8);
    }
    let index = PORTAL_KEYS
        .iter()
        .position(|known| *known == (namespace, key))?;
    Some(index as u8)
}

/// Removes the variant layers. `None` past [`MAX_VARIANT_LAYERS`].
fn unwrapped(mut value: &PortalValue) -> Option<&PortalValue> {
    for _ in 0..MAX_VARIANT_LAYERS {
        match value {
            PortalValue::Variant(inner) => value = inner,
            other => return Some(other),
        }
    }
    match value {
        PortalValue::Variant(_) => None,
        other => Some(other),
    }
}

/// Only 1 is a preference. The portal documents unknown numbers as "no preference".
fn preference(value: &PortalValue) -> Option<bool> {
    match value {
        PortalValue::U32(number) => Some(*number == PREFERRED),
        _ => None,
    }
}

fn flag(value: &PortalValue) -> Option<bool> {
    match value {
        PortalValue::Bool(on) => Some(*on),
        _ => None,
    }
}

/// Clamps to [`MIN_TEXT_SCALE`]..=[`MAX_TEXT_SCALE`]. Infinity and NaN are refused.
fn text_scale(value: &PortalValue) -> Option<f32> {
    match value {
        PortalValue::F64(scale) if scale.is_finite() => {
            Some((*scale as f32).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE))
        }
        _ => None,
    }
}

/// Unknown button names are ignored by the parser.
fn buttons(value: &PortalValue) -> Option<ButtonLayout> {
    match value {
        PortalValue::Str(text) if text.len() <= MAX_BUTTON_LAYOUT_BYTES => {
            Some(ButtonLayout::parse(text))
        }
        _ => None,
    }
}

/// The portal documents values outside 0..=1 as "unset".
fn accent(value: &PortalValue) -> Option<Option<[f32; 3]>> {
    let PortalValue::Rgb(red, green, blue) = value else {
        return None;
    };
    let parts = [*red, *green, *blue];
    let in_range = parts.iter().all(|part| (0.0..=1.0).contains(part));
    Some(in_range.then(|| parts.map(|part| part as f32)))
}

/// The settings the bus reported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SystemSettings {
    dark: bool,
    high_contrast: bool,
    reduced_motion: bool,
    animations: bool,
    text_scale: f32,
    power_saver: bool,
    /// Not used yet: `Env::system_accent` takes a light and a dark colour, and the portal gives
    /// one.
    accent: Option<[f32; 3]>,
    /// For the shell's `WindowFrame`.
    buttons: ButtonLayout,
}

impl Default for SystemSettings {
    fn default() -> SystemSettings {
        SystemSettings {
            dark: false,
            high_contrast: false,
            reduced_motion: false,
            animations: true,
            text_scale: 1.0,
            power_saver: false,
            accent: None,
            buttons: ButtonLayout::CLOSE_ONLY,
        }
    }
}

impl SystemSettings {
    pub(crate) fn take(&mut self, change: Change) {
        match change {
            Change::Dark(on) => self.dark = on,
            Change::HighContrast(on) => self.high_contrast = on,
            Change::ReducedMotion(on) => self.reduced_motion = on,
            Change::Accent(accent) => self.accent = accent,
            Change::TextScale(scale) => self.text_scale = scale,
            Change::Animations(on) => self.animations = on,
            Change::PowerSaver(on) => self.power_saver = on,
            Change::Buttons(buttons) => self.buttons = buttons,
        }
    }

    #[cfg(fuzzing)]
    pub(super) fn assert_in_range(&self) {
        assert!((0.5..=3.0).contains(&self.text_scale));
        let parts = self.accent.unwrap_or_default();
        assert!(parts.iter().all(|part| (0.0..=1.0).contains(part)));
    }

    /// GNOME turns animations off where the portal says `reduced-motion`.
    pub(crate) fn reduce_motion(&self) -> bool {
        self.reduced_motion || !self.animations
    }

    pub(crate) fn buttons(&self) -> ButtonLayout {
        self.buttons
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "kept for the system accent"))]
    pub(crate) fn accent(&self) -> Option<[f32; 3]> {
        self.accent
    }

    /// Applies the settings to the app. True if one changed and a frame is needed.
    pub(crate) fn apply<W: SurfaceWindow, I: ShellInput>(&self, driver: &mut Driver<W, I>) -> bool {
        let mut changed = driver.set_text_settings(self.text_scale, self.dark);
        let core = &mut driver.core;
        changed |= core.increase_contrast(self.high_contrast);
        changed |= core.reduce_motion(self.reduce_motion());
        changed |= core.power_saving(self.power_saver);
        changed
    }
}
