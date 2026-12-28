//! The system's picker on the main thread, and the read of the picked file on the pick's thread.
//!
//! **Threads.** Work reaches the main thread as a block on the main operation queue, which holds
//! only plain values and the pick's [`PickAnswer`]. UIKit's and AppKit's objects are made, used and
//! released on that thread. The one object that leaves it is the picked file's `NSURL`, which
//! carries the security scope and may be used from any thread.
//!
//! **Lifetimes.** The [`Presenter`] remembers each picker weakly. UIKit retains its picker while it
//! shows, and the picker owns the delegate that tells its end. So when UIKit releases it, for
//! whatever reason, the pick ends too. A panel's completion handler tells the panel's end and holds
//! the panel until then. AppKit calls it once the panel closed, or could not be shown.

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

unsafe extern "C" {
    /// The main queue is the address of this object (`dispatch/queue.h`).
    static _dispatch_main_q: AnyObject;
    /// `delta` nanoseconds after `when`, where 0 is now (`dispatch/time.h`).
    safe fn dispatch_time(when: u64, delta: i64) -> u64;
    /// Copies the block and calls it once (`dispatch/queue.h`).
    fn dispatch_after(when: u64, queue: &AnyObject, block: &Block<dyn Fn()>);
}

thread_local! {
    /// Used on the main thread only.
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

/// Does nothing while the thread is ending.
fn with_presenter(work: impl FnOnce(&Presenter<SystemStage>)) {
    // Works on a clone, as the system's code that `work` runs may come back here.
    if let Ok(presenter) = PRESENTER.try_with(Presenter::clone) {
        work(&presenter);
    }
}

/// The answer of a picker that was handed to the system, owned by the delegate or the handler that
/// tells the picker's end. Dropped with no end told, it answers "closed": the picker is gone with
/// no file, as when the app itself took it off the screen.
struct ShownAnswer {
    pick: u64,
    answer: PickAnswer,
}

impl ShownAnswer {
    /// Ends with the first of the picked files, or with a failure when the system names none.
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

/// Queues `work` for the main thread and returns. The queue promises no order. If a close runs
/// before its picker's turn, the picker finds its pick refused and does not show.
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
        // SAFETY: the block must be sendable. It owns only `work`, which is `Send`. The queue calls
        // it once, on the main thread, and only that call touches the cell. Whichever thread
        // releases the last reference drops what is left.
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
    // here, on the main thread, as the marker shows, and the main queue calls and releases it
    // there. The queue is a static of libdispatch, whose address is the main queue.
    unsafe { dispatch_after(when, &_dispatch_main_q, &block) };
}

/// `None` after a panic in `body`, which must not unwind into the platform's frames. What `body`
/// owned drops as it unwinds. A pick's answer among it ends the pick.
fn guarded<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}

/// A copy of `string` that is wiped when it drops. Foundation's own UTF-8 copy goes with the pool
/// and is not wiped. `None` for a string with no UTF-8 form (half of a surrogate pair).
fn text_of(string: &NSString) -> Option<Zeroizing<String>> {
    autoreleasepool(|_| {
        // SAFETY: `UTF8String` takes nothing and returns a nullable C string.
        let text: *const c_char = unsafe { msg_send![string, UTF8String] };
        if text.is_null() {
            return None;
        }
        // SAFETY: not null, so a C string that lives as long as the string or this closure's pool.
        // It is copied before either ends.
        let text = unsafe { CStr::from_ptr(text) };
        text.to_str()
            .ok()
            .map(|text| Zeroizing::new(text.to_owned()))
    })
}
