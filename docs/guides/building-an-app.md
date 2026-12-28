# Building an app

`framebind create` makes an app that runs. This guide says what its parts are, which settings and permissions they take, how to build a release, and what the framework gives a screen. The tools each platform needs are in the [`README.md`](../../README.md#your-first-app). No Kotlin or Swift is needed. How the system works inside is in [`architecture.md`](../architecture.md), and every public name is in [`docs/public-api/`](../public-api/).

A **view** builds a part of the screen once; any `FnOnce(&mut BuildCx) -> ElementId` closure is one. An **element** is one box of it. A **signal** (`Signal<T>`) is a value, and a **binding** is a closure on an element that runs again when a signal it read changes. A **scope** owns the signals, effects and timers made in it and frees them together. The **host** is the platform's side, which owns the window. Every size is in dp (density-independent pixels).

## 1. Create an app

### 1.1 Make it and run it

`cargo install` links a program, so install a linker first: `xcode-select --install` on a Mac, `sudo apt install gcc` on Linux, Microsoft's C++ build tools on Windows ([section 1.9](#19-an-app-for-linux-and-windows)).

```sh
rustup toolchain install 1.101.0
cargo +1.101.0 install framebind-cli --version 0.1.0 --locked
framebind create notes --id org.example.notes --name Notes
cd notes
framebind doctor --fix
```

- **`create`** writes into a new or empty folder, whose name becomes the Rust crate's name. `--id` is the application id: use a domain you own, turned round. Without it the id is `com.example.notes`, which app stores refuse. `--name` is the name under the icon.
- **`--platforms`** takes `android`, `ios`, `mac`, `linux` and `windows`, joined by commas. Without it the app gets all five. The tool cannot add a platform to an app later.
- **Install the toolchain first.** The app pins that version of Rust, and the tool does not download a toolchain unasked.
- **`doctor`** checks the machine and the app and prints a fix under each failed check. `--fix` lists the commands, asks once and runs them. It installs no JDK, Android SDK, Xcode, C compiler or Microsoft build tools, and accepts no licence for you.
- **Trust.** `add`, `build` and `run` run the project's own cargo settings, build scripts and Gradle files, so use them only in a project you trust. `doctor` lets no file of the project decide which program it runs; `--fix` may run the `sdkmanager` of the SDK that the project's `local.properties` names, and says so before it asks.

| You want | Command | You build on |
| --- | --- | --- |
| Run on an Android phone or emulator | `framebind run` | Mac, Linux or Windows |
| An Android APK | `framebind build`, `framebind build release` | Mac, Linux or Windows |
| Run on this Mac | `framebind run mac` | a Mac with Apple silicon |
| Run in the iOS Simulator | `framebind run ios-sim` | a Mac with Apple silicon |
| Run on an iPhone | `framebind run ios --device <name> --sign <identity> --profile <file>` | a Mac ([signing](apple-signing-and-distribution.md)) |
| Run on this computer | `framebind run linux`, `framebind run windows` | that system |
| Folder and archive to give away | `framebind build linux release`, `framebind build windows release` | that system |
| The tests | `cargo test -p notes` | any |

`framebind run` builds for the connected device's processor, installs, starts and follows the log until Ctrl-C. With more than one device, add `--device <serial>`. `-v` before a command prints each command line the tool runs. The tool exits with 0 when done, 1 when a step failed, 2 when setup is missing or wrong, and 64 for bad arguments.

### 1.2 What `create` wrote

| Path | What it is | Written for |
| --- | --- | --- |
| `crates/notes` | Your screens. `app()` returns the root view; `src/tests.rs` drives it with no device | every app |
| `crates/notes-android` | An Android library (`cdylib`) with one `app!` line, and a `build.rs` that turns a missing one into a link error | `android` |
| `crates/notes-apple` | An Apple static library with one `app!` line | `ios`, `mac` |
| `crates/notes-desktop` | The program for Linux and Windows, with its icons | `linux`, `windows` |
| `framebind-app.properties`, `android/` | The Android settings and the Gradle project with its wrapper | `android` |
| `framebind-apple.properties`, `apple/` | The Apple settings, the Swift shell and the app's Apple files | `ios`, `mac` |
| `framebind-desktop.properties` | The settings for Linux and Windows | `linux`, `windows` |
| `.cargo/config.toml` | Puts Microsoft's C runtime into the Windows program | `windows` |
| `Cargo.toml` | The workspace, with every Framebind crate at one exact version | every app |
| `rust-toolchain.toml` | The Rust version and the targets | every app |

You work in `crates/notes`. Its `src/lib.rs` starts as a counter:

```rust
use framebind_core::{Align, Justify, LiveRegion, View, signal};
use framebind_widgets::{ColorRole, SPACE, TypeRole, button, column, text};

/// The app's name, the screen's title.
pub const NAME: &str = "Notes";

pub fn app() -> impl View {
    let count = signal(0_u32);
    column((
        text(NAME).style(TypeRole::Display),
        text(move || count.get().to_string())
            .style(TypeRole::Number)
            .name("Count")
            .live(LiveRegion::Polite),
        button("Add one").on_tap(move || count.update(|n| *n = n.saturating_add(1))),
    ))
    .align(Align::Center)
    .justify(Justify::Center)
    .gap(SPACE.l)
    .safe_area()
    .background(ColorRole::Background)
}
```

Its test finds things on the screen as a screen reader does ([Testing](testing.md)):

```rust
use framebind_test::{Finder, TestApp};

use crate::app;

#[test]
fn add_one_counts_up() {
    let mut screen = TestApp::new(app);
    screen.tap(&Finder::label("Add one"));
    screen.settle();
    assert_eq!(screen.value_of(&Finder::label("Count")).as_deref(), Some("1"));
}
```

`framebind add <crate>` adds a Rust package to the views crate. A package whose name ends in `-apple` or `-desktop` is a plugin's half and goes to the app's crate of that platform; for Framebind's published halves the tool prints the `.platform_half(..)` line for that crate's `app!` line. After the Rust half of a published plugin with a Kotlin half it prints what the Android app needs: the dependency, the lines of `framebind-app.properties` and the entry of the activity's `plugins` list. `framebind add --plugin <folder>` adds a plugin of your own with a Kotlin half and writes those files itself, except permission keys.

### 1.3 The `app!` line

Each platform crate is one line, which names the root view:

```rust
framebind_android::app!(|| framebind_android::AppConfig::new(notes::app));
```

The other two use `framebind_apple` and `framebind_desktop`; the desktop line also writes `fn main`. The line holds the only `unsafe` an app crate needs, an exported symbol, so do not write that yourself.

The same line installs `ZeroOnFree` as the global allocator: memory the app frees is zeroed, so a secret does not stay in it. A `#[global_allocator]` of your own beside it does not build. To keep yours and the zeroing, name it: `app!(|| AppConfig::new(notes::app), allocator: MyAlloc = MyAlloc::new())`. `zero_on_free = off` in place of `allocator:` turns the zeroing off, so freed memory keeps its bytes: only for an app with no secret, or an allocator that wipes on free. On Android it also needs `security.off.zero-on-free = <reason>` in `framebind-app.properties`, and on Linux and Windows in the desktop crate's `framebind-app.toml`.

`AppConfig` takes the app's choices. `with_renderer` asks the renderer for something, for example the frame report ([Reading the renderer's numbers](renderer-numbers.md)). More are named in the sections below and in the [`framebind-android` reference](../reference/framebind-android.md#framebind_androidapp-and-appconfig).

### 1.4 The Android half and what the build checks

**The activity**, `android/app/src/main/java/<your id>/MainActivity.kt`, extends `dev.framebind.host.HostActivity`. `nativeLibrary` is the `[lib] name` of the `cdylib` crate, and `plugins` lists the plugins:

```kotlin
class MainActivity : HostActivity() {
    override val nativeLibrary = "notes_android"
    override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS
    override val plugins = framebindPlugins()
}
```

**The settings**, `framebind-app.properties`. The Gradle plugin `dev.framebind.app` reads it and builds the crate with `cargo ndk`. An unknown key or an empty value fails the build.

| Key | Value |
| --- | --- |
| `app.android.id` | Required. The application id |
| `app.android.project` | Required. The Gradle project's folder, relative to this file |
| `app.android.module` | The app module; `:app` when absent |
| `app.rust.workspace` | Required. The Cargo workspace's folder, relative to this file |
| `app.rust.crate` | Required. The Cargo package of the `cdylib` |
| `app.allow-screenshots` | `true` or `false`; `true` when absent. `false` refuses a screenshot build of a variant that is not debuggable |
| `permission.<full name>` | `true`. One key for each permission the app requests |
| `plugin.<crate>.module`, `.class` | A plugin's Gradle module (a project path or a Maven `group:name`) and Kotlin class; both or neither |
| `app.env.<NAME>` | A build value, handed to cargo as an environment variable and to Kotlin as `BuildConfig.<NAME>`. Not a place for secrets: it is in the APK |
| `security.off.zero-on-free` | The reason, when the library is built with `zero_on_free = off` |
| `security.off.user-ca-in-debug` | The reason, when a debug variant trusts user-installed certificates |

Keep `allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS`. The build does not find an activity that returns `true` itself, and its release then ships without `FLAG_SECURE`.

**Permissions.** Declare each in `AndroidManifest.xml` and list it here. A permission that a library or plugin brings into the merged manifest needs its key too, so none arrives unnoticed. The HTTPS plugin declares `INTERNET`, connectivity `ACCESS_NETWORK_STATE`, notifications `POST_NOTIFICATIONS`, live updates that and `POST_PROMOTED_NOTIFICATIONS`. The file picker and the secure store declare none.

**Manifest rules.** The build reads the merged manifest and names the element that breaks a rule. Those you are likely to meet:

- The activity keeps `android:hardwareAccelerated="false"` and the `configChanges` that `create` writes. A debug build also refuses to start without them.
- There is one launcher, in the app module's manifest, with `MAIN` and `LAUNCHER` alone. Deep links are refused.
- Every other component is `android:exported="false"`.
- `android:allowBackup="false"` and `android:dataExtractionRules` as written.
- No clear-text traffic. An app with `INTERNET` needs `android:networkSecurityConfig`, with no clear text and no user-installed certificates.
- A release sets `android:memtagMode` (Arm's memory tagging) to `off`, `default`, `async` or `sync`. `create` sets `sync` for debug and `async` for release; a new build type needs a value too.

All rules: [manifest requirements](../reference/framebind-android.md#manifest-requirements).

**Release builds.** `framebind build release` minifies and signs with the debug key, and warns of it. Such an APK installs on your own phone; before you give it to anyone, set your own `signingConfig` in `android/app/build.gradle.kts`. The default processor type is `arm64-v8a`; `--abi x86_64` builds for an emulator and `--abi all` for both. `framebind build --allow-screenshots` makes a local test build that screen captures can see. What follows `--` goes to Gradle.

### 1.5 Overlays and obscured touches

Another app can draw a window over yours, to dim the screen or to trick a tap.

- **Touches under an overlay are dropped.** Android decides whether a window is covered when a finger lands, so an overlay that appears afterwards does not cancel that touch. A second finger under an overlay cancels the gestures in progress. A touch beside the covered spot arrives. If your users rely on a screen dimmer or a chat bubble, turn the drop off with `AppConfig::new(root).accept_obscured_touches()`.
- **Overlays can be hidden while your app is in front** (Android 12 and later). Declare `android.permission.HIDE_OVERLAY_WINDOWS` in the manifest and add `permission.android.permission.HIDE_OVERLAY_WINDOWS = true`. It is granted at install. It hides other apps' windows, not the system's.

### 1.6 An app in a folder of its own

`framebind create` makes an app on the published crates of one version. To try a change of the framework that is not released, build the app from a checkout instead:

- **Cargo.** Your own workspace depends on the framework's crates by path. Copy `[profile.android-dev]` and `[profile.release]` from the framework's `Cargo.toml`, since profiles apply from the root workspace only. Commit `Cargo.lock`: the build runs cargo with `--locked --offline`.
- **Gradle.** Your own root includes `android/build-logic` with `pluginManagement { includeBuild(..) }` and `android/host` as the project `:host`, and is built with the framework's wrapper. The app module applies `id("dev.framebind.app")`, depends on `:host`, sets `minSdk` 30 and, when the settings file is elsewhere, `framebindApp { manifest.set(..) }`.
- **Build** with `<framebind>/scripts/build-android.sh debug --app <folder of framebind-app.properties>`.

The framework's dependency checksums (`android/gradle/verification-metadata.xml`) do not cover your Gradle root.

### 1.7 An app for the iPhone and the Mac

`build` and `run` for an Apple platform need a Mac with Xcode. Elsewhere `create` still writes the files, and `build` exits 2.

```sh
framebind create notes --platforms ios,mac
cd notes
framebind doctor
framebind run mac
```

The files under `apple/`:

| Path | What it is |
| --- | --- |
| `apple/FramebindHost/` | The Swift shell, with the tool's version in `VERSION`. Do not edit it: a build refuses another version |
| `apple/App/PrivacyInfo.xcprivacy` | The [privacy manifest](apple-signing-and-distribution.md#the-privacy-manifest) |
| `apple/App/Assets.xcassets` | The `AppIcon` set, with a placeholder icon to replace |
| `apple/App/iOS/`, `apple/App/macOS/` | The app delegates and `Info.plist` |

**`framebind-apple.properties`.** Only the framebind tool reads it. It refuses an unknown key, a key given twice, a continued line and a file that is not UTF-8.

| Key | Value |
| --- | --- |
| `apple.platforms` | `ios`, `mac` or `ios,mac` |
| `apple.id` | The bundle identifier: names joined by dots, each a letter followed by letters, digits or hyphens. `create` writes the application id with `_` as `-` |
| `apple.name` | The name under the icon |
| `apple.team` | Empty, or a team id of 10 capital letters and digits. A build with `--profile` then refuses another team's profile |
| `apple.crate` | The Cargo package of the static library |

A build writes `apple.id` and `apple.name` into the bundle's `Info.plist`, and for an iPhone sets `UIDeviceFamily` `[1, 2]`, `MinimumOSVersion` 16.0, the orientations and a few more keys. Every other key comes from your `Info.plist`.

| Command | Makes | Signed |
| --- | --- | --- |
| `framebind build ios [debug\|release]` | `target/apple/ios/<executable>.ipa`, iOS 16.0 or later | ad hoc, or `--sign <identity> --profile <file>` |
| `framebind build ios-sim [debug\|release]` | `target/apple/ios-sim/<executable>.zip`, `arm64` only | ad hoc |
| `framebind build mac [debug\|release]` | `target/apple/mac/<executable>.app`, macOS 14.0 or later, Apple silicon only | ad hoc, or `--sign <identity>` with the hardened runtime |

An ad-hoc signed app runs on the Mac that built it and in the Simulator, not on an iPhone. Which identity and profile each way of shipping needs: [Signing and distributing an Apple app](apple-signing-and-distribution.md).

- **Frameworks.** A crate that needs a system framework names it in its `Cargo.toml`: `[package.metadata.framebind.apple]`, `frameworks = ["Network"]`.
- **An iPhone app that reads its own files** (`std::fs::read`, for one) declares a reason in the privacy manifest, or the build fails ([how](apple-signing-and-distribution.md#the-privacy-manifest)).
- **Paths.** A release build fails when a file of the bundle holds your home folder or a folder of Cargo, rustup or the app ([why](../security.md#no-path-of-the-machine-that-built-the-app)).
- **`run mac`** starts the app and follows its log; Ctrl-C ends both.
- **`run ios-sim`** needs a booted simulator, and `--device <udid>` when several are booted.
- **`run ios`** needs `--device`, `--sign` and `--profile`. `xcrun devicectl list devices` shows the names. The iPhone must be unlocked, trust the Mac, have Developer Mode on and be in the profile. Only the app's standard output and error reach the Mac.

### 1.8 An app on Linux: the `.desktop` file

**An app for Linux ships a `.desktop` file and an icon beside its program.** Without the file, GNOME shows none of its notifications or [Live Updates](../../plugins/live-update/desktop/README.md#on-linux), and the app is not told: each is answered as posted. The app also has no menu entry and its window no icon.

`framebind build linux` writes the files into the folder `share/` beside the program. It installs nothing.

**The name** comes from `desktop.title` and `desktop.id`. Do not change the id after a release: GNOME keeps the user's notification settings under it, and the app's folders have its name. An app built by cargo alone gets no name from the properties file and names itself in code:

```rust
framebind_desktop::app!(|| {
    use framebind_desktop::{AppConfig, WindowIdentity};
    AppConfig::new(notes::app)
        .with_window_identity(WindowIdentity::new("Notes", "com.example.notes"))
});
```

**The size of the window** is set in the same place, in dp: `.with_window_size(1200, 800)` for a new window (1024 × 720 without it) and `.with_min_window_size(480, 360)` for how small the user can make it. A Mac and Windows make a new window no larger than the screen. On Linux the desktop decides in the end, and a tiling one gives any size, so the app still has to fit in less. Without the two a Mac's window starts at 960 × 720 and gets no smaller than 360 × 480.

A name in the code wins over the file for the window, so keep the two the same.

**The `.desktop` file** is named after the app id, here `com.example.notes.desktop`:

```ini
[Desktop Entry]
Type=Application
Name=Notes
Exec=/usr/bin/notes
Icon=com.example.notes
StartupWMClass=com.example.notes
Terminal=false
Categories=Office;
```

`Exec` **must name a program that exists, or GNOME ignores the whole file.** A debug build writes the path where the program was built. A release writes the program's name alone, found only in a folder on `PATH`, unless you give `--exec <path>`. `Categories` comes from `desktop.categories`. In a file of your own, leave out `Hidden=true` (the file then counts as deleted) and `DBusActivatable=true` (the menu then waits for an answer the app may never give).

Put the files in place (`<share>` is `~/.local/share` for one user, `/usr/share` for all):

| File | Place |
| --- | --- |
| `com.example.notes.desktop` | `<share>/applications/`, not a folder below it |
| `com.example.notes.svg` | `<share>/icons/hicolor/scalable/apps/` |

After a debug build, for the current user:

```sh
mkdir -p ~/.local/share
cp -R target/desktop/linux/debug/share/. ~/.local/share/
```

A package that puts the program in a folder `bin` puts the app's `assets` folder at `../share/<app id>/assets` from there.

**Taps on notifications.** An app that uses `on_tap` installs a third file, `<share>/dbus-1/services/<app id>.service`, by which the session bus starts it for a tap:

```ini
[D-BUS Service]
Name=com.example.notes
Exec=/usr/bin/notes
```

`build linux` writes it when the desktop crate depends on `framebind-plugin-notifications-desktop`; a release needs `--exec`, and no file is written for a path that holds a quote, a backslash, a backtick or `$`. **Such an app calls `on_tap` at its start, before any unlock:** `dbus-daemon` ends a program it started that does not take its name on the bus within two minutes. With `xdg-desktop-portal` before 1.19.4 no tap is told ([more](../../plugins/notifications/desktop/README.md#a-tap)).

On GNOME, a program started from a terminal needs `xdg-desktop-portal` 1.19.4 or later for its notifications to show.

### 1.9 An app for Linux and Windows

An app is one program, with no installer and no web view. It is built on the system it runs on.

| System | To build | To run also |
| --- | --- | --- |
| Linux, x86_64 or aarch64 with glibc | a C compiler (`sudo apt install gcc`) | a Wayland session, a Vulkan driver, a font, and `libwayland-client0`, `libxkbcommon0`, `libfontconfig1`, `libvulkan1` (Debian and Ubuntu names) |
| Windows 10 version 1809 or later, x86_64 or ARM64 | [Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) with "Desktop development with C++" and the Windows SDK; on ARM64 also "MSVC Build Tools for ARM64/ARM64EC" | nothing |

```sh
framebind create notes --platforms linux,windows --id org.example.notes --name Notes
cd notes
framebind doctor
framebind run linux      # on Windows: framebind run windows
```

**The desktop crate**, `crates/notes-desktop`, holds `src/main.rs` with the `app!` line, `framebind-app.toml` (the reasons for protections turned off; none as written), `icon.svg` for Linux, `icon.ico` for Windows (at most 1 MiB), and for Windows a `build.rs` with the linker rule below and the resource file (icon, version, manifest).

**`framebind-desktop.properties`.** The tool refuses an unknown key, a key given twice and a backslash.

| Key | Value |
| --- | --- |
| `desktop.platforms` | `linux`, `windows` or `linux,windows` |
| `desktop.crate` | The Cargo package of the program |
| `desktop.title` | The window's title: 1 to 50 printable ASCII characters with no `<`, `>`, `&`, quote or backslash, not starting with `@` or `?`, no space at either end |
| `desktop.id` | The app id: 3 to 247 bytes, two or more names joined by dots, each a letter followed by letters, digits or `_`. It names the `.desktop` file and the app's folders. Windows notifications need one of at most 128 characters |
| `desktop.categories` | Optional. Linux menu categories, joined by `;` |

The title and id reach the program as the tool compiles it. A program built by `cargo build` alone has its file name as the title.

| Command | Makes |
| --- | --- |
| `framebind build linux [debug\|release] [--exec <path>] [--allow-screenshots]` | `target/desktop/linux/<debug\|release>/`: the program, `assets`, and `share/`. A release also makes `notes-<version>-linux-<processor>.tar.gz` |
| `framebind build windows [debug\|release] [--allow-screenshots]` | `target/desktop/windows/<debug\|release>/`: the program and `assets`. A release also makes `notes-<version>-windows-<processor>.zip` |

- **The app can be part of a larger Cargo workspace.** The build then takes the `Cargo.lock` and the `target` folder of that one.
- `build` alone makes a debug build, for the processor of the machine.
- `--allow-screenshots` makes a Windows debug build that screen captures can see; a release refuses it. Linux blocks no captures.
- Compiler flags go into `.cargo/config.toml`: the `RUSTFLAGS` of your shell do not reach the build.
- A release that still holds a path of your machine, which may show your user name, gets a warning ([what the check does not find](../security.md#no-path-of-the-machine-that-built-the-app)).

**What the build checks on Linux.** The program may name only glibc, `libgcc_s` and the dynamic loader, and no `RPATH` or `RUNPATH`: link another library into the program, or load it as the app runs. A release prints the oldest glibc it runs on, so build on the oldest system you support. A program built on NixOS runs on NixOS only.

**The DLL rules on Windows.** A DLL beside a program could take the place of Windows' own. The program is linked with `/DEPENDENTLOADFLAG:0x800`, so the DLLs it names come from `System32`, and the build fails without the flag, or for a DLL named by a path, delay-loaded, part of Microsoft's C runtime or missing from this PC. **It does not see a library your code loads as the app runs:** load it with `LOAD_LIBRARY_SEARCH_SYSTEM32`.

**The program is not signed.** Windows' SmartScreen warns before it starts it. The tool signs nothing and makes no MSI, MSIX, Flatpak or AppImage.

**`run`** builds, makes no archive and starts the program with its log on the terminal. With `--check` it starts the app, waits for its first frame and for rest, and ends; it fails when no frame shows, when the app keeps drawing or using the processor, and after 20 seconds. On Linux the app ends with the tool. On Windows, Ctrl-C ends a debug build; close a release build's window yourself before the next build.

**`doctor`** fails, on Linux, for a wrong toolchain or no C compiler, and warns about the session, libraries, Vulkan driver, fonts and loader variables. On Windows it fails for an old Windows, a missing MSVC target, build tools or SDK, and warns about drivers and settings. `--fix` installs no system package, driver, build tools or SDK.

**X11 is not supported.** On a desktop with X11 only the app exits with code 4. **No cross-building:** a Windows app needs Microsoft's linker, runtime and SDK under Microsoft's licence, and a Linux app the glibc of a Linux machine. From a Mac, use such a machine, your own or a build service's.

### 1.10 An app inside the framework's own workspace

This is for people who change Framebind. Add the views crate and a `cdylib` crate, shaped like `crates/framebind-gallery-android` with its `build.rs`, to the workspace's `members`, and point the gallery's Android app at your library (`nativeLibrary` in `MainActivity.kt`, `app.rust.crate` in `framebind-app.properties`). Do not commit those two changes. See [Working on the framework](working-on-the-framework.md).

## 2. The mental model in ten lines

1. A view's `build` runs once. It makes elements and attaches bindings.
2. Nothing is rebuilt when state changes: a changed signal runs only the bindings that read it.
3. So what changes goes inside a closure: `text(move || count.get().to_string())`.
4. Bindings read signals; handlers (`on_tap`, field actions) write them.
5. What you make belongs to the scope it was made in: a screen's signals go when it is popped.
6. Layout, colours, text and accessibility have their own bindings, so a theme switch lays nothing out again.
7. Colours, type and spacing come from theme roles and tokens.
8. At rest the app draws nothing and asks for no frame.
9. The host tells the app about the system through `Env` signals.
10. System features come through plugins, answered later on the UI thread.

## 3. State

| Call | Use |
| --- | --- |
| `signal(v)` | A new `Signal<T>`. It is `Copy`, so closures take it by value |
| `s.get()`, `s.with(\|v\| ..)` | Read and subscribe, by clone or by reference |
| `s.get_untracked()` | Read without subscribing, in handlers |
| `s.set(v)`, `s.update(\|v\| ..)` | Write |
| `s.try_get()`, `s.try_set(v)` | Do nothing when the signal is gone, for callbacks that may outlive it |
| `memo(f)` | A derived value that tells its readers only when it differs |
| `effect(f)` | Runs `f` now and after what it read changes |
| `on_cleanup(f)` | Runs before the effect's next run and when its scope goes |
| `create_scope(None)` | A scope of your own; `dispose()` frees what was made in it |
| `provide(value, \|\| view)`, `inherited::<T>()` | A value for one part of the tree, found by its type |
| `app_local::<T>()` | State of the whole app ([extending](extending.md)) |

- **Do not read a value once and use the copy.** `let n = count.get(); text(move || n.to_string())` does not change.
- **Do not make signals that a binding reads inside a handler or an effect.** Their scope is disposed before the next run. Make them in the view's build.
- **Do not `update` a signal inside its own `with` or `update`.** It panics, and so does `set` on a signal that is gone.
- **Make a provided view inside the closure**, or it misses the value. A lookup does not subscribe: provide a signal for a value that changes.
- **Do not provide key material.** A lock does not clear a provided value or the app's signals. Provide a handle to a store that the lock clears.

## 4. Views and layout

`column(children)`, `row(children)` and `card(children)` (raised, padded) take a tuple of up to 12 views or a `Vec` of one type. Options: `gap`, `padding`, `padding_xy`, `align`, `justify`, `grow`, `width`, `min_width`, `max_width`, `centered`, `wrap` (rows), `background`, `radius`, `shadow`, `aspect_ratio`, `safe_area`. `spacer()` takes the free space and `divider()` is a 1 dp line. Give a screen's root `.grow(1.0)`.

Use `SPACE` for gaps and padding (`xs` 4, `s` 8, `m` 12, `l` 16, `xl` 24 dp) and `RADIUS` for corners (`s` 8, `m` 12, `l` 16, `full` a pill).

**A readable width.** `column((title, body)).centered(640.0)` is a page of text in a wide window: it fills the column around it up to 640 dp and stands in the middle of a wider one. `width(dp)`, `min_width(dp)` and `max_width(dp)` give a fixed width and its bounds.

**Your own boxes.** When `Flex` lacks what you need (a fixed height, absolute placement), write a view closure, `|cx: &mut BuildCx|`, and bind a `LayoutStyle` with `cx.bind_layout`. Build it with `..LayoutStyle::default()`, since fields are added over time. The defaults: a column that does not wrap, `shrink: 1.0`, `align_items: Align::Stretch`, sizes `Dimension::Auto`. Attach children with `cx.set_children`. Widgets use the same [element layer](extending.md).

**Width classes.** `width_layout(make)` builds the view for the window's width class and again only when the class changes: `Compact` under 600 dp, `Medium` from 600, `Expanded` from 840, `Large` from 1,200, `ExtraLarge` from 1,600.

```rust
fn notes_and_secrets() -> impl View {
    width_layout(|class| {
        let (notes, secrets) = (text("Notes"), text("Secrets"));
        if class >= WidthClass::Medium {
            row((notes, secrets)).gap(SPACE.m)
        } else {
            column((notes, secrets))
        }
    })
}
```

A rebuild disposes the old child's signals and timers, so make state that must survive outside `make`, and read it in the child's bindings.

**The safe area.** The root fills the window, under the system bars and the keyboard. Give the root `.safe_area()` once; a box inside that has it too counts the bars twice.

## 5. Text and theme

`text(content)` is `Body` type in `OnSurface` colour. Change them with `.style(TypeRole)` and `.color(ColorRole)`; `.max_lines(n)` ends with an ellipsis. Sizes in dp in the default look, for touch screens and for the compact density of desktops:

| `TypeRole` | Touch | Compact | Screen readers |
| --- | --- | --- | --- |
| `Display` | 28 | 22 | heading |
| `Title` | 20 | 15 | heading |
| `Headline` | 16 | 13 | heading |
| `Body` | 16 | 13 | text |
| `Label` | 15 | 13 | text |
| `Caption` | 13 | 12 | text |
| `Number` | 32 | 22 | text |

The common colour roles are `Background`, `Surface`, `OnSurface`, `OnSurfaceMuted`, `Primary`, `OnPrimary`, `Outline`, `Danger` and `Scrim`; `ColorRole` has more. In a custom element take `let source = theme_source(cx);` while building and call `source.get()` inside a binding, so a theme change repaints.

**Dark mode** is `Env::dark`. `Env::system_dark` is the system's setting; an in-app switch writes `Env::dark_override` (`Some(true)`, `Some(false)` or `None`).

**A theme for one part of the screen:**

```rust
fn danger_buttons(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::PrimaryFill, base.colors.danger_fill)
        .with_role(ColorRole::OnPrimary, base.colors.on_danger);
    themed
}

row((button("Keep"), theme_override(danger_buttons, button("Discard"))))
```

The framework checks no colour pair you set: check the contrast yourself, and honour `input.increase_contrast` and `input.reduce_transparency`. More: [theme reference](https://docs.rs/framebind-widgets/0.1.0/framebind_widgets/).

**Text size.** Text follows the user's text size (`Env::font_scale`, 0.5 to 3) and bold text. Do not give rows with text a fixed height. A Mac app keeps a font scale of 1.

## 6. Widget reference

All are in `framebind_widgets`; options and examples are in the [widget reference](https://docs.rs/framebind-widgets/0.1.0/framebind_widgets/). A label is a `TextValue`: a `&'static str`, a `String`, or a closure that returns a `String` and follows its signals.

| For | Widgets |
| --- | --- |
| Actions | `button`, `icon_button`, `chip`, `chip_row` |
| Choices | `checkbox`, `switch`, `switch_row`, `radio_group`, `segmented`, `slider` |
| Text input | `text_field`, `secret_field`, `search_field` |
| Layout | `column`, `row`, `card`, `grid`, `spacer`, `divider`, `labelled`, `expander`, `width_layout` |
| Lists and scrolling | `scroll_view`, `virtual_list`, `virtual_grid`, `list_section`, `list_row`, `swipe_row` |
| Screens and bars | `navigator`, `scaffold`, `top_bar`, `tab_bar`, `sidebar`, `window_bar` |
| Messages | `dialog`, `snackbar_host`, `show_snackbar`, `snackbar`, `notice`, `empty_state` |
| Pictures and progress | `text`, `caption`, `icon`, `image`, `avatar`, `illustration`, `spinner`, `progress_bar` |

`icons` holds 53 [Lucide](../../crates/framebind-widgets/assets/lucide/) icons, such as `icons::SEARCH`. An icon or picture without a `.label(..)` is decoration to a screen reader.

A button without `on_tap` is disabled for screen readers. A checkbox, radio group or slider without `on_change` is disabled.

**Dialogs.** `dialog(open, title, body).button(label, f)` takes up to three buttons; a tap closes it, then runs `f`. Put it in the screen's root column, not inside a scroll view. **Snackbars** show in the `snackbar_host` built last, so give each screen that shows them its own, and do not show one while a dialog is open: keyboard and screen reader users cannot reach it.

### Images

`image(picture)` shows an `Image` from `framebind_core`, made with `from_asset`, `from_static`, `from_file`, `from_bytes`, `from_rgba` or `from_loader` (your own fetch, off the UI thread). Each returns a `Result`. Decoding runs off the UI thread; until the picture is there, and when it fails, the box shows a placeholder colour, and `.on_state(..)` hears which. Make an `Image` once and clone it: clones share the decoded picture. A picture has no size of its own: give `.aspect_ratio(..)`, or a parent with a size. On Linux and Windows the formats are PNG, JPEG, WebP and a GIF's first frame; `default-features = false` on `framebind-desktop` leaves the decoder out.

**From the network,** `framebind_plugin_https::image_loader(&https, url, user_agent)` loads through the HTTPS plugin. With no `user_agent`, Android adds its own, which names the device's model and build to the host. Nothing is kept on disk, and a failed load is not retried while a clone of the `Image` lives: make a new one. A picture behind an `Authorization` header needs `from_loader` with your own request.

#### The app's own pictures

Put them into a folder `assets` in the app's root, beside `Cargo.toml`; `Image::from_asset("images/beach.jpg")` reads `assets/images/beach.jpg`. Every `build` and `run` packs the whole folder, hidden files too, so keep nothing else there.

| System | Where it ends up |
| --- | --- |
| Android | the APK's `assets/`, with what is in `android/app/src/main/assets` |
| iPhone, iOS Simulator | `assets/` in the bundle |
| Mac | `Contents/Resources/assets/` |
| Linux, Windows | `assets` beside the program |

The Apple and desktop builds stop at a symbolic link, at a name with a control character, `:` or `\`, at a path over 1,024 bytes and at two paths that differ only in case. They leave out `.DS_Store`, `Thumbs.db` and `desktop.ini`. Gradle packs without these checks. An app made by an older tool adds `sourceSets.getByName("main").assets.srcDir("../../assets")` to `android { }`.

## 7. Navigation

`let (nav, screens) = navigator(|nav| home(nav));` gives a `Copy` handle and the view that shows the stack. `nav.push(move || details(nav, id))` builds a screen in its own scope; `nav.pop()` returns. The system's Back pops too (predictive on Android 14 and later), and on the root screen it leaves the app. On a Mac, Windows and Linux, Escape is Back while no text field has the focus. `nav.can_pop()` is a signal for a Back button.

Pass a screen what it needs as arguments: an id, or a signal owned by a screen below. Use one navigator; nested ones are not supported.

**Your own Back handler:** `cx.on_back(element, enabled, f)`, while the element lives. The one registered last wins, and replaces the predictive animation on that screen. While `enabled` is false, Back goes to the system, which leaves the app on Android even from a pushed screen. So keep it true on a pushed screen and call `nav.pop()` yourself.

## 8. Scroll views

`scroll_view((content,))` takes the space its parent gives it. Inside another scroll view use `.fit()` or `.extent(dp)`, or it gets no height. `.offset(signal)` keeps the position, and writing the signal jumps.

**The fling curve on Android.** By default a released list glides with the phone's own scroller, so it follows any tuning by the phone's maker. `AppConfig::new(root).with_fling_curve(FlingCurve::Spline)` uses stock Android's formula on every phone. A tuned scroller may glide longer on a slow swipe, which draws more frames.

## 9. Lists with thousands of rows

`virtual_list` builds the rows in view and four more on each side, each in its own scope.

```rust
let list = virtual_list(
    move || items.with(Vec::len),
    ROW_HEIGHT,
    move |i| list_row(items.with(|v| v.get(i).cloned()), s),
)
.key(move |i| items.with(|v| v.get(i).map(|item| item.id)))
.offset(s.offset);
```

- The length is tracked. `row(i)` runs untracked, once per built row, so a row whose data changes reads it in its own bindings.
- Without `.key`, rows are keyed by index. When items move, key by item id.
- `.measured()` gives each row its content's height, and the height you pass is then the estimate. Scroll to a row with a `ScrollHandle` (`.handle(h)`, `h.jump_to_row(i)`).
- `.refresh(refresh(on_refresh).refreshing(move || loading.get()))` is pull to refresh. Set `loading` back to false also when the work fails. A keyboard cannot pull, so add a button where one is expected.
- `.sticky_rows(|i| is_header(i))` keeps section headers at the top.
- The list fills the free space; inside another scroll view give it `.extent(dp)`.
- Rows past `MAX_DP` dp of content are cut, with a warning in the log.

## 10. Forms

A field edits a `Signal<EditBuffer>`, made in the screen's scope: `EditBuffer::new("")`, or `EditBuffer::new_secret()`, which wipes its bytes when replaced or dropped. A field over a secret buffer is a password field whatever `.kind(..)` says.

| Option | Effect |
| --- | --- |
| `.kind(InputKind::Email \| Url \| Number)` | The keyboard |
| `.on_enter(EnterAction::Next, f)` | The keyboard's Enter key (`Next`, `Done`, `Go`, `Search`, `Send`) |
| `.focus_handle(&h)` | `h.focus()` moves the focus here |
| `.on_change(\|text\| ..)` | A copy of the text after each edit |
| `.accept(\|c\| ..)`, `.max_chars(n)` | Which characters, and how many as a person counts them. Applies to typing and paste, not to your own writes |
| `.enabled(signal or memo)` | A disabled control takes no input |
| `.error(\|\| Option<String>)` | A message under the field, announced once |

Validate on submit and send the focus to the field at fault. Do not echo what the user typed, and on a secret field say nothing that hints at it:

```rust
let email_error: Signal<Option<&'static str>> = signal(None);
let email_handle = FocusHandle::new();
let email_field = text_field(email)
    .placeholder("Email")
    .kind(InputKind::Email)
    .focus_handle(&email_handle)
    .error(move || email_error.get().map(str::to_owned));
// On submit:
if email.with(|b| b.text().contains('@')) {
    email_error.set(None);
} else {
    email_error.set(Some("Enter an email address"));
    email_handle.focus();
}
```

**Secrets.** `secret_field` masks the text, has a Show button, and masks again when the focus leaves or the app goes to the background. A masked secret is never copied, and a screen reader gets bullets; a shown one can be read by [accessibility services](../security.md#accessibility-services). `.allow_copy(false)` also keeps a shown secret off the clipboard. On the Mac and GNOME a shown secret has no Copy ([why](../security.md#the-clipboard-on-linux)). `.reveal_label(..)` and `.reveal_text(show, hide)` rename the button.

Your part:

- Never log a secret or put it in a `Debug` print, an error, a snackbar or a label.
- Do not copy it into a `String`. Read it inside `password.with(..)` and write it straight to where it goes.
- Do not give a secret field an `on_change` that keeps the text.
- Clear the buffer once used: `password.update(|b| b.set_text(""))`.
- Mark other secrets on screen: `text(..).sensitive()`, or `cx.mark_secret(e)` for a drawing, a picture or a copy. Glass bars then do not show them through, and an iPhone covers them while the screen is recorded, mirrored or shared. Mark the value, not the card around it, and give it a size that does not tell its length.
- A snackbar or dialog that repeats a marked value is not marked. Close a secret you revealed when `Env::secrets_hidden` turns true.
- Give each secret a copy button that needs no reveal: if iOS wrongly reports a capture, the field can be neither revealed nor copied from its menu.
- `AppConfig::hide_in_capture(CaptureHiding::App)` hides the whole app on an iPhone in place of the marked things. For a setting of your user, see [What a capture hides](#what-a-capture-hides).

**Autofill.** `.autofill(AutofillHint::Username)` and `Password` (also `NewPassword`, `OneTimeCode`) let the user's password manager fill a sign-in form, on Android and on the iPhone, which also [needs your website](apple-signing-and-distribution.md#passwords-on-the-iphone-your-website). On Linux and Windows a password manager types, so put the password right after the user name. **Never hint a master password or a vault entry:** the hint lets the password manager write into the field. A lock or sheet you draw over a form needs `modal: true` in its `Semantics`, or the form behind it can still be filled. See [security](../security.md#autofill).

## 11. Async work and plugins

A plugin is a Rust crate with a typed API and a native half for each system ([Writing a plugin](writing-a-plugin.md)). Call it on the UI thread; the answer comes back there.

```rust
#[derive(Clone, Debug, PartialEq)]
enum State { Asking, Model(String), Missing, Unknown }

impl State {
    fn text(&self) -> &str {
        match self {
            State::Asking => "Asking…",
            State::Model(model) => model,
            State::Missing => "Plugin missing",
            State::Unknown => "Unknown",
        }
    }
}

// Inside the view's build:
let state = signal(State::Asking);
// Made in the build, so the call belongs to the view's scope:
// it is cancelled if the view goes before the answer comes.
let _call = framebind_plugin_demo::device_info(move |reply| {
    state.set(match reply {
        Ok(info) => State::Model(info.model),
        Err(PluginError::Missing) => State::Missing,
        Err(_) => State::Unknown,
    });
});
let line = text(move || state.with(|s| format!("Device: {}", s.text())));
```

- A call is cancelled when its scope goes. To cancel earlier, keep the `CallHandle`.
- `PluginError::Missing` means no native half is registered. Do not show a plugin's own error message to users.
- A plugin's `on_*` listener lives as long as the scope. Call it in a screen's build, not in a handler that runs on every tap.
- For work of your own, `spawn(work, done)` runs off the UI thread, and `ui_channel` sends values back. The result belongs to the view whose handler called `spawn`: when that view goes, as a "Try again" button inside `show_when` does, the result is dropped. Start such work in an `effect` of the screen.

## 12. Timers and animation

All time comes from the frames the host draws.

- `after(ms, f)` runs `f` once; `cancel()` on the `Timer` stops it. A popped screen drops its timers.
- `spring(target, spec)` and `tween(target, Tween::new(ms, easing))` give a value that follows `target()` and reads like a signal.
- `ticker(f)` calls `f(dt_ms)` each frame after `start()`, until `f` returns false. `Ticker::sleep(ms)` skips frames for motion in steps.

```rust
let down = signal(false);
let y = spring(move || if down.get() { 100.0 } else { 0.0 }, SpringConfig::SNAPPY);
cx.bind_transform(e, move || Transform::translate(0.0, y.get()));
```

`Transform` translates and scales uniformly; there is no rotation. Input and accessibility follow it.

The crate `framebind-motion` shows, hides, swaps and resizes with motion ([reference](../reference/framebind-motion.md)):

```rust
use framebind_motion::{animated_show, animated_size, cross_fade};

column((
    button("Details").on_tap(move || open.update(|o| *o = !*o)),
    animated_show(move || open.get(), || text("Last synced today")),
    cross_fade(move || tab.get(), |tab| text(move || format!("Page {tab}"))),
    animated_size(text(move || note.get())),
))
```

A child that is leaving still takes taps and focus until it has faded.

**Ask for frames only when the picture changes.** A settled spring asks for none; a ticker returns false or sleeps. Keep a steady animation's phase in a `Cell`, not a signal. Slow down or stop while `Env::power_saving` is true. Where your own animation starts, read `Env::reduce_motion`, and when it is true change at once.

## 13. Host state in `Env`

`cx.env()` returns a `Copy` set of signals that the host writes.

| Field | What it says |
| --- | --- |
| `dark`, `system_dark`, `dark_override` | The theme ([section 5](#5-text-and-theme)) |
| `safe_area` | Edges covered by system bars and keyboard |
| `window_size`, `scale` | The window in dp; pixels per dp |
| `font_scale` | The user's text size, 0.5 to 3 |
| `reduce_motion`, `reduce_motion_override` | The system's setting (Android "remove animations"; Reduce Motion on iPhone and Mac), and your own switch, which wins |
| `power_saving` | Battery saver or a low-memory device |
| `foreground`, `lifecycle` | Whether the app is shown; `Active`, `Inactive` or `Background` |
| `locale` | The device's language, as a checked tag |
| `system_accent` | The platform's accent colour |
| `screen_captured`, `secrets_hidden` | An iPhone's screen is recorded, mirrored or shared; the secrets are not drawn now. |
| `hide_in_capture` | What is hidden then. The app writes it ([What a capture hides](#what-a-capture-hides)). |
| `focus`, `press` | The focused element; the latest press |

The framework has no translations: match `locale`'s `language()` and pick your own strings. `system_accent` changes a look only when you pass it on with `set_look(DEFAULT_LOOK.with_accent(..))`.

The Android host sends `locale`, `lifecycle` and `system_accent` (from Android 12). The Apple and desktop hosts send none: `locale` stays `und`, `lifecycle` follows only the foreground.

### Save when the window closes

On Mac, Linux and Windows the program ends soon after its window closes, and cuts off what other threads still write. `on_window_close` is the last call before that:

```rust
use framebind_core::{EditBuffer, Signal, on_window_close, spawn};

fn save_at_close(text: Signal<EditBuffer>, save: fn(String)) {
    on_window_close(move |hold| {
        let text = text.with(|text| text.text().to_owned());
        spawn(
            move || {
                save(text);
                drop(hold);
            },
            |()| {},
        );
    });
}
```

- **The window waits while `hold` exists,** and closes 2 seconds after the call (`MAX_CLOSE_WAIT_MS`) whatever still runs. An app cannot refuse the close.
- **Write the file in `spawn`, as here.** The handler itself runs on the UI thread, where your code has no time limit.
- **On a phone it never runs:** Android and iOS end an app in the background without a word. So save when `env.foreground` turns false, which also comes before this call on a desktop, and use `on_window_close` only for the wait.
- **After a panic that ends the app, a crash, a kill or a power cut there is no call.** Save while the user works too.
- **In a test** `TestApp::close_window()` does the same.

### Files and folders

`app_folders()` gives the app's folders, read at start. `device_info()` and `app_version()` work the same way. Call them on the UI thread. Android gives all three; Linux and Windows give the folders of an app with an app id; the Apple host gives none.

| | `files()` | `no_backup()` | `cache()` |
| --- | --- | --- | --- |
| For | kept until uninstall | the app's own data, left out of Android's backup | what can be made again |
| Linux | `$XDG_DATA_HOME/<app id>/files` | `$XDG_STATE_HOME/<app id>` | `$XDG_CACHE_HOME/<app id>` |
| Windows | `%LOCALAPPDATA%\<app id>\files` | `%LOCALAPPDATA%\<app id>\no_backup` | `%LOCALAPPDATA%\<app id>\cache` |

- **`None` is not a new install.** There may be files this start cannot reach. Tell the user nothing is kept; make no new key for old data.
- Store paths relative to a folder; the system may move it.
- **Every file is plaintext.** Only the platform's storage encryption protects them; a backup that the app allows can read them, and so can root. Never write a key, token or other secret: use the [secure store](#secrets).
- On Linux and Windows no folder is left out of every backup. A new Linux folder is for its owner only, and a folder that is a link, another user's or writable by all is refused. Whoever starts the program can choose the folders through its environment.

### Settings

`framebind-settings` keeps switches, numbers and short texts in one plain file in `no_backup()`. **Never put a secret in it.**

- `Settings::open("app")` in the root's build; `Err(SettingsError::Corrupt)` can be followed by `open_empty`. An `UnknownVersion` file was written by a newer app: replace it only if the user may lose it.
- Where there are no folders, `open` answers `NoFolders`; `open_in(folder, name)` takes your own. On an iPhone create that folder first.
- A change is there at once and a thread writes the file. A change made as the app closes can be lost: for one that must not be, call `flush()` in a `spawn` job when it is made, or [as the window closes](#save-when-the-window-closes), never on the UI thread.
- Settings are not signals: keep what a view follows in a signal.
- Limits: 512 settings, keys of 64 bytes (`a-z0-9._-`), texts of 4,096 bytes, a file of 64 KiB.

### What a capture hides

While an iPhone's screen is recorded, mirrored or shared, an app hides its secrets ([Forms](#10-forms)). To let your user choose, write `cx.env().hide_in_capture`:

| Choice | What a capture shows |
| --- | --- |
| `CaptureHiding::Secrets` (the default) | The app, with a solid shape in place of each secret. |
| `CaptureHiding::App` | An opaque cover, with the text of `captureCoverText` on it. |
| `CaptureHiding::Nothing` | All of the app. |

**Start strict and relax later, never the other way round.** The user's choice is known only once the app has read its settings, and a recording may run already. So the `app!` line passes the strictest choice you offer, and the root writes the user's when it is read:

```rust
use framebind_core::{BuildCx, CaptureHiding, ElementId, View};
use framebind_widgets::switch_row;

// In the `app!` line: AppConfig::new(root).hide_in_capture(CaptureHiding::App)

fn hiding(whole_app: bool) -> CaptureHiding {
    if whole_app { CaptureHiding::App } else { CaptureHiding::Secrets }
}

fn root() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let choice = cx.env().hide_in_capture;
        let settings = open_settings().ok();
        if let Some(settings) = &settings {
            // Off until the user turns it on. With settings that cannot be read the app stays hidden.
            choice.set(hiding(settings.bool("hide-app").unwrap_or(false)));
        }
        switch_row("Hide the whole app while the screen is recorded")
            .toggled(move || choice.get() == CaptureHiding::App)
            .on_change(move |on| {
                choice.set(hiding(on));
                if let Some(settings) = &settings {
                    let _ = settings.set_bool("hide-app", on);
                }
            })
            .build(cx)
    }
}
```

`open_settings` is yours ([Settings](#settings); on an iPhone it needs a folder of your own). An app that reads its settings later, after an unlock for one, writes the choice then: the cover is up until that moment if a recording runs, and the app is usable at once after it.

- **When it holds.** A stricter choice holds from the next frame on, also in a capture that runs. From `App` to `Secrets` the cover goes after two frames.
- **`Nothing` waits.** Chosen while a capture hides something, it holds once that capture has ended. Until then the secrets stay hidden: a caller who sees the screen could have asked the user for it. If you offer `Nothing`, say so where `Env::secrets_hidden` is true, for example "The secrets stay hidden until this recording or call has ended".
- **A recording that runs when the app is opened** hides the secrets, also when the stored choice is `Nothing`. Who wants secrets in a recording opens the app first and then starts it. Only `AppConfig::hide_in_capture(CaptureHiding::Nothing)`, your own choice for every user, holds from the first frame.
- **The framework stores nothing.** Keep the choice yourself, as above. It is no secret, so a plain settings file will do. Whoever holds the unlocked phone can change it; ask for the unlock first if that matters to your app.
- **Other systems.** The code is the same everywhere. Android and Windows keep the window out of every capture and do not read the choice; a native Mac and Linux hide nothing. Show the setting on an iPhone only.

### Secrets

`framebind-plugin-secure-store` keeps small secrets by name in the system's store. What the store protects differs, so the app says what it accepts.

**Add it:** `framebind add framebind-plugin-secure-store` and, for each platform, the half it names (`-apple`, `-desktop`), with the printed lines. The desktop line takes your `desktop.id`; nothing compares the two, and under another id the app finds none of its secrets. With no half every call answers `Unavailable`.

**Use it.** Make the `SecureStore` on the UI thread and call `get`, `put`, `delete` and `clear` on a worker thread; a debug build panics on the UI thread. Each call waits at most 10 seconds, `unlock` without end. A name has 1 to 64 bytes of `a-z0-9._-`, does not start with a dot and is not encrypted. A secret has at most 16 KiB; an app keeps at most 256. At sign-out call `clear`, and again if it fails. `Locked` is usual on Linux at a start: offer a button that calls `unlock`. The crate's docs (`cargo doc --open -p framebind-plugin-secure-store`) have a whole example.

| Constructor | Stores on | Use it for |
| --- | --- | --- |
| `SecureStore::app_only()` | Android, iPhone, a signed Mac app: no other program of the user can read it | a key, a token. **Start here** |
| `SecureStore::any_strength()` | every system with a store | a token the server can revoke, when other programs may read it on Linux and Windows |
| `.in_hardware()` on either | where hardware holds the key | a secret that a copy of the disk must not give away. It keeps no program out |

A system that gives less refuses the call (`TooWeak`, `NoHardware`). No call falls back to a weaker way.

| | Android | iPhone | Mac with a profile | Linux | Windows |
| --- | --- | --- | --- | --- | --- |
| Kept in | a file encrypted with a Keystore key | Keychain | data protection keychain | the user's keyring | a file encrypted for the signed-in user |
| Another program of the user reads it | no | no | no | **yes, while the keyring is open** | **yes** |
| `in_hardware()` | if the phone's hardware holds the key | yes | yes | `NoHardware` | `NoHardware` |
| After an uninstall | gone | erased at the next install's first call | stays | stays | stays |

A Mac app without a profile gets `NotSigned` from every call, and a Linux session without a keyring `Unavailable`. No system protects a secret from an administrator or from code inside the app. The iOS Simulator protects nothing.

**Three rules:**

1. `Ok(None)` while the app has data that needs the secret means the secret is lost, not a first start. Ask for the password; make no new key for the old data.
2. Do not overwrite a secret that has no other copy, not after `None`, `KeyLost` or `Corrupt`. It can become readable again. No error deletes anything; a `put` does.
3. What `get` returns on Linux and Windows is input from outside: check it. Take no server address from the store.

**A vault on Linux and Windows keeps no key that opens it by itself:** any program of the user could read it. Keep it encrypted under the user's password or PIN, or ask at each start.

A secret can be gone (`None`) after a restore to another device, a change of app id, or another keyring or Windows profile. On an iPhone, deleting the file `secure-store-installed` in Application Support makes the next call erase every secret. An administrator's password reset on Windows gives `KeyLost`; an unusable Android key gives `Unavailable` until `clear`. Details: the [Apple](../../plugins/secure-store/apple/README.md) and [desktop](../../plugins/secure-store/desktop/README.md) READMEs and [security](../security.md#the-secure-store).

#### When a `put` fails

`error.may_have_stored()` says whether the secret may be in the store all the same: a `put` that ran out of time can still have finished. Then keep the app's own mark that there is a secret, and `delete` or `put` it later. Where it is false, nothing was written and the old secret is still there.

#### Test it without a store

`framebind_plugin_secure_store::testing::MemoryStore` keeps secrets in memory for a test. `answer_on` puts it behind the app's calls:

```rust
use framebind_plugin_secure_store::Readers;
use framebind_plugin_secure_store::testing::MemoryStore;
use framebind_test::TestApp;

let store = MemoryStore::new(Readers::AppOnly);
store.insert("token", b"old");
let app = TestApp::with_native(my_root, |native| store.answer_on(native));
```

`refuse(Some(error))` makes each call fail, and `fail_after_storing(Some(error))` makes a `put` fail that did store. The module exists only in a build with debug assertions, so a release build that names it does not compile.

#### Sign a Mac app for the store

`framebind build mac` adds no provisioning profile, so sign the built app again:

1. Make a Mac provisioning profile for `apple.id` in your Apple Developer account.
2. Copy it to `Contents/embedded.provisionprofile` in the app.
3. Write an entitlements file with `com.apple.application-identifier` (`<team>.<apple.id>`) and `com.apple.developer.team-identifier`, and `keychain-access-groups` if the app has groups.
4. Sign with the hardened runtime and read back:

```sh
codesign --force --options runtime --entitlements notes.entitlements --sign "<identity>" <app>
codesign -d --entitlements - <app>
```

macOS ends an app at its start when the profile does not allow its entitlements. Without the hardened runtime another program can run code inside the app and read the secrets.

KeePassXC refuses a secret that holds one of its `{REF:...}` references.

### Notifications

`framebind-plugin-notifications` shows, replaces, removes and schedules local notifications and tells which one was tapped. It has no push messages.

**Add it:** `framebind add framebind-plugin-notifications` and each platform's half (`-apple`, `-desktop`), with the printed lines. Android needs `permission.android.permission.POST_NOTIFICATIONS = true` and shows a plain small icon until the app [names its own](../../plugins/notifications/rust/README.md#registering-the-plugin-in-an-android-app).

- `request_access` from a tap of the user's: on Android 13 and later, iPhone and Mac nothing shows before the user allows it.
- `show(id, notification, on_result)`: there are 24 ids, and a show of the same id replaces it. `schedule` hands one to the system, at most 30 days ahead; on Android it can come late.
- `on_tap` once, in the root view. A tap is a wish to go somewhere, not proof: on Linux and Windows any program of the user can make one.
- A title has at most 96 bytes, a text 192; at most 8 channels; one show goes out every 1.25 s and 8 wait, then `Busy`. No pictures, buttons or replies.

| | Android | iPhone | Mac | Linux | Windows |
| --- | --- | --- | --- | --- | --- |
| The user allows it first | from Android 13 | yes | yes | no | no |
| `LockScreen::Hidden` keeps it off a locked screen | yes, with a secure lock | **no: title shows** | **no** | **no** | **no** |
| `schedule` while closed | yes; lost at restart | yes | yes | no | yes |
| `on_tap` | yes | yes; a tap that starts the app may say nothing | yes | with the `.service` file and portal 1.19.4 | yes |
| `show` says the user turned them off | yes | yes | yes | no | yes |
| `open_settings` | yes | yes | no | no | yes |

`abilities(..)` answers most of this at run time.

**What a vault puts in one.** **Everything in a notification leaves the app:** a locked screen, apps with notification access, the system's history, a watch. GNOME keeps title and text on disk until it is removed.

- Use `Notification::fixed` with a sentence of the app's own, such as "Sync finished". `with_user_text` is for the user's words; a vault puts no title, name or value of an entry there.
- A `Place` stands for a screen, never a record.
- Keep `LockScreen::Hidden`, the default. Outside Android it still posts the title, so put no title there that must not show on a locked screen.

**At lock, sign-out and start** take everything away. `clear` removes this plugin's notifications, from earlier runs too; live updates need their own call. An app that starts locked calls both at its start, since a crash can leave some behind.

```rust
fn take_everything_away() {
    framebind_plugin_notifications::clear(|_| {});
    framebind_plugin_live_update::end_all(); // in an app that has live updates
}
```

`clear` does not reach a copy in the system's history or on a watch.

**An Apple app with its own notification delegate** keeps it: then no tap reaches `on_tap`, and your delegate decides whether the plugin's notifications (identifiers starting `dev.framebind.notifications.`) show in front. Apple keeps 64 scheduled notifications per app and drops the oldest.

**Linux** needs the files of [section 1.8](#18-an-app-on-linux-the-desktop-file). **Windows** needs `desktop.id`; the first notification writes two keys under `HKEY_CURRENT_USER\Software\Classes` (`AppUserModelId\<app id>` and `CLSID\{..}`, which hold no notification text). Your uninstaller runs the app once with an argument of your own, and the app removes them:

```rust
framebind_desktop::app!(|| {
    use framebind_plugin_notifications_desktop::{NotificationsHalf, forget_registration};
    if std::env::args().any(|argument| argument == "--uninstall") {
        let is_gone = forget_registration("com.example.notes").is_ok();
        std::process::exit(if is_gone { 0 } else { 1 });
    }
    framebind_desktop::AppConfig::new(notes::app).platform_half(NotificationsHalf::new())
});
```

## 14. Custom drawing

`cx.canvas(style, paint)` is an element that draws itself with a `Painter` (rects, lines, polylines, shadows, text, icons, clips), in dp from its top-left.

```rust
fn level_bar(level: Signal<f32>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let source = theme_source(cx);
        let style = LayoutStyle { height: Dimension::Dp(8.0), ..LayoutStyle::default() };
        cx.canvas(style, move |p| {
            let c = source.get().colors;
            let (w, h) = p.size();
            p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [h / 2.0; 4], c.outline);
            let filled = w * level.get().clamp(0.0, 1.0);
            p.fill_rect(PaintRect::new(0.0, 0.0, filled, h), [h / 2.0; 4], c.primary);
        })
    }
}
```

The paint callback only reads signals and does not allocate on a steady repaint. To make a reusable widget with text, an icon and accessibility, see the [component contract](../component-contract.md#how-to-write-a-custom-drawn-widget).

## 15. Accessibility in screens

Widgets label themselves. What a screen adds:

- A line that changes and matters: `text(..).live(LiveRegion::Polite)`, and `.name("..")` to read it as "name, value". `Off` for something that changes every second.
- Your own tappable element: `cx.on_tap` (which also gives keyboard focus and Enter) with `Semantics { role: Role::Button, label: Some(..), .. }`.
- Decoration: `Semantics { hidden: true, ..Semantics::default() }`.
- A card read as one thing: `cx.set_merge_semantics(e, true)`. Buttons and fields inside keep their own nodes.
- A control of your own takes the role of the standard one (`Checkbox`, `RadioGroup` and `Radio`, `Slider`, `Tab`, `Menu`, `ListBox`) with its states ([roles](https://docs.rs/framebind-core/0.1.0/framebind_core/)).
- A control a user raises or lowers takes `cx.on_adjust(e, f)` with `Role::Slider` and `range`; `f` gets `Increment`, `Decrement` or `Set(v)` from screen readers and keys.
- A drag or long press needs `cx.on_activate(e, f)` as another way.
- `Semantics::disabled` does not stop `on_tap`.

## 16. Common mistakes

| The compiler or the app says | Why, and the fix |
| --- | --- |
| `type annotations needed` for a closure view | Write `move \|cx: &mut BuildCx\|` |
| `closure may outlive the current function` | Widgets keep `'static` closures: use `move`, and clone a `String` first if you need it again |
| `mismatched types` in `row(vec![..])` | A `Vec` holds one view type: use a tuple or `Box<dyn View>` |
| `Children` is not implemented | A tuple holds at most 12 views: nest, or use a `Vec` |
| A text closure returns `&str` | It returns a `String`; a fixed text needs no closure |
| `EnabledValue: From<bool>` | `enabled` takes a signal or a memo |
| `Box<impl View>` in `nav.push` | Return the view itself, or `Box<dyn View>` |
| A scroll view or list is empty | It is inside another scroll view without `.extent(dp)` |

A whole app to read is the widget gallery, `crates/framebind-gallery`.
