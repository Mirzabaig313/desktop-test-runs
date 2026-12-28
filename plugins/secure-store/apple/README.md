# framebind-plugin-secure-store-apple

The secure store plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), in Rust
over the **data protection keychain**, and over no other. It answers the Rust half
`framebind-plugin-secure-store`.

**A Mac app needs a signature with a provisioning profile.** An unsigned app, and one signed ad hoc,
gets `NotSigned` from every call; the login keychain is never used in its place. **`framebind build
mac` makes no such signature,** with or without `--sign`: sign the app that it built yourself, as
"Signing a Mac app" below says.

**The half has not run on an iPhone, or in a Mac app with a provisioning profile.** It has run
in the iPhone simulator.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-secure-store` and on this crate, and its `app!` line
registers one `SecureStoreHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_secure_store_apple::SecureStoreHalf;
    AppConfig::new(root).platform_half(SecureStoreHalf::new())
});
```

The app links the Security framework itself, since a static library's own link line does not reach
the `swiftc` link of an Apple app. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["Security"]
```

Off Apple systems the crate builds, and its half answers every call as if none were registered
(`PluginError::Missing`).

## What it keeps, and when

- **One item for each secret,** a generic password under the service
  `<bundle id>.framebind.secure_store` with the secret's name as its account.
- **In the app's default access group:** the first entry of `keychain-access-groups`, or the app's
  own group when there is none. When other apps of the team have that first entry too, they can read
  the secrets, although `security()` says `ThisApp`. When a later version of the app no longer has
  the group, the secrets in it read `None`.
- **Readable while the device is unlocked, on this device only** (`WhenUnlockedThisDeviceOnly`), and
  not in iCloud Keychain. A put writes this class each time, over an older item too.
- **On another device** a restored backup brings the app's files without its secrets. `None` in an
  app that has data means a lost secret, not a first start.
- **A damaged item** reads `None`: Apple's keychain treats what it cannot decode as absent, and
  deletes it.
- **An app extension** and a program with no bundle id get `Unavailable` from every call.
- **In the simulator** the store says that any program of the user can read it and that no hardware
  holds its key.

| The keychain says | The app gets |
| --- | --- |
| `errSecMissingEntitlement` (-34018) | `NotSigned` |
| `errSecInteractionNotAllowed` (-25308) | `Locked` |
| `errSecIO` (-36), `errSecDiskFull` (-34) | `Io` |
| `errSecItemNotFound` (-25300) | "none", or "was not there", once the keychain has confirmed that the app has access |
| anything else | `Unavailable` |

No error deletes anything. By its published source the keychain answers a full disk with
`errSecNotAvailable` (-25291), so the app gets `Unavailable`. A marker (below) that cannot be read
or written is `Io`.

## A new install on an iPhone starts empty

An iPhone keeps an app's keychain items when the app is deleted, and deletes the app's folder. So
the first call of a new install erases the items that an old one left. It knows a new install by one
file that is certainly missing: `secure-store-installed` in the app's Application Support folder.

**So an app also loses its secrets at its next start when this file is gone for another reason:**

- the app deleted it, or emptied that folder, and stored nothing after that. A put makes the file
  again, without an erase;
- the phone was restored without it: the app keeps that folder out of the phone's backup, the user
  turned the app off in iCloud Backup, or the app's data did not arrive.

Any other answer to the look for the file, a locked phone's for example, erases nothing, and the
call is an error.

**Nothing is erased on a Mac,** also not by an iPhone app that runs on an Apple silicon Mac. There
the iPhone app and the app's Mac build **share their secrets**: a user has one keychain, and both
have the same service and access group. A `clear` of one clears both.

**A file system that cannot sync,** which no iPhone has, could lose the file in a power cut. There
the half leaves a note in the keychain, under the service `<bundle id>.framebind.secure_store.keep`,
before the first put, and erases nothing where it finds one. A new install there finds the old
secrets.

## What leaves the app, and what is wiped

Nothing leaves the device, and nothing is logged. The crate's copy of a secret on its way in wipes
itself when the system lets go of it, and the copy on its way out is the store's `Secret`. Not
wiped: the `CFData` that the keychain returns, the copy of a put that Apple's Security framework
makes in the app's process for its message to the keychain, and what the keychain's own process
keeps.

## Signing a Mac app

Sign the app with a development or Developer ID certificate, the hardened runtime, the profile at
`Contents/embedded.provisionprofile`, and these entitlements:

- `com.apple.application-identifier` (`<team>.<bundle id>`)
- `com.apple.developer.team-identifier`
- `keychain-access-groups`, if the app has one

Read them back with `codesign -d --entitlements -`. macOS ends an app at its start when the profile
does not allow its entitlements.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
