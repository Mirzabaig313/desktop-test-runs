mod opened;
mod saver;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, ThreadId};

use framebind_core::app_folders;

use crate::SettingsError;
use crate::folder::SettingsFile;
use crate::format::Value;
use crate::names::is_key;
use opened::{Found, Loaded};
use saver::Shared;

/// The folder of [`Settings::open`] in the app's `no_backup` folder.
const FOLDER: &str = "framebind-settings";

const FLUSH_ON_THE_UI_THREAD: &str = "Settings::flush called on the UI thread; use a worker thread";

const BAD_KEY_IN_A_READ: &str = "a setting is read under a key that no setting can have";

/// An app's small settings, kept in one plain file. **Never put a secret in them.**
///
/// A key and the name of the file are 1 to [`MAX_SETTING_KEY_BYTES`](crate::MAX_SETTING_KEY_BYTES)
/// characters of `a` to `z`, `0` to `9`, `.`, `_` and `-`, not starting with a dot. A read returns
/// `None` for a missing key and for a value of another type. Reading an invalid key panics in a
/// debug build and returns `None` in a release build.
///
/// A change is made in memory at once and saved in the background (see the [crate
/// docs](crate#saving)). Setting an equal value saves nothing.
///
/// Clones and other opens of the same file in this process share one state, on any thread. Reads
/// are not reactive: for a view that follows a setting, keep the value in a signal and write both.
/// `Debug` prints counts only.
#[derive(Clone)]
pub struct Settings {
    shared: Arc<Shared>,
    /// The thread of the app's runtime, where a flush must not run. `None` for `open_in`, which
    /// cannot know it.
    ui_thread: Option<ThreadId>,
}

impl Settings {
    /// Reads the settings `name` from the app's own folder,
    /// `no_backup()/framebind-settings/<name>.settings`. Call it on the UI thread, inside the app's
    /// runtime; the root's build is a good place.
    ///
    /// Without a file the settings are empty. When the file is already open in this process, this
    /// returns another handle to the same settings and reads nothing.
    ///
    /// # Errors
    ///
    /// [`SettingsError::NoFolders`] when the host gave the app no folders,
    /// [`SettingsError::BadName`], [`SettingsError::FolderRefused`], [`SettingsError::Io`],
    /// [`SettingsError::Corrupt`] and [`SettingsError::UnknownVersion`]. The file stays as it is.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn open(name: &str) -> Result<Settings, SettingsError> {
        Settings::read(app_file(name)?, Some(thread::current().id()))
    }

    /// As [`open`](Self::open), but starts empty without reading the file: for an app that starts
    /// again after its file was refused.
    ///
    /// The first change or [`flush`](Self::flush) replaces the file. When the file is already open
    /// in this process, this returns another handle to those settings and [clears](Self::clear)
    /// them.
    ///
    /// # Errors
    ///
    /// [`SettingsError::NoFolders`], [`SettingsError::BadName`],
    /// [`SettingsError::FolderRefused`] and [`SettingsError::Io`].
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn open_empty(name: &str) -> Result<Settings, SettingsError> {
        Settings::empty(app_file(name)?, Some(thread::current().id()))
    }

    /// Reads `<name>.settings` in `folder`, on any thread. The first save makes a missing folder,
    /// except on an iPhone.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open), without [`SettingsError::NoFolders`].
    pub fn open_in(folder: &Path, name: &str) -> Result<Settings, SettingsError> {
        Settings::read(SettingsFile::new(folder, name)?, None)
    }

    /// As [`open_empty`](Self::open_empty), for `<name>.settings` in `folder` and on any thread.
    ///
    /// # Errors
    ///
    /// As [`open_empty`](Self::open_empty), without [`SettingsError::NoFolders`].
    pub fn open_empty_in(folder: &Path, name: &str) -> Result<Settings, SettingsError> {
        Settings::empty(SettingsFile::new(folder, name)?, None)
    }

    fn read(file: SettingsFile, ui_thread: Option<ThreadId>) -> Result<Settings, SettingsError> {
        file.check()?;
        let found = opened::open(file, |file| {
            file.remove_old_temporaries();
            file.read().map(Loaded::Saved)
        })?;
        let (Found::Live(shared) | Found::New(shared)) = found;
        Ok(Settings { shared, ui_thread })
    }

    fn empty(file: SettingsFile, ui_thread: Option<ThreadId>) -> Result<Settings, SettingsError> {
        file.check()?;
        let found = opened::open(file, |file| {
            file.remove_old_temporaries();
            Ok(Loaded::Unsaved)
        })?;
        Ok(match found {
            Found::New(shared) => Settings { shared, ui_thread },
            Found::Live(shared) => {
                let settings = Settings { shared, ui_thread };
                settings.clear();
                settings
            }
        })
    }

    fn get<T>(&self, key: &str, read: fn(&Value) -> Option<T>) -> Option<T> {
        debug_assert!(is_key(key), "{BAD_KEY_IN_A_READ}");
        self.shared.value(key, read)
    }

    /// The switch `key`.
    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key, |value| match value {
            Value::Bool(on) => Some(*on),
            _ => None,
        })
    }

    /// The whole number `key`.
    pub fn i64(&self, key: &str) -> Option<i64> {
        self.get(key, |value| match value {
            Value::I64(number) => Some(*number),
            _ => None,
        })
    }

    /// The number `key`, which is finite.
    pub fn f64(&self, key: &str) -> Option<f64> {
        self.get(key, |value| match value {
            Value::F64(number) => Some(*number),
            _ => None,
        })
    }

    /// The text `key`, copied.
    pub fn text(&self, key: &str) -> Option<String> {
        self.get(key, |value| match value {
            Value::Text(text) => Some(text.clone()),
            _ => None,
        })
    }

    /// Sets the switch `key`, replacing a value of any type.
    ///
    /// # Errors
    ///
    /// [`SettingsError::BadKey`] and [`SettingsError::Full`]. The settings stay as they were.
    pub fn set_bool(&self, key: &str, on: bool) -> Result<(), SettingsError> {
        self.set(key, Value::Bool(on))
    }

    /// Sets the whole number `key`, replacing a value of any type.
    ///
    /// # Errors
    ///
    /// As [`set_bool`](Self::set_bool).
    pub fn set_i64(&self, key: &str, number: i64) -> Result<(), SettingsError> {
        self.set(key, Value::I64(number))
    }

    /// Sets the number `key`, replacing a value of any type.
    ///
    /// # Errors
    ///
    /// As [`set_bool`](Self::set_bool), and [`SettingsError::NotFinite`].
    pub fn set_f64(&self, key: &str, number: f64) -> Result<(), SettingsError> {
        self.set(key, Value::F64(number))
    }

    /// Sets the text `key`, replacing a value of any type. Never a secret: the file is plain.
    ///
    /// # Errors
    ///
    /// As [`set_bool`](Self::set_bool), and [`SettingsError::TooLarge`] for a text of more than
    /// [`MAX_SETTING_TEXT_BYTES`](crate::MAX_SETTING_TEXT_BYTES).
    pub fn set_text(&self, key: &str, text: &str) -> Result<(), SettingsError> {
        self.set(key, Value::Text(text.to_owned()))
    }

    /// Removes the setting `key`. Removing a missing one changes nothing.
    ///
    /// # Errors
    ///
    /// [`SettingsError::BadKey`].
    pub fn remove(&self, key: &str) -> Result<(), SettingsError> {
        self.shared.change(|entries| entries.remove(key))
    }

    /// Removes every setting.
    pub fn clear(&self) {
        // `Entries::clear` cannot fail.
        let _ = self.shared.change(|entries| Ok(entries.clear()));
    }

    fn set(&self, key: &str, value: Value) -> Result<(), SettingsError> {
        self.shared.change(|entries| entries.set(key, value))
    }

    /// Waits until every change made before the call is on disk, or until the last try to save them
    /// failed. Call it on a worker thread. With nothing to save it returns at once.
    ///
    /// # Errors
    ///
    /// [`SettingsError::Io`] or [`SettingsError::FolderRefused`]. The changes stay in memory.
    ///
    /// # Panics
    ///
    /// In a debug build, on the UI thread: the thread that called [`open`](Self::open) or
    /// [`open_empty`](Self::open_empty) for this handle or the one it was cloned from. A handle
    /// from [`open_in`](Self::open_in) or [`open_empty_in`](Self::open_empty_in) has no such check,
    /// and a flush of it on the UI thread blocks the app.
    pub fn flush(&self) -> Result<(), SettingsError> {
        debug_assert!(
            self.ui_thread != Some(thread::current().id()),
            "{FLUSH_ON_THE_UI_THREAD}"
        );
        self.shared.flush()
    }

    /// Why the last try to save failed, or `None` when it did not. The unsaved changes are still in
    /// memory, and the saver tries twice more. After that the next change or [`flush`](Self::flush)
    /// tries again.
    pub fn last_error(&self) -> Option<SettingsError> {
        self.shared.last_error()
    }
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (entries, unsaved) = self.shared.counts();
        f.debug_struct("Settings")
            .field("entries", &entries)
            .field("unsaved_changes", &unsaved)
            .finish()
    }
}

fn app_file(name: &str) -> Result<SettingsFile, SettingsError> {
    let folders = app_folders().ok_or(SettingsError::NoFolders)?;
    SettingsFile::new(&folders.no_backup().join(FOLDER), name)
}
