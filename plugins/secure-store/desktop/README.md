# framebind-plugin-secure-store-desktop

The secure store plugin's platform half for desktop systems, in Rust. It answers the Rust half
`framebind-plugin-secure-store`.

- **On Windows** each secret is a file of the app that Windows encrypts for the signed-in user
  (DPAPI).
- **On Linux** each secret is an item of the user's keyring, over the Secret Service
  (`org.freedesktop.secrets` on the session bus).

**On neither system does it keep other programs of the user out.** Any program that the user runs
can read each secret without a question, put a value of its own in its place, and delete it; on
Linux while the keyring is open, where only KeePassXC asks the user first. So
`SecureStore::app_only()` keeps nothing here (`TooWeak`). An app that accepts this uses
`SecureStore::any_strength()`. `in_hardware()` is always `NoHardware`.

**A vault must not keep a key here that opens it by itself.** Keep such a key only encrypted under
the user's password or PIN. A token that the server can revoke is what this store is for.

On every other system this crate builds and has no store: every call is `Unavailable`.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-secure-store` and on this crate, and its `app!` line
registers one `SecureStoreHalf` with the id that the app's window has:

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
`framebind-desktop.properties`. Nothing compares the two, so change both together.

## What it protects on Windows

| Who | |
| --- | --- |
| Another program that the user runs | **not stopped.** It can read, replace and delete each secret, and put an old one back |
| An administrator of the PC, or of the company's domain | **not stopped.** The domain keeps a key that opens what any of its users encrypted |
| Someone with a copy of the disk or of the user's profile, and the Windows password | **not stopped** |
| The same without the password | stopped as well as the password is strong; **not at all** when it is empty or Windows signs in by itself |
| Another user of the PC without administrator rights | stopped |
| Someone who gives a file another name, or another app's | it does not open |
| Someone who changes a file | never a wrong secret: it does not open, or it opens as what was stored. A program of the user can write a whole file that is right |

- **Names show.** The app's id is the name of a folder, and the name of each secret is in the name
  of its file: `%LOCALAPPDATA%\org.example.app\secure-store\s-refresh-token.blob`. Put nothing about
  the user into a name. The size of a file tells the size of the secret.
- **Whoever starts the program chooses the folder.** Windows finds the local app data through the
  program's variable `USERPROFILE`. With another one every secret reads as `None`.
- **After an administrator set a new Windows password** for a local account no older secret can be
  read: `KeyLost`. Once the old password is set again it can be read again, so no error deletes a
  file. When the user changes the password, nothing is lost.
- **On `KeyLost`** ask the user to sign in again and store the new token over the old one. Leave a
  secret alone that has no other copy: a put replaces it for good.
- **`None` can be a temporary Windows profile:** its folder is empty, and what is stored in it is
  gone at the sign-out. A vault treats `None` as a lost key and makes no new one for old data.
- **A changed file** is `Corrupt`, `UnknownVersion`, `KeyLost` or `Unavailable`, depending on the
  byte. Windows does not check 16 bytes near the start of its own part: with those changed the file
  opens as the same secret.
- **A put is whole or not there,** also when the process ends inside it or two processes put at
  once. By what Microsoft writes of NTFS it is on the disk when it answers, if the disk obeys. Not
  tried with a power cut.
- **A file that another program holds** is tried again for 2 s, then the call is `Io`.
- **After `clear`** a backup of the user's profile can still hold a secret, with the keys to it.
- **An uninstall leaves the files.** Offer "delete my data", which calls `clear`.

Windows' own encryption was tested on Windows Server 2022, Windows Server 2025 and Windows 11 on
Arm. Not tried: Windows 10, Windows 11 on an Intel or AMD PC, a company's domain, a Microsoft
account, a virus scanner that holds a file.

## What it protects on Linux

**Any program of the user can read the secrets while the keyring is open, and can put its own value
under the app's name.**

- **No keyring, no store.** Every call is `Unavailable`, and nothing is written anywhere.
- **`None` means that the keyring which answers now shows no such secret.** It does not say that
  there never was one: another keyring program may answer than the one that stored it, a KeePassXC
  database may not be open in a tab or its group not be shown, KWallet's file with the attributes
  may be lost. A vault that has data under a key treats `None` as a lost key: it asks for the
  password, makes no new key for the old data and deletes nothing.
- **`delete` can be `true` while a copy is left** in a second KeePassXC database that is locked,
  since KeePassXC does not say what is in one. To be sure, call `clear`, which is `Locked` in that
  state; then call `unlock`, and `clear` again.
- **Names are visible.** The app's id and the name of each secret are attributes and the label of
  the item. KWallet writes attributes to a plain file, and KeePassXC shows the label in a
  notification when an item is read.
- **The secret crosses the session bus unencrypted** (the `plain` transfer), over the user's own
  socket. A program that can watch the bus runs as the user.
- **A program that takes the service's name while no keyring runs is taken for one.**
- **A keyring with an empty password is on the disk unencrypted,** and does not say so.
- **After `clear`** a backup of the keyring's file can still hold a secret, and KeePassXC keeps it
  in its recycle bin and in an entry's history.
- **An uninstall leaves the secrets.** Offer "delete my data", which calls `clear`.
- **A process that forks without starting another program** must not use the store in the child.

### The answer of each call

| The keyring | `get` | `put` | `delete` |
| --- | --- | --- | --- |
| no service, or one that does not come up | `Unavailable` | `Unavailable` | `Unavailable` |
| no collection, or none open | `Locked` | `Locked` | `Locked` |
| open, no item | `None` | makes one | `false` |
| no item, and a second collection is locked | **`Locked`** | makes one in the default collection, when that is open | `Locked` |
| no item, and there is no default collection | **`Locked`** | `Locked` | `Locked` |
| an open item | the secret | writes over it | `true` |
| a locked item, also beside an open one | `Locked` | `Locked` | `Locked` |
| several open items | the newest; `Corrupt` when two are equally new and differ | writes over the newest, deletes the others | deletes all, `true` |
| it locks during the call | `Locked`, or the secret | `Unavailable`: it may have stored | `Locked` |

A locked keyring may hold the secret, so a `get` is `Locked` then and not `None`. `clear` deletes
every open item of the app, and is `Locked` after that when something is locked or there is no
default collection. `unlock` asks for one locked collection after the other, makes the default one
where there is none, and waits for the user. A window that the user closes is `Refused`.

One step on the bus has 5 s, and one question to the keyring 15 s in all. Past either the call is
`TimedOut`, and a put may have stored. A `get` that times out in the step that asks for the secret
ends the connection, so a late answer is not kept. An item that KeePassXC opened for that connection
alone is `Locked` at the next call.

### What each keyring does

| | GNOME Keyring 48 | KWallet 6.13 | KeePassXC 2.7.10 |
| --- | --- | --- | --- |
| `Locked` until the app calls `unlock` | while the keyring is locked | always, also when the wallet was opened at sign-in | as installed yes, after each start of the app: it asks the user for each item |
| Says what a locked collection holds | yes | yes | no, so "nothing found" beside a locked one is `Locked` |
| A new item | at once | at once; on the disk about 5 s later | behind a prompt, also with nothing to ask |
| A deleted item | at once | at once | behind a prompt, which as installed asks the user; it goes to the recycle bin |
| A secret it does not take | none | none | one that holds a reference, `{REF:...}` |
| A prompt that is given up | closes its window | leaves its window | leaves its window |

All three ran with this crate in the versions of Debian 13, with nobody at a window. **What a person
does at a window, and the keyring of a person's own desktop, have not been tried.**

KWallet 5.97 to 5.99 refuses the plain transfer, and every call is `Unavailable`.

A put and a delete let KeePassXC's prompt run for 2 s at most. If it asks the user, the half gives it
up then and the call is `Locked`. **The window stays, and a later "yes" in it still deletes the
item.** A put after that, in the same run of the app, makes a new item, which the late "yes" does not
reach. After a restart of the app the window is not known any more, and a late "yes" deletes what
was stored since.

**KeePassXC (2.7.0 and later) refuses a secret that holds one of its references,** such as
`{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}`, anywhere in it and in any case of letters. The put is
`Refused`, and an old secret under that name stays as it was. Other placeholders (`{TITLE}`,
`{T-CONV:...}`) are kept and read unchanged. Encode such a text first, in Base64 for example.

## What is wiped

Nothing is logged. On Windows every buffer of this crate that held a secret is wiped as soon as it is
used, and so is the block that Windows returns. On Linux a secret that is read is copied once, into
the store's `Secret`, which wipes itself. **The message that `zbus` builds or receives holds the
secret too, and is freed without a wipe** as soon as the call is done. The allocator that `app!`
installs zeroes it then.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
