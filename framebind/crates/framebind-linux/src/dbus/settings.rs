//! The settings portal's values: which keys the host reads, how each value
//! is decoded, and the settings they make, written into the app through the driver and
//! `HostCore`'s setters.
//!
//! Every value comes from another process on the session bus, so it is hostile input (rule 38):
//! [`decode`] checks its type before anything else, takes the portal's own rule for a number it
//! does not know ("unknown values should be treated as 0", the interface's documentation), holds
//! the text scale to the range the app supports, and refuses a value of the wrong type or one
//! wrapped in more variants than the portal sends.

use framebind_core::ButtonLayout;
use framebind_host::driver::{Driver, ShellInput};
use framebind_host::host::AccessibilitySync;
use framebind_host::surface::SurfaceWindow;

/// The portal's namespace of the desktop-neutral appearance keys.
pub(crate) const APPEARANCE: &str = "org.freedesktop.appearance";
/// GNOME's interface settings, which the GNOME and GTK portal backends pass through.
pub(crate) const GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
/// GNOME's accessibility settings, passed through the same way: `high-contrast`, which a portal
/// without `contrast` still has.
pub(crate) const GNOME_A11Y_INTERFACE: &str = "org.gnome.desktop.a11y.interface";
/// GNOME's window manager settings, passed through the same way: `button-layout`, the buttons of
/// the window's own frame.
pub(crate) const GNOME_WM_PREFERENCES: &str = "org.gnome.desktop.wm.preferences";
/// The power profile portal's interface, read as a property; it says whether
/// `power-profiles-daemon` runs its power-saver profile.
pub(crate) const POWER_PROFILE_MONITOR: &str = "org.freedesktop.portal.PowerProfileMonitor";
/// The property of [`POWER_PROFILE_MONITOR`] that holds the power-saver state.
pub(crate) const POWER_SAVER_ENABLED: &str = "power-saver-enabled";

/// The settings portal's keys the host reads at start and follows, as (namespace, key), in the
/// order a read hands them on: GNOME's `high-contrast` before `contrast`, so the portal's own key
/// wins where both are.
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

/// The namespaces of [`PORTAL_KEYS`], read with one `ReadAll`.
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

/// The most variant layers around a value: `SettingChanged` and `ReadAll` put a value inside one,
/// the deprecated `Read` inside two (the portal's documentation), and the bus code unwraps one.
pub(crate) const MAX_VARIANT_LAYERS: usize = 2;

/// The smallest text scale the host passes on: GNOME's own lower limit for
/// `text-scaling-factor`, and the app's (`App::set_font_scale`).
pub(crate) const MIN_TEXT_SCALE: f32 = 0.5;
/// The largest text scale the host passes on, as [`MIN_TEXT_SCALE`].
pub(crate) const MAX_TEXT_SCALE: f32 = 3.0;

/// The longest `button-layout` text the host reads, in bytes: GNOME's longest sensible value
/// (`appmenu:minimize,maximize,close` and the like) is far shorter, and a longer one is refused
/// before it is copied or parsed.
pub(crate) const MAX_BUTTON_LAYOUT_BYTES: usize = 256;

/// The portal's number for "prefer dark", "higher contrast" and "reduced motion".
const PREFERRED: u32 = 1;

/// A value from the bus, as far as the decoder looks into it: the bus code makes one from each
/// D-Bus value, so the decoder and its tests need no D-Bus library.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PortalValue {
    U32(u32),
    Bool(bool),
    F64(f64),
    /// A structure of three doubles, `(ddd)`.
    Rgb(f64, f64, f64),
    /// A string of at most [`MAX_BUTTON_LAYOUT_BYTES`] bytes (the bus code makes a longer one
    /// [`PortalValue::Other`]).
    Str(String),
    /// A value inside a variant.
    Variant(Box<PortalValue>),
    /// Any other type.
    Other,
}

/// One setting a value from the bus makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Change {
    Dark(bool),
    HighContrast(bool),
    ReducedMotion(bool),
    /// The accent as red, green and blue in 0..=1; `None` when unset or out of range.
    Accent(Option<[f32; 3]>),
    TextScale(f32),
    Animations(bool),
    PowerSaver(bool),
    /// The window frame's buttons, parsed from GNOME's `button-layout`.
    Buttons(ButtonLayout),
}

/// What [`decode`] made of a value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Decoded {
    Change(Change),
    /// A key the host does not read: ignored.
    Unknown,
    /// A value of the wrong type, or wrapped too deep: refused, and the setting keeps its value.
    Refused,
}

/// The setting `value` makes for `key` in `namespace`.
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

/// The bit of `key` in `namespace` among the keys the host reads (the [`PORTAL_KEYS`], then the
/// power-saver property), `None` for any other key.
pub(crate) fn key_bit(namespace: &str, key: &str) -> Option<u8> {
    if (namespace, key) == (POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED) {
        return Some(PORTAL_KEYS.len() as u8);
    }
    let index = PORTAL_KEYS
        .iter()
        .position(|known| *known == (namespace, key))?;
    Some(index as u8)
}

/// `value` without its variant layers, `None` past [`MAX_VARIANT_LAYERS`].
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

/// Whether a `u` preference asks for the setting: 1 does; 0 and every number the portal does not
/// document are "no preference".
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

/// A text scale held to [`MIN_TEXT_SCALE`]..=[`MAX_TEXT_SCALE`]; one that is not a number is
/// refused.
fn text_scale(value: &PortalValue) -> Option<f32> {
    match value {
        PortalValue::F64(scale) if scale.is_finite() => {
            Some((*scale as f32).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE))
        }
        _ => None,
    }
}

/// A button layout from a string of at most [`MAX_BUTTON_LAYOUT_BYTES`] bytes, through core's
/// bounded parser, which counts an unknown name for nothing; a longer string or another type is
/// refused.
fn buttons(value: &PortalValue) -> Option<ButtonLayout> {
    match value {
        PortalValue::Str(text) if text.len() <= MAX_BUTTON_LAYOUT_BYTES => {
            Some(ButtonLayout::parse(text))
        }
        _ => None,
    }
}

/// An accent of three doubles; one outside 0..=1 is unset, as the portal's documentation says.
fn accent(value: &PortalValue) -> Option<Option<[f32; 3]>> {
    let PortalValue::Rgb(red, green, blue) = value else {
        return None;
    };
    let parts = [*red, *green, *blue];
    let in_range = parts.iter().all(|part| (0.0..=1.0).contains(part));
    Some(in_range.then(|| parts.map(|part| part as f32)))
}

/// The settings the bus reported, each at its default until a value comes: light, normal
/// contrast, no reduced motion, animations on, a text scale of 1, no power saver, and GNOME's
/// default button layout, close only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SystemSettings {
    dark: bool,
    high_contrast: bool,
    reduced_motion: bool,
    animations: bool,
    text_scale: f32,
    power_saver: bool,
    /// Read and kept: `Env::system_accent` takes a light and a dark colour, and the portal gives
    /// one.
    accent: Option<[f32; 3]>,
    /// The window frame's buttons, which the shell sets into its `WindowFrame`.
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
    /// These settings with `change` made.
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

    /// Whether motion is reduced: the portal's `reduced-motion`, or GNOME's animations off.
    pub(crate) fn reduce_motion(&self) -> bool {
        self.reduced_motion || !self.animations
    }

    /// The window frame's buttons: the desktop's `button-layout`, or close only.
    pub(crate) fn buttons(&self) -> ButtonLayout {
        self.buttons
    }

    /// The accent read from the portal, kept for `Env::system_accent`.
    #[cfg_attr(not(test), expect(dead_code, reason = "kept for the system accent"))]
    pub(crate) fn accent(&self) -> Option<[f32; 3]> {
        self.accent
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
        changed |= core.reduce_motion(self.reduce_motion());
        changed |= core.power_saving(self.power_saver);
        changed
    }
}
