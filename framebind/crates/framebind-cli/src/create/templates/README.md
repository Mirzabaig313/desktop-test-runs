# {{label}}

An app built on [Framebind](https://crates.io/crates/framebind-core) {{version}}, written by `framebind create`. Its platforms are {{platforms}}.

## Commands

Run them in this folder.

| Task | Command |
| --- | --- |
| Check the machine and the app | `framebind doctor` (then `framebind doctor --fix` for what it can install) |
{{#android}}
| Build, install, start and follow the log on the attached phone | `framebind run` |
| Build the APK | `framebind build` (`framebind build release` for a release build) |
{{/android}}
| Run the tests (no phone needed) | `cargo test` |
{{#android}}
| Add a Rust package | `framebind add <crate>` |
| Add a plugin package (a Rust crate and a Kotlin module) | `framebind add --plugin <folder>` |
{{/android}}
{{#apple}}

On a Mac, `framebind build ios` makes an `.ipa`, `framebind build ios-sim` a zip for the iOS Simulator and `framebind build mac` an `.app`, for the platforms `framebind-apple.properties` lists, signed ad hoc unless `--sign <identity>` names an identity. `framebind run mac` builds and starts the Mac app and follows its log; `framebind run ios-sim` installs and starts the app in an iOS Simulator you have booted and follows its log; `framebind run ios --device <name or identifier> --sign <identity> --profile <file>` installs and starts it on a connected iPhone (a device runs only a signed app, and `xcrun devicectl list devices` lists the identifiers).
{{/apple}}

## Layout

| Path | What it is |
| --- | --- |
| `crates/{{crate}}` | The views: `app()` returns the root view, and `src/tests.rs` drives it with no device |
{{#android}}
| `crates/{{crate}}-android` | The Android library: one `app!` line that names `app()` |
| `android/` | The Gradle build of the APK |
{{/android}}
{{#apple}}
| `crates/{{crate}}-apple` | The Apple static library: one `app!` line that names `app()` |
| `apple/FramebindHost` | The Swift shell, a copy of the framework's own with the version it came from in `VERSION`: do not edit it |
| `apple/App` | The app's own Apple files: its `Info.plist`, `PrivacyInfo.xcprivacy` and `Assets.xcassets` |
{{/apple}}
{{#android}}
| `framebind-app.properties` | The Android manifest, which the Gradle build reads: its id, crate, plugins and permissions |
{{/android}}
{{#apple}}
| `framebind-apple.properties` | The Apple settings, which only the framebind tool reads: its platforms, bundle identifier, name, team and crate |
{{/apple}}
{{#android}}

## Before you publish: Android

The application id is `{{id}}`. An id under `com.example` is refused by app stores: set your own in `framebind-app.properties` (`app.android.id`), in `android/app/build.gradle.kts` (`namespace`; the application id comes from the manifest) and in the package of the Kotlin files, or make the app again with `framebind create <folder> --id <your id>`.

A release build is signed with the debug key. A store build needs your own signing key.
{{/android}}
{{#apple}}

## Before you publish: Apple

The bundle identifier is `{{apple_id}}`: Apple's identifiers hold letters, digits, hyphens and periods only, so the application id's underscores are hyphens. An id under `com.example` is refused by app stores: set your own in `framebind-apple.properties` (`apple.id`; the build writes it, and `apple.name`, into each bundle's `Info.plist`), or make the app again with `framebind create <folder> --id <your id>`.

No signing identity, provisioning profile or team id is in these files: `apple.team` is empty (set it, and a build with `--profile` checks the profile's team). `apple/App/PrivacyInfo.xcprivacy` holds Framebind's declarations, and the app adds its own.
{{/apple}}
