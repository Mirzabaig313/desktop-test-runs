# framebind-plugin-file-picker

The file picker plugin for Framebind apps. The user chooses one file in the system's document
picker, and the app gets its bytes, its display name and its type.

This crate is the Rust half of the plugin. Make one `FilePicker` on the UI thread and call
`FilePicker::pick` from a worker thread with a `CancelToken`. The call blocks that thread until the
user picks a file (`Some`) or closes the picker (`None`), the token is cancelled, or the host goes
away. A pick has no deadline, so give every pick a token and cancel it, for example on sign-out or
when the app goes to the background. `PickOptions::with_types` names the types the picker offers.

## What it does and does not do

- **No permission.** The system's picker gives the app read access to the one document the user
  picks. No lasting grant is requested or taken.
- **A size limit.** The platform half reads the whole file into one message, so a file is at most
  `MAX_PICKED_FILE_BYTES` (32 MiB). A larger one is `PickError::TooLarge`, and nothing of it reaches
  the app.
- **Wiped.** A `PickedFile` wipes its name, type and bytes when it drops. A reply that does not
  decode is refused whole and wiped. The Android half and the host overwrite the byte arrays they
  own. The display name and the type come from Android as `String`s, which cannot be wiped.
- **One pick at a time.** A second pick is `PickError::Busy`.
- **Cancellation.** A waiting pick ends with `PickError::Cancelled`. A picker already on screen
  stays there until the user leaves it, as on Android, unless the platform half can close it.
- **A stalled provider.** On Android a file provider that stalls keeps the platform half busy until
  its read ends. A cancel closes the file to end a stalled read, and asks the provider to stop
  opening it, which a provider may ignore.
- **Nothing leaves the app,** and nothing is logged. `Debug` prints lengths.

## Platform halves

| Platform | Half |
| --- | --- |
| Android | The Kotlin class `dev.framebind.plugin.filepicker.FilePickerPlugin`, published as `dev.framebind:plugin-file-picker`, over `ACTION_OPEN_DOCUMENT` |
| iPhone, Mac Catalyst, macOS | `framebind-plugin-file-picker-apple` |
| Windows, Linux | `framebind-plugin-file-picker-desktop` |

With no half registered, a pick answers `PickError::Unavailable` at once.

To write a half in Rust, implement `platform::PickerSource` and `platform::PickedItem` over the
platform's calls and forward every method of `PlatformHalf` to a `platform::FilePickerEngine`. The
engine reads the requests, runs one pick at a time, passes a cancel on, reads the file up to its
limit, and wipes what it does not send.

## Registering the plugin in an Android app

1. The app's Rust crate that holds its views depends on `framebind-plugin-file-picker`.
2. The app module depends on the Kotlin half: the published artifact with
   `implementation("dev.framebind:plugin-file-picker:<version>")`, or the Gradle module
   `:plugin-file-picker` in the same build with `implementation(project(":plugin-file-picker"))`
   and `include` and `projectDir` in its settings.
3. `framebind-app.properties` names the plugin. It needs no permission key:

   ```properties
   plugin.framebind-plugin-file-picker.module = dev.framebind:plugin-file-picker
   plugin.framebind-plugin-file-picker.class = dev.framebind.plugin.filepicker.FilePickerPlugin
   ```

   For the published artifact, `.module` is its `group:name` with no version, which stays in the app
   module's own dependency line. For a module in the same Gradle build, `.module` is its Gradle
   path, `:plugin-file-picker`.
4. The activity's `plugins` list holds `FilePickerPlugin()`.

The Gradle plugin then checks that the plugin entry matches this crate, and that both halves declare
the same channel, message limit and sensitive flag.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
