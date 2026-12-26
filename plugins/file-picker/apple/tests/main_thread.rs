//! The half over this Mac's real main queue, with no app and no window: a cancel and a close end a
//! pick while the main thread is busy, and a pick that ended before its turn shows nothing.
//!
//! A harness runs its tests on other threads and never runs the main queue, so this binary has its
//! own `main` (`harness = false`). It opens no panel.

#[cfg(target_os = "macos")]
fn main() {
    use std::sync::Arc;

    use framebind_core::plugin::{PlatformHalf, PluginError};
    use framebind_plugin_file_picker::platform::PICK;
    use framebind_plugin_file_picker_apple::FilePickerHalf;
    use framebind_test::plugin::half::HalfDriver;

    let any_file = vec![1, 0, 0, 0, 0];
    let half = Arc::new(FilePickerHalf::new());
    let driver = HalfDriver::new(Arc::clone(&half) as Arc<dyn PlatformHalf>);

    // This is the main thread, and it runs none of its queue until the end.
    let cancelled = driver.call(PICK, any_file.clone());
    main_queue::wait_until(|| format!("{half:?}").contains("picking: true"));
    driver.cancel(&cancelled);
    driver.wait_for_hooks();
    driver.wait_for_calls();

    let closed = driver.call(PICK, any_file);
    main_queue::wait_until(|| format!("{half:?}").contains("picking: true"));
    driver.close();
    driver.wait_for_hooks();
    driver.wait_for_calls();
    assert_eq!(closed.answer(), Err(PluginError::HostGone));

    main_queue::run_what_is_queued();
    assert!(
        !main_queue::has_app(),
        "a pick that ended asks for no window"
    );
    println!("main_thread: passed");
}

#[cfg(target_os = "macos")]
mod main_queue {
    //! The main queue, run by hand.

    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSOperationQueue;

    /// A hang guard only.
    const LONG: Duration = Duration::from_secs(10);

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        /// `AppKit/NSApplication.h:196`: null until the first `sharedApplication`.
        static NSApp: Option<&'static AnyObject>;
    }

    pub fn has_app() -> bool {
        // SAFETY: a global of AppKit's, read on the main thread, which alone sets it.
        unsafe { NSApp }.is_some()
    }

    pub fn wait_until(is_done: impl Fn() -> bool) {
        let started = Instant::now();
        while !is_done() {
            assert!(started.elapsed() < LONG, "the pick starts");
            thread::yield_now();
        }
    }

    /// Runs the main thread's loop until the work queued so far is done.
    pub fn run_what_is_queued() {
        let is_done = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&is_done);
        let last = RcBlock::new(move || done.store(true, Ordering::SeqCst));
        // SAFETY: the block owns an `Arc` of an atomic only, so any thread may run and drop it.
        unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&last) };
        let started = Instant::now();
        while !is_done.load(Ordering::SeqCst) {
            assert!(started.elapsed() < LONG, "the main queue runs");
            autoreleasepool(|_| {
                // SAFETY: `NSRunLoop.h`'s `currentRunLoop` and `runUntilDate:`, and `NSDate.h`'s
                // `dateWithTimeIntervalSinceNow:`, on this thread's own loop.
                unsafe {
                    let run_loop: Retained<AnyObject> =
                        msg_send![class!(NSRunLoop), currentRunLoop];
                    let soon: Retained<AnyObject> =
                        msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: 0.01_f64];
                    let () = msg_send![&run_loop, runUntilDate: &*soon];
                }
            });
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("skipped: the native Mac's main queue only");
}
