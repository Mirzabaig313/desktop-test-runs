//! Never put a password, a key, a token or any other secret in these settings: the file is plain
//! to everyone who can read the app's folder.
//!
//! The crate keeps an app's small settings (a theme, a switch, the last tab) in one file and saves
//! it in the background. It cannot tell a password from a colour, so the rule above is the app's to
//! keep.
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
//! [`no_backup`](framebind_core::AppFolders::no_backup) folder, on the calling thread. The read is
//! at most [`MAX_SETTINGS_FILE_BYTES`], so the root's build can make it. Where the host gives the
//! app no folders it answers [`SettingsError::NoFolders`]. [`Settings::open_in`] takes any folder
//! and any thread. A save makes the folder when it is missing, but **on an iPhone the folder has to be
//! there**: what makes one in Rust's standard library also asks for a file's status, and an iPhone
//! app with that call needs a reason from Apple's list. Without the folder a save is
//! [`SettingsError::Io`].
//!
//! Every open of one file in a process shares one state, and so does every clone. So an app that is
//! made again while an old save runs (Android recreates an activity) sees the change that is being
//! saved. Two processes each have a state of their own, and the last one that saves wins.
//!
//! # Damaged files
//!
//! A file is read whole or refused whole, and a refusal changes nothing on disk: the file stays as
//! it is. The app decides. [`Settings::open_empty`] starts with no settings, and its first save
//! replaces the old file. [`SettingsError::UnknownVersion`] means that a newer version of the app
//! wrote the file: there an app may prefer to go on without saving.
//!
//! # Saving
//!
//! A change is made in memory at once, and the thread `framebind-settings` writes the file. There
//! is at most one such thread for each file. It ends when nothing is left to save, so none
//! runs at rest. Changes made while it writes are saved together by its next write. A slider that
//! changes a setting at every step writes the file again and again, so set the value when the drag
//! ends.
//!
//! A save writes a new file, syncs it and renames it over the old one. A process that is killed at
//! any moment leaves the old file or the new one, whole. This holds as far as the file system can
//! sync: some, such as a Mac's network home, cannot, and the save goes on without it.
//!
//! A save that fails is tried again after 100 ms and after 500 ms, each time with the newest
//! settings. When the last try fails too, the changes stay in memory: [`Settings::last_error`] says
//! so, and the next change or [`Settings::flush`] starts over.
//!
//! **Known gap: a change made while the app closes can be lost, and no call prevents it.** The end
//! of the app does not wait for a save, [`Settings::flush`] may not run on the UI thread, and the
//! app hears of no moment before its end at which a worker thread still has time. A save that runs
//! goes on while the process lives. For a change that must not be lost, call [`Settings::flush`] on
//! a worker thread when the change is made.
//!
//! # Who can read the file
//!
//! On Unix systems a new folder is for its owner only (mode 0700), and so is the file (0600). A
//! folder that is a symbolic link or that belongs to another user is refused with
//! [`SettingsError::FolderRefused`]. On Windows the folder's access list is the one it inherits.
//! A folder that exists keeps its mode, also one that lets others in. The check of the folder and
//! its use are two steps, so the check holds only where no other user can change the folder above.
//! Nothing is encrypted and nothing is logged.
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
