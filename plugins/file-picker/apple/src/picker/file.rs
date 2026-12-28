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

/// From `sys/fcntl.h`. Opening a pipe that took the file's place then does not wait for a writer.
const O_NONBLOCK: i32 = 0x0000_0004;
/// From `sys/fcntl.h`. The coordinator resolved the URL, so a link at its end was put there since.
const O_NOFOLLOW: i32 = 0x0000_0100;

const MAX_REPORTED_BYTES: u64 = MAX_PICKED_FILE_BYTES as u64;

pub(super) struct UrlFile {
    /// The picker's own object, which carries the right to read the file outside the app's sandbox.
    url: Retained<NSURL>,
}

impl UrlFile {
    pub(super) fn new(url: Retained<NSURL>) -> UrlFile {
        UrlFile { url }
    }
}

impl PickedFile for UrlFile {
    /// Reads inside a coordinated read, which runs its block on this thread. It first waits for a
    /// writer in another app and for a file provider to fetch the file. The cancel ends that wait.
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
            // Checked before the coordinator, which fetches a file that is only in the cloud and
            // then opens it. A pipe would block it, with no cancel, until somebody writes to it.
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
            // symbolic link is resolved, so the values below are the file's.
            let options = NSFileCoordinatorReadingOptions::WithoutChanges
                | NSFileCoordinatorReadingOptions::ResolvesSymbolicLink;
            coordinator.coordinateReadingItemAtURL_options_error_byAccessor(
                &self.url, options, None, &accessor,
            );
            // Not set when the coordinated read failed or was cancelled, as its block never ran.
            answer.take().unwrap_or_else(|| Err(unreadable()))
        })
    }
}

/// The name is the one of the URL the user picked.
fn read_at(url: &NSURL, picked: &NSURL, reader: &ItemReader<'_>) -> Result<PickReply, PluginError> {
    // Checked again, as another file may be there by now.
    if is_other_than_file(url) {
        return Err(unreadable());
    }
    // SAFETY: a constant of Foundation, set before any code of the app runs and never changed.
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

/// Passes on `read` alone. A `File` as `dyn Read` would link std's own `read_to_end` for files,
/// which asks for the size with `fstat`. On an iPhone that is an API that needs a declared reason.
struct PlainRead(File);

impl Read for PlainRead {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

/// Refuses a file that is not regular, or whose reported size is over the cap, before its bytes are
/// fetched. An unknown size is accepted. The checks inside the coordinated read are the ones that
/// count.
fn check_before_fetch(url: &NSURL) -> Result<(), PluginError> {
    if is_other_than_file(url) {
        return Err(unreadable());
    }
    if size_of(url).is_some_and(|size| size > MAX_REPORTED_BYTES) {
        return Err(ErrorCode::TooLarge.into());
    }
    Ok(())
}

fn size_of(url: &NSURL) -> Option<u64> {
    // SAFETY: a constant of Foundation, set before any code of the app runs and never changed.
    let key = unsafe { NSURLFileSizeKey };
    let size = value::<NSNumber>(url, key)?;
    u64::try_from(size.longLongValue()).ok()
}

/// Whether `url` names a folder, a package, a pipe or anything else but a regular file. False when
/// the file system does not say. The open or the read then fails.
fn is_other_than_file(url: &NSURL) -> bool {
    // SAFETY: a constant of Foundation, set before any code of the app runs and never changed.
    let key = unsafe { NSURLIsRegularFileKey };
    value::<NSNumber>(url, key).is_some_and(|is_regular| !is_regular.boolValue())
}

/// What the file system says of `key` now, without the value the URL cached. `None` when it says
/// nothing, or something of another class.
fn value<T: objc2::DowncastTarget>(url: &NSURL, key: &NSURLResourceKey) -> Option<Retained<T>> {
    url.removeCachedResourceValueForKey(key);
    let mut value: Option<Retained<AnyObject>> = None;
    // SAFETY: the call sets `value` to an object or leaves it nil (`Foundation/NSURL.h`). The
    // object's class is checked below.
    let found = unsafe { url.getResourceValue_forKey_error(&mut value, key) };
    // The error names the file, so it is dropped unread.
    found.ok()?;
    value?.downcast::<T>().ok()
}

/// Opens the file at `url`. The path is used in place, with no copy made here.
pub(super) fn open(url: &NSURL) -> Result<File, PluginError> {
    let path = url.fileSystemRepresentation();
    // SAFETY: a C string in memory of the URL or of the innermost pool (`Foundation/NSURL.h`). It
    // is used only in this function, which opens no pool, and the URL outlives it.
    let path = unsafe { CStr::from_ptr(path.as_ptr()) };
    OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(Path::new(OsStr::from_bytes(path.to_bytes())))
        .map_err(|_| unreadable())
}

fn unreadable() -> PluginError {
    ErrorCode::Unreadable.into()
}

/// The right to read a picked file, given back when it drops.
struct SecurityScope<'a> {
    url: &'a NSURL,
    /// Only a granted right is given back. A URL that needs no grant is read without one.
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
            // SAFETY: balances the one start in `enter`, which was granted.
            unsafe { self.url.stopAccessingSecurityScopedResource() };
        }
    }
}

struct Canceller(Retained<NSFileCoordinator>);

// SAFETY: the only message sent through it is `cancel`, which any thread may send
// (`Foundation/NSFileCoordinator.h`). Retain and release may run on any thread.
unsafe impl Send for Canceller {}

impl Canceller {
    fn cancel(&self) {
        self.0.cancel();
    }
}
