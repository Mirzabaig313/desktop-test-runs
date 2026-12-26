//! The decisions of a file picker half, over the platform's picker as a [`PickerSource`]: which
//! call shows it, what each call answers, and what a cancel reaches.
//!
//! One lock guards which pick runs. It is held only to read or change that: the source's `show`,
//! the item's `read`, a cancel hook and the call's reply all run with it free, and it is never
//! held together with a [`PickCancel`]'s.

use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};

use super::reply::closed_reply;
use super::request::decode_request;
use super::{ErrorCode, ItemReader, PICK, PickCancel, PickReply};
use crate::CHANNEL;

/// The calls a half runs at once: one pick, which waits for the user on its thread, and one more,
/// which answers a second pick [`ErrorCode::Busy`] at once.
const CONCURRENCY: usize = 2;

/// The platform's file picker, as [`FilePickerEngine`] shows it. Kotlin twin `DocumentSource`.
///
/// **Threads.** `show`, and [`PickedItem::read`] after it, run on the `framebind-plugin` thread of
/// one call, one pick at a time. The next pick may run on another thread, and an idle thread
/// ends, so a source keeps nothing it set up on the thread (a COM apartment on Windows) from one
/// call to the next. A cancel runs the hook of [`PickCancel::on_cancel`] on the host's control
/// thread, whose doc says what a hook may do.
///
/// **Locks.** The engine calls `show`, `read` and a cancel hook with no lock of its own held, so
/// each may wait for a callback of the platform's that uses the [`PickCancel`].
pub trait PickerSource: Send + Sync + 'static {
    /// Shows the picker offering `types` (the grammar of
    /// [`PickOptions::with_types`](crate::PickOptions::with_types), at most
    /// [`MAX_TYPES`](crate::MAX_TYPES); none means any file) and waits on the calling thread, with
    /// no deadline, until the user picked or closed it.
    ///
    /// On a cancel a source closes the picker where its platform can, and returns as soon as it
    /// can; what it returns then reaches nobody, and an item is dropped unread. Until it returns,
    /// every other pick is answered [`ErrorCode::Busy`].
    ///
    /// # Errors
    ///
    /// The error is the call's answer. [`PluginError::Missing`] where the platform has no picker
    /// to show, so the app reads `PickError::Unavailable`; [`ErrorCode::Unreadable`] (`.into()`)
    /// for any other failure.
    fn show(&self, types: &[&str], cancel: &PickCancel) -> Result<Shown, PluginError>;
}

/// How a picker ended.
#[non_exhaustive]
pub enum Shown {
    /// The user closed it with no file.
    Closed,
    /// The user picked this file.
    Picked(Box<dyn PickedItem>),
}

/// Never the item.
impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Shown::Closed => "Closed",
            Shown::Picked(_) => "Picked(..)",
        })
    }
}

/// The file the user picked, not yet opened. Kotlin twin `PickedDocument`.
///
/// It is made, read and dropped on the thread of its pick's `show`, so it need not be `Send`.
pub trait PickedItem {
    /// Opens the file and hands it to [`ItemReader::read`] with its name, its type and its size,
    /// then returns that reply. The size is of the bytes the read gives, so it is taken as close
    /// to the read as the platform allows: on Apple inside the coordinated read, since a file
    /// provider may change the file before it. One over the cap refuses the file. The read may run
    /// inside a callback the platform gives the opened file to, as `NSFileCoordinator` does, where
    /// that callback runs on this thread. It may block; a hook of the pick's cancel can end a read
    /// that stalls.
    ///
    /// # Errors
    ///
    /// The error is the call's answer: [`ErrorCode::Unreadable`] (`.into()`) for a file that
    /// cannot be opened or that the half refuses, or what [`ItemReader::read`] gave.
    fn read(self: Box<Self>, reader: &ItemReader<'_>) -> Result<PickReply, PluginError>;
}

/// A file picker half over a [`PickerSource`]: a [`PlatformHalf`] on the plugin's channel that a
/// platform's half hands its calls and hooks to. Kotlin twin `FilePickerPlugin`.
///
/// - A [`PICK`] whose request does not decode is `PluginError::BadMessage`; one with a type
///   outside the grammar, or too many, is [`ErrorCode::BadType`]. Neither shows anything.
/// - One pick runs at a time, picker and read together: another is [`ErrorCode::Busy`], also while
///   a cancelled pick's picker is still on screen. The place is free before the answer goes out.
/// - A cancelled pick answers [`ErrorCode::Cancelled`], which the host drops; its file is not
///   opened, and a read stops before its next step.
///
/// `cancel` and `close` tell the source, through its [`PickCancel`], and wait for nothing.
/// `Debug` shows whether a pick runs.
pub struct FilePickerEngine<S> {
    source: S,
    /// The one pick that runs.
    running: Mutex<Option<Pick>>,
}

struct Pick {
    /// The id of its call.
    id: u64,
    cancel: PickCancel,
}

impl<S: PickerSource> FilePickerEngine<S> {
    /// An engine over `source`, which shows nothing until the first call.
    pub fn new(source: S) -> FilePickerEngine<S> {
        FilePickerEngine {
            source,
            running: Mutex::new(None),
        }
    }

    /// The answer of a [`PICK`], still in the type that wipes it. The place is free again when it
    /// returns.
    fn pick(&self, call: &HalfCall) -> Result<PickReply, PluginError> {
        let types = decode_request(call.payload())?;
        let place = self.take_place(call.id())?;
        let reader = ItemReader::new(&place.cancel, call);
        let answer = self.show_and_read(&types, &place.cancel, &reader);
        reader.check_wanted()?;
        answer
    }

    fn show_and_read(
        &self,
        types: &[&str],
        cancel: &PickCancel,
        reader: &ItemReader<'_>,
    ) -> Result<PickReply, PluginError> {
        // A cancel that came before the place was taken found no pick to end; its flag shows here.
        reader.check_wanted()?;
        let item = match self.source.show(types, cancel)? {
            Shown::Closed => return Ok(closed_reply()),
            Shown::Picked(item) => item,
        };
        reader.check_wanted()?;
        item.read(reader)
    }

    /// Makes call `id` the pick that runs, until the place drops.
    fn take_place(&self, id: u64) -> Result<Place<'_>, ErrorCode> {
        let mut running = lock(&self.running);
        if running.is_some() {
            return Err(ErrorCode::Busy);
        }
        let cancel = PickCancel::new();
        *running = Some(Pick {
            id,
            cancel: cancel.clone(),
        });
        Ok(Place {
            running: &self.running,
            cancel,
        })
    }

    /// Cancels the pick that runs, if `is_meant` says so of its call's id.
    fn cancel_pick(&self, is_meant: impl FnOnce(u64) -> bool) {
        let cancel = lock(&self.running)
            .as_ref()
            .filter(|pick| is_meant(pick.id))
            .map(|pick| pick.cancel.clone());
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
    }
}

impl<S: PickerSource> PlatformHalf for FilePickerEngine<S> {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn concurrency(&self) -> usize {
        CONCURRENCY
    }

    fn call(&self, call: HalfCall) {
        let answer = match call.method() {
            PICK => self.pick(&call),
            _ => Err(PluginError::UnknownMethod),
        };
        // Out of its wiping type only here: the call's reply wipes what it does not send.
        call.reply(answer.map(PickReply::into_vec));
    }

    fn cancel(&self, id: u64) {
        self.cancel_pick(|running| running == id);
    }

    fn close(&self) {
        self.cancel_pick(|_| true);
    }
}

impl<S> fmt::Debug for FilePickerEngine<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let picking = lock(&self.running).is_some();
        f.debug_struct("FilePickerEngine")
            .field("picking", &picking)
            .finish_non_exhaustive()
    }
}

/// The one pick's place, given back when it drops, by a panic of the source's too.
struct Place<'a> {
    running: &'a Mutex<Option<Pick>>,
    cancel: PickCancel,
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let ended = lock(self.running).take();
        drop(ended);
        // Drops the source's hook, with no lock held.
        self.cancel.end();
    }
}

/// A poisoned lock is taken over: no code of a source's or a host's runs under it, so its state is
/// whole.
fn lock(running: &Mutex<Option<Pick>>) -> MutexGuard<'_, Option<Pick>> {
    running.lock().unwrap_or_else(PoisonError::into_inner)
}
