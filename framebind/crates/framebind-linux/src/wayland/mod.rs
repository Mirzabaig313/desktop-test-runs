//! The Wayland window: its Vulkan surface, its frame source and its configure step, built on
//! every target, and on Linux the client that connects, opens the window and runs it on the
//! event loop.

#[cfg(target_os = "linux")]
mod client;
#[cfg_attr(
    all(test, not(target_os = "linux")),
    expect(
        dead_code,
        reason = "`client`, which is Linux-only, is the caller outside the tests"
    )
)]
pub(crate) mod frames;
pub(crate) mod surface;
pub(crate) mod window;

#[cfg(target_os = "linux")]
pub(crate) use client::run;
