//! The file picker plugin's platform half for iPhone, Mac Catalyst and macOS. It shows the system's
//! own picker (`UIDocumentPickerViewController`, or `NSOpenPanel` on a native Mac) and reads the
//! one file the user picks.
//!
//! Register one [`FilePickerHalf`] in the `app!` line, beside the Rust half
//! `framebind_plugin_file_picker`:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_file_picker_apple::FilePickerHalf;
//!     AppConfig::new(root).platform_half(FilePickerHalf::new())
//! });
//! ```
//!
//! The app has to link UniformTypeIdentifiers itself. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`. A sandboxed Mac app also needs Apple's entitlement to read
//! files the user selects, which Framebind does not set.
//!
//! - **The picker** is a sheet over the window in use. A Mac app with no key or main window, as
//!   while another app is in front, gets the panel as a window of its own. An iPhone app with no
//!   window in the foreground is answered `ErrorCode::Unreadable`. A pick waits at most two seconds
//!   for an earlier picker to leave the screen, and is then answered `Unreadable` too.
//! - **The types** become uniform types: an exact one by the system's table, and `image/*`,
//!   `audio/*`, `video/*` and `text/*` as the system's image, audio, movie and text types. When the
//!   system does not know one of them, the picker offers every file. The types are a help for the
//!   user and no check: the app checks the type of the `PickedFile` itself.
//! - **A cancel** closes the picker and answers at once.
//! - **The read** is in place, inside a coordinated read, which first fetches a file that is only
//!   in the cloud. A file whose size is over the cap is refused before that. Anything but a regular
//!   file is refused. No copy is written and no bookmark is kept.
//!
//! A cancel ends the wait for a file provider or for another app that writes the file. It cannot
//! end a read of an open file that stalls in the kernel, as on a network volume that went away:
//! other picks are answered `ErrorCode::Busy` until the system gives up. The same holds when
//! someone puts a pipe in the file's place just after the half checked it.
//!
//! Nothing leaves the app and nothing is logged. The bytes are read once, into the reply's own
//! buffer, and this crate's copies of the name and the type are wiped. The strings and URLs that
//! Foundation holds, and the path as `std` hands it to the system, cannot be wiped.
//!
//! On other systems the crate builds, and its half answers every call as with no half.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod half;
mod outcome;
#[cfg(target_vendor = "apple")]
#[expect(
    unsafe_code,
    reason = "the system's picker, its uniform types and the coordinated read; the crate's only unsafe code"
)]
mod picker;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only Apple's main thread has pickers to order")
)]
mod presenter;
mod source;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only Apple's picker asks for the kinds")
)]
mod types;

pub use half::FilePickerHalf;

#[cfg(test)]
mod tests;
