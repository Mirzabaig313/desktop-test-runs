//! The Linux host, over `framebind-host`: an app reaches it through `framebind_desktop::app!`,
//! whose `fn main` calls [`run`] on Linux.
//!
//! The crate builds on every target, so its tests run on any machine: only the OS calls are
//! `cfg(target_os = "linux")`. It holds the start (the panic hook, the app's config from its
//! `app!` line and the start-up check, the app's own folders, the decoder of its picture files, the
//! lab channel's `display` key), and on Linux the
//! Wayland window and its event loop. Three layers keep the window apart from the app:
//!
//! - The shell (`wayland::client`, `event_loop`, Linux only) speaks the Wayland protocol and
//!   polls the descriptors. It builds the `HostCore` at start and hands it to the driver; from
//!   then on it decodes each event into plain numbers, calls only the driver, and carries out
//!   what the driver answers.
//! - The driver (`framebind_host::driver`) takes those numbers and answers what the shell does
//!   next: ask the compositor for a frame, set or cancel the deadline timer. It owns the arming
//!   of the frame source, the size step, the surface slot and the shell's input
//!   (`shell_input`), which holds what of the seat and the keyboard is open.
//! - `HostCore`, inside the driver, is the app.
//!
//! The Wayland surface (`wayland::surface`), the frame source (`wayland::frames`, with the rule
//! that the render thread alone makes requests on the `wl_surface`) and the pure steps, the
//! decoders of the pointer, touch, the cursor and the keyboard among them (`wayland::pointer`,
//! `wayland::touch`, `wayland::cursor`, `wayland::keyboard`), and the input method's text input
//! but for its Wayland objects (`wayland::text_input`), build on every target, so their tests run
//! on a Mac. So do the system's fonts (`fonts`), but for the call that finds
//! `libfontconfig` and the checks of the font folders, and the read of the compositor's keymap
//! (`xkb::keymap_file`), but for `libxkbcommon`, which parses it (`xkb::layout`,
//! `xkb::compose`), the decision when the app is in the background (`background`), and the
//! accessibility tree's pacing and adapter but for AccessKit's adapter itself (`accessibility`).
//! On Linux only: the page lock, over the shared kernel calls of `framebind_host::page_lock` with glibc's
//! constants (`page_lock`), core dumps turned off (`core_dumps`), and `SIGTERM` and `SIGINT` as an
//! ask for the close (`end_signals`).
//!
//! `unsafe_code` is denied at the crate root. The Wayland surface's items
//! (`wayland::surface`, the Vulkan surface of a Wayland window), and in `wayland::client` the
//! function that hands it the Wayland pointers and its one caller, allow it on their own items,
//! with the reason. So do the function that maps a font file (`fonts::files::open_font`) and the
//! modules of `libfontconfig`'s C calls (`fonts::fontconfig`), of
//! `libxkbcommon`'s (`xkb::layout`, `xkb::compose`), of the objects both libraries hand over
//! (`owned_object`) and of the signals' handler (`end_signals`).

#![deny(unsafe_code)]

#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
mod accessibility;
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

pub use run::run;

#[cfg(test)]
mod test_support;

/// The tests of this crate count heap operations over the system allocator, and, while
/// `free_spy::watch` runs, the blocks freed holding a marker text.
#[cfg(test)]
#[global_allocator]
static COUNTING: framebind_host::testing::heap::Counting<framebind_test::free_spy::FreeSpy> =
    framebind_host::testing::heap::Counting::new(framebind_test::free_spy::FreeSpy);
