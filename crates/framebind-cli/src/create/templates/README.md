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
{{#linux}}
| Build and start the app on this Linux machine, with its log | `framebind run linux` |
| Build the app for Linux | `framebind build linux` (`framebind build linux release` for a release build) |
{{/linux}}
{{#windows}}
| Build and start the app on this Windows machine, with its log | `framebind run windows` |
| Build the app for Windows | `framebind build windows` (`framebind build windows release` for a release build) |
{{/windows}}
| Run the tests (no phone needed) | `cargo test` |
{{#android}}
| Add a Rust package | `framebind add <crate>` |
| Add a plugin package (a Rust crate and a Kotlin module) | `framebind add --plugin <folder>` |
{{/android}}
{{#apple}}

On a Mac, `framebind build ios` makes an `.ipa`, `framebind build ios-sim` a zip for the iOS Simulator and `framebind build mac` an `.app`, for the platforms `framebind-apple.properties` lists, signed ad hoc unless `--sign <identity>` names an identity. `framebind run mac` builds and starts the Mac app and follows its log; `framebind run ios-sim` installs and starts the app in an iOS Simulator you have booted and follows its log; `framebind run ios --device <name or identifier> --sign <identity> --profile <file>` installs and starts it on a connected iPhone (a device runs only a signed app, and `xcrun devicectl list devices` lists the identifiers).
{{/apple}}
{{#desktop}}

The program for Linux and Windows is built on the system it is for. `framebind` gives it the title and the app id of `framebind-desktop.properties`, in the variables `FRAMEBIND_DESKTOP_TITLE` and `FRAMEBIND_DESKTOP_APP_ID`. Built by cargo alone, without them, its window has the program's file name as its title.
{{/desktop}}
{{#linux}}

On Linux, `framebind build linux` writes the folder `target/desktop/linux/debug` or `release`: the program, your `assets` folder if there is one, and in `share/` its desktop entry and icon, which GNOME needs before it shows the app's notifications. A release also gives `target/desktop/linux/{{crate}}-<version>-linux-<processor>.tar.gz` with that folder. Nothing is installed. A debug build's entry starts the program where it was built. A release's names the program alone, so a desktop ignores the entry until the program is in a folder on `PATH`; name the place a package installs it at with `framebind build linux release --exec /usr/bin/{{crate}}`. A program does not start on a system whose glibc is older than the one it was built with, so build a release on the oldest system you support; the build prints the version the program needs. Compiler flags for these commands go into `.cargo/config.toml`: a `RUSTFLAGS` variable does not reach them. `framebind run linux --check` starts the app, waits for its first frame and for rest, and ends.

On Linux the build needs a C compiler (`sudo apt install gcc`, or your distribution's package); `cargo install framebind-cli` needs it too, so install it first. The app runs in a Wayland session with a Vulkan driver, and not on a desktop with X11 only. `framebind doctor` checks each of these.
{{/linux}}
{{#windows}}

On Windows the build needs Microsoft's C++ build tools (Visual Studio Build Tools with "Desktop development with C++"); `cargo install framebind-cli` needs them too, so install them first. The app runs on Windows 10 version 1809 or later.

`framebind build windows` writes the program, and your `assets` folder if there is one, into the folder `target/desktop/windows/debug` or `release`. A release also gives `target/desktop/windows/{{crate}}-<version>-windows-<processor>.zip` with that folder. Nothing is installed. The program carries its icon, its version and Microsoft's C runtime inside, and loads the DLLs it names from Windows' own folder only (from Windows 10 version 1607 on); the build checks each of these and fails when one is missing. It warns about a DLL it does not know as a part of Windows, and fails when this PC's `System32` lacks it. A library your own code loads as the app runs is not checked: load it with `LOAD_LIBRARY_SEARCH_SYSTEM32`, or a file beside the program can take its place. It uses Rust's MSVC target also with the GNU toolchain (`framebind doctor --fix` adds it). Compiler flags for these commands go into `.cargo/config.toml`: a `RUSTFLAGS` or `LINK` variable does not reach them.

`framebind run windows --check` starts the app, waits for its first frame and for rest, and ends. Without `--check`, Ctrl-C ends a debug build with the tool; a release build has no console, so close its window. If only the tool is ended, as an editor's stop button may do, the app goes on, unless it prints with `println!` or `eprintln!`: these panic once nobody reads. Close the app before the next build, which may not be able to replace the folder of a program that runs.

The app asks Windows to keep its window out of screen captures. `framebind build windows --allow-screenshots` makes a debug build that shows in them, for tests; a release build refuses the option.
{{/windows}}

## Pictures

Put the app's pictures into a folder `assets` beside this file: each build packs it. `Image::from_asset("images/beach.jpg")` shows `assets/images/beach.jpg`.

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
{{#desktop}}
| `crates/{{crate}}-desktop` | The program for Linux and Windows: one `app!` line that names `app()`, and its icon, a placeholder to replace |
{{/desktop}}
{{#android}}
| `framebind-app.properties` | The Android manifest, which the Gradle build reads: its id, crate, plugins and permissions |
{{/android}}
{{#apple}}
| `framebind-apple.properties` | The Apple settings, which only the framebind tool reads: its platforms, bundle identifier, name, team and crate |
{{/apple}}
{{#desktop}}
| `framebind-desktop.properties` | The settings for Linux and Windows, which only the framebind tool reads: its platforms, crate, window title and app id |
{{/desktop}}
{{#android}}

## Before you publish: Android

The application id is `{{id}}`. An id under `com.example` is refused by app stores: set your own in `framebind-app.properties` (`app.android.id`), in `android/app/build.gradle.kts` (`namespace`; the application id comes from the manifest) and in the package of the Kotlin files, or make the app again with `framebind create <folder> --id <your id>`.

A release build is signed with the debug key, whose password is public, and `framebind build release` warns of it. Give such a build to nobody: a store build, or one you hand out, needs your own signing key.
{{/android}}
{{#apple}}

## Before you publish: Apple

The bundle identifier is `{{apple_id}}`: Apple's identifiers hold letters, digits, hyphens and periods only, so the application id's underscores are hyphens. An id under `com.example` is refused by app stores: set your own in `framebind-apple.properties` (`apple.id`; the build writes it, and `apple.name`, into each bundle's `Info.plist`), or make the app again with `framebind create <folder> --id <your id>`.

No signing identity, provisioning profile or team id is in these files: `apple.team` is empty (set it, and a build with `--profile` checks the profile's team). `apple/App/PrivacyInfo.xcprivacy` holds Framebind's declarations, and the app adds its own.
{{/apple}}
{{#desktop}}

## Before you publish: Linux and Windows

The app id is `{{id}}`. An id under `com.example` is an example: set your own in `framebind-desktop.properties` (`desktop.id`), or make the app again with `framebind create <folder> --id <your id>`.

A release is signed with `--sign`; without it, Windows warns before it starts a program it does not know.
{{/desktop}}
{{#windows}}

`framebind build windows release --sign "<name on your certificate>"` signs the program with the certificate in your certificate store.
{{/windows}}
{{#linux}}

`framebind build linux release --sign <name of your GnuPG key>` writes a signature beside the archive, as `<archive>.asc`.
{{/linux}}
