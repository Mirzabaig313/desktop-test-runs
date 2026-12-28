//! The secure store plugin's platform half for desktop systems. The other platforms' halves answer
//! on the same channel and wire.
//!
//! - **On Windows** each secret is a file of the app that Windows encrypts for the signed-in user
//!   (DPAPI).
//! - **On Linux** each secret is an item of the user's keyring, over the Secret Service
//!   (`org.freedesktop.secrets` on the session bus), which GNOME Keyring, KWallet and KeePassXC
//!   offer.
//!
//! **On neither system does it keep other programs of the user out.** Any program that the user
//! runs can read each secret without a question, put a value of its own in its place, and delete
//! it; on Linux while the keyring is open, and KeePassXC alone asks the user first. So a store of
//! `app_only()` keeps nothing here (`TooWeak`), and what `get` returns is input from outside: the
//! Rust half's crate docs say how a vault checks a key.
//!
//! **A vault does not keep a key here that opens it by itself.** It keeps such a key only encrypted
//! under the user's password or PIN. A token that the server can take back is what this store is
//! for.
//!
//! On every other system this crate builds and has no store: every call is answered as with no
//! half, and an app reads `SecureStoreError::Unavailable`.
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
//! # What an app has to know on Windows
//!
//! What this protection, the basic one, stops and does not stop:
//!
//! | Who | |
//! | --- | --- |
//! | Another program that the user runs | **not stopped.** Windows asks only who the user is. The program can read, replace and delete each secret, and put an old one back |
//! | An administrator of the PC, or of the company's domain | **not stopped.** The domain keeps a key that opens what any of its users encrypted |
//! | Someone with a copy of the disk or of the user's profile, and the Windows password | **not stopped** |
//! | The same without the password | stopped as well as the password is strong; **not at all** when it is empty, or when Windows signs in by itself |
//! | Another user of the PC without administrator rights | stopped |
//! | Someone who gives a file another name or another app's | seen: it does not open |
//! | Someone who changes a file | **never a wrong secret.** Nearly every byte is checked: the answer is then `Corrupt`, `UnknownVersion`, `KeyLost` or `Unavailable`, by the byte, since Microsoft writes that no code of its encryption says for certain that data was changed. 16 bytes near the start of Windows' own part are in no check: with those changed the file opens as the same secret. A program of the user can write a file that is right |
//!
//! - **`in_hardware()` is `NoHardware` on every PC,** also on one with a security chip (TPM): this
//!   version keeps no key in the chip. A secret that a later version kept there is `UnknownVersion`
//!   to this one, and stays.
//! - **Names show.** The app's id is the name of a folder and the name of each secret is in the
//!   name of its file: `s-refresh-token.blob`. Anyone who can list the folder reads them, and a
//!   backup holds them. So a name tells nothing about the user: no address, no account. The size of
//!   a file tells the size of the secret.
//! - **Where the files are:** `secure-store` in the app's folder in the user's local app data,
//!   which does not roam. The app's folder is its id in lower case, with a `_` in front when
//!   Windows reserves the first part (`nul.example.app`). This crate asks Windows where the local
//!   app data is, and **Windows itself follows the program's variable `USERPROFILE`** (not
//!   `LOCALAPPDATA`). So whoever starts the program chooses the folder: with another one there
//!   every secret reads as `None`, and a put goes into that other folder, still encrypted for the
//!   user. The folder gets the access that it inherits: the user, the system and the
//!   administrators.
//! - **After an administrator set a new Windows password** for a local account no secret of before
//!   can be read: `KeyLost`. Once the old password is set again it can be read again, so **no error
//!   deletes a file.** A new secret works at once. When the user changes the password, nothing is
//!   lost. All this was seen on 2026-12-27 on Windows Server 2022, Windows Server 2025 and Windows
//!   11 on Arm. Not tried: a company's domain, where by Microsoft's pages the PC gets its keys back
//!   once it reaches the domain, and a Microsoft account whose password is changed on the web.
//! - **What an app does on `KeyLost`:** it asks the user to sign in again and stores the new token
//!   over the old one. A secret that has no other copy it leaves alone, since a put replaces it for
//!   good: it opens again if the old password comes back.
//! - **`None` can be another profile.** When Windows cannot load the user's profile it signs in
//!   with a temporary one: its folder is empty, so every secret reads as `None`, and what is stored
//!   then is gone at the sign-out. The secrets are still in the user's own profile. A vault that
//!   has data under a key treats `None` as a lost key: it asks for the password, makes no new key
//!   for the old data and deletes nothing.
//! - **`Unavailable` is every answer that is not certain,** and an app tries again later. A PC of a
//!   domain that never reached its domain controller is one case.
//! - **A put is whole or not there,** also when the process ends inside it or two processes put at
//!   once: the last one wins. A put that is `Io` can have stored.
//! - **After a power cut** a put that answered `Ok` is on the disk by what Microsoft writes of
//!   NTFS: its new name is written through before the answer. Not every disk obeys that, by the
//!   same page, and another file system than NTFS promises nothing. No power was cut to try it.
//! - **A file that another program holds,** a virus scanner for example, is tried again for 2 s in
//!   all by one question to the files; then the call is `Io` and the old secret is there. A put
//!   asks three. One that lets others delete the file meanwhile holds up nothing.
//! - **After `clear` a secret can still be somewhere:** in a backup of the profile, which has the
//!   user's keys too, and in parts of the disk that are not used any more.
//! - **The secrets stay when the app is uninstalled.** An app offers "delete my data", which calls
//!   `clear`.
//! - **`unlock` shows nothing.** It says whether Windows encrypts for this user now.
//!
//! # What an app has to know on Linux
//!
//! - **Any program of the user can read the secrets while the keyring is open, and can put a value
//!   of its own under the app's name.** GNOME Keyring and KWallet ask nobody. KeePassXC asks the
//!   user before a program reads an item, unless that is turned off, and does not stop one that
//!   watches the bus. A store of `in_hardware()` answers `NoHardware`.
//! - **There may be no keyring:** on a server, in a bare session, in a Flatpak without the
//!   permission. Every call is then `Unavailable`, and **nothing is written anywhere.** No file
//!   takes the keyring's place.
//! - **`Locked` is usual at a start, and `unlock` is the way on.** KWallet is `Locked` for an app
//!   until the app's first `unlock`, also when the wallet was opened at sign-in. KeePassXC as it is
//!   installed says `Locked` until the user allowed the app the item, and asks again after each
//!   start of the app. An item that the user denied stays `Locked` while the app runs. One allowed
//!   "once" is read once.
//! - **Names are visible.** The app's id and the name of each secret are attributes of the item,
//!   and its label. The keyring's window shows them, KWallet writes them to a plain file that can
//!   be read while the wallet is closed, and KeePassXC shows the label in a notification when the
//!   item is read. A name says nothing that is secret. No byte of a secret is in one.
//! - **A keyring with an empty password is on the disk unencrypted** (GNOME Keyring; a user who
//!   signs in automatically may have one). The service does not say so, and `security` says
//!   `Unknown`.
//! - **A put is not on the disk at once with KWallet:** it writes about 5 seconds later, so a power
//!   cut in that time loses it.
//! - **After `clear` a secret can still be somewhere:** in a backup of the keyring's file, and with
//!   KeePassXC in the database's recycle bin and in an entry's history.
//! - **The secrets stay when the app is uninstalled.** An app offers "delete my data", which calls
//!   `clear`.
//! - **A process that forks and does not start another program** does not use the store in the
//!   child: both would read and write one connection.
//!
//! # What `None` means on Linux
//!
//! **The keyring that answers now shows no such secret, and nothing that it shows is locked.** It
//! does not say that there never was one. These cannot be told from "never stored":
//!
//! - KeePassXC shows only a database that is open in a tab, and of it only the group that the user
//!   chose to show.
//! - Another keyring program answers than the one that stored the secret: the user changed
//!   desktops, or two are installed.
//! - KWallet's file with the attributes is lost or was not copied with the wallet.
//! - GNOME Keyring cannot read its file and `unlock` made a new, empty collection. Until then the
//!   answer is `Locked`.
//!
//! So a vault that has data under a key and gets `None` treats the key as lost for now: it asks for
//! the password, makes no new key for the old data and deletes nothing.
//!
//! # What each call says on Linux
//!
//! | The keyring | `get` | `put` | `delete` |
//! | --- | --- | --- | --- |
//! | no service, or one that does not come up | `Unavailable` | `Unavailable` | `Unavailable` |
//! | no collection, or none open | `Locked` | `Locked` | `Locked` |
//! | open, no item | `None` | makes one | `false` |
//! | no item, and a second collection is locked | **`Locked`** | makes one in the default collection, when that is open | `Locked` |
//! | no item, and there is no default collection | **`Locked`** | `Locked` | `Locked` |
//! | an open item | the secret | writes over it | `true` |
//! | a locked item, also beside an open one | `Locked` | `Locked` | `Locked` |
//! | several open items | the newest; `Corrupt` when two are equally new and differ | writes over the newest, deletes the others | deletes all, `true` |
//! | it locks during the call | `Locked`, or the secret | `Unavailable`: it may have stored | `Locked` |
//!
//! `clear` deletes every open item of the app's, and is `Locked` after that when a collection or an
//! item is locked, or when there is no default collection. A second keyring that stays locked makes
//! `get` and `delete` `Locked` for a name that was never stored: **a locked keyring may hold it,
//! and `None` would tell the app that its key is lost.** `unlock` asks for that keyring too. One
//! case cannot be seen: an open item, and a newer one in a locked database of a service that does
//! not mention it, as KeePassXC does not.
//!
//! **In that case `delete` is `true` and the item in the locked database stays,** also when the
//! open item is one without a secret. An app that has to be sure that nothing is left, at a
//! sign-out for example, calls `clear`: it is `Locked` in that state, after it deleted what is
//! open. The app calls `unlock`, and then `clear` again.
//!
//! **Only `unlock` is made to show a window.** It asks for one locked collection after the other,
//! makes the default one where there is none, and waits for the user. A window that the user closes
//! is `Refused`, and the rest is not asked for.
//!
//! **KeePassXC can show a window for a put and a delete too.** It gives a prompt for every new and
//! every deleted item, also when it has nothing to ask; as it is installed it asks before it
//! deletes. The half runs the prompt for 2,000 ms, gives it up then, and answers `Locked`. **That
//! does not close KeePassXC's window, nor KWallet's.** A "yes" in it after that still deletes the
//! item. So a put that comes after such a delete, in the same run of the app, makes a new item in
//! place of writing over the old one, and a late "yes" does not reach it. The window of an earlier
//! run is not known, and a late "yes" there deletes what was stored since.
//!
//! **KeePassXC does not take a secret that holds one of its references,** a text such as
//! `{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}`, anywhere in it and in any case of letters
//! (2.7.0 and later). The put is `Refused`, and an old secret under that name stays as it was. A
//! random key practically never holds one; a text that the user wrote can. An app that has to keep
//! such a text encodes it first, in Base64 for example. Everything else is read as it was put,
//! KeePassXC's other placeholders too.
//!
//! A new item that KeePassXC ended half way can be left without a secret. The put was `Refused`,
//! and a `get` takes that item for none: it is `None`, or `Locked` beside a locked database.
//!
//! # The bus
//!
//! **The secret crosses the user's session bus as it is.** The session with the service is `plain`,
//! the specification's word for no encryption on the way. The bus is a socket of the user's own. A
//! program that can watch it runs as the user. It could ask GNOME Keyring or KWallet itself; with
//! KeePassXC the user would be asked about that program, and nobody is asked about one that
//! watches.
//!
//! The halves of a process share one connection. It is made at the first call and ends when the
//! last half closes: a service can unlock an item for one connection alone. Between two calls no
//! thread reads it, and it has asked the bus for no signal. A connection or a service that is gone
//! is found by the next call, which makes it again within the call; what was unlocked for the old
//! one alone is `Locked` then. Every call goes to the program that had the service's name when the
//! call began, by its own address, so one that takes the name over meanwhile gets no secret. **A
//! program that takes the name while no keyring runs is taken for one:** it runs as the user.
//!
//! One step on the bus has 5,000 ms, and one question to the keyring 15,000 ms in all; past either
//! the call is `TimedOut`, and a put may have stored. A put asks three questions: what is there,
//! how many there are, and to store. The app waits 10,000 ms, whatever the keyring does. `unlock`
//! waits for the user with no limit. A step that asked for a secret and had no answer in time ends the
//! connection: the late answer would wait there with the secret.
//!
//! # Memory
//!
//! Nothing is logged, and no error, `Debug` or panic holds a name, a byte of a secret or a text of
//! the system.
//!
//! **On Windows** every buffer of this crate that held a secret is wiped as soon as it is used:
//! what is given to the encryption and to the digest, and the block that Windows returns, before it
//! is freed. What Windows' own code copies meanwhile is its own.
//!
//! **On Linux** a secret that is read is copied once, into the store's `Secret`, which wipes
//! itself; one that is put is borrowed. **The message that `zbus` builds or receives holds the
//! secret too, and is freed without a wipe**, as soon as the call is done. The allocator that `app!` installs zeroes it then.
//! The bus's and the keyring's own copies are theirs.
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
