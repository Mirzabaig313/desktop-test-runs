// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.

//! UIKit's constants that iOS 17 added. A strong link to one would stop the app at launch on iOS
//! 16, so they are looked up with `dlsym`. iOS 16 gets no toggle trait and no announcement
//! priority.

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

use objc2_foundation::NSString;
use objc2_ui_kit::UIAccessibilityTraits;

/// `RTLD_DEFAULT` of Darwin's `dlfcn.h`, `((void *) -2)`: every image the process has loaded.
const RTLD_DEFAULT: *mut c_void = std::ptr::without_provenance_mut(usize::MAX - 1);

// SAFETY: the signature of `dlfcn.h`.
unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// `None` when no loaded image defines the global `name`.
pub(super) fn constant_address(name: &CStr) -> Option<usize> {
    // SAFETY: a handle `dlsym` documents, and a NUL-terminated string that lives for the call.
    let address = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
    (!address.is_null()).then(|| address.expose_provenance())
}

/// `UIAccessibilityTraitToggleButton`, or 0 before iOS 17.
pub(super) fn toggle_trait() -> UIAccessibilityTraits {
    static TOGGLE: OnceLock<UIAccessibilityTraits> = OnceLock::new();
    *TOGGLE.get_or_init(|| {
        constant_address(c"UIAccessibilityTraitToggleButton").map_or(0, |address| {
            // SAFETY: a `const UIAccessibilityTraits` global of UIKit's, which lives as long as the
            // process.
            unsafe { *std::ptr::with_exposed_provenance::<UIAccessibilityTraits>(address) }
        })
    })
}

/// `UIAccessibilitySpeechAttributeAnnouncementPriority`, from iOS 17.
pub(super) fn priority_key() -> Option<&'static NSString> {
    static KEY: OnceLock<usize> = OnceLock::new();
    string_at(
        *KEY.get_or_init(|| string_address(c"UIAccessibilitySpeechAttributeAnnouncementPriority")),
    )
}

/// `UIAccessibilityPriorityHigh`, from iOS 17.
pub(super) fn priority_high() -> Option<&'static NSString> {
    static HIGH: OnceLock<usize> = OnceLock::new();
    string_at(*HIGH.get_or_init(|| string_address(c"UIAccessibilityPriorityHigh")))
}

/// The address of the string that the `NSString * const` global `name` holds, or 0.
fn string_address(name: &CStr) -> usize {
    constant_address(name).map_or(0, |address| {
        // SAFETY: an `NSString * const` global of UIKit's, which lives as long as the process.
        let string = unsafe { *std::ptr::with_exposed_provenance::<*const NSString>(address) };
        string.expose_provenance()
    })
}

/// The string at an address from [`string_address`], or `None` for 0.
pub(super) fn string_at(address: usize) -> Option<&'static NSString> {
    // SAFETY: an address that is not 0 is a constant string of UIKit's, which is never freed or
    // changed.
    unsafe { std::ptr::with_exposed_provenance::<NSString>(address).as_ref() }
}
