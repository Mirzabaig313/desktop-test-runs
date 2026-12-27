//! Security framework's four `SecItem` functions, and the constants for them, declared by hand.
//!
//! Each was read in the macOS 27.0 SDK, in `Security.framework/Headers/SecItem.h`, at the line its
//! comment names; the iOS 27.0 SDK has the same file. Each is there from macOS 10.15 and iOS 13.0
//! or earlier, below the deployment targets (macOS 14.0, iOS 16.0).
//!
//! A `CFDictionaryRef` is an `NSDictionary`, a `CFStringRef` an `NSString` and a `CFTypeRef` any
//! object: Apple's toll-free bridging, which the header marks with `CF_BRIDGED_TYPE`.

use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSString};

/// `CFDictionaryRef`.
pub(super) type Dictionary = NSDictionary<NSString, AnyObject>;

/// `MacTypes.h:281`: `typedef SInt32 OSStatus`.
pub(super) type OSStatus = i32;

// SAFETY: each function has the C signature of the header line that its comment names, with the
// types above. A dictionary is only read, for the time of the call. Each constant is a
// `CFStringRef` that the framework sets when it is loaded and never changes or frees.
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    /// `SecItem.h:1178`: `OSStatus SecItemCopyMatching(CFDictionaryRef query, CFTypeRef *result)`.
    /// `result` may be null (`__nullable`); else the caller owns the object that it gets
    /// (`CF_RETURNS_RETAINED`).
    pub(super) fn SecItemCopyMatching(query: &Dictionary, result: *mut *mut AnyObject) -> OSStatus;
    /// `SecItem.h:1227`: `OSStatus SecItemAdd(CFDictionaryRef attributes, CFTypeRef *result)`.
    /// `result` may be null.
    pub(super) fn SecItemAdd(attributes: &Dictionary, result: *mut *mut AnyObject) -> OSStatus;
    /// `SecItem.h:1246`: `OSStatus SecItemUpdate(CFDictionaryRef query,
    /// CFDictionaryRef attributesToUpdate)`.
    pub(super) fn SecItemUpdate(query: &Dictionary, attributes_to_update: &Dictionary) -> OSStatus;
    /// `SecItem.h:1277`: `OSStatus SecItemDelete(CFDictionaryRef query)`.
    pub(super) fn SecItemDelete(query: &Dictionary) -> OSStatus;

    /// `SecItem.h:53`.
    pub(super) static kSecClass: &'static NSString;
    /// `SecItem.h:70`.
    pub(super) static kSecClassGenericPassword: &'static NSString;
    /// `SecItem.h:448`.
    pub(super) static kSecAttrAccessible: &'static NSString;
    /// `SecItem.h:456`.
    pub(super) static kSecAttrSynchronizable: &'static NSString;
    /// `SecItem.h:478`.
    pub(super) static kSecAttrAccount: &'static NSString;
    /// `SecItem.h:480`.
    pub(super) static kSecAttrService: &'static NSString;
    /// `SecItem.h:613`.
    pub(super) static kSecAttrAccessibleWhenUnlockedThisDeviceOnly: &'static NSString;
    /// `SecItem.h:926`.
    pub(super) static kSecMatchLimit: &'static NSString;
    /// `SecItem.h:928`.
    pub(super) static kSecMatchLimitOne: &'static NSString;
    /// `SecItem.h:930`.
    pub(super) static kSecMatchLimitAll: &'static NSString;
    /// `SecItem.h:964`.
    pub(super) static kSecReturnData: &'static NSString;
    /// `SecItem.h:970`.
    pub(super) static kSecReturnPersistentRef: &'static NSString;
    /// `SecItem.h:991`.
    pub(super) static kSecValueData: &'static NSString;
    /// `SecItem.h:1055`.
    pub(super) static kSecUseDataProtectionKeychain: &'static NSString;
}
