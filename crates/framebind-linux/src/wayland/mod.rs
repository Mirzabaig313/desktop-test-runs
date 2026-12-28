//! The Wayland window. The `*_client` modules hold the Wayland objects and are Linux-only. The
//! others hold the decisions and build on every target.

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
