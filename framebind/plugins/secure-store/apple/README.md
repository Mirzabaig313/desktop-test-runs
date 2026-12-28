# framebind-plugin-secure-store-apple

The secure store plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), in Rust
over the **data protection keychain**, and over no other. It answers the Rust half
`framebind-plugin-secure-store` on the same channel and wire as the other platforms' halves.

**A Mac app needs a signature with a provisioning profile.** An unsigned app, and one signed ad hoc,
gets `NotSigned` from every call; the login keychain is never used in its place. **`framebind build
mac` makes no such signature,** also not with `--sign`, which passes no profile and no entitlements:
sign the app that it built yourself, as the end of "What only a real device shows" says.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-secure-store` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `SecureStoreHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_secure_store_apple::SecureStoreHalf;
    AppConfig::new(root).platform_half(SecureStoreHalf::new())
});
```

The app links Security itself: a static library's own link line does not reach the `swiftc` link of
an Apple app. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["Security"]
```

Off Apple systems the crate builds, so an app crate that registers the half compiles there; its half
answers every call as with no half (`PluginError::Missing`).

## What it keeps, and when

- **One item for each secret,** a generic password under the service
  `<bundle id>.framebind.secure_store` with the secret's name as its account.
- **In the app's default access group:** the first entry of `keychain-access-groups`, and where
  there is none, the app's own. When that first entry is a group that other apps of the team have
  too, they can read the secrets, and `security()` says `ThisApp` all the same. When a later version
  of the app no longer has the group, the secrets in it read `None`.
- **Readable while the device is unlocked, on this device only** (`WhenUnlockedThisDeviceOnly`), and
  not in iCloud Keychain. A put writes this class each time, over an older item too.
- **On another device** a restored backup brings the app's files and not its secrets. An app with
  data that needs a secret reads `None` as a lost secret, never as a first start.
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
| `errSecItemNotFound` (-25300) | "none", or "was not there", once the keychain has also said that the app has access |
| anything else | `Unavailable` |

No error deletes anything. For a full disk the keychain does not say -34 but `errSecNotAvailable`
(-25291), by its published source, so the app gets `Unavailable`. A marker (below) that cannot be
read or written is `Io`.

## A new install on an iPhone starts empty

An iPhone keeps an app's keychain items when the app is deleted, and deletes the app's folder. So
the first call of a new install erases the items that an old one left. It knows a new install by one
file that is certainly missing: `secure-store-installed` in the app's Application Support folder.

**So an app loses its secrets at its next start when this file is gone:**

- the app deleted it, or emptied that folder, and stored nothing after that. A put makes the file
  again, without an erase;
- the phone was restored without it: the app keeps that folder out of the phone's backup, the user
  turned the app off in iCloud Backup, or the app's data did not arrive.

Any other answer to the look for the file, a locked phone's for example, erases nothing, and the
call is an error.

**Nothing is erased on a Mac.** The rule is not compiled for a Mac or for Mac Catalyst, where a
reinstalled app finds its folder and its items, and an iPhone app that runs on an Apple silicon Mac
does not use it. There the iPhone app and the app's Mac build **share their secrets**: a user has
one keychain, and both have the same service and access group. A `clear` of one clears both.

**A file system that cannot sync** (no iPhone's) could lose the file in a power cut. There the half
leaves a note in the keychain, under the service `<bundle id>.framebind.secure_store.keep`, before
the first put, and erases nothing where it finds one. A new install there finds the old secrets.

## What leaves the app, and what is wiped

Nothing leaves the device, and nothing is logged. The crate's copy of a secret on its way in wipes
itself when the system lets go of it, and the copy on its way out is the store's `Secret`. Not
wiped: the `CFData` that the keychain returns, the copy of a put that Apple's Security framework
makes in the app's process for its message to the keychain and frees as it is, and what the
keychain's own process keeps.

## Tests

`cargo test -p framebind-plugin-secure-store-apple` runs the half over a fake keychain and a fake
folder on every host. On a Mac it also makes the real dictionaries, and checks that the real
keychain refuses this unsigned test program. That stores nothing and shows nothing.

One ignored test runs the whole half in an app bundle that is signed ad hoc:

```sh
app="$(mktemp -d)/Unsigned.app"
mkdir -p "$app/Contents/MacOS"
cp "$test_program" "$app/Contents/MacOS/Unsigned" # the path that `cargo test --no-run` prints
plutil -create xml1 "$app/Contents/Info.plist"
plutil -insert CFBundleIdentifier -string dev.framebind.test.unsigned "$app/Contents/Info.plist"
plutil -insert CFBundleExecutable -string Unsigned "$app/Contents/Info.plist"
codesign --force --sign - "$app"
"$app/Contents/MacOS/Unsigned" --ignored an_unsigned_app_is_told_so
```

Five more ignored tests, whose names begin with `a_signed_program`, store and delete items of their
own in the real keychain. They need a test program that has access: one that is signed with a
provisioning profile, or one for the simulator with an access group linked in:

```sh
plutil -create xml1 "$group"
plutil -insert keychain-access-groups -json '["TEAMID0000.dev.framebind.test.signed"]' "$group"
section="-Wl,-sectcreate,__TEXT,__entitlements,$group"
CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUSTFLAGS="-C link-arg=$section" \
  cargo test --no-run --lib --target aarch64-apple-ios-sim -p framebind-plugin-secure-store-apple
xcrun simctl spawn booted "$test_program" --ignored signed_program
```

**The half in a real app,** with its own bundle, folder and keychain, in a simulator that the script
makes and deletes: a first start, a restart, an update, an uninstall with a new install, a folder
that the app empties, and a marker that cannot be opened.

```sh
plugins/secure-store/apple/tests/simulator/run.sh
```

## What only a real device shows

No iPhone and no Mac app with a provisioning profile has run this crate.

| To check | Where it can run |
| --- | --- |
| Put, start again, get; the five `a_signed_program` tests; the time and the answer of the three syncs before the first put (`F_FULLFSYNC` on a file and on two folders) | Test Lab, a person with a phone |
| The first-run rule with the marker removed by a test, and with a pending file left | Test Lab, a person with a phone |
| A locked iPhone: every call, `unlock` among them, and the erase of a first run while it is locked | a person with a phone |
| A start before the first unlock after a restart: nothing is erased, and the secret is there after it | a person with a phone |
| A real uninstall and a new install: starts empty, and its own first secret stays | a person with a phone |
| "Offload App" and back: the secret stays | a person with a phone |
| A restore on the same phone (stays), on another phone (`None`), from iCloud with the app turned off in the backup (starts empty), and a transfer from phone to phone | a person with two phones |
| An app extension of the app: every call `Unavailable`, the app's secrets untouched | Test Lab, a person with a phone |
| An app with two access groups: where a secret goes, and what it reads when the first group is taken away | a signed Mac app, a person with a phone |
| A Mac build with a profile: `security()` is `ThisApp` and `SecureEnclave`; put, start again, get; a second program without the entitlement finds nothing; a reinstall keeps the secrets; a get while the screen is locked | a signed Mac app |
| The app's iPhone build beside its Mac build on one Apple silicon Mac: the iPhone app's first start erases nothing, both read each other's secrets, a `clear` of one clears both | a signed Mac app and the same app from TestFlight |

For the Mac build with a profile: sign the app with a development or Developer ID certificate, the
hardened runtime, the profile at `Contents/embedded.provisionprofile`, and the entitlements
`com.apple.application-identifier` (`<team>.<bundle id>`), `com.apple.developer.team-identifier`
and, if the app has one, `keychain-access-groups`; read them back with `codesign -d --entitlements
-`; then start it. macOS ends an app whose entitlements the profile does not allow as it starts.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
