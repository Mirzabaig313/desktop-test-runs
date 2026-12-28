//! Network framework's path monitor (`nw_path_monitor`), declared by hand, on one serial dispatch
//! queue per half.
//!
//! An `nw` object and a dispatch queue are Objective-C objects on these systems, so [`Retained`]
//! owns the one reference each create call gives. The monitor copies the handler block and releases
//! it after the cancel. A cancel does not wait: a path already on its way to the queue still
//! reaches the handler. So the block owns everything it uses.
//!
//! The headers do not say that a monitor retains its queue, so the half keeps the queue alive until
//! each of its monitors was cancelled.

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

/// Also the name of the thread that runs a path callback.
const QUEUE_LABEL: &CStr = c"framebind-connectivity";

/// `nw_interface_type_wifi` (`Network/interface.h`).
const INTERFACE_WIFI: u32 = 1;
/// `nw_interface_type_cellular`.
const INTERFACE_CELLULAR: u32 = 2;
/// `nw_interface_type_wired`.
const INTERFACE_WIRED: u32 = 3;

/// `nw_path_monitor_update_handler_t`, `void (^)(nw_path_t path)` (`Network/path_monitor.h`).
type UpdateHandler = Block<dyn Fn(*mut AnyObject)>;

// From `Network/path_monitor.h` and `Network/path.h`. `nw_path_monitor_t`, `nw_path_t` and
// `dispatch_queue_t` are object pointers. Both enums are `unsigned int` in C, as they have no
// negative value.
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    /// A monitor the caller releases, or null on failure.
    fn nw_path_monitor_create() -> *mut AnyObject;
    /// The queue of every handler call. Set before the start.
    fn nw_path_monitor_set_queue(monitor: &AnyObject, queue: &AnyObject);
    /// The handler is called with the current path at the start and with each change.
    fn nw_path_monitor_set_update_handler(monitor: &AnyObject, handler: &UpdateHandler);
    fn nw_path_monitor_start(monitor: &AnyObject);
    /// Returns before the cancel completed.
    fn nw_path_monitor_cancel(monitor: &AnyObject);

    fn nw_path_get_status(path: &AnyObject) -> u32;
    fn nw_path_is_expensive(path: &AnyObject) -> bool;
    /// Since macOS 10.15 and iOS 13.0.
    fn nw_path_is_constrained(path: &AnyObject) -> bool;
    fn nw_path_uses_interface_type(path: &AnyObject, interface_type: u32) -> bool;
}

unsafe extern "C" {
    /// A queue the caller releases (`dispatch/queue.h`). A null attribute is
    /// `DISPATCH_QUEUE_SERIAL`.
    fn dispatch_queue_create(label: *const c_char, attr: *const AnyObject) -> *mut AnyObject;
}

struct Queue(Retained<AnyObject>);

// SAFETY: this crate only hands the queue to `nw_path_monitor_set_queue` and releases it. A
// dispatch queue may be used from any thread, and its reference count is atomic.
unsafe impl Send for Queue {}
// SAFETY: as for `Send`. A shared queue is only read, to pass it to a monitor.
unsafe impl Sync for Queue {}

impl Queue {
    /// `None` when the system makes none.
    fn new() -> Option<Queue> {
        // SAFETY: the label is a static C string, and a null attribute asks for a serial queue.
        let queue = unsafe { dispatch_queue_create(QUEUE_LABEL.as_ptr(), ptr::null()) };
        // SAFETY: a queue is an Objective-C object, null or with one reference that is ours, which
        // `Retained` takes over.
        unsafe { Retained::from_raw(queue) }.map(Queue)
    }
}

/// The system's path monitors. All run on one serial queue, so a path of a new monitor never
/// overtakes one of an ended monitor.
pub(crate) struct SystemPaths {
    queue: OnceLock<Option<Queue>>,
}

impl SystemPaths {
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

/// A started path monitor. Dropping it cancels it once, then releases it.
struct PathMonitor(Retained<AnyObject>);

// SAFETY: the calls on a started monitor are its cancel and its release, both in `drop`, so one
// thread makes them. The system uses the monitor on its queue's threads whichever thread started
// it, and Swift's wrapper of the same monitor, `NWPathMonitor`, is `Sendable`.
unsafe impl Send for PathMonitor {}

impl Monitor for PathMonitor {}

impl PathMonitor {
    /// Starts a monitor that calls `on_path` on `queue`. `None` when the system makes none.
    fn start(queue: &Queue, on_path: OnPath) -> Option<PathMonitor> {
        // SAFETY: the call takes nothing.
        let monitor = unsafe { nw_path_monitor_create() };
        // SAFETY: a monitor is an Objective-C object, null or with one reference that is ours,
        // which `Retained` takes over.
        let monitor = unsafe { Retained::from_raw(monitor) }?;
        let handler = RcBlock::new(move |path: *mut AnyObject| guarded(|| on_path(read(path))));
        // SAFETY: the monitor and the queue are live objects of the declared types, and the block
        // has the signature of `nw_path_monitor_update_handler_t`. The monitor copies the block,
        // which owns `on_path`, itself `Send` and `Sync`, so it may run and be released on the
        // queue's threads after this returns. The queue outlives this monitor's cancel:
        // `PathSource` ends its monitor before it drops the `SystemPaths` that holds the queue, and
        // a read's monitor ends inside a borrow of it. The queue and the handler are set before the
        // start, as the header asks.
        unsafe {
            nw_path_monitor_set_queue(&monitor, &queue.0);
            nw_path_monitor_set_update_handler(&monitor, &handler);
            nw_path_monitor_start(&monitor);
        }
        Some(PathMonitor(monitor))
    }
}

impl Drop for PathMonitor {
    /// Waits for no callback, so it may run inside one. A callback that comes later uses only what
    /// its block owns.
    fn drop(&mut self) {
        // SAFETY: the monitor is live until the field drops after this. `start` is the only maker
        // of this type, so it was started, and this is its one cancel.
        autoreleasepool(|_| unsafe { nw_path_monitor_cancel(&self.0) });
    }
}

/// A null path reads as an invalid one.
fn read(path: *mut AnyObject) -> PathReading {
    // SAFETY: the system calls the handler with null or a path that lives until the handler
    // returns, and the borrow ends in this function.
    let Some(path) = (unsafe { path.as_ref() }) else {
        return PathReading::default();
    };
    // SAFETY: `path` is a live `nw_path_t`, which is immutable, and the interface types are
    // constants of the header.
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

/// Catches a panic of `body`, as it must not unwind into the platform's frames.
fn guarded(body: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(body)) {
        drop_panic_payload(payload);
    }
}
