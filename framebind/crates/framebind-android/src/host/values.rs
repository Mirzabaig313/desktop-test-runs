//! The values Kotlin hands over at create and on later changes: folders, versions, device, locale
//! and accent.
//!
//! All of it is untrusted. Each part goes through core's checked constructor. A refused part is
//! left out, with a log line that names its slot or part and never its value.

use framebind_core::{AppFolders, AppVersion, DeviceInfo, HostValues, Locale, Rgba, SystemAccent};

/// The info array's slots. Kotlin's twins are `HostValues.INFO_*`.
pub(crate) const INFO_FILES: usize = 0;
pub(crate) const INFO_CACHE: usize = 1;
pub(crate) const INFO_NO_BACKUP: usize = 2;
pub(crate) const INFO_APP_VERSION: usize = 3;
pub(crate) const INFO_OS_VERSION: usize = 4;
pub(crate) const INFO_MAKER: usize = 5;
pub(crate) const INFO_MODEL: usize = 6;
/// The array's exact length. An array of any other length is refused whole.
pub(crate) const INFO_LENGTH: usize = 7;

const OS_NAME: &str = "Android";

/// One slot of the info array as JNI read it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Slot {
    /// A null element. The folders are then left out, and a text is empty.
    Absent,
    Text(String),
    /// JNI could not read the element. Refused like a bad value.
    Unreadable,
}

/// The platform's accent pair in ARGB. `has` is false below Android 12.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AccentArgb {
    pub light: i32,
    pub dark: i32,
    pub has: bool,
}

#[cfg(test)]
impl AccentArgb {
    pub(crate) const NONE: AccentArgb = AccentArgb {
        light: 0,
        dark: 0,
        has: false,
    };
}

/// What `nativeCreate` received.
pub(crate) struct CreateValues<'a> {
    /// `None` for a null array.
    pub info: Option<&'a [Slot]>,
    /// `PackageInfo.longVersionCode`. Negative is refused.
    pub version_code: i64,
    /// `Build.VERSION.SDK_INT`. Negative is refused.
    pub os_level: i32,
    /// The system locale's tag, or `None` when it could not be read.
    pub locale_tag: Option<&'a str>,
    pub accent: AccentArgb,
}

/// The parts of `create` that pass their checks. `log` gets one fixed line per refusal.
pub(crate) fn host_values(create: &CreateValues<'_>, log: &dyn Fn(&str)) -> HostValues {
    let mut values = HostValues::new();
    match create.info.filter(|info| info.len() == INFO_LENGTH) {
        Some(info) => {
            if let Some(folders) = folders(info, log) {
                values = values.with_folders(folders);
            }
            if let Some(device) = device(info, create.os_level, log) {
                values = values.with_device(device);
            }
            if let Some(version) = version(info, create.version_code, log) {
                values = values.with_app_version(version);
            }
        }
        None => log("host_values=Refused part=info"),
    }
    if let Some(locale) = locale(create.locale_tag, log) {
        values = values.with_locale(locale);
    }
    if let Some(accent) = accent(create.accent, log) {
        values = values.with_system_accent(accent);
    }
    values
}

/// An unread tag is `None` without a log line. A refused one is logged.
pub(crate) fn locale(tag: Option<&str>, log: &dyn Fn(&str)) -> Option<Locale> {
    let locale = Locale::parse(tag?);
    if locale.is_none() {
        log("host_values=Refused part=locale");
    }
    locale
}

/// A see-through accent would break the contrast a look checks, so it is refused and logged.
pub(crate) fn accent(argb: AccentArgb, log: &dyn Fn(&str)) -> Option<SystemAccent> {
    if !argb.has {
        return None;
    }
    let (Some(light), Some(dark)) = (opaque(argb.light), opaque(argb.dark)) else {
        log("host_values=Refused part=accent");
        return None;
    };
    Some(SystemAccent::new(light, dark))
}

fn opaque(argb: i32) -> Option<Rgba> {
    let [a, r, g, b] = argb.to_be_bytes();
    (a == u8::MAX).then_some(Rgba(r, g, b, a))
}

fn refuse_slot(slot: usize, log: &dyn Fn(&str)) {
    log(&format!("host_values=Refused slot={slot}"));
}

/// All three folders or none. A refused or unreadable slot is logged, an absent one is not.
fn folders(info: &[Slot], log: &dyn Fn(&str)) -> Option<AppFolders> {
    let slots = [INFO_FILES, INFO_CACHE, INFO_NO_BACKUP];
    let mut paths = Vec::with_capacity(slots.len());
    let mut refused = false;
    for slot in slots {
        match &info[slot] {
            Slot::Text(path) if AppFolders::new(path, path, path).is_ok() => paths.push(path),
            Slot::Absent => {}
            Slot::Text(_) | Slot::Unreadable => {
                refused = true;
                refuse_slot(slot, log);
            }
        }
    }
    if refused || paths.len() != slots.len() {
        return None;
    }
    AppFolders::new(paths[0], paths[1], paths[2]).ok()
}

/// Empty for an absent slot. `None`, and logged, when it fails `check` or could not be read.
fn text_slot<'a>(
    info: &'a [Slot],
    slot: usize,
    check: impl Fn(&str) -> bool,
    log: &dyn Fn(&str),
) -> Option<&'a str> {
    match &info[slot] {
        Slot::Absent => Some(""),
        Slot::Text(text) if check(text) => Some(text),
        Slot::Text(_) | Slot::Unreadable => {
            refuse_slot(slot, log);
            None
        }
    }
}

/// Core has one rule for all four device texts, so any place in `DeviceInfo::new` checks it.
fn device_text(text: &str) -> bool {
    DeviceInfo::new(text, "", 0, "", "").is_ok()
}

fn device(info: &[Slot], os_level: i32, log: &dyn Fn(&str)) -> Option<DeviceInfo> {
    let version = text_slot(info, INFO_OS_VERSION, device_text, log);
    let maker = text_slot(info, INFO_MAKER, device_text, log);
    let model = text_slot(info, INFO_MODEL, device_text, log);
    let Ok(level) = u32::try_from(os_level) else {
        log("host_values=Refused part=os_level");
        return None;
    };
    DeviceInfo::new(OS_NAME, version?, level, maker?, model?).ok()
}

fn version(info: &[Slot], version_code: i64, log: &dyn Fn(&str)) -> Option<AppVersion> {
    // Core checks the name alone, whatever the build number.
    let name = text_slot(
        info,
        INFO_APP_VERSION,
        |t| AppVersion::new(t, 0).is_ok(),
        log,
    );
    let Ok(build) = u64::try_from(version_code) else {
        log("host_values=Refused part=version_code");
        return None;
    };
    AppVersion::new(name?, build).ok()
}
