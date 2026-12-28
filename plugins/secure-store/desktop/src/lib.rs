//! The secure store plugin's platform half for desktop systems.
//!
//! - **On Windows** each secret is a file of the app that Windows encrypts for the signed-in user
//!   (DPAPI).
//! - **On Linux** each secret is an item of the user's keyring, over the Secret Service
//!   (`org.freedesktop.secrets` on the session bus), which GNOME Keyring, KWallet and KeePassXC
//!   offer.
//!
//! **On neither system does it keep other programs of the user out.** Any program that the user
//! runs can read each secret without a question, put a value of its own in its place, and delete
//! it; on Linux while the keyring is open, where only KeePassXC asks the user first. So a store of
//! `app_only()` keeps nothing here (`TooWeak`), and what `get` returns is untrusted input: the Rust
//! half's crate docs say how a vault checks a key. `in_hardware()` is always `NoHardware`.
//!
//! **A vault must not keep a key here that opens it by itself.** Keep such a key only encrypted
//! under the user's password or PIN. A token that the server can revoke is what this store is for.
//!
//! On every other system this crate builds and has no store: an app reads
//! `SecureStoreError::Unavailable`.
//!
//! An app registers one [`SecureStoreHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_secure_store`, which asks. It gives the id that its window has:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_secure_store_desktop::SecureStoreHalf;
//!     let store = SecureStoreHalf::new("org.example.App").expect("the id is the window's");
//!     AppConfig::new(root).platform_half(store)
//! });
//! ```
//!
//! The crate's README lists who can read a secret on Windows, how each Linux keyring behaves, and
//! the answer of each call by the state of the keyring.
//!
//! # On both systems
//!
//! - **`None` does not prove that there never was a secret.** On Windows the user can be signed in
//!   with a temporary profile, whose folder is empty. On Linux another keyring program can answer
//!   than the one that stored the secret, or KeePassXC does not show the database. A vault that has
//!   data under a key treats `None` as a lost key: it asks for the password, makes no new key for
//!   the old data and deletes nothing.
//! - **Names are visible,** as names of files on Windows and as attributes and labels on Linux. Put
//!   nothing about the user into one.
//! - **After `clear` a secret can still be somewhere:** in a backup, in unused parts of the disk,
//!   in KeePassXC's recycle bin and in an entry's history.
//! - **The secrets stay when the app is uninstalled.** Offer "delete my data", which calls `clear`.
//!
//! # On Windows
//!
//! - **`KeyLost`** follows when an administrator sets a new Windows password for a local account.
//!   The secret can be read again once the old password is set again, so do not overwrite one that
//!   has no other copy. A password that the user changes loses nothing.
//! - **`UnknownVersion`** is also the answer for a secret that a later version kept in a security
//!   chip.
//! - **A put is whole or not there,** also when the process ends inside it or two processes put at
//!   once: the last one wins. A put that is `Io` can have stored. When it answers, its new name is
//!   written through to the disk on NTFS, if the disk obeys that. Not tried with a power cut.
//! - **A file that another program holds,** such as a virus scanner, is tried again for 2 s in each
//!   question to the files, of which a put asks three. Then the call is `Io` and the old secret is
//!   there.
//! - **`unlock` shows nothing.** It says whether Windows encrypts for this user now.
//!
//! # On Linux
//!
//! - **With no keyring every call is `Unavailable`,** and nothing is written anywhere.
//! - **`Locked` is usual at a start, and `unlock` is the way on.** KWallet answers it until the
//!   app's first `unlock`, also when the wallet was opened at sign-in. KeePassXC as installed
//!   answers it until the user allowed the app the item, and asks again after each start of the
//!   app.
//! - **`Refused` from a put** is KeePassXC not taking a secret that holds one of its references, a
//!   text such as `{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}`. The old secret stays. Encode a text
//!   that the user wrote, in Base64 for example.
//! - **KeePassXC can show a window for a put and a delete too.** The half gives it up after 2,000
//!   ms and answers `Locked`, but the window stays, and **a later "yes" in it still deletes the
//!   item.** A put after that, in the same run of the app, makes a new item that the "yes" does not
//!   reach. After a restart of the app it deletes what was stored since.
//! - **`delete` can be `true` while a copy is left** in a second, locked KeePassXC database. To be
//!   sure that nothing is left, call `clear`: it is `Locked` then. Call `unlock`, and `clear`
//!   again.
//! - **A keyring with an empty password is on the disk unencrypted,** and does not say so.
//! - **The secret crosses the user's session bus unencrypted** (the `plain` transfer), so a program
//!   that can watch the bus reads it. A program that takes the service's name while no keyring runs
//!   is taken for one.
//! - **A process that forks without starting another program** must not use the store in the child:
//!   both would use one connection.
//!
//! One step on the bus has 5,000 ms, and one question to the keyring 15,000 ms in all. Past either
//! the call is `TimedOut`, and a put may have stored.
//!
//! # Memory
//!
//! Nothing is logged, and no error, `Debug` or panic holds a name, a byte of a secret or a text of
//! the system.
//!
//! On Windows every buffer of this crate that held a secret is wiped as soon as it is used, and so
//! is the block that Windows returns. What Windows' own code copies meanwhile is out of reach.
//!
//! On Linux a secret that is read is copied once, into the store's `Secret`, which wipes itself;
//! one that is put is borrowed. **The message that `zbus` builds or receives holds the secret too,
//! and is freed without a wipe** as soon as the call is done. The allocator that `app!` installs
//! zeroes it then. The copies of the bus and the keyring are out of reach.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod app_id;
#[cfg(any(target_os = "windows", test, fuzzing))]
mod blob;
#[cfg(any(target_os = "windows", test))]
mod blob_files;
#[cfg(any(target_os = "windows", test))]
mod blob_keeper;
#[cfg(fuzzing)]
pub mod fuzz_entry;
mod half;
#[cfg(target_os = "linux")]
mod service;
#[cfg(any(target_os = "linux", test))]
mod service_rules;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "Windows' calls: encryption, digest, folder, handles; the crate's only unsafe code"
)]
mod win32;

pub use app_id::AppIdError;
pub use half::SecureStoreHalf;

#[cfg(test)]
mod tests;
