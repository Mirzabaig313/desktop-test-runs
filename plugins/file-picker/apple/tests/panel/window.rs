//! The window the panels show on, declared by hand from AppKit's headers.

use std::cell::RefCell;
use std::sync::mpsc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSArray, NSOperationQueue, NSString};

use crate::rect::Rect;

thread_local! {
    /// On the main thread only.
    static WINDOW: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// Runs the app until the process exits.
pub fn run_app(started: impl FnOnce()) {
    // SAFETY: on the main thread, which `main` runs on. Each message has the arguments its header
    // declares (`NSApplication.h`, `NSWindow.h`). The window is kept in `WINDOW` and never closed,
    // so nothing releases it behind this code.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![&app, setActivationPolicy: 0_isize];
        let window: Retained<AnyObject> = msg_send![
            msg_send![class!(NSWindow), alloc],
            initWithContentRect: Rect([0.0, 0.0], [640.0, 400.0]),
            styleMask: 1_usize,
            backing: 2_usize,
            defer: false,
        ];
        let title = NSString::from_str("Framebind file picker check");
        let () = msg_send![&window, setTitle: &*title];
        let () = msg_send![&window, center];
        let sender: Option<&AnyObject> = None;
        let () = msg_send![&window, makeKeyAndOrderFront: sender];
        let () = msg_send![&app, activate];
        WINDOW.set(Some(window));
        started();
        let () = msg_send![&app, run];
    }
}

pub fn has_sheet() -> bool {
    with_window(|window| {
        // SAFETY: a getter of `NSWindow`, on the main thread.
        let sheet: Option<Retained<AnyObject>> = unsafe { msg_send![window, attachedSheet] };
        sheet.is_some()
    })
}

pub fn has_other_window() -> bool {
    with_window(|window| {
        // SAFETY: getters of `NSApplication` and `NSWindow`, on the main thread.
        unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let windows: Retained<NSArray<AnyObject>> = msg_send![&app, windows];
            windows.iter().any(|other| {
                let is_visible: bool = msg_send![&other, isVisible];
                is_visible && !std::ptr::eq(&raw const *other, window)
            })
        }
    })
}

pub fn hide() {
    with_window(|window| {
        let sender: Option<&AnyObject> = None;
        // SAFETY: a method of `NSWindow` that takes a nullable sender, on the main thread.
        let () = unsafe { msg_send![window, orderOut: sender] };
        true
    });
}

/// Runs `work` with the window on the main thread, and waits for its answer.
fn with_window(work: fn(&AnyObject) -> bool) -> bool {
    let (answer_to, answer) = mpsc::channel();
    let block = RcBlock::new(move || {
        let done = WINDOW.with_borrow(|window| window.as_deref().is_some_and(work));
        let _ = answer_to.send(done);
    });
    // SAFETY: the block owns a function and a channel's sender, which any thread may drop.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
    answer.recv().unwrap_or(false)
}
