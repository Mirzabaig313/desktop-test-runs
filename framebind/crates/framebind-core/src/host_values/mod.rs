//! What the host knows about the app and the device when it starts: the app's folders, the
//! device, the app's version, and the start values of the locale and the system accent. The
//! host hands them over before the root view is built
//! ([`App::with_host_values`](crate::App::with_host_values)), and the app reads the first three
//! with [`app_folders`], [`device_info`] and [`app_version`], its root's build included; the
//! locale and the accent start [`Env::locale`](crate::Env::locale) and
//! [`Env::system_accent`](crate::Env::system_accent). Each value is checked when it is made, so
//! a host's bad path, text, tag or colour is refused before it reaches the app (guideline 38).

use std::cell::RefCell;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::locale::Locale;
use crate::reactive::extension;
use crate::system_accent::SystemAccent;

/// The longest folder path [`AppFolders::new`] keeps, in bytes of the path's encoded form (on
/// Unix, its bytes); past it the path is refused with [`HostValueError::PathTooLong`].
pub const MAX_FOLDER_PATH_BYTES: usize = 4_096;

/// The longest text [`DeviceInfo::new`] and [`AppVersion::new`] keep, in UTF-8 bytes; past it
/// the text is refused with [`HostValueError::TextTooLong`].
pub const MAX_DEVICE_TEXT_BYTES: usize = 128;

/// Why a host value was refused when it was made. `Display` gives a fixed sentence and never
/// the value.
///
/// The enum is `#[non_exhaustive]`: match it with a fallback arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HostValueError {
    /// A folder path is not absolute by the rule of the target the app is built for
    /// ([`Path::is_absolute`]); an empty path is not absolute.
    RelativePath,
    /// A folder path is longer than [`MAX_FOLDER_PATH_BYTES`].
    PathTooLong,
    /// A folder path holds a NUL byte.
    PathHasNul,
    /// A text is longer than [`MAX_DEVICE_TEXT_BYTES`].
    TextTooLong,
    /// A text holds a control character (Unicode's general category Cc, [`char::is_control`]).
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

/// The app's own folders, as the platform names them. Each path is absolute and checked when
/// made; the folders themselves are the platform's, and nothing here creates or reads them:
/// `std::fs` does that.
///
/// "Absolute" is the rule of the target the app is built for ([`Path::is_absolute`]), and it
/// differs from [`FilePath`](crate::image::FilePath)'s check on purpose: that one takes a leading
/// `/` and a drive on every system, and leaves the choice to the host's reader. A path is kept as given, not normalised: a `..` component
/// stays in it.
///
/// The host reads them at every start, since a platform may move them (Android moves them with
/// an app moved to adopted storage). An app keeps paths relative to a folder, never an
/// absolute path built from one.
///
/// A file under any of the three is plaintext at rest: the platform's own storage encryption
/// applies, and nothing of the framework's.
///
/// `Debug` prints each path's length only. The type is `Send` and `Sync`, so a worker thread
/// can take a clone.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppFolders {
    files: PathBuf,
    cache: PathBuf,
    no_backup: PathBuf,
}

impl AppFolders {
    /// The three folders, each checked: absolute, at most [`MAX_FOLDER_PATH_BYTES`] bytes and
    /// no NUL byte.
    ///
    /// # Errors
    ///
    /// [`HostValueError::RelativePath`], [`HostValueError::PathTooLong`] or
    /// [`HostValueError::PathHasNul`] for the first path that fails a check, in the order
    /// `files`, `cache`, `no_backup`.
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

    /// The folder for the app's files: kept until the app is uninstalled, and part of a
    /// platform backup when the app allows backups.
    pub fn files(&self) -> &Path {
        &self.files
    }

    /// The folder for files the app can make again: the system may delete them when space is
    /// short.
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// As [`files`](Self::files), and left out of the platform's automatic backup where the platform
    /// has one: Android's. On Linux and Windows it is only a folder of its own, and a backup of the
    /// user's files holds it.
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

/// The length of `path`'s encoded form, in bytes.
fn path_len(path: &Path) -> usize {
    path.as_os_str().len()
}

/// `path` when it is absolute, at most [`MAX_FOLDER_PATH_BYTES`] and free of NUL.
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

/// `text` when it is at most [`MAX_DEVICE_TEXT_BYTES`] and holds no control character. An
/// empty text is kept: a host that does not know a value writes it empty.
fn checked_text(text: String) -> Result<String, HostValueError> {
    if text.len() > MAX_DEVICE_TEXT_BYTES {
        return Err(HostValueError::TextTooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(HostValueError::TextNotPrintable);
    }
    Ok(text)
}

/// The device the app runs on, as the host reads it at start. Each text is at most
/// [`MAX_DEVICE_TEXT_BYTES`] and holds no Unicode control character (general category Cc:
/// U+0000 to U+001F and U+007F to U+009F, [`char::is_control`]); other characters pass, the
/// bidi and format characters (Cf, such as U+202A to U+202E) and U+2028 and U+2029 among them.
/// An empty text is a value the host did not know.
///
/// The texts are the host's data: the OS name is whatever the host writes, not a name this
/// crate defines. A maker and a model identify a class of device, so an app that sends them
/// anywhere shares that. `Debug` prints each text's length only.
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
    /// The device's values, each text checked.
    ///
    /// # Errors
    ///
    /// [`HostValueError::TextTooLong`] or [`HostValueError::TextNotPrintable`] for the first
    /// text that fails a check, in argument order.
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

    /// The operating system's name, as the host wrote it.
    pub fn os_name(&self) -> &str {
        &self.os_name
    }

    /// The operating system's version as people read it (a release name or number).
    pub fn os_version(&self) -> &str {
        &self.os_version
    }

    /// The operating system's version as one number that grows with each release (on Android
    /// the API level); 0 when the host has none.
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

/// The app's version, as its package declares it: a name people read and a build number.
/// `Debug` prints the name's length and the build number.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppVersion {
    name: String,
    build: u64,
}

impl AppVersion {
    /// The version `name` (checked as a device text) with build number `build`.
    ///
    /// # Errors
    ///
    /// [`HostValueError::TextTooLong`] past [`MAX_DEVICE_TEXT_BYTES`];
    /// [`HostValueError::TextNotPrintable`] when it holds a control character.
    pub fn new(name: impl Into<String>, build: u64) -> Result<AppVersion, HostValueError> {
        Ok(AppVersion {
            name: checked_text(name.into())?,
            build,
        })
    }

    /// The version's name ("1.2.3"); empty when the host has none.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The build number, which grows with each release of the app.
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

/// What the host hands the app at start, before its root view is built
/// ([`App::with_host_values`](crate::App::with_host_values)). Each part is absent unless the
/// host set it, and an absent part reads `None`. A host that refused a part (a relative folder,
/// a text past its limit) leaves that part out.
///
/// The struct is `#[non_exhaustive]`: build it with [`HostValues::new`] and the `with_`
/// methods.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostValues {
    folders: Option<AppFolders>,
    device: Option<DeviceInfo>,
    app_version: Option<AppVersion>,
    locale: Option<Locale>,
    system_accent: Option<SystemAccent>,
}

impl HostValues {
    /// No values: every reader answers `None`.
    pub const fn new() -> HostValues {
        HostValues {
            folders: None,
            device: None,
            app_version: None,
            locale: None,
            system_accent: None,
        }
    }

    /// These values with the app's folders, replacing any set before.
    #[must_use]
    pub fn with_folders(mut self, folders: AppFolders) -> HostValues {
        self.folders = Some(folders);
        self
    }

    /// These values with the device's values, replacing any set before.
    #[must_use]
    pub fn with_device(mut self, device: DeviceInfo) -> HostValues {
        self.device = Some(device);
        self
    }

    /// These values with the app's version, replacing any set before.
    #[must_use]
    pub fn with_app_version(mut self, version: AppVersion) -> HostValues {
        self.app_version = Some(version);
        self
    }

    /// These values with the device's locale, replacing any set before: the start value of
    /// [`Env::locale`](crate::Env::locale), which holds [`Locale::UNDETERMINED`] without it.
    #[must_use]
    pub fn with_locale(mut self, locale: Locale) -> HostValues {
        self.locale = Some(locale);
        self
    }

    /// These values with the platform's accent colour, replacing any set before: the start
    /// value of [`Env::system_accent`](crate::Env::system_accent). An accent with either alpha
    /// below 255 is refused and leaves no accent, as
    /// [`App::set_system_accent`](crate::App::set_system_accent) refuses it.
    #[must_use]
    pub fn with_system_accent(mut self, accent: SystemAccent) -> HostValues {
        self.system_accent = SystemAccent::opaque(Some(accent));
        self
    }

    /// The app's folders these values give, `None` when they hold none. For a host that looks for
    /// the folders only when the app's own code named none.
    pub fn folders(&self) -> Option<&AppFolders> {
        self.folders.as_ref()
    }

    /// The start value of [`Env::locale`](crate::Env::locale) these values give, `None` when
    /// they hold none (the app then starts at [`Locale::UNDETERMINED`]). For a host that keeps
    /// the last value it passed on, so its first change check compares with the start.
    pub fn locale(&self) -> Option<Locale> {
        self.locale
    }

    /// The start value of [`Env::system_accent`](crate::Env::system_accent) these values give,
    /// `None` when they hold none. For a host that keeps the last value it passed on.
    pub fn system_accent(&self) -> Option<SystemAccent> {
        self.system_accent
    }
}

/// The current app's host values, kept in its runtime from before its root's build.
#[derive(Default)]
struct StoredHostValues(RefCell<HostValues>);

/// Keeps `values` as the current app's host values.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn store(values: HostValues) {
    let stored = extension::<StoredHostValues>();
    let old = stored.0.replace(values);
    drop(old);
}

/// A clone of what `part` picks from the current app's host values.
fn read<T: Clone>(part: impl FnOnce(&HostValues) -> &Option<T>) -> Option<T> {
    let stored = extension::<StoredHostValues>();
    let values = stored.0.borrow();
    part(&values).clone()
}

/// The locale the host gave at start, for [`Env::locale`](crate::Env::locale)'s start value.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn start_locale() -> Option<Locale> {
    read(|values| &values.locale)
}

/// The accent the host gave at start, for
/// [`Env::system_accent`](crate::Env::system_accent)'s start value.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn start_system_accent() -> Option<SystemAccent> {
    read(|values| &values.system_accent)
}

/// The app's folders, as the host gave them at start, or `None` when it gave none (a host that
/// sets no values, a test app built without them, or a set the host refused).
///
/// Call it on the UI thread inside the app's runtime: in the root's build, a handler, an
/// effect. Each call clones three paths, so it is not for a per-frame path: read it once and
/// keep the clone. A worker thread gets a clone, since [`AppFolders`] is `Send`.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn app_folders() -> Option<AppFolders> {
    read(|values| &values.folders)
}

/// The device the app runs on, as the host read it at start, or `None` when the host gave
/// none.
///
/// Call it on the UI thread inside the app's runtime, the root's build included. Each call
/// clones four texts, so it is not for a per-frame path.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn device_info() -> Option<DeviceInfo> {
    read(|values| &values.device)
}

/// The app's version, as the host read it at start, or `None` when the host gave none.
///
/// Call it on the UI thread inside the app's runtime, the root's build included. Each call
/// clones the version's name, so it is not for a per-frame path.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn app_version() -> Option<AppVersion> {
    read(|values| &values.app_version)
}

#[cfg(test)]
mod tests;
