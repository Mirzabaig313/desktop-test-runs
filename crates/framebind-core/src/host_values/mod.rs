//! What the host tells the app at start: its folders, the device, its version, the locale and the
//! accent colour.
//!
//! The host passes them to [`App::with_host_values`](crate::App::with_host_values) before the root
//! view is built. Each value is checked when it is made.

use std::cell::RefCell;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::capture_hiding::CaptureHiding;
use crate::locale::Locale;
use crate::reactive::extension;
use crate::system_accent::SystemAccent;

/// The longest folder path that [`AppFolders::new`] takes, in bytes.
pub const MAX_FOLDER_PATH_BYTES: usize = 4_096;

/// The longest text that [`DeviceInfo::new`] and [`AppVersion::new`] take, in UTF-8 bytes.
pub const MAX_DEVICE_TEXT_BYTES: usize = 128;

/// Why a host value was refused. `Display` never prints the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HostValueError {
    /// A folder path is not absolute on the target the app is built for ([`Path::is_absolute`]).
    RelativePath,
    /// A folder path is longer than [`MAX_FOLDER_PATH_BYTES`].
    PathTooLong,
    /// A folder path holds a NUL byte.
    PathHasNul,
    /// A text is longer than [`MAX_DEVICE_TEXT_BYTES`].
    TextTooLong,
    /// A text holds a control character ([`char::is_control`]).
    TextNotPrintable,
}

impl fmt::Display for HostValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HostValueError::RelativePath => "a folder path is not absolute.",
            HostValueError::PathTooLong => "a folder path is too long.",
            HostValueError::PathHasNul => "a folder path holds a NUL byte.",
            HostValueError::TextTooLong => "a host text is too long.",
            HostValueError::TextNotPrintable => "a host text holds a control character.",
        })
    }
}

impl std::error::Error for HostValueError {}

/// The app's own folders. Each path is absolute, and nothing here creates or reads it: use
/// `std::fs`.
///
/// The host reads the paths at every start, because a platform may move them. Store paths relative
/// to a folder and never absolute ones. The framework does not encrypt files in these folders.
///
/// Unlike [`FilePath`](crate::image::FilePath), a path must be absolute on the target the app is
/// built for. It is not normalised, so a `..` stays in it. `Debug` prints only the lengths.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppFolders {
    files: PathBuf,
    cache: PathBuf,
    no_backup: PathBuf,
}

impl AppFolders {
    /// The three folders.
    ///
    /// # Errors
    ///
    /// The first check that fails: [`HostValueError::PathTooLong`], [`HostValueError::PathHasNul`]
    /// or [`HostValueError::RelativePath`]. The paths are checked in argument order.
    pub fn new(
        files: impl Into<PathBuf>,
        cache: impl Into<PathBuf>,
        no_backup: impl Into<PathBuf>,
    ) -> Result<AppFolders, HostValueError> {
        Ok(AppFolders {
            files: checked_folder(files.into())?,
            cache: checked_folder(cache.into())?,
            no_backup: checked_folder(no_backup.into())?,
        })
    }

    /// For the app's files. They stay until the app is uninstalled and are part of a platform
    /// backup if the app allows backups.
    pub fn files(&self) -> &Path {
        &self.files
    }

    /// For files the app can make again. The system may delete them when space is short.
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// Like [`files`](Self::files), but left out of Android's automatic backup. On Linux and
    /// Windows a backup of the user's files includes it.
    pub fn no_backup(&self) -> &Path {
        &self.no_backup
    }
}

impl fmt::Debug for AppFolders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppFolders")
            .field("files_len", &path_len(&self.files))
            .field("cache_len", &path_len(&self.cache))
            .field("no_backup_len", &path_len(&self.no_backup))
            .finish()
    }
}

/// In bytes of the encoded form.
fn path_len(path: &Path) -> usize {
    path.as_os_str().len()
}

fn checked_folder(path: PathBuf) -> Result<PathBuf, HostValueError> {
    if path_len(&path) > MAX_FOLDER_PATH_BYTES {
        return Err(HostValueError::PathTooLong);
    }
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(HostValueError::PathHasNul);
    }
    if !path.is_absolute() {
        return Err(HostValueError::RelativePath);
    }
    Ok(path)
}

/// An empty text is allowed. It stands for a value the host does not know.
fn checked_text(text: String) -> Result<String, HostValueError> {
    if text.len() > MAX_DEVICE_TEXT_BYTES {
        return Err(HostValueError::TextTooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(HostValueError::TextNotPrintable);
    }
    Ok(text)
}

/// The device the app runs on.
///
/// The texts are what the host reports, at most [`MAX_DEVICE_TEXT_BYTES`] long and without control
/// characters ([`char::is_control`]). Bidi and format characters are not filtered out. An empty
/// text is a value the host did not know. `Debug` prints only the lengths.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeviceInfo {
    os_name: String,
    os_version: String,
    os_level: u32,
    maker: String,
    model: String,
}

impl DeviceInfo {
    /// The device's values.
    ///
    /// # Errors
    ///
    /// [`HostValueError::TextTooLong`] or [`HostValueError::TextNotPrintable`], for the first text
    /// that fails.
    pub fn new(
        os_name: impl Into<String>,
        os_version: impl Into<String>,
        os_level: u32,
        maker: impl Into<String>,
        model: impl Into<String>,
    ) -> Result<DeviceInfo, HostValueError> {
        Ok(DeviceInfo {
            os_name: checked_text(os_name.into())?,
            os_version: checked_text(os_version.into())?,
            os_level,
            maker: checked_text(maker.into())?,
            model: checked_text(model.into())?,
        })
    }

    /// The name of the operating system.
    pub fn os_name(&self) -> &str {
        &self.os_name
    }

    /// The version of the operating system as people read it.
    pub fn os_version(&self) -> &str {
        &self.os_version
    }

    /// The version of the operating system as a number that grows with each release, such as
    /// Android's API level. 0 when the host has none.
    pub fn os_level(&self) -> u32 {
        self.os_level
    }

    /// The device's maker.
    pub fn maker(&self) -> &str {
        &self.maker
    }

    /// The device's model.
    pub fn model(&self) -> &str {
        &self.model
    }
}

impl fmt::Debug for DeviceInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceInfo")
            .field("os_name_len", &self.os_name.len())
            .field("os_version_len", &self.os_version.len())
            .field("os_level", &self.os_level)
            .field("maker_len", &self.maker.len())
            .field("model_len", &self.model.len())
            .finish()
    }
}

/// The app's version, as its package declares it. `Debug` prints the length of the name.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppVersion {
    name: String,
    build: u64,
}

impl AppVersion {
    /// The version `name` with the build number `build`.
    ///
    /// # Errors
    ///
    /// [`HostValueError::TextTooLong`] or [`HostValueError::TextNotPrintable`] for the name.
    pub fn new(name: impl Into<String>, build: u64) -> Result<AppVersion, HostValueError> {
        Ok(AppVersion {
            name: checked_text(name.into())?,
            build,
        })
    }

    /// The version people read, such as "1.2.3". Empty when the host has none.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The build number, which grows with each release.
    pub fn build(&self) -> u64 {
        self.build
    }
}

impl fmt::Debug for AppVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppVersion")
            .field("name_len", &self.name.len())
            .field("build", &self.build)
            .finish()
    }
}

/// What the host hands the app at start ([`App::with_host_values`](crate::App::with_host_values)).
/// Every part is optional. Build it with [`HostValues::new`] and the `with_` methods.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostValues {
    folders: Option<AppFolders>,
    device: Option<DeviceInfo>,
    app_version: Option<AppVersion>,
    locale: Option<Locale>,
    system_accent: Option<SystemAccent>,
    capture_hiding: Option<CaptureHiding>,
}

impl HostValues {
    /// No values.
    pub const fn new() -> HostValues {
        HostValues {
            folders: None,
            device: None,
            app_version: None,
            locale: None,
            system_accent: None,
            capture_hiding: None,
        }
    }

    /// Sets the app's folders.
    #[must_use]
    pub fn with_folders(mut self, folders: AppFolders) -> HostValues {
        self.folders = Some(folders);
        self
    }

    /// Sets the device.
    #[must_use]
    pub fn with_device(mut self, device: DeviceInfo) -> HostValues {
        self.device = Some(device);
        self
    }

    /// Sets the app's version.
    #[must_use]
    pub fn with_app_version(mut self, version: AppVersion) -> HostValues {
        self.app_version = Some(version);
        self
    }

    /// Sets the start value of [`Env::locale`](crate::Env::locale), which is
    /// [`Locale::UNDETERMINED`] otherwise.
    #[must_use]
    pub fn with_locale(mut self, locale: Locale) -> HostValues {
        self.locale = Some(locale);
        self
    }

    /// Sets the start value of [`Env::system_accent`](crate::Env::system_accent). An accent with a
    /// colour that is not opaque is refused and leaves none.
    #[must_use]
    pub fn with_system_accent(mut self, accent: SystemAccent) -> HostValues {
        self.system_accent = SystemAccent::opaque(Some(accent));
        self
    }

    /// Sets the start value of [`Env::hide_in_capture`](crate::Env::hide_in_capture), which is
    /// [`CaptureHiding::Secrets`] otherwise. An app sets it with `AppConfig::hide_in_capture`.
    #[must_use]
    pub fn with_capture_hiding(mut self, hiding: CaptureHiding) -> HostValues {
        self.capture_hiding = Some(hiding);
        self
    }

    /// The app's folders, if set.
    pub fn folders(&self) -> Option<&AppFolders> {
        self.folders.as_ref()
    }

    /// The start value of [`Env::locale`](crate::Env::locale), if set. A host compares the first
    /// change with it.
    pub fn locale(&self) -> Option<Locale> {
        self.locale
    }

    /// The start value of [`Env::system_accent`](crate::Env::system_accent), if set.
    pub fn system_accent(&self) -> Option<SystemAccent> {
        self.system_accent
    }
}

/// In the runtime from before the root's build.
#[derive(Default)]
struct StoredHostValues(RefCell<HostValues>);

/// Keeps `values` for the current app. Panics outside [`Runtime::enter`](crate::Runtime::enter), as
/// the functions below do.
pub(crate) fn store(values: HostValues) {
    let stored = extension::<StoredHostValues>();
    let old = stored.0.replace(values);
    drop(old);
}

fn read<T: Clone>(part: impl FnOnce(&HostValues) -> &Option<T>) -> Option<T> {
    let stored = extension::<StoredHostValues>();
    let values = stored.0.borrow();
    part(&values).clone()
}

/// The start value of [`Env::locale`](crate::Env::locale).
pub(crate) fn start_locale() -> Option<Locale> {
    read(|values| &values.locale)
}

/// The start value of [`Env::system_accent`](crate::Env::system_accent).
pub(crate) fn start_system_accent() -> Option<SystemAccent> {
    read(|values| &values.system_accent)
}

/// The start value of [`Env::hide_in_capture`](crate::Env::hide_in_capture).
pub(crate) fn start_capture_hiding() -> CaptureHiding {
    read(|values| &values.capture_hiding).unwrap_or_default()
}

/// The app's folders, or `None` when the host gave none.
///
/// Call it on the UI thread, for example in the root's build or in a handler. It clones three
/// paths, so read it once and not per frame. [`AppFolders`] is `Send`, so a worker thread can have
/// a copy.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn app_folders() -> Option<AppFolders> {
    read(|values| &values.folders)
}

/// The device the app runs on, or `None` when the host gave none. Call it on the UI thread. It
/// clones four texts, so read it once and not per frame.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn device_info() -> Option<DeviceInfo> {
    read(|values| &values.device)
}

/// The app's version, or `None` when the host gave none. Call it on the UI thread.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn app_version() -> Option<AppVersion> {
    read(|values| &values.app_version)
}

#[cfg(test)]
mod tests;
