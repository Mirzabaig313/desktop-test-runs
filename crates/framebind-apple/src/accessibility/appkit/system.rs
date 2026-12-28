//! The parts of AppKit that the accessibility elements need, declared by hand from the headers
//! named below. All exist since macOS 10.13 or earlier.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, extern_class, extern_methods, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSDictionary, NSString};

extern_class!(
    /// `NSResponder.h`: `NS_SWIFT_UI_ACTOR @interface NSResponder : NSObject`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub(crate) struct NSResponder;
);

extern_class!(
    /// `NSView.h`: `@interface NSView : NSResponder`.
    #[unsafe(super(NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    pub(crate) struct NSView;
);

impl NSView {
    extern_methods!(
        // SAFETY: `NSView.h`: `@property NSRect bounds`. An `NSRect` is a `CGRect`.
        #[unsafe(method(bounds))]
        pub(crate) fn bounds(&self) -> CGRect;

        // SAFETY: `NSView.h`: `@property (getter=isFlipped, readonly) BOOL flipped`.
        #[unsafe(method(isFlipped))]
        pub(crate) fn is_flipped(&self) -> bool;

        // SAFETY: `NSView.h`: `@property (nullable, readonly, unsafe_unretained) NSWindow *window`.
        #[unsafe(method(window))]
        pub(crate) fn window(&self) -> Option<Retained<AnyObject>>;
    );
}

extern_class!(
    /// `NSAccessibilityElement.h`: `@interface NSAccessibilityElement : NSObject <NSAccessibility>`.
    #[unsafe(super(NSObject))]
    pub(crate) struct NSAccessibilityElement;
);

extern_class!(
    /// `NSAccessibilityCustomAction.h`: `@interface NSAccessibilityCustomAction : NSObject`.
    #[unsafe(super(NSObject))]
    pub(crate) struct NSAccessibilityCustomAction;
);

// SAFETY: each signature is the one of `NSAccessibility.h`, quoted above it. An `NSRect` is a
// `CGRect`, and roles, subroles and notification names are `NSString`s.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    /// `NSRect NSAccessibilityFrameInView(NSView *parentView, NSRect frame)`
    fn NSAccessibilityFrameInView(view: &NSView, frame: CGRect) -> CGRect;
    /// `_Nullable id NSAccessibilityUnignoredAncestor(id element)`
    fn NSAccessibilityUnignoredAncestor(element: &AnyObject) -> *mut AnyObject;
    /// `NSString * _Nullable NSAccessibilityRoleDescription(NSAccessibilityRole role,
    /// NSAccessibilitySubrole _Nullable subrole)`
    fn NSAccessibilityRoleDescription(role: &NSString, subrole: Option<&NSString>)
    -> *mut NSString;
    /// `void NSAccessibilityPostNotificationWithUserInfo(id element,
    /// NSAccessibilityNotificationName notification, NSDictionary * _Nullable userInfo)`
    fn NSAccessibilityPostNotificationWithUserInfo(
        element: &AnyObject,
        notification: &NSString,
        user_info: Option<&NSDictionary<NSString, AnyObject>>,
    );
}

/// From the view's coordinates to the screen's.
pub(super) fn frame_on_screen(view: &NSView, frame: CGRect) -> CGRect {
    // SAFETY: a live view, on the main thread, since `NSView` is main thread only.
    unsafe { NSAccessibilityFrameInView(view, frame) }
}

/// The nearest object at or above `view` that assistive technologies see, usually the window.
pub(super) fn unignored_ancestor(view: &NSView) -> Option<Retained<AnyObject>> {
    // SAFETY: a live view on the main thread. The answer is nil or an object at +0, retained at
    // once.
    unsafe { Retained::retain_autoreleased(NSAccessibilityUnignoredAncestor(view)) }
}

/// The application object. `None` in a process with no AppKit linked.
pub(super) fn application(_mtm: MainThreadMarker) -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"NSApplication")?;
    // SAFETY: `+[NSApplication sharedApplication]` takes nothing. The marker proves the main
    // thread.
    Some(unsafe { msg_send![class, sharedApplication] })
}

/// How the system says `role` and `subrole` in the user's language.
pub(super) fn role_description(role: &str, subrole: &str) -> Option<Retained<NSString>> {
    let (role, subrole) = (NSString::from_str(role), NSString::from_str(subrole));
    // SAFETY: two live strings. The answer is nil or a string at +0, retained at once.
    unsafe { Retained::retain_autoreleased(NSAccessibilityRoleDescription(&role, Some(&subrole))) }
}

///
/// # Safety
/// `user_info` holds for each key the value type AppKit documents for it.
pub(super) unsafe fn post_notification(
    element: &AnyObject,
    name: &str,
    user_info: Option<&NSDictionary<NSString, AnyObject>>,
) {
    // SAFETY: live objects for the call. The values are the caller's duty.
    unsafe {
        NSAccessibilityPostNotificationWithUserInfo(element, &NSString::from_str(name), user_info);
    }
}
