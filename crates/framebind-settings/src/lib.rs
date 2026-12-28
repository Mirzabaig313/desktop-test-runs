//! Small app settings (a theme, a switch, the last tab) in one plain file, saved in the background.
//!
//! **Never put a password, a key, a token or any other secret in them.** Everyone who can read the
//! app's folder can read the file, and the crate cannot tell a password from a colour.
//!
//! ```no_run
//! use framebind_core::{BuildCx, Rgba, TextStyle, View};
//! use framebind_settings::{Settings, SettingsError};
//!
//! fn root() -> impl View {
//!     // In the root's build: the first screen already has the user's choice.
//!     let settings = match Settings::open("app") {
//!         // The file is damaged: start again. It stays as it is until the first save.
//!         Err(SettingsError::Corrupt) => Settings::open_empty("app"),
//!         opened => opened,
//!     };
//!     let dark = settings.ok().and_then(|s| s.bool("dark")).unwrap_or(false);
//!     move |cx: &mut BuildCx| {
//!         let theme = if dark { "Dark" } else { "Light" };
//!         cx.text(move || theme.to_owned(), || (TextStyle::new(16.0), Rgba(0, 0, 0, 255)))
//!     }
//! }
//! ```
//!
//! # Opening
//!
//! [`Settings::open`] reads `framebind-settings/<name>.settings` in the app's
//! [`no_backup`](framebind_core::AppFolders::no_backup) folder on the calling thread. The file is
//! at most [`MAX_SETTINGS_FILE_BYTES`], small enough to read in the root's build.
//! Where the host gives the app no folders, as on an iPhone and a Mac, it returns
//! [`SettingsError::NoFolders`]. [`Settings::open_in`] takes any folder and runs on any thread.
//!
//! A save makes a missing folder, **except on an iPhone**. `std::fs::create_dir` also reads a
//! file's status, which Apple accepts only from an app that declares a reason. Without the folder a
//! save fails with [`SettingsError::Io`].
//!
//! Every open of a file in one process shares one state, as clones do. An Android activity that is
//! recreated during a save sees the change being saved. Two processes have separate states, and the
//! last save wins.
//!
//! # Damaged files
//!
//! A damaged file is refused whole and stays on disk. [`Settings::open_empty`] starts with no
//! settings, and its first save replaces the file. On [`SettingsError::UnknownVersion`] a newer
//! version of the app wrote the file, so an app may prefer to run without saving.
//!
//! # Saving
//!
//! A change is made in memory at once. A thread named `framebind-settings`, at most one for each
//! file, writes the file and ends when nothing is left to save. Changes made during a write go out
//! together in the next one. Set a slider's value when the drag ends, not at every step.
//!
//! A save writes a new file, syncs it and renames it over the old one. A killed process leaves the
//! old file or the new one, whole. On a file system that cannot sync, such as a network home on a
//! Mac, the save goes on without the sync.
//!
//! A failed save is tried again after 100 ms and after 500 ms with the newest settings. If the last
//! try fails, the changes stay in memory, [`Settings::last_error`] gives the error, and the next
//! change or [`Settings::flush`] starts over.
//!
//! **A change made while the app closes can be lost.** The app does not wait for a save when it
//! ends. For a change that must not be lost, call [`Settings::flush`] on a worker thread right
//! after it, or in a `spawn` job started by `framebind_core::on_window_close`.
//!
//! # Who can read the file
//!
//! On Unix systems a new folder has mode 0700 and the file 0600. A folder that is a symbolic link
//! or belongs to another user is refused with [`SettingsError::FolderRefused`] (on an iPhone the
//! owner is not checked). An existing folder keeps its mode, even one that lets others in. On
//! Windows the folder inherits its access list.
//!
//! The folder is checked first and used afterwards, so the check holds only where no other user can
//! change the folder above it. Nothing is encrypted.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod folder;
mod format;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
mod names;
mod settings;
#[cfg(test)]
mod test_support;

pub use error::SettingsError;
pub use format::{MAX_SETTING_TEXT_BYTES, MAX_SETTINGS, MAX_SETTINGS_FILE_BYTES};
pub use names::MAX_SETTING_KEY_BYTES;
pub use settings::Settings;
