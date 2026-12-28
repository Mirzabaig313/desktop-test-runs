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
| Windows | a file of the app, encrypted by Windows for the signed-in user (DPAPI) | **yes, silently** |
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

Three rules for an app:

- **`None` while the app has data that needs the secret** is a lost secret, not a first start: the
  app asks the user to sign in or for the password, and makes no new key for the old data.
- **It does not overwrite then,** and not after `KeyLost` or `Corrupt` either, when the secret has
  no other copy: a restored password or profile can make it readable again.
- **On Windows and Linux what `get` returns is input from outside:** another program of the user can
  put a value there. The app checks its form, and a key against the account before it encrypts.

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

| Platform | The half | Published as |
| --- | --- | --- |
| Android | the Kotlin class `dev.framebind.plugin.securestore.SecureStorePlugin` | `dev.framebind:plugin-secure-store` on Maven Central |
| iPhone and Mac | `SecureStoreHalf`, in Rust | the crate `framebind-plugin-secure-store-apple` |
| Linux and Windows | `SecureStoreHalf`, in Rust | the crate `framebind-plugin-secure-store-desktop` |

**An app registers each half itself,** as below. With none registered every call is `Unavailable`. A half written in Rust stands on this
crate's `platform` module: it implements `SecretKeeper` over its system's calls, and
`SecureStoreEngine` reads the requests, makes the checks, runs the keeper on threads of its own and
writes the replies. `plugins/secure-store/wire-vectors.txt` in the Framebind repository holds every
half to one wire. The tests of a half run `platform::testing::check_half` over a fake
of its system.

## Registering the plugin in an Android app

1. The app's Rust crate that holds its views depends on `framebind-plugin-secure-store`.
2. The app module depends on the Kotlin half: the published artifact with
   `implementation("dev.framebind:plugin-secure-store:<version>")`, or the Gradle module
   `:plugin-secure-store` in the same build with `implementation(project(":plugin-secure-store"))`
   and `include` and `projectDir` in its settings.
3. `framebind-app.properties` names the plugin; it needs no permission key:

   ```properties
   plugin.framebind-plugin-secure-store.module = dev.framebind:plugin-secure-store
   plugin.framebind-plugin-secure-store.class = dev.framebind.plugin.securestore.SecureStorePlugin
   ```

   For the published artifact, `.module` names its `group:name` with no version; the version
   stays in the app module's own dependency line. For a module in the same Gradle build,
   `.module` names its Gradle path, `:plugin-secure-store`.
4. The activity's `plugins` list holds `SecureStorePlugin()`.

The Gradle plugin then checks that the plugin entry matches this crate, and its generated unit
test compares the channel, the message limit and the sensitive flag of `SecureStorePlugin` with
this crate's `[package.metadata.framebind]`.

## Registering the plugin on the other platforms

In an app of `framebind create` the crate `crates/<name>-apple` depends on
`framebind-plugin-secure-store-apple`, and `crates/<name>-desktop` on
`framebind-plugin-secure-store-desktop`. The `app!` line of each registers its half:

```rust,ignore
// crates/<name>-apple/src/lib.rs
framebind_apple::app!(|| {
    framebind_apple::AppConfig::new(my_app::app)
        .platform_half(framebind_plugin_secure_store_apple::SecureStoreHalf::new())
});

// crates/<name>-desktop/src/main.rs: the id is `desktop.id` of framebind-desktop.properties
framebind_desktop::app!(|| {
    let store = framebind_plugin_secure_store_desktop::SecureStoreHalf::new("com.example.notes")
        .expect("the id is the window's");
    framebind_desktop::AppConfig::new(my_app::app).platform_half(store)
});
```

**On a Mac the store works only in an app signed with a provisioning profile,** and
`framebind build mac` makes no such signature, with or without `--sign`: every call is `NotSigned` until
you sign the built app yourself. The README of `framebind-plugin-secure-store-apple` has the
entitlements. No iPhone and no Mac app with a profile has run the half yet.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
