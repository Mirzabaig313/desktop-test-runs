//! The values of this Mac that need no app: the kernel's, the version, and what a program with no
//! bundle is told. No test asks UserNotifications anything.

use std::ptr;
use std::sync::mpsc::sync_channel;

use objc2::rc::Retained;
use objc2::{AnyThread, msg_send};
use objc2_foundation::NSString;

use super::{AppleSystem, status_of, tell, text_of, wait_for};
use crate::source::{OLDER_MODEL, PRODUCT, System};

#[test]
fn the_kernel_names_the_model() {
    let older = AppleSystem.kernel_text(OLDER_MODEL).expect("a model");
    assert!(older.contains(','), "{older}");
    if let Some(product) = AppleSystem.kernel_text(PRODUCT) {
        assert!(product.contains(','), "{product}");
    }
}

#[test]
fn a_value_that_is_no_text_is_none() {
    assert_eq!(AppleSystem.kernel_text(c"hw.framebind_none"), None);
    // Past the cap: the kernel refuses the short buffer.
    assert_eq!(AppleSystem.kernel_text(c"kern.proc.all"), None);
}

#[test]
fn the_version_is_a_supported_one() {
    // The oldest systems a Framebind app runs on are iOS 16 and macOS 14.
    assert!(AppleSystem.os_version()[0] >= 14);
}

#[test]
fn a_program_with_no_bundle_asks_nothing() {
    assert_eq!(AppleSystem.app_version(), None);
    AppleSystem.ask_for_notifications();
    assert_eq!(AppleSystem.authorization_status(), None);
}

#[test]
fn a_handler_with_no_value_ends_the_wait() {
    assert_eq!(status_of(ptr::null_mut()), None);
    let (to, from) = sync_channel::<isize>(1);
    tell(&to, || panic!("a handler's fault"));
    tell(&to, || None);
    drop(to);
    assert_eq!(wait_for(&from), None);
}

#[test]
fn a_text_with_no_utf8_form_is_none() {
    assert_eq!(text_of(&NSString::from_str("1.2")).as_deref(), Some("1.2"));
    let half_pair = [0xd800_u16];
    // SAFETY: `initWithCharacters:length:` copies that many UTF-16 units
    // (`Foundation/NSString.h:945`).
    let broken: Retained<NSString> = unsafe {
        msg_send![NSString::alloc(), initWithCharacters: half_pair.as_ptr(), length: 1_usize]
    };
    assert_eq!(text_of(&broken), None);
}
