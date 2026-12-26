//! The Wayland window: its Vulkan surface, its frame source, its configure step, what the seat's
//! pointer and touches and the input method's text input become for the app and the clipboard's
//! decisions, built on every target, and on Linux the client that connects, opens the window and
//! runs it on the event loop, with the seat's devices, its text input and the clipboard's objects.

#[cfg(target_os = "linux")]
mod client;
pub(crate) mod clipboard;
pub(crate) mod cursor;
#[cfg(target_os = "linux")]
mod decoration_client;
pub(crate) mod decorations;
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
pub(crate) mod outputs;
pub(crate) mod pointer;
pub(crate) mod scale;
#[cfg(target_os = "linux")]
mod scale_client;
pub(crate) mod seat;
#[cfg(target_os = "linux")]
mod seat_client;
pub(crate) mod surface;
pub(crate) mod text_input;
pub(crate) mod touch;
pub(crate) mod window;

#[cfg(target_os = "linux")]
pub(crate) use client::run;
