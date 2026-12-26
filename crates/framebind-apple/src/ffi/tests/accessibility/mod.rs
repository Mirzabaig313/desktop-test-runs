//! The accessibility exports: what every build refuses (here), the glue behind them with the
//! tests' element port (`fake_port.rs`, on the Mac host), and the UIKit port's check of the view
//! (`uikit.rs`, on the Catalyst target). The AppKit port behind them is the `mac_elements` test's.

#[cfg(not(target_os = "ios"))]
mod fake_port;
#[cfg(target_os = "ios")]
mod uikit;

use std::ptr::null_mut;

use super::*;

/// The context the tests hand over with their hook: a number the hook gives back, never read
/// through.
const CONTEXT: usize = 0x5150;

thread_local! {
    /// The calls of [`count_hook`] on this thread that came with [`CONTEXT`].
    static HOOK_CALLS: Cell<u32> = const { Cell::new(0) };
    /// What [`count_hook`] does besides, as a shell's hook that broke its rule would.
    static ON_HOOK: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// The shell's hook: it counts, and runs what the test asked for.
extern "C" fn count_hook(context: *mut c_void) {
    if context.addr() == CONTEXT {
        HOOK_CALLS.set(HOOK_CALLS.get() + 1);
    }
    if let Some(act) = ON_HOOK.get() {
        act();
    }
}

fn hook_calls() -> u32 {
    HOOK_CALLS.get()
}

/// Calls the attach export with `view`, `hook` and the tests' context.
fn attach(host: i64, view: *mut c_void, hook: Option<AccessibilityHookFn>) -> bool {
    let context = std::ptr::without_provenance_mut(CONTEXT);
    // SAFETY: every view the tests pass is null or a live Objective-C object they keep past the
    // host, and `count_hook` reads nothing through its context.
    unsafe { framebind_host_accessibility_attach(host, view, hook, context) }
}

/// The `trees=<n> assistive=<0|1>` lines the report export logs for `assistive`.
fn reported(host: i64, assistive: bool) -> Vec<String> {
    take_lines();
    framebind_host_accessibility_report(host, assistive);
    lines_of(LOG_INFO)
}

/// A host's answers to a handle that names no host, for the two zero-handle tests.
pub(super) fn refuses_a_handle_that_names_no_host(host: i64) {
    let object = NSObject::new();
    assert!(!attach(host, as_ptr(&object), Some(count_hook)));
    framebind_host_accessibility_appear(host, true);
    assert!(framebind_host_accessibility_elements(host).is_null());
    assert!(framebind_host_accessibility_hit_test(host, 1.0, 1.0).is_null());
    assert!(framebind_host_accessibility_focused(host).is_null());
    assert!(!framebind_host_accessibility_flush(host));
    assert!(reported(host, true).is_empty(), "nothing is logged");
    assert_eq!(hook_calls(), 0, "no hook was kept");
}

#[test]
fn attach_refuses_null_and_dead_handles() {
    let host = new_host();
    let object = NSObject::new();
    assert!(!attach(host, null_mut(), Some(count_hook)), "a null view");
    assert!(!attach(host, as_ptr(&object), None), "a null hook");
    assert!(
        framebind_host_accessibility_elements(host).is_null(),
        "nothing is attached"
    );
    assert!(framebind_host_accessibility_focused(host).is_null());
    framebind_host_accessibility_appear(host, true);
    assert!(!framebind_host_accessibility_flush(host));
    assert_eq!(reported(host, false), ["trees=0 assistive=0"]);
    framebind_host_destroy(host);
    assert!(!attach(host, as_ptr(&object), Some(count_hook)));
    assert!(!attach(0, as_ptr(&object), Some(count_hook)));
    assert_eq!(hook_calls(), 0);
}

#[test]
fn a_dead_handle_flush_is_refused() {
    assert!(!framebind_host_accessibility_flush(0));
    let host = new_host();
    framebind_host_destroy(host);
    assert!(!framebind_host_accessibility_flush(host));
}

#[test]
fn a_panicking_question_answers_null() {
    with_process_sink(record, || {
        take_lines();
        PANIC_IN_GUARD.set(true);
        assert!(framebind_host_accessibility_elements(1).is_null());
        PANIC_IN_GUARD.set(true);
        assert!(framebind_host_accessibility_hit_test(1, 1.0, 1.0).is_null());
        PANIC_IN_GUARD.set(true);
        assert!(framebind_host_accessibility_focused(1).is_null());
        assert_eq!(
            lines_of(LOG_ERROR),
            [
                "panic=framebind_host_accessibility_elements",
                "panic=framebind_host_accessibility_hit_test",
                "panic=framebind_host_accessibility_focused"
            ]
        );
    });
}
