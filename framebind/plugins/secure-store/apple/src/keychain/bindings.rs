//! Security framework's four `SecItem` functions and their constants, from
//! `Security.framework/Headers/SecItem.h` of the macOS 27.0 SDK. All are there from macOS 10.15 and
//! iOS 13.0 or earlier.
//!
//! By Apple's toll-free bridging a `CFDictionaryRef` is an `NSDictionary`, a `CFStringRef` an
//! `NSString` and a `CFTypeRef` any object.

use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSString};

pub(super) type Dictionary = NSDictionary<NSString, AnyObject>;

pub(super) type OSStatus = i32;

// SAFETY: each function has its C signature in `SecItem.h`, with the types above. A dictionary is
// only read, for the time of the call. Each constant is a `CFStringRef` that the framework sets
// when it is loaded and never changes or frees.
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    /// `OSStatus SecItemCopyMatching(CFDictionaryRef query, CFTypeRef *result)`. `result` may be
    /// null; else the caller owns the object that it gets (`CF_RETURNS_RETAINED`).
    pub(super) fn SecItemCopyMatching(query: &Dictionary, result: *mut *mut AnyObject) -> OSStatus;
    /// `OSStatus SecItemAdd(CFDictionaryRef attributes, CFTypeRef *result)`. `result` may be null.
    pub(super) fn SecItemAdd(attributes: &Dictionary, result: *mut *mut AnyObject) -> OSStatus;
    /// `OSStatus SecItemUpdate(CFDictionaryRef query, CFDictionaryRef attributesToUpdate)`.
    pub(super) fn SecItemUpdate(query: &Dictionary, attributes_to_update: &Dictionary) -> OSStatus;
    /// `OSStatus SecItemDelete(CFDictionaryRef query)`.
    pub(super) fn SecItemDelete(query: &Dictionary) -> OSStatus;

    pub(super) static kSecClass: &'static NSString;
    pub(super) static kSecClassGenericPassword: &'static NSString;
    pub(super) static kSecAttrAccessible: &'static NSString;
    pub(super) static kSecAttrSynchronizable: &'static NSString;
    pub(super) static kSecAttrAccount: &'static NSString;
    pub(super) static kSecAttrService: &'static NSString;
    pub(super) static kSecAttrAccessibleWhenUnlockedThisDeviceOnly: &'static NSString;
    pub(super) static kSecMatchLimit: &'static NSString;
    pub(super) static kSecMatchLimitOne: &'static NSString;
    pub(super) static kSecMatchLimitAll: &'static NSString;
    pub(super) static kSecReturnData: &'static NSString;
    pub(super) static kSecReturnPersistentRef: &'static NSString;
    pub(super) static kSecValueData: &'static NSString;
    pub(super) static kSecUseDataProtectionKeychain: &'static NSString;
}
