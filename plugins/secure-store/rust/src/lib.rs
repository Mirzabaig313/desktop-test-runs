//! Keeps an app's small secrets, a token or a wrapped key, by name in the platform's secure store.
//! This is the plugin's Rust half; a platform half answers on the same channel.
//!
//! # What each platform protects
//!
//! The platforms do not protect a secret equally, and no code of this crate changes that:
//!
//! | Platform | Store | Can another program of the same user read or replace the secret? |
//! | --- | --- | --- |
//! | Android | an encrypted file of the app, its key in the Keystore | no |
//! | iPhone | the Keychain | no |
//! | Mac, signed with a provisioning profile | the data protection keychain | no |
//! | Mac, signed ad hoc | none: every call is [`NotSigned`](SecureStoreError::NotSigned) | |
//! | Windows, basic | a file of the app, encrypted by Windows for the signed-in user (DPAPI) | **yes, silently** |
//! | Windows, basic plus the security chip | the same, and under a key in the PC's chip (TPM) | **yes, silently.** The chip stops a copy of the disk, not a program |
//! | Linux | the user's keyring (GNOME Keyring, KWallet and others) | **yes, silently, while the keyring is unlocked** |
//!
//! So an app names the strength it accepts when it makes its store, and there is no store without a
//! named one. **[`SecureStore::app_only`] works on Android, on iPhones and on a properly signed
//! Mac, and stores nothing on Windows and Linux.** [`SecureStore::any_strength`] takes what the
//! platform has. [`SecureStore::in_hardware`] asks on top that hardware holds the key.
//!
//! A platform that gives less is refused before anything is stored, and a secret that was kept in a
//! weaker way is refused when it is read. Nothing falls back by itself. `delete` and `clear` work
//! in every store, so an app can always remove what is not to be there.
//!
//! No platform keeps a secret from the app's own process, its libraries included, or from an
//! administrator. A debug build can be read by a debugger, so it holds test secrets only. The same
//! goes for the iPhone simulator, whose files belong to the Mac's user: `app_only()` works there
//! and protects nothing.
//!
//! # Keep a token
//!
//! ```no_run
//! use std::thread;
//!
//! use framebind_core::plugin::CancelToken;
//! use framebind_plugin_secure_store::{SecureStore, SecureStoreError};
//!
//! // On the UI thread, where the app builds its root: one store, and one token for the session.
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
//! A name has 1 to [`MAX_NAME_BYTES`] bytes of `a` to `z`, `0` to `9`, `.`, `_` and `-` and does
//! not start with a dot. A secret has 1 to [`MAX_SECRET_BYTES`] bytes. An app keeps at most
//! [`MAX_SECRETS`]. An app that has more to protect encrypts it itself and keeps the key here.
//!
//! # What an app does with each answer
//!
//! **No error deletes anything, and none leads to a weaker store.**
//!
//! | Answer | The app |
//! | --- | --- |
//! | [`Unavailable`], [`Locked`], [`Busy`], [`TimedOut`], [`Io`] | tries again later; the secret may be fine. If it lasts, the app lets the user sign in without the stored secret. It makes no new key for old data |
//! | [`KeyLost`], [`Corrupt`] | cannot use the secret now, and asks the user again. **It does not overwrite a secret that has no other copy:** a restored password or profile can make it readable again |
//! | [`KeyLost`] from a **put** (Windows with the chip only) | the chip's key cannot be used on this PC, and old secrets still hang on it. The app deletes only the names whose value it can get again, as in the example below. A secret with no other copy stays until the user decides: a disk that was moved can be read again in its old PC. Not `clear`, which takes everything |
//! | [`UnknownVersion`] | keeps the secret and makes no new key for old data: the app is older than what it found. It asks the user to update the app. `delete` gives the secret up |
//! | [`NoHardware`] | decides by itself: it keeps the secret the basic way with a second line of code, or keeps nothing and asks for the password |
//! | [`TooWeak`] | with `app_only()`: this platform cannot do it, so the app keeps nothing. With `in_hardware()`: the secret is there and is kept in a weaker way; the app moves it, as in the example below |
//! | [`Refused`] | goes on without the secret; the user said no |
//! | [`NotSigned`] | nothing: the developer signs the app with a provisioning profile |
//! | [`BadName`], [`Empty`], [`TooLarge`], [`Full`] | corrects what it asked for |
//! | [`Cancelled`], [`Closed`] | nothing for a get: it ended the call itself, or is closing. A put, a `delete` or a `clear` may have done its work or not, and one that still waited behind another call as the app closed never ran: the app makes it again at the next start |
//! | `Ok(None)`, while the app has data that needs the secret | treats it as a lost secret, not as a first start |
//!
//! The last line matters most to a vault. An iPhone gives no error for a damaged item, and on a new
//! phone the app's files arrive from a backup without their key. An app that makes a new key for
//! `None` loses the old data for good.
//!
//! # On Windows and Linux, what `get` returns is input from outside
//!
//! Another program of the user can put a value of its own under the app's name, also under the
//! security chip, which does not show who wrote a secret, and also before the app's first start. If
//! a vault encrypts new data under a key it read here, and that key was planted, whoever planted it
//! reads the data. So:
//!
//! 1. Check the length and the form of what `get` returns, as of any input from outside.
//! 2. **Check a key against the account before encrypting with it:** decrypt something that is
//!    known to belong to the account, or compare with a check value that the user's password
//!    protects. If it does not fit, use nothing and ask for the password.
//! 3. With no data to check it against, do not use a key that is there. Make a new one.
//! 4. Never take a server's name or address from the store.
//! 5. A token can be planted too: it signs the app in to the planter's account, and what the user
//!    stores then is the planter's to read. So show which account is signed in, and compare it with
//!    the account of the data on the device.
//!
//! A vault that does this, and reads `None` as above:
//!
//! ```
#![doc = include_str!("doc_key_example.rs")]
//! ```
//!
//! `app_only()` avoids the question, since it reads nothing there.
//!
//! # Windows: basic, or with the security chip
//!
//! ```no_run
//! use framebind_plugin_secure_store::SecureStore;
//!
//! // Basic: Windows' encryption for the signed-in user.
//! let basic = SecureStore::any_strength();
//!
//! // Basic plus the PC's security chip. Refused with `NoHardware` where there is none.
//! let chip = SecureStore::any_strength().in_hardware();
//! ```
//!
//! **The protection with the chip is not built:** `in_hardware()` is `NoHardware` on every PC, with
//! a chip or without. What these docs say of the chip is how it is designed.
//!
//! **The chip does not keep other programs of the user out.** `any_strength().in_hardware()` says:
//! I accept that other programs of the user can read it, and I want the key in hardware. With the
//! chip a copy of the disk is worth nothing on another PC, even with the user's password, unless
//! the page file, the hibernation file or a crash dump holds the secret: encrypt the disk.
//!
//! A put protects a secret the way its own store asks for. So a `basic.put` over a secret that is
//! under the chip makes it a basic one.
//!
//! **Do not keep a key that opens a vault by itself on Windows, with either protection. Keep it
//! only encrypted under the user's password or PIN.** Any program that the user runs can read this
//! store without a question. The same holds on Linux. A token that the server can take back is what
//! this store is for.
//!
//! The chip where there is one, and the basic way elsewhere, is the app's own code; no call does it
//! silently. This example is whole and can be copied:
//!
//! ```
#![doc = include_str!("doc_example.rs")]
//! ```
//!
//! - **Only `NoHardware` leads to the basic way.** A chip that is there and fails, or is not ready,
//!   is `Unavailable`, and the app tries again. Whoever can switch the chip off in the PC's
//!   firmware can lead such an app to the basic way, so an app that must never go there leaves that
//!   line out.
//! - **`NAMES` holds what a sign-in gives back,** and no more. A secret under the chip that is not
//!   in it keeps every `save` at `KeyLost` until the user agreed to delete it.
//! - **After the chip was cleared,** `load` is `KeyLost`, the app lets the user sign in, and `save`
//!   stores the new token. Without the `KeyLost` arm every later `save` fails on this PC.
//! - **The move from basic to the chip** runs at each start, because a secret can get there late:
//!   from an older version of the app, or from a day when the chip was off.
//! - **Two threads or two processes.** Between the read and the put of a move another one can store
//!   a newer token, which the move then overwrites with the older one. The lock in `Stores` keeps
//!   two threads apart, as long as every clone is of one `Stores`. It does not reach another
//!   process: an app that runs twice at once makes the move in one of them only.
//! - **The old copy is not undone.** Backups and unused parts of the disk can still hold it. Where
//!   that matters, the app gets a new token or key and stores that.
//!
//! On the other platforms both stores keep a secret in the same way, and `in_hardware()` only
//! refuses: on Linux always, so the example keeps the secret in the keyring there.
//!
//! # What stays, and what shows
//!
//! - **Names are not encrypted.** So a name tells nothing about the user: no address, no account.
//! - **On Android, while the phone is locked,** code that runs as the app, and root, can read the
//!   secrets once the user has unlocked the phone after its last start. So can a tool that breaks
//!   into a phone that was taken in that state. Before that first unlock every call is `Locked`.
//! - **On Android** a phone can keep the key and no longer be able to use it. Every get and put is
//!   then `Unavailable` until the app calls `clear`, which gives up every secret and lets the next
//!   put make a new key.
//! - **On a Mac** other programs are kept out only of an app that is built with the hardened
//!   runtime. Without it one can run its code inside the app, and `Readers::ThisApp` says more than
//!   is true.
//! - **After `clear`** an old backup can still be opened on Windows and Linux, with the user's
//!   password. Where that matters, the app has its server take the token back.
//! - **A store that hangs** is `Busy` until the app is started again, for `delete` and `clear` too.
//!   A sign-out that gets it tries again, at the next start at the latest.
//!
//! # Memory
//!
//! Every buffer of this crate that held a secret is wiped as soon as it is used: the request, the
//! reply, a [`Secret`], and an answer that came too late. The caller's own bytes, and what the
//! operating system copies, are not this crate's to wipe. Nothing is logged, and no error holds a
//! name or a byte of a secret.
//!
//! # Platform halves
//!
//! With no platform half registered every call is `Unavailable`. A half is registered with
//! `AppConfig::platform_half`, or on Android listed by the app's activity. One written in Rust
//! stands on [`platform`].
//!
//! [`Unavailable`]: SecureStoreError::Unavailable
//! [`Locked`]: SecureStoreError::Locked
//! [`Busy`]: SecureStoreError::Busy
//! [`TimedOut`]: SecureStoreError::TimedOut
//! [`Io`]: SecureStoreError::Io
//! [`KeyLost`]: SecureStoreError::KeyLost
//! [`Corrupt`]: SecureStoreError::Corrupt
//! [`UnknownVersion`]: SecureStoreError::UnknownVersion
//! [`NoHardware`]: SecureStoreError::NoHardware
//! [`TooWeak`]: SecureStoreError::TooWeak
//! [`Refused`]: SecureStoreError::Refused
//! [`NotSigned`]: SecureStoreError::NotSigned
//! [`BadName`]: SecureStoreError::BadName
//! [`Empty`]: SecureStoreError::Empty
//! [`TooLarge`]: SecureStoreError::TooLarge
//! [`Full`]: SecureStoreError::Full
//! [`Cancelled`]: SecureStoreError::Cancelled
//! [`Closed`]: SecureStoreError::Closed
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
mod wire;

pub use error::SecureStoreError;
pub use limits::{
    CALL_DEADLINE_MS, MAX_MESSAGE_BYTES, MAX_NAME_BYTES, MAX_SECRET_BYTES, MAX_SECRETS,
};
pub use secret::Secret;
pub use security::{KeyHolder, Readers, StoreSecurity};
pub use store::SecureStore;

use framebind_core::plugin::Channel;

/// The plugin's channel: `framebind.secure_store`, sensitive, with [`MAX_MESSAGE_BYTES`] as its
/// limit. Every platform half declares the same three.
pub const CHANNEL: Channel =
    Channel::secret("framebind.secure_store").max_message(MAX_MESSAGE_BYTES);

/// The docs' example names the crate as an app does, and a test runs it.
#[cfg(test)]
extern crate self as framebind_plugin_secure_store;

#[cfg(test)]
mod tests;
