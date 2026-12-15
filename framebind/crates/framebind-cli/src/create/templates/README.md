# {{label}}

An Android app built on [Framebind](https://crates.io/crates/framebind-core) {{version}}, written by `framebind create`.

## Commands

Run them in this folder.

| Task | Command |
| --- | --- |
| Check the machine and the app | `framebind doctor` (then `framebind doctor --fix` for what it can install) |
| Build, install, start and follow the log on the attached phone | `framebind run` |
| Build the APK | `framebind build` (`framebind build release` for a release build) |
| Run the tests (no phone needed) | `cargo test` |
| Add a Rust package | `framebind add <crate>` |
| Add a plugin package (a Rust crate and a Kotlin module) | `framebind add --plugin <folder>` |

## Layout

| Path | What it is |
| --- | --- |
| `crates/{{crate}}` | The views: `app()` returns the root view, and `src/tests.rs` drives it with no phone |
| `crates/{{crate}}-android` | The Android library: one `app!` line that names `app()` |
| `android/` | The Gradle build of the APK |
| `framebind-app.properties` | The app's manifest: its id, its crates, its plugins and permissions |

## Before you publish

The application id is `{{id}}`. An id under `com.example` is refused by app stores: set your own in `framebind-app.properties` (`app.android.id`), in `android/app/build.gradle.kts` (`namespace` and `applicationId`) and in the package of the Kotlin files, or make the app again with `framebind create <folder> --id <your id>`.

A release build is signed with the debug key. A store build needs your own signing key.
