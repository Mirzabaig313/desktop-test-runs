//! The secure store plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): an
//! app's secrets as items of the **data protection keychain**, and of no other. The other
//! platforms' halves answer on the same channel and wire.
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
//! The app links Security itself: a static library's own link line does not reach the `swiftc` link
//! of an Apple app. The crate's manifest names it under `[package.metadata.framebind.apple]`.
//!
//! # What an app has to know
//!
//! - **A Mac app needs a signature with a provisioning profile.** An unsigned one, and one that is
//!   signed ad hoc, gets `NotSigned` from every call. The login keychain is never used in its
//!   place.
//! - **A secret can be read while the device is unlocked, and on this device only.** It is not in
//!   iCloud Keychain, and a backup that is restored to another device does not bring it. The app's
//!   files do arrive there: so an app that has data which needs a secret reads `None` as a lost
//!   secret, never as a first start.
//! - **A damaged item reads `None`.** Apple's keychain treats an item that it cannot decode as
//!   absent, and deletes it. No error says so.
//! - **On an iPhone a new install starts empty.** The system keeps an app's items when the app is
//!   deleted. The first call of a new install erases them, before it does anything else. It knows a
//!   new install by one file that is missing, `secure-store-installed` in the app's Application
//!   Support folder. **So an app loses its secrets at its next start when that file is gone:** the
//!   app deleted it or emptied that folder and stored nothing after that, or the phone was restored
//!   without it. A restore is without it when the app keeps that folder out of the phone's backup,
//!   when the user turned the app off in iCloud Backup, and when the app's data did not arrive.
//! - **On a Mac nothing is erased.** In a Mac build, Mac Catalyst included, this code is not there,
//!   and an iPhone app that runs on a Mac does not use it. **An app's Mac build and its iPhone app
//!   share their secrets on one Mac:** a user has one keychain there, so a put or a `clear` of one
//!   is a put or a `clear` of both.
//! - **An app group in the signature shares secrets.** They go into the first entry of
//!   `keychain-access-groups`, and where there is none, into the app's own group. When the first
//!   entry is a group that other apps of the developer have too, they can read the secrets, and
//!   `security()` says `ThisApp` all the same. Without that entry in a later version the secrets in
//!   it read `None`.
//! - **An app extension is refused:** every call is `Unavailable`. It has a folder of its own, so
//!   it cannot tell a new install of the app.
//! - **In the simulator** the store says that any program of the user can read it, and that no
//!   hardware holds its key. It is for test secrets.
//! - **An app with no bundle id** gets `Unavailable` from every call: the id is what keeps its
//!   items apart from those of its developer's other apps.
//!
//! `unlock` shows nothing here. It says whether the keychain answers the app. On a locked iPhone
//! that can be `Ok` while a `get` is `Locked`, so an app does not call `unlock` and `get` in turn
//! until one of them works.
//!
//! # Memory
//!
//! The bytes of a put are copied once, into a buffer that wipes itself when the system lets go of
//! it. The bytes of a get are copied once out of the system's own `CFData`. **Not wiped, and out of
//! reach from here:** that `CFData`; the copy of a put that Apple's Security framework makes in the
//! app's process for the message to the keychain, and frees as it is; and what the keychain's own
//! process keeps. Nothing is logged, and no error, `Debug` or panic holds a name or a byte of a
//! secret.
//!
//! Off Apple systems the crate builds, and its half answers every call as with no half; its tests,
//! with a fake keychain, run on every host.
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
