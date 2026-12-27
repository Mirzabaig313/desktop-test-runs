# framebind-plugin-secure-store

Keeps a Framebind app's small secrets, a token or a wrapped key, by name in the platform's secure
store. This crate is the Rust half of the plugin; a platform half answers on the same channel.

## What each platform protects

| Platform | Store | Can another program of the same user read or replace the secret? |
| --- | --- | --- |
| Android | an encrypted file of the app, its key in the Keystore | no |
| iPhone | the Keychain | no |
| Mac, signed with a provisioning profile | the data protection keychain | no |
| Mac, signed ad hoc | none: every call is `NotSigned` | |
| Windows, basic | a file of the app, encrypted by Windows for the signed-in user (DPAPI) | **yes, silently** |
| Windows, basic plus the security chip | the same, and under a key in the PC's chip (TPM) | **yes, silently.** The chip stops a copy of the disk, not a program |
| Linux | the user's keyring (GNOME Keyring, KWallet and others) | **yes, silently, while the keyring is unlocked** |

So an app names the strength it accepts, and there is no store without a named one:

- `SecureStore::app_only()`: no other program of the user can read it. **It works on Android, on
  iPhones and on a properly signed Mac, and stores nothing on Windows and Linux.**
- `SecureStore::any_strength()`: whatever the platform has.
- `.in_hardware()` on either: hardware holds the key. It does not keep other programs of the user
  out. On Windows it answers `NoHardware` on every PC: the protection with the security chip is not
  built.

A platform that gives less is refused before anything is stored, and a secret that was kept in a
weaker way is refused when it is read. Nothing falls back by itself, and no error deletes anything.

## Use

```rust
// On the UI thread, where the app builds its root.
let store = SecureStore::app_only();

// On a worker thread, after the first screen is built.
store.put("refresh-token", &bytes, &cancel)?;
let token = store.get("refresh-token", &cancel)?;
```

A call waits at most 10 seconds and asks the user nothing. `unlock` alone may show the system's
window, and waits for the user. The crate's docs say what an app does with each error, how a vault
checks a key that it read on Windows or Linux before it encrypts with it, and what a vault does not
keep there.

On Android, code that runs as the app, and root, can read the secrets while the phone is locked,
once the user has unlocked it after its last start. Before that every call is `Locked`.

## Memory and logs

Every buffer of this crate that held a secret is wiped as soon as it is used. Nothing is logged,
`Debug` prints lengths, and no error holds a name or a byte of a secret.

## Platform halves

With no platform half registered every call is `Unavailable`. A half written in Rust stands on this
crate's `platform` module: it implements `SecretKeeper` over its system's calls, and
`SecureStoreEngine` reads the requests, makes the checks, runs the keeper on threads of its own and
writes the replies. `plugins/secure-store/wire-vectors.txt` in the Framebind repository holds every
half to one wire. The tests of a half run `platform::testing::check_half` over a fake
of its system.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
