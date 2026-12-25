//! The coordinated read of a picked file, in place, on the pick's own thread.

use std::cell::Cell;
use std::ffi::{CStr, OsStr};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::ptr::NonNull;

use block2::StackBlock;
use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::MAX_PICKED_FILE_BYTES;
use framebind_plugin_file_picker::platform::{ErrorCode, ItemReader, PickCancel, PickReply};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSFileCoordinator, NSFileCoordinatorReadingOptions, NSNumber, NSURL, NSURLContentTypeKey,
    NSURLFileSizeKey, NSURLIsRegularFileKey, NSURLResourceKey,
};

use super::content_type::UTType;
use super::{guarded, text_of};
use crate::source::PickedFile;

/// `O_NONBLOCK` (`sys/fcntl.h:113`). It changes nothing for a regular file; opening a pipe
/// that took a file's place does not wait for a writer.
const O_NONBLOCK: i32 = 0x0000_0004;
/// `O_NOFOLLOW` (`sys/fcntl.h:123`): the coordinator resolved the URL, so a link at its end was put
/// there since.
const O_NOFOLLOW: i32 = 0x0000_0100;

/// The cap on a file's bytes, as a size is given.
const MAX_REPORTED_BYTES: u64 = MAX_PICKED_FILE_BYTES as u64;

/// The file at a URL the system's picker gave.
pub(super) struct UrlFile {
    /// The picker's own object: the right to read the file outside the app's sandbox goes with it.
    url: Retained<NSURL>,
}

impl UrlFile {
    pub(super) fn new(url: Retained<NSURL>) -> UrlFile {
        UrlFile { url }
    }
}

impl PickedFile for UrlFile {
    /// Reads the file inside a coordinated read, which runs its block on this thread and first
    /// waits for a writer in another app and for a file provider to fetch the file
    /// (`Foundation/NSFileCoordinator.h:241-250`). The cancel ends that wait.
    fn read(
        self: Box<Self>,
        reader: &ItemReader<'_>,
        cancel: &PickCancel,
    ) -> Result<PickReply, PluginError> {
        autoreleasepool(|_| {
            if !self.url.isFileURL() {
                return Err(unreadable());
            }
            let _scope = SecurityScope::enter(&self.url);
            // Before the coordinator, which first fetches a file that is only in the cloud and
            // then opens it: a pipe would hold it, with no cancel, until somebody writes to it.
            if let Some(target) = self.url.URLByResolvingSymlinksInPath() {
                check_before_fetch(&target)?;
            }
            let coordinator = NSFileCoordinator::new();
            let canceller = Canceller(coordinator.clone());
            cancel.on_cancel(move || canceller.cancel());
            let answer = Cell::new(None);
            let accessor = StackBlock::new(|url: NonNull<NSURL>| {
                // SAFETY: the coordinator hands the block a URL that lives until it returns.
                let url = unsafe { url.as_ref() };
                answer.set(guarded(|| read_at(url, &self.url, reader)));
            });
            // `WithoutChanges`: other apps are not asked to save the file first. The link of a
            // symbolic link is followed here, so the values below are the file's.
            let options = NSFileCoordinatorReadingOptions::WithoutChanges
                | NSFileCoordinatorReadingOptions::ResolvesSymbolicLink;
            coordinator.coordinateReadingItemAtURL_options_error_byAccessor(
                &self.url, options, None, &accessor,
            );
            // Not set: the coordinated read failed or was cancelled, and its block never ran.
            answer.take().unwrap_or_else(|| Err(unreadable()))
        })
    }
}

/// Hands the file at `url` to `reader`, with the name of the URL the user picked.
fn read_at(url: &NSURL, picked: &NSURL, reader: &ItemReader<'_>) -> Result<PickReply, PluginError> {
    // Again: another file may be there by now.
    if is_other_than_file(url) {
        return Err(unreadable());
    }
    // SAFETY: a constant of Foundation's, set before any code of the app runs and never changed.
    let content_type = unsafe { NSURLContentTypeKey };
    let mime_type = value::<UTType>(url, content_type).and_then(|known| known.mime_type());
    let name = picked.lastPathComponent().as_deref().and_then(text_of);
    let mut bytes = PlainRead(open(url)?);
    reader.read(
        name.as_ref().map_or("", |name| name.as_str()),
        mime_type.as_ref().map(|mime_type| mime_type.as_str()),
        size_of(url),
        &mut bytes,
    )
}

/// A file as `ItemReader` reads it: `read` alone. A `File` handed over as `dyn Read` brings std's own
/// `read_to_end` for files into the app, which nothing calls and which asks for the size with
/// `fstat`, on an iPhone an API that needs a declared reason.
struct PlainRead(File);

impl Read for PlainRead {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

/// Refuses a file for what the system says of it without its bytes: one that is not a regular file,
/// and one over the cap. A size the system does not give refuses nothing. The checks inside the
/// coordinated read are the ones that count.
fn check_before_fetch(url: &NSURL) -> Result<(), PluginError> {
    if is_other_than_file(url) {
        return Err(unreadable());
    }
    if size_of(url).is_some_and(|size| size > MAX_REPORTED_BYTES) {
        return Err(ErrorCode::TooLarge.into());
    }
    Ok(())
}

/// The file's size, as the file system gives it.
fn size_of(url: &NSURL) -> Option<u64> {
    // SAFETY: a constant of Foundation's, set before any code of the app runs and never changed.
    let key = unsafe { NSURLFileSizeKey };
    let size = value::<NSNumber>(url, key)?;
    u64::try_from(size.longLongValue()).ok()
}

/// Whether `url` names a folder, a package, a pipe or anything else but a regular file. False
/// when the file system does not say: the open and the read then tell.
fn is_other_than_file(url: &NSURL) -> bool {
    // SAFETY: a constant of Foundation's, set before any code of the app runs and never changed.
    let key = unsafe { NSURLIsRegularFileKey };
    value::<NSNumber>(url, key).is_some_and(|is_regular| !is_regular.boolValue())
}

/// What the file system says of `key` for `url` now: a value the URL kept from before is dropped.
/// `None` when it says nothing, or something of another class.
fn value<T: objc2::DowncastTarget>(url: &NSURL, key: &NSURLResourceKey) -> Option<Retained<T>> {
    url.removeCachedResourceValueForKey(key);
    let mut value: Option<Retained<AnyObject>> = None;
    // SAFETY: the call sets `value` to an object or leaves it nil
    // (`Foundation/NSURL.h:315`); its class is checked below, not assumed.
    let found = unsafe { url.getResourceValue_forKey_error(&mut value, key) };
    // The error names the file; it is let go unread.
    found.ok()?;
    value?.downcast::<T>().ok()
}

/// Opens the file at `url` for reading. The path is read in place, from the URL's own copy.
pub(super) fn open(url: &NSURL) -> Result<File, PluginError> {
    let path = url.fileSystemRepresentation();
    // SAFETY: a C string in memory of the URL's or of the innermost pool's
    // (`Foundation/NSURL.h:257-262`), used only in this function, which opens no pool; the URL
    // outlives it.
    let path = unsafe { CStr::from_ptr(path.as_ptr()) };
    OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(Path::new(OsStr::from_bytes(path.to_bytes())))
        // The error's text goes nowhere.
        .map_err(|_| unreadable())
}

fn unreadable() -> PluginError {
    ErrorCode::Unreadable.into()
}

/// The right to read a picked file, held until it drops, by a panic too.
struct SecurityScope<'a> {
    url: &'a NSURL,
    /// Whether the system granted it: only then it is given back (`NSURL.h:915-924`). A URL that
    /// needs no grant is read without one.
    is_granted: bool,
}

impl SecurityScope<'_> {
    fn enter(url: &NSURL) -> SecurityScope<'_> {
        // SAFETY: a grant is balanced by one stop, in `drop`.
        let is_granted = unsafe { url.startAccessingSecurityScopedResource() };
        SecurityScope { url, is_granted }
    }
}

impl Drop for SecurityScope<'_> {
    fn drop(&mut self) {
        if self.is_granted {
            // SAFETY: balances the one start of `enter`, which granted it.
            unsafe { self.url.stopAccessingSecurityScopedResource() };
        }
    }
}

/// Ends a coordinated read's wait from another thread.
struct Canceller(Retained<NSFileCoordinator>);

// SAFETY: the one message sent through it is `cancel`, which any thread may send and which returns
// at once (`Foundation/NSFileCoordinator.h:321-326`); retain and release may run on any thread.
unsafe impl Send for Canceller {}

impl Canceller {
    fn cancel(&self) {
        self.0.cancel();
    }
}
