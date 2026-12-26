//! The system's picker on the main thread, and the read of the picked file on the pick's.
//!
//! The headers named in this module and its parts are those of the macOS 27.0 SDK for AppKit and
//! of the iOS 27.0 SDK for UIKit; `NSURL.h`, `NSFileCoordinator.h`, `NSOperation.h`, `UTType.h` and
//! `UTCoreTypes.h` are the same files in both.
//!
//! **Threads.** Work reaches the main thread as a block on the main operation queue, which holds
//! plain values and the pick's [`PickAnswer`] only. Every object of UIKit's and AppKit's is made,
//! used and let go inside such a block or inside the system's own calls on that thread. The one
//! object that leaves it is the picked file's `NSURL`, which carries the security scope and may
//! be used from any thread.
//!
//! **Lifetimes.** The [`Presenter`] remembers each picker weakly, to close it and to wait until it
//! is gone, and holds it only while the system is asked to show or to close it. UIKit keeps its
//! picker while it shows, and the picker owns the delegate that tells its end, so when UIKit lets
//! go of it, for whatever reason, the pick ends too. A picker UIKit refused is asked for a turn
//! later, and ends its pick then. A panel's completion handler tells the panel's end and holds the
//! panel until then; AppKit calls it once the panel closed, or could not be shown
//! (`AppKit/NSSavePanel.h:194,199`).

use std::cell::Cell;
use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

use block2::{Block, RcBlock};
use framebind_text::unwind::drop_panic_payload;
use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, msg_send};
use objc2_foundation::{NSArray, NSOperationQueue, NSString, NSURL};
use zeroize::Zeroizing;

use crate::outcome::PickAnswer;
use crate::presenter::{Presenter, Request};
use crate::source::Screen;
use file::UrlFile;
use system::SystemStage;

#[cfg(target_os = "macos")]
#[path = "appkit.rs"]
mod system;
#[cfg(target_os = "ios")]
#[path = "uikit.rs"]
mod system;

mod content_type;
mod file;

#[cfg(test)]
pub(crate) mod tests;

// In libSystem, which every program links.
unsafe extern "C" {
    /// `dispatch/queue.h:590,621`: the main queue is the address of this object.
    static _dispatch_main_q: AnyObject;
    /// `dispatch/time.h:110`: `delta` nanoseconds after `when`; 0 is now (`:79`).
    safe fn dispatch_time(when: u64, delta: i64) -> u64;
    /// `dispatch/queue.h:1278-1279`: copies the block, and calls it once.
    fn dispatch_after(when: u64, queue: &AnyObject, block: &Block<dyn Fn()>);
}

thread_local! {
    /// The pickers of the main thread, the one thread that has any.
    static PRESENTER: Presenter<SystemStage> = Presenter::new(SystemStage);
}

/// The system's picker: `UIDocumentPickerViewController` or `NSOpenPanel`.
pub(crate) struct SystemScreen;

impl Screen for SystemScreen {
    fn present(&self, pick: u64, types: &[&str], answer: PickAnswer) {
        let request = Request {
            pick,
            types: types.iter().map(|text| (*text).to_owned()).collect(),
            answer,
        };
        on_main(move || with_presenter(|presenter| presenter.present(request)));
    }

    fn dismiss(&self, pick: u64) {
        on_main(move || with_presenter(|presenter| presenter.dismiss(pick)));
    }
}

/// Runs `work` with this thread's pickers, unless the thread is ending.
fn with_presenter(work: impl FnOnce(&Presenter<SystemStage>)) {
    // The borrow is of a clone: the system's code that `work` runs may come back here.
    if let Ok(presenter) = PRESENTER.try_with(Presenter::clone) {
        work(&presenter);
    }
}

/// The answer of a picker that was handed to the system, owned by what tells the picker's end.
/// Dropped with no end told, it answers "closed": the picker is gone with no file, as when the app
/// itself took it off the screen.
struct ShownAnswer {
    pick: u64,
    answer: PickAnswer,
}

impl ShownAnswer {
    /// The first of the picked files, or a failure when the system names none.
    fn picked(&self, urls: &NSArray<NSURL>) {
        match urls.firstObject() {
            Some(url) => self.end().picked(Box::new(UrlFile::new(url))),
            None => self.failed(),
        }
    }

    fn closed(&self) {
        self.end().closed();
    }

    fn failed(&self) {
        self.end().failed();
    }

    /// The answer, once the picker counts as closing.
    fn end(&self) -> &PickAnswer {
        with_presenter(|presenter| presenter.ended(self.pick));
        &self.answer
    }
}

impl Drop for ShownAnswer {
    fn drop(&mut self) {
        self.closed();
    }
}

/// Queues `work` for the main thread and returns. The queue runs its blocks one at a time
/// (`Foundation/NSOperation.h:604-609`). The header promises no order: were a close to run before
/// its picker's turn, the picker would find its pick refused and not show.
fn on_main(work: impl FnOnce() + Send + 'static) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        guarded(|| {
            if let Some(work) = work.take() {
                work();
            }
        });
    });
    autoreleasepool(|_| {
        // SAFETY: the block must be sendable. It owns `work`, which is `Send`, and nothing else.
        // The queue calls it once, on the main thread, and only that call touches the cell; the
        // last of the two references, whichever thread lets go of it, drops what is left.
        unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
    });
}

/// Runs `work` on the main thread, which this is, after `millis` and never inside this call.
fn after(_mtm: MainThreadMarker, millis: u32, work: Box<dyn FnOnce()>) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        guarded(|| {
            if let Some(work) = work.take() {
                work();
            }
        });
    });
    let when = dispatch_time(0, i64::from(millis) * 1_000_000);
    // SAFETY: the block takes nothing and returns nothing. It need not be sendable: it is made
    // here, on the main thread, as the marker shows, and the main queue calls it and lets go of it
    // there. The queue is a static of libdispatch's, whose address is the main queue.
    unsafe { dispatch_after(when, &_dispatch_main_q, &block) };
}

/// Runs `body`, the code of a block or of a delegate's method, catching a panic so it never
/// unwinds into the platform's frames (guideline 53); `None` after a panic. What `body` owned
/// drops as it unwinds, a pick's answer with it, which ends the pick.
fn guarded<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}

/// The text of a string of Foundation's, in a copy that is wiped; `None` for one with no UTF-8
/// form (half of a surrogate pair), for which `objc2`'s own conversion has no answer. Foundation's
/// UTF-8 copy goes with the pool and is not wiped.
fn text_of(string: &NSString) -> Option<Zeroizing<String>> {
    autoreleasepool(|_| {
        // SAFETY: `UTF8String` takes nothing and returns a nullable C string
        // (`Foundation/NSString.h:655`).
        let text: *const c_char = unsafe { msg_send![string, UTF8String] };
        if text.is_null() {
            return None;
        }
        // SAFETY: not null, so a C string that ends in a zero and lives as long as the string or
        // the innermost pool, which is this closure's; it is copied before either ends.
        let text = unsafe { CStr::from_ptr(text) };
        text.to_str()
            .ok()
            .map(|text| Zeroizing::new(text.to_owned()))
    })
}
