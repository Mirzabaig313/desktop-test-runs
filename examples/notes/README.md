# Notes

A small app on Framebind: a searchable list, an editor and settings. A note can have a password.

Start with `crates/notes/src/lib.rs`. That crate holds the whole app. The others start it on one kind of system each.

## Run it

| On | Command | In |
| --- | --- | --- |
| Linux (Wayland) | `cargo run -p framebind-cli -- run linux` | `examples/notes` |
| Windows | `cargo run -p framebind-notes-example-desktop` | the repository's folder |
| Android | `scripts/build-android.sh debug --app examples/notes --codegen llvm`, then `adb install` the APK | the repository's folder |
| Mac | `cargo run -p framebind-cli -- run mac` | `examples/notes` |
| iPhone simulator | `cargo run -p framebind-cli -- run ios-sim` | `examples/notes` |
| Any, the tests | `cargo test -p framebind-notes-example` | the repository's folder |

Before the first run on a Mac or in the simulator, link the Swift host into the example:

```sh
cd examples/notes/apple
ln -s ../../../crates/framebind-cli/src/create/templates/apple/FramebindHost
```

## Where things go

- **Notes** are plain, unencrypted files in the app's own folder. Backups of an iPhone or a computer include them.
- **Passwords** go only to the system's secure storage, never to a file or a log. A new iPhone gets the notes without them.
- **On Linux and Windows** other programs that you run can read and change a stored password. The app says so and asks first.
- **On a Mac** the storage needs an app signed with a provisioning profile.

## Limits

- Screen readers cannot read the app on Linux.
- A closing window waits up to 2 seconds for a save or a delete. One that takes longer is cut off.

To start an app of your own, use `framebind create`.
