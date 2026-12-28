//! The secure store plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): an
//! app's secrets as items of the **data protection keychain**, and of no other.
//!
//! An app registers one [`SecureStoreHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_secure_store`, which asks:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_secure_store_apple::SecureStoreHalf;
//!     AppConfig::new(root).platform_half(SecureStoreHalf::new())
//! });
//! ```
//!
//! The app links the Security framework itself, as `[package.metadata.framebind.apple]` in the
//! crate's manifest says. Off Apple systems the crate builds, and its half answers as if none were
//! registered.
//!
//! # What an app has to know
//!
//! - **A Mac app needs a signature with a provisioning profile.** An unsigned one, and one signed
//!   ad hoc, gets `NotSigned` from every call. The login keychain is never used in its place.
//! - **A secret can be read while the device is unlocked, and on this device only.** It is not in
//!   iCloud Keychain, and a backup restored to another device brings the app's files without it. So
//!   `None` in an app that has data means a lost secret, not a first start.
//! - **A damaged item reads `None`.** Apple's keychain treats an item that it cannot decode as
//!   absent and deletes it.
//! - **On an iPhone a new install starts empty.** The system keeps an app's items when the app is
//!   deleted, so the first call of a new install erases them. It knows a new install by one missing
//!   file, `secure-store-installed` in the app's Application Support folder. **An app also loses
//!   its secrets at its next start when that file is gone for another reason:** the app deleted it
//!   or emptied that folder and stored nothing after that, or the phone was restored without it
//!   (the app keeps the folder out of the backup, the user turned the app off in iCloud Backup, or
//!   the app's data did not arrive).
//! - **On a Mac nothing is erased,** also not by an iPhone app that runs there. **An app's Mac
//!   build and its iPhone app share their secrets on one Mac:** a put or a `clear` of one is one of
//!   both.
//! - **An access group in the signature shares secrets.** They go into the first entry of
//!   `keychain-access-groups`, or into the app's own group when there is none. When other apps of
//!   the developer have that first entry too, they can read the secrets, although `security()` says
//!   `ThisApp`. When a later version loses the entry, the secrets in it read `None`.
//! - **An app extension and an app with no bundle id** get `Unavailable` from every call.
//! - **In the simulator** the store says that any program of the user can read it and that no
//!   hardware holds its key. Use test secrets.
//!
//! `unlock` shows nothing here: it says whether the keychain answers the app. On a locked iPhone
//! that can be `Ok` while a `get` is `Locked`, so do not call the two in a loop.
//!
//! # Memory
//!
//! The crate copies the bytes of a put once, into a buffer that wipes itself when the system lets
//! go of it, and the bytes of a get once out of the system's `CFData`. **Not wiped, and out of
//! reach:** that `CFData`; the copy of a put that Apple's Security framework makes in the app's
//! process for its message to the keychain; and what the keychain's own process keeps. Nothing is
//! logged, and no error, `Debug` or panic holds a name or a byte of a secret.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only an Apple system has bundles to judge")
)]
mod bundle;
#[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
mod first_run;
mod half;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only an Apple system has a keychain to ask")
)]
mod items;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only an Apple system has a keychain to keep in")
)]
mod keeper;
#[cfg(target_vendor = "apple")]
#[expect(
    unsafe_code,
    reason = "the keychain's functions, declared by hand; beside them only `first_run::make_one`"
)]
mod keychain;

pub use half::SecureStoreHalf;

#[cfg(test)]
mod tests;
