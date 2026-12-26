# framebind-plugin-file-picker

The file picker plugin for Framebind apps. The user chooses one file in the system's document
picker, and the app gets its bytes, its display name and its type.

This crate is the Rust half of the plugin. An app makes one `FilePicker` on the UI thread, inside
the runtime, and calls `FilePicker::pick` from a worker thread with a `CancelToken`. The call
parks the worker until the user picks a file (`Some`) or closes the picker (`None`), the token is
cancelled, or the host goes away; a pick has no deadline. `PickOptions::with_types` names the
types the picker offers, checked before anything is sent.

## What it does and does not do

- **No permission.** The system's document picker grants the app read access to the one
  document the user picks. No persistable grant is requested or taken.
- **A cap.** The platform half reads the whole file into one message, so a file is at most
  `MAX_PICKED_FILE_BYTES` (32 MiB); a larger one is `PickError::TooLarge`, and nothing of it
  reaches the app.
- **Sensitive and wiped.** The channel, `framebind.file_picker`, is sensitive. The reply is read
  strictly, and a reply that does not decode is refused whole and wiped. A `PickedFile` wipes
  its name, type and bytes when it drops. The Android half zero-fills the request once read,
  every array of a read that ends without a reply and each array a growth or the trim of its
  buffer leaves, and the host zero-fills the reply once Rust has copied it. The display name
  and the type come from the platform as `String`s, which cannot be wiped, and the file's URI
  never reaches Rust.
- **One pick at a time.** The platform half runs one pick, picker and read together, and answers
  a second `PickError::Busy`.
- **Cancellation.** A pick waiting for its reply ends with `PickError::Cancelled` when its token
  is cancelled. A picker already on screen stays there until the user leaves it, as on Android,
  unless the platform half can close it.
- **A stalled provider.** On Android a provider that stalls keeps the platform half busy until
  its read ends: cancelling the token closes the file to end a stalled read, and asks the
  provider to stop opening it, which a provider may ignore.
- **Nothing leaves the app.** The request carries the types only. Nothing is logged, on either
  side; `Debug` prints lengths.

## Platform halves

The Android half is the Kotlin class `dev.framebind.plugin.filepicker.FilePickerPlugin`,
published as `dev.framebind:plugin-file-picker`. It starts `ACTION_OPEN_DOCUMENT` and reads the
picked document through `ContentResolver.openFileDescriptor`.

On any other platform the half is written in Rust over this crate's `platform` module, and the
app registers it with `AppConfig::platform_half`. A half implements `PickerSource` and
`PickedItem` over its platform's calls; `FilePickerEngine` reads the requests, runs one pick at a
time, passes a cancel on, reads the file into the reply's own buffer up to
`MAX_PICKED_FILE_BYTES`, and wipes what it does not send.

With no half registered, the Android host answers a call with `PluginError::Missing`: a pick
answers `PickError::Unavailable` at once. The Apple, Windows and Linux hosts queue the call with
nothing to answer it: a pick waits until its token is cancelled or the host goes away. An app
gives every pick a token it cancels, for example on sign-out or when the app goes to the
background.

## Registering the plugin in an Android app

1. The app's Rust crate that holds its views depends on `framebind-plugin-file-picker`.
2. The app module depends on the Kotlin half: the published artifact with
   `implementation("dev.framebind:plugin-file-picker:<version>")`, or the Gradle module
   `:plugin-file-picker` in the same build with `implementation(project(":plugin-file-picker"))`
   and `include` and `projectDir` in its settings.
3. `framebind-app.properties` names the plugin; it needs no permission key:

   ```properties
   plugin.framebind-plugin-file-picker.module = dev.framebind:plugin-file-picker
   plugin.framebind-plugin-file-picker.class = dev.framebind.plugin.filepicker.FilePickerPlugin
   ```

   For the published artifact, `.module` names its `group:name` with no version; the version
   stays in the app module's own dependency line. For a module in the same Gradle build,
   `.module` names its Gradle path, `:plugin-file-picker`.
4. The activity's `plugins` list holds `FilePickerPlugin()`.

The Gradle plugin then checks that the plugin entry matches this crate, and its generated unit
test compares the channel, the message limit and the sensitive flag of `FilePickerPlugin` with
this crate's `[package.metadata.framebind]`.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
