# framebind-plugin-file-picker-apple

The file picker plugin's platform half for Apple systems, over the system's own picker:
`UIDocumentPickerViewController` on an iPhone and Mac Catalyst, `NSOpenPanel` on a native Mac. It
answers the Rust half `framebind-plugin-file-picker`.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-file-picker` and on this crate, and its `app!` line
registers one `FilePickerHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_file_picker_apple::FilePickerHalf;
    AppConfig::new(root).platform_half(FilePickerHalf::new())
});
```

The app has to link UniformTypeIdentifiers itself. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["UniformTypeIdentifiers"]
```

The half needs no permission and no prompt. A sandboxed Mac app needs Apple's entitlement to read
files the user selects, which Framebind does not set. On other systems the crate builds, and its
half answers every call as with no half (`PluginError::Missing`).

## What it does

- **Shows the picker over the window in use,** as a sheet. A Mac app with no key or main window, as
  while another app is in front, gets the panel as a window of its own. An iPhone app with no window
  in the foreground, or whose picker the system refuses to show, is answered code 2 (unreadable).
- **Waits for a closing picker.** A pick waits at most 2,000 ms until the one before it has left the
  screen, and is then answered code 2.
- **Offers the types asked for:** an exact type by the system's table, and `image/*`, `audio/*`,
  `video/*` and `text/*` as the system's image, audio, movie and text types. When the system does
  not know one of the types, the picker offers every file. The types are a help for the user and no
  check: the app checks the type of its `PickedFile` itself.
- **Reads one file in place,** inside a coordinated read, which first fetches a file that is only in
  the cloud. A file over 32 MiB is refused: by its size before it is fetched, where the system gives
  one, and by its bytes while it is read. Anything that is not a regular file is refused.
- **Closes the picker on a cancel** and on the host's close, and answers at once.

One pick runs at a time. Another is answered code 4 (busy).

## What it cannot do

- A cancel cannot end a read of an open file that stalls in the kernel, as on a network volume that
  went away. Other picks are answered busy until the system gives up.
- When someone who can write in the user's folder puts a pipe in the file's place just after the
  half checked it, the system's coordinator waits for the pipe, with no cancel.
- This crate's copies of the name and the type are wiped, and the bytes are read once, into the
  reply's own buffer. The strings and URLs that Foundation holds, the path as `std` hands it to the
  system, and the system's page cache are not wiped.

## What leaves the app

Nothing. No copy of the file is written, no bookmark is kept, and nothing is logged.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
