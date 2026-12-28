# framebind-plugin-secure-store-desktop

The secure store plugin's platform half for desktop systems, in Rust. It answers the Rust half
`framebind-plugin-secure-store` on the same channel and wire as the other platforms' halves.

- **On Windows** each secret is a file of the app that Windows encrypts for the signed-in user
  (DPAPI).
- **On Linux** each secret is an item of the user's keyring, over the Secret Service
  (`org.freedesktop.secrets` on the session bus).

**On neither system does it keep other programs of the user out.** Any program that the user runs
can read each secret without a question, put a value of its own in its place, and delete it; on
Linux while the keyring is open, and KeePassXC alone asks the user first. So
`SecureStore::app_only()` keeps nothing here (`TooWeak`). An app that accepts this asks with
`SecureStore::any_strength()`.

**A vault does not keep a key here that opens it by itself.** It keeps such a key only encrypted
under the user's password or PIN. A token that the server can take back is what this store is for.

On every other system this crate builds and has no store: every call is answered `Unavailable`.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-secure-store` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `SecureStoreHalf` with the id that the app's window has:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_secure_store_desktop::SecureStoreHalf;
    let store = SecureStoreHalf::new("org.example.App").expect("the id is the window's");
    AppConfig::new(root).platform_half(store)
});
```

The id has at least two parts split by dots, each of ASCII letters, digits and `_` and starting with
a letter, and 247 bytes at most. It is used in lower case. Under a changed id none of the old
secrets is found. In an app of `framebind create` it is the value of `desktop.id` in
`framebind-desktop.properties`. Nothing compares the two, so a change of one is a change of both.

## What it protects on Windows

| Who | |
| --- | --- |
| Another program that the user runs | **not stopped** |
| An administrator of the PC, or of the company's domain | **not stopped** |
| Someone with a copy of the disk, and the Windows password | **not stopped** |
| The same without the password | stopped as well as the password is strong; **not at all** when it is empty or Windows signs in by itself |
| Another user of the PC without administrator rights | stopped |
| Someone who changes a file, or gives it another name | no wrong secret: it does not open, or it opens as what was stored |

- **`in_hardware()` is `NoHardware` on every PC,** also on one with a security chip (TPM): this
  version keeps no key in the chip.
- **Names show.** The app's id is the name of a folder, and the name of each secret is in the name
  of its file: `%LOCALAPPDATA%\org.example.app\secure-store\s-refresh-token.blob`. A name tells
  nothing about the user: no address, no account. The size of a file tells the size of the secret.
- **Whoever starts the program chooses the folder.** Windows finds the local app data through the
  program's variable `USERPROFILE`. With another one every secret reads as `None`.
- **After an administrator set a new Windows password** for a local account no secret of before can
  be read: `KeyLost`. Once the old password is set again it can be read again, so no error deletes a
  file. When the user changes the password, nothing is lost.
- **On `KeyLost`** an app asks the user to sign in again and stores the new token over the old one.
  A secret that has no other copy it leaves alone: a put replaces it for good.
- **`None` can be a temporary Windows profile:** its folder is empty, and what is stored in it is
  gone at the sign-out. A vault treats `None` as a lost key and makes no new one for old data.
- **A put is whole or not there,** also when the process ends inside it or two processes put at
  once. By what Microsoft writes of NTFS it is on the disk when it answers, where the disk obeys. No
  power was cut to try it.
- **After `clear`** a backup of the user's profile can still hold a secret, with the keys to it.
- **An uninstall leaves the files.** An app offers "delete my data", which calls `clear`.

The bytes of a file are in `src/blob/mod.rs` and `src/blob/basic.rs`.

## What it protects on Linux

**Any program of the user can read the secrets while the keyring is open, and can put its own value
under the app's name.** `in_hardware()` is `NoHardware`.

- **No keyring, no store.** Every call is `Unavailable`, and nothing is written anywhere: no file
  takes the keyring's place.
- **`None` means that the keyring which answers now shows no such secret.** It does not say that
  there never was one: another keyring program may answer than the one that stored it, a KeePassXC
  database may not be open in a tab or its group not be shown, KWallet's file with the attributes
  may be lost. A vault that has data under a key treats `None` as a lost key: it asks for the
  password, makes no new key for the old data and deletes nothing.
- **`delete` can be `true` while a copy is left:** in a second KeePassXC database that is locked,
  since KeePassXC does not say what is in one. An app that has to be sure calls `clear`, which is
  `Locked` in that state; it calls `unlock`, and then `clear` again.
- **Names are visible.** The app's id and the name of each secret are attributes and the label of
  the item. KWallet writes attributes to a plain file, and KeePassXC shows the label in a
  notification when an item is read.
- **An answer that comes too late is not kept.** When the keyring does not give a secret within 5 s
  the connection ends with the call, and the late answer with it. A keyring that opened an item for
  that connection alone (KeePassXC) finds it locked at the next call, and the app calls `unlock`.
- **The secret crosses the session bus as it is** (the `plain` transfer), over the user's own
  socket.
- **A keyring with an empty password is on the disk unencrypted,** and does not say so.
- **After `clear`** a backup of the keyring's file can still hold a secret, and KeePassXC keeps it
  in its recycle bin and in an entry's history.
- **An uninstall leaves the secrets.** An app offers "delete my data", which calls `clear`.
- **A process that forks without starting another program** does not use the store in the child.

## What each keyring does

Read in the sources of the versions named; the tests run against a fake service that behaves so.
All three also ran with this crate on 2026-12-28, in the versions of Debian 13 (GNOME Keyring 48.0,
KWallet 6.13.0, KeePassXC 2.7.10), over `dbus-daemon` and `dbus-broker`, with nobody at a window.
**What a person does at a window, and the keyring of a person's own desktop, have not been tried.**

| | GNOME Keyring 48 | KWallet 6.13 | KeePassXC 2.7.10 |
| --- | --- | --- | --- |
| `Locked` until the app calls `unlock` | while the keyring is locked | always, also when the wallet was opened at sign-in | as installed yes, after each start of the app: it asks the user for each item |
| Says what a locked collection holds | yes | yes | no, so "nothing found" beside a locked one is `Locked` |
| A new item | at once | at once; on the disk about 5 s later | behind a prompt, also with nothing to ask |
| A deleted item | at once | at once | behind a prompt, which as installed asks the user; it goes to the recycle bin |
| A secret it does not take | none | none | one that holds a reference, `{REF:...}` |
| A prompt that is given up | closes its window | leaves its window | leaves its window |

KWallet 5.97 to 5.99 refuses the plain transfer, and every call is `Unavailable`.

A put and a delete let KeePassXC's prompt run for 2,000 ms at most. If it asks the user, the half
gives it up then and the call is `Locked`. **The window stays, and a later "yes" in it still deletes
the item.** A put after that, in the same run of the app, makes a new item, which the late "yes"
does not reach. After a restart of the app the window is not known any more. No other call but
`unlock` shows a window.

**KeePassXC (2.7.0 and later) refuses a secret that holds one of its references,** such as
`{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}`, anywhere in it and in any case of letters. The put is
`Refused`, and an old secret under that name stays as it was. Other placeholders (`{TITLE}`,
`{T-CONV:...}`) are kept and read unchanged. An app that has to keep such a text encodes it first,
in Base64 for example.

The crate docs have the answer to each call by the state of the keyring, the time limits, and what
is wiped.

## Tests

```sh
# Linux, with dbus-daemon and setpriv (util-linux). No keyring is needed or touched.
cargo test -p framebind-plugin-secure-store-desktop -- --include-ignored
```

What is kept on Windows is tested on every system, over a stand-in for Windows' encryption and real
files. Windows' own encryption is tested on Windows, by the same command. On 2026-12-27
it passed on Windows Server 2022, Windows Server 2025 and Windows 11 on Arm, on GitHub's machines.
Not tried: Windows 10, Windows 11 on an Intel or AMD PC, a company's domain, a Microsoft account, a
power cut, a virus scanner that holds a file.
One ignored test, `a_script_is_told_the_codes`, works on the user's own folder when
`FRAMEBIND_STORE_STEPS` holds its steps.

One more ignored test, `a_real_keyring_does_as_told`, works on the keyring of the session it runs in
when `FRAMEBIND_REAL_KEYRING` holds its steps, and does nothing without it. `tests/real-keyrings/`
has the container and the script that run it with GNOME Keyring, KWallet and KeePassXC, each in an
empty home folder.

The package leaves out every folder `tests`: what is there reads files from the rest of the
Framebind repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
