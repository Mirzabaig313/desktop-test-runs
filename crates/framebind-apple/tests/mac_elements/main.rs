//! The AppKit elements of the native Mac, on the main thread: an `NSView` in a window away from the
//! screen's corner, the exports as a C caller calls them, and each element asked by Objective-C
//! messages as AppKit asks it, over the gallery's real trees.
//!
//! An element answers nothing off the main thread, where a harness runs its tests, so this binary
//! runs with `harness = false` and its own `main` runs each check in turn, in an autorelease pool
//! of its own. It is an integration test, so it links the library as an app does, with the element
//! port that ships. The window is never shown, and nothing is sent to another process: the
//! notifications are recorded by this binary's own `NSAccessibilityPostNotificationWithUserInfo`,
//! which the library's calls reach in AppKit's place.

#[cfg(target_os = "macos")]
mod checks;
#[cfg(target_os = "macos")]
mod notices;
#[cfg(target_os = "macos")]
mod rig;
#[cfg(target_os = "macos")]
mod secrets;

use std::process::ExitCode;

/// Heap operations are counted over the system allocator.
#[global_allocator]
static COUNTING: framebind_host::testing::heap::Counting<std::alloc::System> =
    framebind_host::testing::heap::Counting::new(std::alloc::System);

#[cfg(target_vendor = "apple")]
framebind_apple::app!(
    || framebind_apple::AppConfig::new(framebind_gallery::gallery),
    zero_on_free = off
);

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    use std::panic::catch_unwind;

    if !std::path::Path::new(rig::SYSTEM_FONT).exists() {
        println!("skipped: the system font file is absent");
        return ExitCode::SUCCESS;
    }
    if !rig::has_metal() {
        println!("skipped: no Metal device");
        return ExitCode::SUCCESS;
    }
    let mut failed = 0;
    for (name, check) in checks::ALL.iter().chain(secrets::ALL) {
        let passed = objc2::rc::autoreleasepool(|_| catch_unwind(check)).is_ok();
        println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
        failed += u32::from(!passed);
    }
    let run = checks::ALL.len() + secrets::ALL.len();
    println!("mac_elements: {run} checks, {failed} failed");
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    println!("skipped: AppKit's elements are built for the native Mac only");
    ExitCode::SUCCESS
}
