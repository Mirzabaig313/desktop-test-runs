//! The file picker plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): the
//! system's own picker, `UIDocumentPickerViewController` on an iPhone and Mac Catalyst and
//! `NSOpenPanel` on a native Mac, and a coordinated read of the one file the user picks. The twin
//! of the Kotlin class `FilePickerPlugin`, on the same channel and wire.
//!
//! An app registers one [`FilePickerHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_file_picker`, which asks:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_file_picker_apple::FilePickerHalf;
//!     AppConfig::new(root).platform_half(FilePickerHalf::new())
//! });
//! ```
//!
//! The app links UniformTypeIdentifiers itself: a static library's own link line does not reach
//! the `swiftc` link of an Apple app. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`. A sandboxed Mac app also needs Apple's entitlement for
//! files the user selects, read only; Framebind sets no entitlement.
//!
//! What the half does on Apple systems:
//!
//! - **The picker** shows over the window in use: a sheet from the top view controller of the
//!   foreground scene's key window, or a sheet on the Mac's key window, else its main window. A Mac
//!   app that has neither, as while another app is in front, gets the panel as a window of its
//!   own; an iPhone app with no window in the foreground is answered `ErrorCode::Unreadable`. A
//!   pick waits for an earlier picker to leave the screen, at most two seconds, and is then
//!   answered `Unreadable` too.
//! - **The types** become uniform types: an exact one by the system's table, and `image/*`,
//!   `audio/*`, `video/*` and `text/*` as the system's image, audio, movie and text types. When the
//!   system does not know one of them, the picker offers every file, so that no file the app asked
//!   for is grey. The types help the user and are no check: an app checks the type of the
//!   `PickedFile` itself.
//! - **A cancel** closes the picker and answers at once.
//! - **The read** is in place, under the URL's security scope, inside a coordinated read, which
//!   first fetches a file that is only in the cloud. A file whose size is over the cap is refused
//!   before that. No copy is written and no bookmark is kept. A
//!   folder, a package or anything else that is not a regular file is refused.
//!
//! A cancel ends the wait for a file provider or for another app that writes the file. A read of
//! an open file that stalls in the kernel (a network volume that went away) cannot be ended: the
//! half answers other picks `ErrorCode::Busy` until the system gives that read up. The same holds
//! when somebody who can write in the user's folder puts a pipe in the file's place in the moment
//! after the half looked at it: the system's own coordinator then waits for the pipe.
//!
//! Nothing leaves the app and nothing is logged. The bytes are read once, into the reply's own
//! buffer; this crate's copies of the name and the type are wiped. The strings and URLs that
//! Foundation holds, and the path as `std` hands it to the system, cannot be.
//!
//! Off Apple systems the crate builds, and its half answers every call as with no half; its
//! tests, with a fake picker, run on every host.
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
