//! The UIKit port behind the exports, as far as it goes off the main thread, where a harness test
//! runs: the attach takes a `UIView` and nothing else, and a question answers nothing. What the
//! elements answer is the Catalyst element test's, on the main thread.

use objc2::ClassType;
use objc2::ffi::class_createInstance;
use objc2::runtime::AnyClass;
use objc2_ui_kit::UIView;

use super::*;

/// A `UIView` by its class alone: allocated, never initialised, and never freed, since its
/// `dealloc` would run on state no initialiser set up. The attach asks an object its class and
/// keeps its address, and off the main thread nothing else reaches it.
fn bare_view() -> *mut c_void {
    let class: *const AnyClass = UIView::class();
    // SAFETY: a registered class and no extra bytes; the object is only asked `isKindOfClass:`,
    // which reads its class.
    unsafe { class_createInstance(class, 0) }.cast()
}

#[test]
fn attach_refuses_what_is_not_a_view() {
    let host = new_host();
    let object = NSObject::new();
    let layer = layer();
    assert!(!attach(host, as_ptr(&object), Some(count_hook)));
    assert!(!attach(host, as_ptr(&layer), Some(count_hook)), "a layer");
    let class: *const AnyClass = UIView::class();
    assert!(
        !attach(host, class.cast_mut().cast(), Some(count_hook)),
        "the class itself is no view"
    );
    assert!(
        attach(host, bare_view(), Some(count_hook)),
        "a refusal keeps nothing"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_second_attach_is_refused() {
    let host = new_host();
    assert!(attach(host, bare_view(), Some(count_hook)));
    assert!(!attach(host, bare_view(), Some(count_hook)));
    framebind_host_destroy(host);
}

#[test]
fn off_the_main_thread_a_question_answers_null() {
    let (host, _clock) = home_host();
    assert!(attach(host, bare_view(), Some(count_hook)));
    assert!(framebind_host_accessibility_elements(host).is_null());
    let (x, y) = middle_px(host, "Add one");
    let (x_pt, y_pt) = (f64::from(x / SCALE), f64::from(y / SCALE));
    assert!(framebind_host_accessibility_hit_test(host, x_pt, y_pt).is_null());
    assert!(!framebind_host_accessibility_flush(host));
    assert_eq!(reported(host, false), ["trees=1 assistive=0"]);
    framebind_host_destroy(host);
}
