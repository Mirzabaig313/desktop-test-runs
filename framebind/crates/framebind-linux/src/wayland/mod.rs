//! The Wayland window: its Vulkan surface, its frame source, its configure step and what the
//! seat's pointer and touches become for the app, built on every target, and on Linux the client
//! that connects, opens the window and runs it on the event loop, with the seat's devices.

#[cfg(target_os = "linux")]
mod client;
pub(crate) mod cursor;
#[cfg_attr(
    all(test, not(target_os = "linux")),
    expect(
        dead_code,
        reason = "`client`, which is Linux-only, is the caller outside the tests"
    )
)]
pub(crate) mod frames;
pub(crate) mod input;
pub(crate) mod keyboard;
pub(crate) mod pointer;
pub(crate) mod seat;
#[cfg(target_os = "linux")]
mod seat_client;
pub(crate) mod surface;
pub(crate) mod touch;
pub(crate) mod window;

#[cfg(target_os = "linux")]
pub(crate) use client::run;
