# framebind-plugin-file-picker-apple

The file picker plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), in Rust
over the system's own picker: `UIDocumentPickerViewController` on an iPhone and Mac Catalyst,
`NSOpenPanel` on a native Mac. It is the twin of the Android half, the Kotlin class
`dev.framebind.plugin.filepicker.FilePickerPlugin`, and answers the Rust half
`framebind-plugin-file-picker` on the same channel and wire.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-file-picker` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `FilePickerHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_file_picker_apple::FilePickerHalf;
    AppConfig::new(root).platform_half(FilePickerHalf::new())
});
```

The app links UniformTypeIdentifiers itself: a static library's own link line does not reach the
`swiftc` link of an Apple app. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["UniformTypeIdentifiers"]
```

The half needs no permission and no prompt. A sandboxed Mac app needs Apple's entitlement for
files the user selects, read only; Framebind sets no entitlement. Off Apple systems the crate
builds, so an app crate that registers the half compiles there; its half answers every call as with
no half (`PluginError::Missing`).

## What it does

- **Shows the picker over the window in use:** a sheet from the top view controller of the
  foreground scene's key window, or a sheet on the Mac's key window, else its main window. A Mac
  app that has neither, as while another app is in front, gets the panel as a window of its own. On
  an iPhone an app with no window in the foreground, or whose picker the system refuses to show, is
  answered code 2 (unreadable).
- **Never shows over a closing picker:** a pick waits until the one before it has left the screen, at
  most 2,000 ms, and is then answered code 2.
- **Offers the types asked for:** an exact type by the system's table, and `image/*`, `audio/*`,
  `video/*` and `text/*` as the system's image, audio, movie and text types. When the system does not
  know one of the types, the picker offers every file, so that no file the app asked for is grey. The
  types help the user and are no check: an app checks the type of its `PickedFile` itself.
- **Reads one file in place,** on the pick's thread, under the URL's security scope, inside a
  coordinated read, which first fetches a file that is only in the cloud. A file over 32 MiB is
  refused: by its size before it is fetched, where the system gives one, and by its bytes while it is
  read. A folder, a package, a pipe
  or anything else that is not a regular file is refused.
- **Closes the picker on a cancel** and on the host's close, and answers at once.

One pick runs at a time; another is answered code 4 (busy).

## What it cannot do

- A cancel ends the wait for a file provider or for another app that writes the file. A read of an
  open file that stalls in the kernel, as on a network volume that went away, cannot be ended: other
  picks are answered busy until the system gives that read up.
- When somebody who can write in the user's folder puts a pipe in the file's place in the moment
  after the half looked at it, the system's coordinator waits for the pipe, with no cancel.
- The bytes are read once, into the reply's own buffer, and this crate's copies of the name and the
  type are wiped. The strings and URLs that Foundation holds, the path as `std` hands it to the
  system, and the system's page cache are not.

## What leaves the app

Nothing. No copy of the file is written, no bookmark is kept, and nothing is logged.

## Tests

`cargo test -p framebind-plugin-file-picker-apple` runs the half with a fake picker on every host,
and on a Mac the uniform types and the coordinated read of real files in a temporary folder. It
opens no panel. Two programs show the real picker to a person, who follows what they print; neither
prints a file's name:

```sh
# The native Mac's panel.
cargo test -p framebind-plugin-file-picker-apple --test panel -- --open
# The document picker, in a small Catalyst app.
plugins/file-picker/apple/tests/catalyst/run.sh
```

The document picker's delegate, and the picker as an object with no window, run on a Mac as Catalyst
tests:

```sh
cargo test --target aarch64-apple-ios-macabi -p framebind-plugin-file-picker-apple
```

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there. The unit tests read `plugins/file-picker/wire-vectors.txt`, which is
beside the crate in the repository and not in the package.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
