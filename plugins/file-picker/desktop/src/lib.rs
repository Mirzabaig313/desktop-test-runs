//! The file picker plugin's platform half for desktop systems: on Linux the desktop portal's own
//! file dialog (`org.freedesktop.portal.FileChooser`, over the session bus), on Windows the common
//! item dialog (`IFileOpenDialog`), and a read of the one file the user picks. The twin of the
//! Kotlin class `FilePickerPlugin`, on the same channel and wire.
//!
//! An app registers one [`FilePickerHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_file_picker`, which asks:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_file_picker_desktop::FilePickerHalf;
//!     AppConfig::new(root).platform_half(FilePickerHalf::new())
//! });
//! ```
//!
//! What the half does on Linux:
//!
//! - **The dialog** runs in the portal's process, not in the app's. It is not attached to the
//!   app's window, which stays usable while it shows. Its title is `Open File`, in English.
//! - **The types** go to the portal as one filter, named by the types themselves. With `*/*`, or
//!   no type, there is no filter. The filter helps the user and binds nobody: the type the reply
//!   carries says what came.
//! - **A cancel** asks the portal to close the dialog.
//! - **The read** is in place. Only a regular file is read, checked after it is open, so a folder,
//!   a pipe or a device is refused at once, whatever took the file's place since the pick. No copy
//!   is written.
//! - **The file's type** comes from its name through the system's list,
//!   `/usr/share/mime/globs2`; a name that is not in it, or that several types claim, is
//!   `application/octet-stream`.
//!
//! What the half does on Windows:
//!
//! - **The dialog** runs in the app's process, on the pick's thread, over the app's window, which
//!   takes no input until the dialog closes: Linux leaves the app usable, Windows does not. The
//!   shell extensions the user installed load into the process with it. Its title is Windows' own,
//!   in the user's language.
//! - **The types** become the extensions that the registry has for them, as one filter named by
//!   the types. With `*/*`, no type, or a type the registry has no extension for, every file is
//!   offered. As on Linux, the filter binds nobody.
//! - **A cancel leaves the dialog** until the user closes it, and other picks are answered
//!   `ErrorCode::Busy` meanwhile. What the user picks in it reaches nobody and is not opened.
//! - **The read** is in place. Only a regular file on a drive or a network share is read, checked
//!   by its handle. A file that is only in the cloud is fetched by the read; one over the cap is
//!   refused before.
//! - **The file's type** is the one the registry has for its extension, else
//!   `application/octet-stream`.
//!
//! With no session bus or no portal on Linux, or on a Windows without the dialog, a pick is
//! answered `PluginError::Missing`. The user has no deadline. On Linux the portal has 25 s to show the
//! dialog, which can start it, and 2,000 ms for every other step. A portal that refuses, leaves the
//! bus or answers with anything but one local file is `ErrorCode::Unreadable`; so is a dialog on
//! Windows that fails. A dialog that ended with no file reads as closed, however it ended.
//!
//! On Linux the half trusts the program that has the portal's name on the session bus: it can name
//! any file that the app can read.
//!
//! The half does not end a read that stalls in the kernel (a network folder that went away): it
//! answers other picks `ErrorCode::Busy` until the system gives that read up.
//!
//! The half sends nothing anywhere, writes no copy of the file and logs nothing. The bytes are
//! read once, into the reply's own buffer; this crate's copies of the path and the name are wiped.
//! The portal's message as `zbus` holds it, the path as `std` hands it to Linux, and what the
//! dialog keeps in the app's process on Windows cannot be.
//!
//! **What Windows itself keeps of a pick,** which the half cannot turn off:
//!
//! - The path of the picked file, in the user's registry, in the list of files chosen in file
//!   dialogs (`OpenSavePidlMRU`), as people who examine Windows describe it. The half sets
//!   `FOS_DONTADDTORECENT`, which Microsoft promises to keep the file out of the recent documents;
//!   whether it keeps it out of that list too is not known. An app that picks a secret file tells
//!   its user.
//! - The dialog's state for the program's next one, such as its last folder.
//! - A file from the web: Windows downloads an address typed as the file's name, and stores the
//!   file before the half sees its path. The half reads that copy and does not remove it.
//!
//! On every other system the crate builds, and its half answers every call as with no half.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the calls to Windows: COM, the file dialog, the registry and the file's handle"
)]
mod dialog;
#[cfg(any(test, target_os = "windows"))]
mod filter;
mod half;
#[cfg(any(test, target_os = "linux"))]
mod mime;
#[cfg(any(test, target_os = "windows"))]
mod owner_rule;
#[cfg(any(test, target_os = "linux"))]
mod picked_path;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(any(test, target_os = "windows"))]
mod shell_source;
#[cfg(any(test, target_os = "windows"))]
mod wide_path;

pub use half::FilePickerHalf;

#[cfg(test)]
mod tests;
