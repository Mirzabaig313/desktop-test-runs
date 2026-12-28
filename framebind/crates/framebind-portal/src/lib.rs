//! The session-bus connection to the Linux desktop portal that Framebind's plugin halves and its
//! Linux host share: made to a Unix socket only, driven by the thread that uses it, and ended so
//! that nothing of it stays. The module `notification` has what the halves that post a notification
//! share.
//!
//! # What is promised
//!
//! Nothing here is: the crate is for the halves of Framebind's own plugins and for
//! `framebind-linux`, outside the version promise that `framebind-core`'s crate doc states, and may
//! change in any release. It holds only what more than one of them needs. The types of `zbus` in its
//! signatures are theirs too, and so is the version of `zbus` that they come from.
//!
//! # Example
//!
//! One use of a connection, on a thread that may block:
//!
//! ```no_run
//! # #[cfg(target_os = "linux")]
//! # fn one_use() -> Option<bool> {
//! use framebind_portal::{Bus, connect, drive, end_connection, portal_object, within};
//! use futures_lite::FutureExt;
//!
//! const BOUND_MS: u32 = 2_000;
//!
//! framebind_portal::block_on(async {
//!     let connection = within(BOUND_MS, connect(&Bus::Session)).await??;
//!     let ask = async {
//!         let path = framebind_portal::PORTAL_PATH;
//!         let portal = portal_object(&connection, path, "org.example.Interface").await?;
//!         portal.call_method("Method", &()).await.ok()
//!     };
//!     // Raced with `drive`, which runs the connection. All of `ask` is dropped with this line.
//!     let answer = within(BOUND_MS, ask.or(drive(&connection))).await.flatten();
//!     end_connection(connection).await;
//!     Some(answer.is_some())
//! })
//! # }
//! ```
//!
//! The host names the app once with [`set_app_id`], and every connection of [`connect`]'s tells the
//! portal that id ([`register`]).
//!
//! On any system but Linux the crate is empty.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(target_os = "linux")]
mod activation;
#[cfg(target_os = "linux")]
mod connection;
#[cfg(target_os = "linux")]
mod identity;
#[cfg(target_os = "linux")]
pub mod notification;
#[cfg(target_os = "linux")]
mod runtime;
#[cfg(target_os = "linux")]
mod socket;

// The private bus in `tests/` names this crate, and unit tests include it too.
#[cfg(all(test, target_os = "linux"))]
extern crate self as framebind_portal;

#[cfg(target_os = "linux")]
pub use activation::{MAX_ACTIVATION_TOKEN_BYTES, keep_activation_token, take_activation_token};
#[cfg(target_os = "linux")]
pub use connection::{
    Bus, Connection, PORTAL, PORTAL_PATH, block_on, connect, connect_without_portal, drive,
    end_connection, error_name, portal_object, within,
};
#[cfg(target_os = "linux")]
pub use identity::{AppIdError, MAX_APP_ID_BYTES, app_id, register, set_app_id, wait_for_app_id};
