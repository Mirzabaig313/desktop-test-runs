//! The host values Kotlin hands over at create (`nativeCreate`'s info array, the version code,
//! the OS level, the accent pair) with the locale Rust reads itself, and the locale and the
//! accent on later changes. Everything here is hostile input (guideline 38 of `AGENTS.md`):
//! each part is built through core's checked constructor, and a refused part is left out with
//! one fixed log line that names its slot or part, never its value (rule 7). The JNI half that
//! reads the Java array is `jni_exports/host_values.rs`; this half is built on every target, so
//! the host tests run it.

use framebind_core::{AppFolders, AppVersion, DeviceInfo, HostValues, Locale, Rgba, SystemAccent};

/// The info array's slots, twins of `HostValues.INFO_*` in `HostValues.kt` (guideline 90):
/// `Context.getFilesDir`, `getCacheDir`, `getNoBackupFilesDir`, `PackageInfo.versionName`,
/// `Build.VERSION.RELEASE`, `Build.MANUFACTURER` and `Build.MODEL`.
pub(crate) const INFO_FILES: usize = 0;
pub(crate) const INFO_CACHE: usize = 1;
pub(crate) const INFO_NO_BACKUP: usize = 2;
pub(crate) const INFO_APP_VERSION: usize = 3;
pub(crate) const INFO_OS_VERSION: usize = 4;
pub(crate) const INFO_MAKER: usize = 5;
pub(crate) const INFO_MODEL: usize = 6;
/// The info array's exact length; an array of any other length gives no folders, device or
/// version. Twin of `HostValues.INFO_LENGTH`.
pub(crate) const INFO_LENGTH: usize = 7;

/// The OS name every Android device reports in [`DeviceInfo::os_name`].
const OS_NAME: &str = "Android";

/// One slot of the info array as JNI read it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Slot {
    /// A null element: the value is unknown. A folder slot then leaves the folders out; a text
    /// slot is the empty text.
    Absent,
    /// The element's text.
    Text(String),
    /// An element JNI could not read (a Java exception): refused as a bad value is.
    Unreadable,
}

/// The accent pair as Kotlin sends it: two ARGB colours and whether the platform has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AccentArgb {
    pub light: i32,
    pub dark: i32,
    pub has: bool,
}

#[cfg(test)]
impl AccentArgb {
    /// No accent (below Android 12).
    pub(crate) const NONE: AccentArgb = AccentArgb {
        light: 0,
        dark: 0,
        has: false,
    };
}

/// What `nativeCreate` received, decoded by [`host_values`].
pub(crate) struct CreateValues<'a> {
    /// The info array's slots; `None` for a null array.
    pub info: Option<&'a [Slot]>,
    /// `PackageInfo.longVersionCode`; negative is refused.
    pub version_code: i64,
    /// `Build.VERSION.SDK_INT`; negative is refused.
    pub os_level: i32,
    /// The system locale's tag, read by Rust; `None` when it could not be read.
    pub locale_tag: Option<&'a str>,
    /// The accent pair.
    pub accent: AccentArgb,
}

/// The host values of `create`, each part checked; `log` gets one fixed line per refusal.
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

/// The locale of a tag Rust read, `None` when it could not be read (nothing logged) or
/// [`Locale::parse`] refuses it (logged).
pub(crate) fn locale(tag: Option<&str>, log: &dyn Fn(&str)) -> Option<Locale> {
    let locale = Locale::parse(tag?);
    if locale.is_none() {
        log("host_values=Refused part=locale");
    }
    locale
}

/// The accent of Kotlin's pair: `None` when the platform has none (nothing logged) or either
/// colour is not opaque (logged): a see-through accent breaks the contrast a look checks.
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

/// An ARGB colour as `Rgba` when its alpha is 255.
fn opaque(argb: i32) -> Option<Rgba> {
    let [a, r, g, b] = argb.to_be_bytes();
    (a == u8::MAX).then_some(Rgba(r, g, b, a))
}

/// Logs the refusal of `slot`.
fn refuse_slot(slot: usize, log: &dyn Fn(&str)) {
    log(&format!("host_values=Refused slot={slot}"));
}

/// The folders, when all three slots hold a path core takes. An absent slot leaves them out
/// silently; each refused or unreadable slot is logged.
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

/// The text of a device or version slot: empty when absent; `None` (logged) when it fails
/// `check` or could not be read.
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

/// Whether core takes `text` as a device text. Checked in the `os_name` place: core checks all
/// four device texts with one rule (`checked_text`), so any place answers for every slot.
fn device_text(text: &str) -> bool {
    DeviceInfo::new(text, "", 0, "", "").is_ok()
}

/// The device, when its three texts and its level pass.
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

/// The app's version, when its name and its build number pass.
fn version(info: &[Slot], version_code: i64, log: &dyn Fn(&str)) -> Option<AppVersion> {
    // The name is checked with build 0: core checks the name alone, whatever the build number.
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
