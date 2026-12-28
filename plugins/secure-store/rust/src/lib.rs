//! Keeps an app's small secrets, such as a token or a wrapped key, by name in the platform's secure
//! store. This is the plugin's Rust half; a platform half answers on the same channel.
//!
//! # What each platform protects
//!
//! | Platform | Store | Can another program of the same user read or replace the secret? |
//! | --- | --- | --- |
//! | Android | an encrypted file of the app, its key in the Keystore | no |
//! | iPhone | the Keychain | no |
//! | Mac, signed with a provisioning profile | the data protection keychain | no |
//! | Mac, signed ad hoc | none: every call is [`NotSigned`](SecureStoreError::NotSigned) | |
//! | Windows | a file of the app, encrypted by Windows for the signed-in user (DPAPI) | **yes, silently** |
//! | Linux | the user's keyring (GNOME Keyring, KWallet and others) | **yes, silently, while the keyring is unlocked** |
//!
//! An app names the strength it accepts when it makes its store. **[`SecureStore::app_only`] works
//! on Android, on iPhones and on a properly signed Mac, and stores nothing on Windows and Linux.**
//! [`SecureStore::any_strength`] takes what the platform has. [`SecureStore::in_hardware`] also
//! requires that hardware holds the key.
//!
//! A platform that gives less is refused before anything is stored or read. Nothing falls back by
//! itself. `delete` and `clear` work in every store.
//!
//! No platform keeps a secret from the app's own process, its libraries included, or from an
//! administrator. A debugger can read a debug build, and the files of the iPhone simulator belong
//! to the Mac's user: use test secrets in both. `app_only()` works in the simulator and protects
//! nothing there.
//!
//! # Keep a token
//!
//! ```no_run
//! use std::thread;
//!
//! use framebind_core::plugin::CancelToken;
//! use framebind_plugin_secure_store::{SecureStore, SecureStoreError};
//!
//! // On the UI thread, where the app builds its root.
//! let store = SecureStore::app_only();
//! let session = CancelToken::new();
//!
//! // On a worker thread, after the first screen is built.
//! let _worker = thread::spawn(move || -> Result<(), SecureStoreError> {
//!     store.put("refresh-token", b"the token's bytes", &session)?;
//!     if let Some(token) = store.get("refresh-token", &session)? {
//!         // `token` wipes itself when it drops.
//!         let _bytes: &[u8] = token.expose();
//!     }
//!     Ok(())
//! });
//! ```
//!
//! A name has 1 to [`MAX_NAME_BYTES`] bytes of `a` to `z`, `0` to `9`, `.`, `_` and `-`, and does
//! not start with a dot. A secret has 1 to [`MAX_SECRET_BYTES`] bytes, and an app keeps at most
//! [`MAX_SECRETS`]. An app with more to protect encrypts it itself and keeps the key here.
//!
//! # When a secret does not come back
//!
//! **No error deletes anything, and none leads to a weaker store.** [`SecureStoreError`] says what
//! to do about each.
//!
//! **`Ok(None)` while the app has data that needs the secret means that the secret is lost, not
//! that this is a first start.** An iPhone gives no error for a damaged item, and on a new phone
//! the app's files arrive from a backup without their key. An app that makes a new key for `None`
//! loses the old data for good.
//!
//! # On Windows and Linux, `get` returns untrusted input
//!
//! Another program of the user can put a value of its own under the app's name, even before the
//! app's first start. If a vault encrypts new data with a planted key, whoever planted it can read
//! that data. So:
//!
//! 1. Check the length and the form of what `get` returns.
//! 2. **Check a key against the account before encrypting with it:** decrypt something that is
//!    known to belong to the account, or compare with a check value that the user's password
//!    protects. If it does not fit, use nothing and ask for the password.
//! 3. With no data to check it against, do not use a key that is there. Make a new one.
//! 4. Never take a server's name or address from the store.
//! 5. A planted token signs the app in to the planter's account, who can then read what the user
//!    stores. Show which account is signed in, and compare it with the account of the data on the
//!    device.
//!
//! A vault that does this, and reads `None` as a lost key:
//!
//! ```
#![doc = include_str!("doc_key_example.rs")]
//! ```
//!
//! `app_only()` avoids the question: it reads nothing on Windows and Linux.
//!
//! **Do not keep a key there that opens a vault by itself.** Any program that the user runs can
//! read it. Keep it only encrypted under the user's password or PIN. A token that the server can
//! revoke is what the store is for on these systems.
//!
//! # Hardware first
//!
//! ```no_run
//! use framebind_plugin_secure_store::SecureStore;
//!
//! let basic = SecureStore::any_strength();
//! let chip = SecureStore::any_strength().in_hardware();
//! ```
//!
//! **On Windows and Linux `in_hardware()` is always [`NoHardware`](SecureStoreError::NoHardware).**
//! Protection with a PC's security chip is not built. Hardware does not keep other programs of the
//! user out: it makes a copy of the data worthless on another device.
//!
//! An app that wants hardware where there is some, and accepts the basic way elsewhere, says so in
//! its own code:
//!
//! ```
#![doc = include_str!("doc_example.rs")]
//! ```
//!
//! - **Only `NoHardware` leads to the basic way.** Hardware that is there and fails, or is not
//!   ready, is `Unavailable`, and the app tries again. An app that must never go the basic way
//!   leaves that line out.
//! - **The `KeyLost` arm is for a security chip that was cleared.** No put of this version answers
//!   `KeyLost`. `NAMES` holds only what a sign-in gives back: another secret under the lost key
//!   keeps every `save` at `KeyLost` until the user agreed to delete it.
//! - **The lock in `Stores` keeps two threads apart,** as long as every clone is of one `Stores`.
//!   It does not reach another process.
//!
//! # What stays, and what shows
//!
//! - **Names are not encrypted.** Put nothing about the user into one.
//! - **On Android, while the phone is locked,** code that runs as the app, and root, can read the
//!   secrets once the user has unlocked the phone after its last start. So can a tool that breaks
//!   into a phone that was taken in that state. Before that first unlock every call is `Locked`.
//! - **On Android** a phone can keep the key and no longer be able to use it. Every get and put is
//!   then `Unavailable` until the app calls `clear`, which gives up every secret and lets the next
//!   put make a new key.
//! - **On a Mac** other programs are kept out only of an app with the hardened runtime. Without it
//!   another program can run its code inside the app, although `security` says
//!   [`Readers::ThisApp`].
//! - **After `clear`** an old backup can still be opened on Windows and Linux with the user's
//!   password. Where that matters, have the server revoke the token.
//! - **A store that hangs** is `Busy` until the app is started again, for `delete` and `clear` too.
//!   A sign-out that gets it has to try again, at the next start at the latest.
//!
//! # Memory
//!
//! Every buffer of this crate that held a secret is wiped as soon as it is used: the request, the
//! reply, a [`Secret`], and an answer that came too late. The caller's own bytes, and what the
//! operating system copies, are not this crate's to wipe. Nothing is logged.
//!
//! # In an app's tests
//!
//! `testing::MemoryStore` keeps secrets in memory and can fail as the systems' stores do. It is not
//! in a release build.
//!
//! # Platform halves
//!
//! With no platform half registered every call is `Unavailable`. A half is registered with
//! `AppConfig::platform_half`, or on Android listed by the app's activity. One written in Rust uses
//! [`platform`].
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod error;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
mod limits;
pub mod platform;
mod rules;
mod secret;
mod security;
mod store;
mod strength;
#[cfg(debug_assertions)]
pub mod testing;
mod wire;

pub use error::SecureStoreError;
pub use limits::{
    CALL_DEADLINE_MS, MAX_MESSAGE_BYTES, MAX_NAME_BYTES, MAX_SECRET_BYTES, MAX_SECRETS,
};
pub use secret::Secret;
pub use security::{KeyHolder, Readers, StoreSecurity};
pub use store::SecureStore;

use framebind_core::plugin::Channel;

/// The plugin's channel. Every platform half declares the same name, sensitivity and limit.
pub const CHANNEL: Channel =
    Channel::secret("framebind.secure_store").max_message(MAX_MESSAGE_BYTES);

/// The docs' examples name the crate as an app does, and a test runs them.
#[cfg(test)]
extern crate self as framebind_plugin_secure_store;

#[cfg(test)]
mod tests;
