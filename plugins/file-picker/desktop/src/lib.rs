//! The file picker plugin's platform half for desktop systems. It shows the desktop portal's file
//! dialog on Linux (`org.freedesktop.portal.FileChooser`, over the session bus) and the common item
//! dialog on Windows (`IFileOpenDialog`), and reads the one file the user picks.
//!
//! Register one [`FilePickerHalf`] in the `app!` line, beside the Rust half
//! `framebind_plugin_file_picker`:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_file_picker_desktop::FilePickerHalf;
//!     AppConfig::new(root).platform_half(FilePickerHalf::new())
//! });
//! ```
//!
//! # Linux
//!
//! - **The dialog** runs in the portal's process. It is not attached to the app's window, which
//!   stays usable while it shows. Its title is `Open File`, in English.
//! - **The types** go to the portal as one filter, named by the types themselves. With `*/*`, or no
//!   type, there is no filter. The filter is a help for the user and no check: look at the type the
//!   reply carries.
//! - **A cancel** asks the portal to close the dialog.
//! - **The read** is in place. Only a regular file is read, checked after it is open, so a folder,
//!   a pipe or a device is refused at once. No copy is written.
//! - **The file's type** comes from its name through the system's list, `/usr/share/mime/globs2`. A
//!   name that is not in it, or that several types claim, is `application/octet-stream`.
//! - **The portal** has 25 s to show the dialog and 2,000 ms for every other step. The user has no
//!   deadline. A portal that refuses, leaves the bus or answers with anything but one local file is
//!   `ErrorCode::Unreadable`.
//!
//! The half trusts the program that owns the portal's name on the session bus: it can name any file
//! that the app can read.
//!
//! # Windows
//!
//! - **The dialog** runs in the app's process, over the app's window, which takes no input until
//!   the dialog closes. The shell extensions the user installed load into the process with it. Its
//!   title is Windows' own, in the user's language.
//! - **The types** become the extensions that the registry has for them, as one filter named by the
//!   types. With `*/*`, no type, or a type the registry has no extension for, every file is
//!   offered. As on Linux, the filter is no check.
//! - **A cancel leaves the dialog open** until the user closes it, and other picks are answered
//!   `ErrorCode::Busy` meanwhile. What the user picks in it is not opened.
//! - **The read** is in place. Only a regular file on a drive or a network share is read, checked
//!   by its handle. A file that is only in the cloud is fetched by the read. One over the cap is
//!   refused before that.
//! - **The file's type** is the one the registry has for its extension, else
//!   `application/octet-stream`.
//! - **A dialog that fails** is `ErrorCode::Unreadable`.
//!
//! Windows itself keeps some of a pick, which the half cannot turn off:
//!
//! - The path of the picked file, in the user's registry, in the list of files chosen in file
//!   dialogs (`OpenSavePidlMRU`). The half sets `FOS_DONTADDTORECENT`, which keeps the file out of
//!   the recent documents. Whether it keeps it out of that list too is not known. An app that picks
//!   a secret file should tell its user.
//! - The dialog's state for the program's next one, such as its last folder.
//! - A file from the web: Windows downloads an address typed as the file's name, and stores the
//!   file before the half sees its path. The half reads that copy and does not remove it.
//!
//! # On both
//!
//! With no session bus or no portal on Linux, or no dialog on Windows, a pick is answered
//! `PluginError::Missing`. A dialog that ended with no file reads as closed, however it ended.
//!
//! A cancel cannot end a read that stalls in the kernel, as on a network folder that went away.
//! Other picks are answered `ErrorCode::Busy` until the system gives up.
//!
//! The half sends nothing anywhere, writes no copy of the file and logs nothing. The bytes are read
//! once, into the reply's own buffer, and this crate's copies of the path and the name are wiped.
//! The portal's message as `zbus` holds it, the path as `std` hands it to Linux, and what the
//! dialog keeps in the app's process on Windows cannot be wiped.
//!
//! On other systems the crate builds, and its half answers every call as with no half.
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
#[cfg(all(fuzzing, target_os = "linux"))]
#[doc(hidden)]
pub use portal::fuzz_entry;

#[cfg(test)]
mod tests;
