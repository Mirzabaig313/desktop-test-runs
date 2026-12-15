// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.

//! UIKit's constants that iOS 17 added, found by name at run time.
//!
//! The app runs from iOS 16. A strong link to a symbol iOS 16 lacks stops the app at launch, so
//! no code names the bindings' statics for these; `dlsym` finds each one, and an absent one
//! answers nothing: iOS 16 gets no toggle trait and no announcement priority.

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

use objc2_foundation::NSString;
use objc2_ui_kit::UIAccessibilityTraits;

/// `RTLD_DEFAULT` of Darwin's `dlfcn.h`, `((void *) -2)`: search every image the process has
/// loaded.
const RTLD_DEFAULT: *mut c_void = std::ptr::without_provenance_mut(usize::MAX - 1);

// SAFETY: `dlsym` is libSystem's, with the C signature of `dlfcn.h` written here.
unsafe extern "C" {
    /// Darwin's `dlsym`: the address of the symbol `symbol` names, or null.
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// The address of the global `name` names, or `None` when no loaded image defines it.
pub(super) fn constant_address(name: &CStr) -> Option<usize> {
    // SAFETY: `RTLD_DEFAULT` is a handle `dlsym` documents, and `name` is a NUL-terminated
    // string that lives for the call. `dlsym` reads nothing else and has no other duty.
    let address = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
    (!address.is_null()).then(|| address.expose_provenance())
}

/// `UIAccessibilityTraitToggleButton` (iOS 17), or 0 where UIKit lacks it.
pub(super) fn toggle_trait() -> UIAccessibilityTraits {
    static TOGGLE: OnceLock<UIAccessibilityTraits> = OnceLock::new();
    *TOGGLE.get_or_init(|| {
        constant_address(c"UIAccessibilityTraitToggleButton").map_or(0, |address| {
            // SAFETY: the symbol is UIKit's `const UIAccessibilityTraits` global (a `u64`),
            // defined for the life of the process, so its address is valid and aligned for one
            // read.
            unsafe { *std::ptr::with_exposed_provenance::<UIAccessibilityTraits>(address) }
        })
    })
}

/// `UIAccessibilitySpeechAttributeAnnouncementPriority` (iOS 17), an attributed string's key.
pub(super) fn priority_key() -> Option<&'static NSString> {
    static KEY: OnceLock<usize> = OnceLock::new();
    string_at(
        *KEY.get_or_init(|| string_address(c"UIAccessibilitySpeechAttributeAnnouncementPriority")),
    )
}

/// `UIAccessibilityPriorityHigh` (iOS 17), the priority key's value for an assertive
/// announcement.
pub(super) fn priority_high() -> Option<&'static NSString> {
    static HIGH: OnceLock<usize> = OnceLock::new();
    string_at(*HIGH.get_or_init(|| string_address(c"UIAccessibilityPriorityHigh")))
}

/// The address of the string a UIKit `NSString * const` global named `name` holds, or 0.
fn string_address(name: &CStr) -> usize {
    constant_address(name).map_or(0, |address| {
        // SAFETY: the symbol is one of UIKit's `NSString * const` globals, defined for the life
        // of the process, so its address is valid and aligned for one read of a pointer.
        let string = unsafe { *std::ptr::with_exposed_provenance::<*const NSString>(address) };
        string.expose_provenance()
    })
}

/// The string at `address`, which `string_address` found, or `None` for 0.
pub(super) fn string_at(address: usize) -> Option<&'static NSString> {
    // SAFETY: a non-zero address is a UIKit constant string, which lives for the process and
    // is never changed.
    unsafe { std::ptr::with_exposed_provenance::<NSString>(address).as_ref() }
}
