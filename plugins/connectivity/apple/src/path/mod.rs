//! Network framework's path monitor (`nw_path_monitor`), declared by hand, on one serial dispatch
//! queue per half.
//!
//! The headers named here are those of the macOS 27.0 SDK, and `path.h`, `path_monitor.h`,
//! `interface.h`, `nw_object.h` and `dispatch/queue.h` are the same files in the iOS 27.0 SDK.
//!
//! Lifetimes. An `nw` object and a dispatch queue are Objective-C objects on these systems, and
//! `nw_release` and `dispatch_release` are `release` (`Network/nw_object.h:164-167`,
//! `dispatch/object.h:301-305`), so [`Retained`] holds the one reference each create call gives
//! and lets it go once. The monitor copies the handler block and lets it go after it was cancelled.
//! It also keeps the queue, by what runs on macOS 27.3 showed; the header does not say so, and the
//! half does not rest on it: its queue outlives each of its monitors' cancel. A cancel does not wait: a path already on its way to the queue still
//! reaches the handler, also when the monitor was let go at once. So the block owns what it uses,
//! and nothing of the half's is lent to it.

use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::OnceLock;

use block2::{Block, RcBlock};
use framebind_text::unwind::drop_panic_payload;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;

use crate::reading::PathReading;
use crate::source::{Monitor, OnPath, Paths};

#[cfg(test)]
mod tests;

/// The half's dispatch queue, which names the thread that runs a path callback.
const QUEUE_LABEL: &CStr = c"framebind-connectivity";

/// `nw_interface_type_wifi` (`Network/interface.h:47-48`).
const INTERFACE_WIFI: u32 = 1;
/// `nw_interface_type_cellular` (`Network/interface.h:49-50`).
const INTERFACE_CELLULAR: u32 = 2;
/// `nw_interface_type_wired` (`Network/interface.h:51-52`).
const INTERFACE_WIRED: u32 = 3;

/// `nw_path_monitor_update_handler_t`, `void (^)(nw_path_t path)` (`Network/path_monitor.h:147`).
type UpdateHandler = Block<dyn Fn(*mut AnyObject)>;

// `nw_path_monitor_t`, `nw_path_t` and `dispatch_queue_t` are object pointers. Both enums are
// `unsigned int` in C, since they have no negative value.
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    /// `Network/path_monitor.h:53-55`: a monitor the caller releases, or null on failure.
    fn nw_path_monitor_create() -> *mut AnyObject;
    /// `Network/path_monitor.h:180-183`: the queue of every handler call, set before the start.
    fn nw_path_monitor_set_queue(monitor: &AnyObject, queue: &AnyObject);
    /// `Network/path_monitor.h:161-164`: called with the current path at the start and with each
    /// change.
    fn nw_path_monitor_set_update_handler(monitor: &AnyObject, handler: &UpdateHandler);
    /// `Network/path_monitor.h:193-195`.
    fn nw_path_monitor_start(monitor: &AnyObject);
    /// `Network/path_monitor.h:206-208`. It returns before the cancel completed (`:123-139`).
    fn nw_path_monitor_cancel(monitor: &AnyObject);

    /// `Network/path.h:75-77`: a `nw_path_status_t`.
    fn nw_path_get_status(path: &AnyObject) -> u32;
    /// `Network/path.h:176-178`.
    fn nw_path_is_expensive(path: &AnyObject) -> bool;
    /// `Network/path.h:194-196`: since macOS 10.15 and iOS 13.0; the others since 10.14 and 12.0.
    fn nw_path_is_constrained(path: &AnyObject) -> bool;
    /// `Network/path.h:279-282`; the type is a `nw_interface_type_t`.
    fn nw_path_uses_interface_type(path: &AnyObject, interface_type: u32) -> bool;
}

// In libSystem, which every program links.
unsafe extern "C" {
    /// `dispatch/queue.h:1086-1092`: a queue the caller releases. A null attribute is
    /// `DISPATCH_QUEUE_SERIAL` (`:713-721`).
    fn dispatch_queue_create(label: *const c_char, attr: *const AnyObject) -> *mut AnyObject;
}

/// A serial dispatch queue: it runs one block at a time, in order.
struct Queue(Retained<AnyObject>);

// SAFETY: this crate only hands the queue to `nw_path_monitor_set_queue` and releases it. A
// dispatch queue is the system's own means to pass work between threads, with a reference count
// that `dispatch_retain` and `dispatch_release` keep from any of them (`dispatch/queue.h:38-67`).
unsafe impl Send for Queue {}
// SAFETY: as for `Send`: a shared queue is only read, to pass it to a monitor.
unsafe impl Sync for Queue {}

impl Queue {
    /// A new serial queue; `None` when the system makes none.
    fn new() -> Option<Queue> {
        // SAFETY: the label is a C string that lives for the whole program, and a null attribute
        // asks for a serial queue.
        let queue = unsafe { dispatch_queue_create(QUEUE_LABEL.as_ptr(), ptr::null()) };
        // SAFETY: a queue is an Objective-C object, null or with one reference that is ours
        // (`dispatch/queue.h:1057-1058`), which `Retained` takes over.
        unsafe { Retained::from_raw(queue) }.map(Queue)
    }
}

/// Makes the system's path monitors, on one serial queue made at the first, so a path of a new
/// monitor never overtakes one of an ended monitor.
pub(crate) struct SystemPaths {
    queue: OnceLock<Option<Queue>>,
}

impl SystemPaths {
    /// Makes neither a queue nor a monitor.
    pub(crate) fn new() -> SystemPaths {
        SystemPaths {
            queue: OnceLock::new(),
        }
    }
}

impl Paths for SystemPaths {
    fn watch(&self, on_path: OnPath) -> Option<Box<dyn Monitor>> {
        let queue = self.queue.get_or_init(Queue::new).as_ref()?;
        let monitor = autoreleasepool(|_| PathMonitor::start(queue, on_path))?;
        Some(Box::new(monitor))
    }
}

/// A started path monitor, cancelled once and then released once, when it drops.
struct PathMonitor(Retained<AnyObject>);

// SAFETY: the calls on a started monitor are its cancel and its release, both in `drop`, so one
// thread makes them. The system uses the monitor on its queue's threads meanwhile, whichever
// thread started it (`Network/path_monitor.h:168-172`), and Swift's face of the same monitor,
// `NWPathMonitor`, is `Sendable`.
unsafe impl Send for PathMonitor {}

impl Monitor for PathMonitor {}

impl PathMonitor {
    /// Starts a monitor that calls `on_path` on `queue`; `None` when the system makes none.
    fn start(queue: &Queue, on_path: OnPath) -> Option<PathMonitor> {
        // SAFETY: the call takes nothing.
        let monitor = unsafe { nw_path_monitor_create() };
        // SAFETY: a monitor is an Objective-C object, null or with one reference that is ours
        // (`Network/path_monitor.h:47-51`), which `Retained` takes over.
        let monitor = unsafe { Retained::from_raw(monitor) }?;
        let handler = RcBlock::new(move |path: *mut AnyObject| guarded(|| on_path(read(path))));
        // SAFETY: the monitor and the queue are live objects of the declared types, and the block
        // takes the one argument of `nw_path_monitor_update_handler_t` and returns nothing. The
        // monitor copies the block, which owns `on_path`, itself `Send` and `Sync`, so it may run
        // and be let go on the queue's threads after this returns. The queue lives until this
        // monitor's cancel: `PathSource` ends its monitor before it drops the `SystemPaths` that
        // holds the queue, and a read's monitor ends inside a borrow of it. The queue and the
        // handler are set before the start, as the header asks.
        unsafe {
            nw_path_monitor_set_queue(&monitor, &queue.0);
            nw_path_monitor_set_update_handler(&monitor, &handler);
            nw_path_monitor_start(&monitor);
        }
        Some(PathMonitor(monitor))
    }
}

impl Drop for PathMonitor {
    /// Waits for no callback, so it may run inside one; a callback that comes later uses only
    /// what its block owns.
    fn drop(&mut self) {
        // SAFETY: the monitor is live until the field drops after this, and was started by
        // `start`, the only maker of this type; this is its one cancel.
        autoreleasepool(|_| unsafe { nw_path_monitor_cancel(&self.0) });
    }
}

/// Reads the values of the path a handler was called with; a null one reads as an invalid path.
fn read(path: *mut AnyObject) -> PathReading {
    // SAFETY: the system calls the handler with null or a path that lives until the handler
    // returns, and the borrow ends in this function.
    let Some(path) = (unsafe { path.as_ref() }) else {
        return PathReading::default();
    };
    // SAFETY: `path` is a live `nw_path_t`, which never changes (`Network/path.h:65-67`), and the
    // interface types are constants of the header.
    unsafe {
        PathReading {
            status: nw_path_get_status(path),
            is_expensive: nw_path_is_expensive(path),
            is_constrained: nw_path_is_constrained(path),
            uses_wifi: nw_path_uses_interface_type(path, INTERFACE_WIFI),
            uses_cellular: nw_path_uses_interface_type(path, INTERFACE_CELLULAR),
            uses_wired: nw_path_uses_interface_type(path, INTERFACE_WIRED),
        }
    }
}

/// Runs `body`, a handler's own code, catching a panic so it never unwinds into the platform's
/// frames (guideline 53).
fn guarded(body: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(body)) {
        drop_panic_payload(payload);
    }
}
