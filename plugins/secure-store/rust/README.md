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

An app names the strength it accepts:

- `SecureStore::app_only()`: no other program of the user can read it. **It works on Android, on
  iPhones and on a properly signed Mac, and stores nothing on Windows and Linux.**
- `SecureStore::any_strength()`: whatever the platform has.
- `.in_hardware()` on either: hardware holds the key. It does not keep other programs of the user
  out. On Windows and Linux it always answers `NoHardware`: protection with a PC's security chip is
  not built.

A platform that gives less is refused before anything is stored or read. Nothing falls back by
itself, and no error deletes anything.

## Use

```rust
// On the UI thread, where the app builds its root.
let store = SecureStore::app_only();

// On a worker thread, after the first screen is built.
store.put("refresh-token", &bytes, &cancel)?;
let token = store.get("refresh-token", &cancel)?;
```

Three rules:

- **`None` while the app has data that needs the secret means that the secret is lost.** Ask the
  user to sign in or for the password, and make no new key for the old data.
- **Do not overwrite a secret that has no other copy** then, or after `KeyLost` or `Corrupt`: a
  restored password or profile can make it readable again.
- **On Windows and Linux `get` returns untrusted input:** another program of the user can put a
  value there. Check its form, and check a key against the account before encrypting with it.

A call waits at most 10 seconds and asks the user nothing. Only `unlock` may show the system's
window, and it waits for the user. The crate's docs say what to do about each error, how a vault
checks a key that it read on Windows or Linux, and what a vault must not keep there.

On Android, code that runs as the app, and root, can read the secrets while the phone is locked,
once the user has unlocked it after its last start. Before that every call is `Locked`.

`SecureStoreError::may_have_stored` says whether a `put` that failed may have written the secret all
the same.

## In an app's tests

`testing::MemoryStore` keeps secrets in memory and wipes them as they drop. It exists only in builds
with debug assertions, so a release build cannot name it.

## Memory and logs

Every buffer of this crate that held a secret is wiped as soon as it is used. Nothing is logged,
`Debug` prints lengths, and no error holds a name or a byte of a secret.

## Platform halves

| Platform | The half | Published as |
| --- | --- | --- |
| Android | the Kotlin class `dev.framebind.plugin.securestore.SecureStorePlugin` | `dev.framebind:plugin-secure-store` on Maven Central |
| iPhone and Mac | `SecureStoreHalf`, in Rust | the crate `framebind-plugin-secure-store-apple` |
| Linux and Windows | `SecureStoreHalf`, in Rust | the crate `framebind-plugin-secure-store-desktop` |

An app registers each half itself, as below. With none registered every call is `Unavailable`.

To write another half in Rust, implement `SecretKeeper` from this crate's `platform` module over the
system's calls and hand it to `SecureStoreEngine`, which reads the requests, makes the checks, runs
the keeper on threads of its own and writes the replies. `platform::testing::check_half` tests a
half over a fake of its system.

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
`framebind build mac` makes no such signature, with or without `--sign`: every call is `NotSigned`
until you sign the built app yourself. The README of `framebind-plugin-secure-store-apple` lists the
entitlements.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
