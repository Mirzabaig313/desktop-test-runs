//! The Linux host of Framebind. An app reaches it through `framebind_desktop::app!`, whose `fn
//! main` calls [`run`] on Linux.
//!
//! Three layers keep the window apart from the app:
//!
//! - The shell (`wayland::client`, `event_loop`) speaks Wayland and polls the descriptors. It turns
//!   events into plain numbers, calls only the driver, and does what the driver answers.
//! - The driver (`framebind_host::driver`) decides when to ask for a frame and when to set the
//!   deadline timer. It also holds the open input state of the seat and the keyboard
//!   (`shell_input`).
//! - `HostCore`, inside the driver, is the app.
//!
//! Only OS calls are `cfg(target_os = "linux")`. The rest builds everywhere, so its tests run on
//! any machine. `unsafe_code` is denied here and allowed, with a reason, where a C library is
//! called.

#![deny(unsafe_code)]

#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod background;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod check;
#[cfg(target_os = "linux")]
mod core_dumps;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod dbus;
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "glibc's `sigaction`, which `rustix` has not, and the write of a signal's handler"
)]
mod end_signals;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod event_loop;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod fonts;
#[cfg(any(target_os = "linux", all(test, unix)))]
#[expect(
    unsafe_code,
    reason = "the one release of a C library's object (# Safety of `Owned::new`)"
)]
mod owned_object;
#[cfg(target_os = "linux")]
mod page_lock;
mod run;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod shell_input;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod wake;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod wayland;
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod xkb;

#[cfg(all(fuzzing, target_os = "linux"))]
#[doc(hidden)]
pub use dbus::fuzz_entry;
pub use run::run;

#[cfg(test)]
mod test_support;

/// Counts heap operations in the tests, and finds freed blocks that still hold a marker text
/// (`free_spy::watch`).
#[cfg(test)]
#[global_allocator]
static COUNTING: framebind_host::testing::heap::Counting<framebind_test::free_spy::FreeSpy> =
    framebind_host::testing::heap::Counting::new(framebind_test::free_spy::FreeSpy);
