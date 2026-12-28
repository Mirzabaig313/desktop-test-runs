//! An app with no window, and a notification center's delegate of its own that lets everything
//! through.

use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{ClassType, class, define_class, msg_send};
use objc2_foundation::{NSBundle, NSOperationQueue};

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and the class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindCheckDelegate"]
    /// Shows every notification, in the list and as a banner.
    struct OwnDelegate;

    impl OwnDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &AnyObject,
            _notification: &AnyObject,
            completion: &DynBlock<dyn Fn(usize)>,
        ) {
            completion.call((1 << 3 | 1 << 4,));
        }
    }
);

/// Sets the app's own delegate, as an app does when it launches. Main thread.
pub fn set_own_delegate() {
    // SAFETY: `UNUserNotificationCenter.h:42,48`, on the main thread, in a program with a bundle
    // identifier; the property is weak, so the object is kept for the life of the process.
    unsafe {
        let delegate: Retained<OwnDelegate> = msg_send![OwnDelegate::class(), new];
        let center: Retained<AnyObject> =
            msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
        let () = msg_send![&center, setDelegate: &*delegate];
        std::mem::forget(delegate);
    }
}

fn shared() -> Retained<AnyObject> {
    // SAFETY: `AppKit/NSApplication.h`'s `sharedApplication`, on the main thread.
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

/// Runs the app on the main thread until it ends.
pub fn run(is_in_front: bool) {
    let app = shared();
    // SAFETY: `AppKit/NSApplication.h`'s `setActivationPolicy:` with the regular policy, 0,
    // `activateIgnoringOtherApps:` and `run`, on the main thread.
    unsafe {
        let _: Bool = msg_send![&app, setActivationPolicy: 0_isize];
        if is_in_front {
            let () = msg_send![&app, activateIgnoringOtherApps: Bool::YES];
        }
        let () = msg_send![&app, run];
    }
}

/// Brings the app to the front after the person typed in another app's window: by a call of its
/// own, which the system can refuse, and then as a click on its icon in the Dock does.
pub fn come_to_front() {
    let block = RcBlock::new(|| {
        // SAFETY: as in `run`, on the main thread.
        let () = unsafe { msg_send![&shared(), activateIgnoringOtherApps: Bool::YES] };
    });
    // SAFETY: the block owns nothing, and the main queue calls it.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
    thread::sleep(Duration::from_millis(500));
    if is_in_front() {
        return;
    }
    let path = autoreleasepool(|_| NSBundle::mainBundle().bundlePath().to_string());
    let _ = Command::new("/usr/bin/open")
        .arg(path)
        .stderr(Stdio::null())
        .status();
    thread::sleep(Duration::from_secs(1));
}

/// Whether the app is the one in front.
pub fn is_in_front() -> bool {
    let (told_to, told) = channel();
    let block = RcBlock::new(move || {
        // SAFETY: `AppKit/NSApplication.h`'s `isActive`, on the main thread.
        let is_active: Bool = unsafe { msg_send![&shared(), isActive] };
        let _ = told_to.send(is_active.as_bool());
    });
    // SAFETY: the block owns a `Sender` alone, which may cross threads, and the main queue calls
    // it.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
    told.recv().unwrap_or(false)
}

/// Quits as an app does: `before` and then the end of the process, both on the main thread.
pub fn quit(before: impl Fn() + Send + 'static) {
    let block = RcBlock::new(move || {
        before();
        // SAFETY: `AppKit/NSApplication.h`'s `terminate:`, on the main thread.
        let () = unsafe { msg_send![&shared(), terminate: None::<&AnyObject>] };
    });
    // SAFETY: the block owns `before` alone, which may cross threads, and the main queue calls it.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
}
