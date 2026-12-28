# Building an app

This guide starts with `framebind create`, which makes an app that runs, and then says what its parts are. After it you can build screens from the widgets in `framebind-widgets`, keep their state in signals, move between screens, show long lists, take input in forms, call platform code through a plugin, animate without wasting frames, and draw your own widgets. It ends with a complete small app (a sign-in screen and a list screen).

What you need first:

- The tools for the platforms you build for: the table in the [`README.md`](../../README.md#your-first-app).
- Rust you can read without effort. No Kotlin or Swift is needed.

For how the system works inside (threads, the frame pipeline, the host), read [`docs/architecture.md`](../architecture.md). For the rules a widget must meet, read [`docs/component-contract.md`](../component-contract.md). Every public name used here is listed in [`docs/public-api/`](../public-api/); `cargo doc --open` in your app's folder has the item-level docs.

Terms used throughout:

| Term | Meaning |
| --- | --- |
| view | Anything that implements `framebind_core::View`: it builds a part of the element tree once and returns its root `ElementId`. Any `FnOnce(&mut BuildCx) -> ElementId` closure is a view. |
| element | One node of the tree (`ElementId`): a box with a layout, a look, handlers and accessibility semantics. |
| binding | A closure attached to an element with `cx.bind_layout`, `cx.bind_visual`, `cx.bind_transform`, `cx.bind_semantics`, a text's content, or a canvas's paint. It reads signals; when one of them changes, only that binding runs again. |
| signal | `Signal<T>`: a value that bindings and effects subscribe to by reading it. |
| scope | `Scope`: owns the signals, effects, elements and timers made inside it, and frees them all when disposed. |
| runtime | The reactive runtime the `App` owns. Signals and scopes work only inside it: in a build, a handler, a binding, or `App::update`. |
| host | The platform's side, which owns the window and drives the `App`: `framebind-android` with a Kotlin shell, `framebind-apple` with a Swift shell, or `framebind-linux` and `framebind-windows` behind `framebind-desktop`. |
| dp | Density-independent pixels. Every size in the API is in dp. |

## 1. Create an app

### 1.1 Make it and run it

`cargo install` links a program, so a linker comes first: the command line tools of Xcode on a Mac (`xcode-select --install`), a C compiler on Linux (`sudo apt install gcc`), and Microsoft's C++ build tools on Windows ([section 1.9](#19-an-app-for-linux-and-windows)).

```sh
rustup toolchain install 1.101.0
cargo +1.101.0 install framebind-cli --version 0.1.0 --locked
framebind create notes --id org.example.notes --name Notes
cd notes
framebind doctor --fix
```

- **`create`** writes the app into a new or empty folder. The folder's name becomes the name of its Rust crate. `--id` is the application id: use a domain you own, turned round. Without it the id is `com.example.notes`, which app stores refuse. `--name` is the name under the icon.
- **`--platforms`** takes `android`, `ios`, `mac`, `linux` and `windows`, joined by commas. Without it the app gets all five. The tool cannot add a platform to an app later.
- **Install the toolchain first**, as above. The app pins that version of Rust, and the tool never downloads a toolchain unasked, so without it `create` writes the files and then stops at `Cargo.lock`.
- **`doctor`** checks the machine and the app, and prints a fix under each check that fails. `--fix` lists the commands it would run, asks once and runs them. It does not install a JDK, the Android SDK, Xcode, a C compiler or Microsoft's build tools, and it accepts no licence for you. It checks for what each platform of the app needs that this computer can build: an app with `android` fails the check on a computer without the Android tools. No file of the project decides which program it runs: it starts no cargo alias and no toolchain folder the project names, and no `adb` that only the project's `local.properties` names. `--fix` may run the `sdkmanager` of the SDK named there, and says so before it asks. Every other command (`add`, `build`, `run`) runs the project's own cargo settings, build scripts or Gradle files, so use those only in a project you trust.

Then run it. Which commands work depends on the computer you build on:

| You want | Command | You build on |
| --- | --- | --- |
| The app on an Android phone or emulator | `framebind run` | a Mac, Linux or Windows |
| An Android APK | `framebind build`, or `framebind build release` | a Mac, Linux or Windows |
| The app on this Mac | `framebind run mac` | a Mac with Apple silicon |
| The app in the iOS Simulator | `framebind run ios-sim` | a Mac with Apple silicon |
| The app on an iPhone | `framebind run ios --device <name> --sign <identity> --profile <file>` | a Mac ([signing](apple-signing-and-distribution.md)) |
| The app on this Linux computer | `framebind run linux` ([section 1.9](#19-an-app-for-linux-and-windows)) | Linux, with a Wayland session |
| The app on this Windows computer | `framebind run windows` (the same section) | Windows |
| A folder and an archive to give away | `framebind build linux release`, or `framebind build windows release` | that system |
| The tests | `cargo test -p notes` | any of them |

`framebind run` builds for the processor of the connected device, installs the app, starts it and follows its log until Ctrl-C. With more than one device, name one with `--device <serial>`. A release build is signed with the debug key, and `framebind build release` warns of it: it installs on your own phone, and a store needs a key of your own.

What was run and what was not: section 1.7 says it for the Apple commands, and section 1.9 for Linux and Windows. **The Windows commands ran on GitHub's Windows Server only, not yet on a developer's own PC.**

### 1.2 What `create` wrote

| Path | What it is | Written for |
| --- | --- | --- |
| `crates/notes` | The views: your screens. `app()` returns the root view, and `src/tests.rs` drives it with no device. No platform code is in it | every app |
| `crates/notes-android` | The app as an Android library (`cdylib`): one `app!` line, and a `build.rs` that turns a missing `app!` line into a link error | `android` |
| `crates/notes-apple` | The app as an Apple static library: one `app!` line | `ios`, `mac` |
| `crates/notes-desktop` | The app as a program for Linux and Windows: one `app!` line, and the icon ([section 1.9](#19-an-app-for-linux-and-windows)) | `linux`, `windows` |
| `framebind-app.properties` | The Android settings: the application id, the crate, the plugins and the permissions | `android` |
| `android/` | The Gradle project of the APK, with its wrapper | `android` |
| `framebind-apple.properties`, `apple/` | The Apple settings, and the Swift shell with the app's own Apple files ([section 1.7](#17-an-app-for-the-iphone-and-the-mac)) | `ios`, `mac` |
| `framebind-desktop.properties` | The settings for Linux and Windows: the window's title and the app id among them | `linux`, `windows` |
| `.cargo/config.toml` | Puts Microsoft's C runtime inside the Windows program | `windows` |
| `Cargo.toml` | The workspace. It names every Framebind crate at one exact version | every app |
| `rust-toolchain.toml` | The version of Rust and the targets of the app's platforms | every app |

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

and its test finds what the screen shows as a screen reader does:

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

`framebind add <crate>` adds a Rust package to the views crate, or, when its name ends in `-apple` or `-desktop`, a plugin's half to the app's crate of that platform ([section 1.7](#17-an-app-for-the-iphone-and-the-mac)). After the Rust half of one of Framebind's published plugins, in an app with an Android part, it prints what the Kotlin half needs, and writes none of it: the dependency, the lines of `framebind-app.properties` with the permission keys, and the entry of the activity's `plugins` list. `framebind add --plugin <folder>` adds a plugin with a Kotlin half; it alone needs an app with an Android part.

### 1.3 The `app!` line

`crates/notes-android/src/lib.rs` is one line. `framebind_android::app!` exports the function the host calls at start-up to get the root view; it is the only `unsafe` (an exported symbol) an app crate carries, and you do not write it by hand:

```rust
framebind_android::app!(|| framebind_android::AppConfig::new(notes::app));
```

`crates/notes-apple` has the same line with `framebind_apple`, and `crates/notes-desktop` with `framebind_desktop`, where it also writes `fn main`.

The same line installs `ZeroOnFree` as the app's global allocator, so memory the app frees is zeroed first and a secret does not stay in freed memory. Do not declare a `#[global_allocator]` of your own beside it: that fails to build. To keep an allocator of your own and the zeroing, name it: `app!(|| AppConfig::new(notes::app), allocator: MyAlloc = MyAlloc::new())`. `app!(|| AppConfig::new(notes::app), zero_on_free = off)` turns the zeroing off and installs no allocator; freed memory then keeps its bytes, so use it only for an app that holds no secret or an allocator that wipes on free itself. The opt-out also needs `security.off.zero-on-free = <reason>` in `framebind-app.properties`, or the Gradle plugin refuses the library, and the host writes `zero_on_free=off` to the log at start. The app reads which form it used from `FRAMEBIND_ZERO_ON_FREE`, a constant `app!` emits in the module where the line is written ([reference](../reference/framebind-android.md#framebind_androidapp-and-appconfig)).

To ask the renderer for something, pass a `RendererConfig` with `AppConfig::with_renderer`. A config without the call makes no choice: every stage follows its state. This one measures the GPU time of each frame, where the device can give it, and opts out of the position-coordinates shaders (stage 0b, on by default since 2026-11-28), so the renderer keeps the interpolating shaders. Stage 1, the clamped clip (on by default since 2026-11-29), needs stage 0b and follows it off with no warning, and stage 2, the opaque path (on by default since 2026-11-30), needs stage 1 and turns off with it, counting one `RendererStageNeeds` warning (stage 2 always warns), so this one opt-out keeps today's drawing, with the clip test in the fragment stage, and counts one warning; add an opt-out of `RendererStage::OpaquePath` to count none:

```rust
use framebind_android::{AppConfig, RendererConfig, RendererStage, StageChoice};

framebind_android::app!(|| {
    AppConfig::new(notes::app).with_renderer(
        RendererConfig::new()
            .with_frame_report(true)
            .with_stage(RendererStage::PositionCoordinates, StageChoice::Off),
    )
});
```

To keep stage 0b and drop only the clamped clip, opt out of `RendererStage::ClampedClip` in the same way; stage 2 turns off with it and counts one warning unless the config opts out of `RendererStage::OpaquePath` too. To keep stages 0b and 1 and drop only the opaque path, opt out of `RendererStage::OpaquePath`; the renderer then draws each quad whole with the clamped pipelines. With the opaque path on, the renderer draws the interior of each opaque quad with an opaque pipeline, with depth where the device has a lazily allocated memory type and D16 as a depth attachment and in runs elsewhere; no choice is needed for either.

A stage is a renderer change behind a choice: while it is in the Lab state `StageChoice::Default` leaves it off, and in the Default state it is on and `StageChoice::Off` opts out ([the stage table](../reference/framebind-render.md#renderer-stages)). An app has no stage in the Lab state and no property that changes these choices: both belong to Framebind's own lab, behind the Cargo feature `lab` of the platform crate, which an app leaves off ([reference](../reference/framebind-android.md#framebind_androidapp-and-appconfig)).

### 1.4 The Android half and what the build checks

`create` writes all of this, and you change little of it. Three files matter:

1. **The activity**, `android/app/src/main/java/<your id>/MainActivity.kt`, extends `dev.framebind.host.HostActivity`. `nativeLibrary` is the `[lib] name` of the `cdylib` crate, and `plugins` lists the plugins your app uses. `framebind add --plugin` writes that list, in `FramebindPlugins.kt`:

   ```kotlin
   class MainActivity : HostActivity() {
       override val nativeLibrary = "notes_android"
       override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS
       override val plugins = framebindPlugins()
   }
   ```

2. **The settings**, `framebind-app.properties`. The Gradle plugin `dev.framebind.app` reads it, builds the crate that `app.rust.crate` names with `cargo ndk` for one processor type (`arm64-v8a` by default; `framebind build --abi x86_64` for the emulator, `--abi all` for both), and its `checkNativeLibrary<Variant>` checks that the library exports `Java_dev_framebind_host_RustBridge_nativeCreate` (it does only when `app!` is there). `app.allow-screenshots = false` makes the build refuse `-Pframebind.allowScreenshots=true` in a variant that is not debuggable, so the build switch cannot reach a release. An activity that returns `true` itself is not found, and its release ships without `FLAG_SECURE`: keep `allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS`, or leave the property out.

3. **The manifest**, `android/app/src/main/AndroidManifest.xml`. Its activity must keep `android:hardwareAccelerated="false"` and a `configChanges` with at least `orientation|screenSize|smallestScreenSize|screenLayout`; the plugin fails the build in every variant without them, and a debuggable build also refuses to start without them. The plugin checks each variant's merged manifest (what your module, its libraries and the plugins declare together) against more rules, and fails the build naming the element and the attribute when one is broken:

   - The one launcher is declared in your app module's own manifest (or a variant's overlay, with a full class name, no `${...}` placeholder), and its one intent-filter holds only `MAIN` and `LAUNCHER`: deep links are refused. A library cannot add a launcher or replace yours.
   - Every other component sets `android:exported="false"`. A `<provider>` and any component with an intent-filter must set it (a receiver with a filter needs `android:exported="false"` written out). A provider sets no `android:grantUriPermissions="true"` and has no `<grant-uri-permission>` child.
   - On `<application>`: `android:allowBackup="false"`, `android:dataExtractionRules` set, to a file that excludes every kind of data from cloud backups and device transfers as the one `create` writes does, `android:extractNativeLibs="false"` (the literal text; AGP writes it unless `packaging.jniLibs.useLegacyPackaging` is on), `android:usesCleartextTraffic` absent or `false` (`false` written out when the app requests `INTERNET`, which also needs `android:networkSecurityConfig`, whose file `checkNetworkConfig<Variant>` checks: no clear text and no user-installed CAs, [reference](../reference/framebind-android.md#manifest-requirements)), and no `android:debuggable` in a variant that is not debuggable.
   - In a release variant, `android:memtagMode` on `<application>` is set to `off`, `default`, `async` or `sync`: Arm's memory tagging, which catches memory-safety bugs on phones that have it (a Pixel 8 or newer) and does nothing elsewhere. A release build fails unless the app module's own manifests (the main one or a variant's overlay) set it: a library's value merged in does not count; `off` passes, since an app may turn the protection off but not forget it. The app `create` writes has `android:memtagMode="${framebindMemtag}"` and sets the placeholder per build type in `build.gradle.kts` (`manifestPlaceholders["framebindMemtag"] = "sync"` in debug, where a fault is reported at the access, and `"async"` in release, which costs little). Every build type needs a value: for one beyond debug and release, set the placeholder in `defaultConfig` and override it in debug, or the merge fails with AGP's manifest-merger error. A `<process>` may not name a weaker mode than the application (a process's `default` means it names none); a value that is not exactly one of the four names fails in every variant.
   - No `android:directBootAware` on the application or any component and no `android:defaultToDeviceProtectedStorage`, other than `"false"`; no `android:sharedUserId`.
   - No element with an XML namespace (such as `<x:activity>`): the rules would not see it.
   - The same permission rule as for the Android permissions: a `permission.<full name> = true` key in `framebind-app.properties` for each permission the merged manifest requests, so a library or plugin that adds a permission needs its key in your file.
   - The `AndroidTest` APK's manifest is checked too, with the rules that fit it (no exported component, no provider grant, no shared user id, no direct boot, no cleartext, `extractNativeLibs` `false`, no namespaced element, and the permission list). A module with `android.dynamicFeatures` is refused.

   [The reference](../reference/framebind-android.md#manifest-requirements) lists every rule and what it checks.

### 1.5 Overlays and obscured touches

Another app can draw a window over yours (a screen dimmer, a chat bubble, or a window made to trick a tap). The Android host protects an app in two ways.

- **Touches under an overlay are dropped, with no code from you.** When another app's window covers the spot a finger lands on, the host does not give that touch to your app. Android decides whether a window is covered when a finger lands and keeps the answer for that gesture, so the drop works on where a finger lands: an overlay that appears after the finger is down does not cancel that touch, and its lift still reaches your app. When a second finger lands under an overlay, the host cancels the gestures in progress, so your handlers get a cancel and never a tap. A touch covered elsewhere on the screen still arrives. If your users rely on a screen dimmer or a chat bubble, turn the drop off in your `AppConfig`:

  ```rust
  let config = AppConfig::new(root).accept_obscured_touches();
  ```

- **Overlays are hidden while your app is in front, on Android 12 and later, if you ask.** Declare the permission in your app module's manifest and list it in `framebind-app.properties`. It is a normal permission, granted at install, with no prompt. The permission goes in your app's `AndroidManifest.xml`, the key in your `framebind-app.properties`, and the build fails when the manifest requests a permission the properties file does not list. The gallery does this.

  ```xml
  <uses-permission android:name="android.permission.HIDE_OVERLAY_WINDOWS" />
  ```

  ```properties
  permission.android.permission.HIDE_OVERLAY_WINDOWS = true
  ```

  `HostActivity` calls `Window.setHideOverlayWindows(true)` when the permission is granted. It hides other apps' windows only; the system's own windows (the status bar, a call screen) stay. Without the permission the call is skipped and the touch drop above still works.

### 1.6 An app in a folder of its own

`framebind create` makes an app in a folder of its own, on the published parts of one Framebind version. This section is for an app that uses a checkout of the framework instead, to try a change that is not released. An app can have a repository of its own, and then it edits no file of `scripts/` or `android/host/`. The layout for an app `notes`, in a folder `notes/` beside a checkout of this repository in a folder `framebind/`:

```
notes/
  Cargo.toml                       its own workspace: the two crates, the profiles
  Cargo.lock                       committed
  crates/notes, crates/notes-android      section 1.10, steps 1 and 2, with path dependencies on ../../../framebind/crates/...
  app/framebind-app.properties     the app's manifest
  app/android/                     the app's own Gradle root
    settings.gradle.kts, build.gradle.kts, gradle.properties
    app/build.gradle.kts, app/proguard-rules.pro
    app/src/main/AndroidManifest.xml, res/, java/<package>/MainActivity.kt
```

**The Cargo workspace.** `notes/Cargo.toml` lists the two crates as `members` and depends on the framework's crates by path. Copy `[profile.android-dev]` and `[profile.release]` from `framebind/Cargo.toml` (profiles apply from the root workspace only). Commit `Cargo.lock`, and keep the crates both workspaces share at the versions the framework locks: a fresh resolve picks newer patch versions, which `cargo update -p <name> --precise <version>` puts back. The build runs `cargo metadata` and `cargo ndk` with `--locked --offline`, so a lock that no longer matches fails it with the plugin's stale-lock message: after a framework crate gains a dependency, update the lock with cargo, read the diff for an entry nobody declared, and pin what moved beyond the new entries. `scripts/build-android.sh` runs `cargo fetch --locked` first, so a fresh checkout gets its crates.

**The manifest.** `app/framebind-app.properties` (the gallery's is `android/gallery/framebind-app.properties`; [the reference](../reference/framebind-android.md#manifest-requirements) lists every rule). Paths are relative to the file's folder:

```properties
app.android.id = com.example.notes
app.android.project = android
app.android.module = :app
app.rust.workspace = ..
app.rust.crate = notes-android
app.allow-screenshots = false
```

`app.allow-screenshots = false` makes the build refuse `-Pframebind.allowScreenshots=true` in a variant that is not debuggable, so the build switch cannot reach a release. An activity that returns `true` itself is not found, and its release ships without `FLAG_SECURE`: keep `allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS`, or leave the property out. The file lists no plugin and no permission here, so the build fails if the merged manifest requests a permission or the Rust dependencies bring in a plugin crate without a line in it.

**The Gradle root.** It is a second root beside the framework's, built with the framework's wrapper. Its `settings.gradle.kts` includes the framework's build logic with `pluginManagement { includeBuild("../../../framebind/android/build-logic") }`, includes `:host` with `project(":host").projectDir = file("../../../framebind/android/host")` and `:app`, and names the framework's folder twice (`pluginManagement` is evaluated apart from the rest of the file). Its `build.gradle.kts` loads the plugin with `id("dev.framebind.app") apply false` and moves `:host`'s build folder into the app's root (`project(":host") { layout.buildDirectory.set(rootProject.layout.projectDirectory.dir("build/host")) }`), so the two roots never share `framebind/android/host/build/`. The app module applies `id("dev.framebind.app")` and nothing else for Android, and points the plugin at the manifest when it is not in the module's folder: `framebindApp { manifest.set(file("../../framebind-app.properties")) }`. It sets the namespace, `compileSdk`, `minSdk` 30, the release build type and `implementation(project(":host"))`, and sets the `framebindMemtag` placeholder per build type as the gallery does; the plugin sets the application id and the NDK version, so the module sets neither. It declares `testImplementation("junit:junit:4.13.2")` when it has plugin entries. Copy the gallery's manifest, resources and activity; section 1.4 says what they must keep.

**Building.** From the app's folder (`notes/app`), with `ANDROID_HOME` set:

```sh
../../framebind/scripts/build-android.sh debug --app .
```

`CARGO_TARGET_DIR` set to the framework's `target/` shares its compiled crates. The APK is `notes/app/android/app/build/outputs/apk/debug/app-debug.apk`. One `build-android.sh` runs at a time: a second one exits with a message naming the lock folder (`framebind/android/build-logic/.gradle/app-build.lock`). After a change to `build-logic`, run one Gradle build of one root at a time, also when you run Gradle directly in the app's root (`../../framebind/android/gradlew -p android …`, from `notes/app`): two roots compiling a changed `build-logic` at once raced once. The checks of the plugin run in every build, and `:app:testDebugUnitTest` runs the app's own unit tests (and the generated plugin metadata tests, when there are plugin entries).

`framebind/android/gradle/verification-metadata.xml` covers the framework's root only. The app's own Gradle root, built with the framework's wrapper, does not check the checksums of its dependencies against it.

### 1.7 An app for the iPhone and the Mac

`framebind create` writes the Apple half of an app beside the Android half, and `framebind build` and `framebind run` build and start it. `build` and `run` for an Apple platform need a Mac with Xcode. On Linux and Windows `create` still writes the Apple files, `doctor` prints each Apple row as "not applicable on this OS", and `build` or `run` with an Apple platform exits 2 with "Apple builds need a Mac with Xcode; framebind doctor shows what is missing". Signing for a device or a store is in [Signing and distributing an Apple app](apple-signing-and-distribution.md), which also states what 0.1.0 has not tested.

From a new app to a running Mac app:

```sh
framebind create notes --platforms ios,mac
cd notes
framebind doctor     # then `framebind doctor --fix` installs the Rust targets it reports missing
framebind run mac
```

**What `create` writes.** `--platforms` takes `android`, `ios`, `mac`, `linux` and `windows` joined by commas, in any order, each at most once; with no `--platforms` the app gets all five. A bad list is exit 64 and nothing is written. `--id` and `--name` work as for an Android app. An app with `ios` or `mac` gets these files, and each platform adds only its own:

| Path | What it is | Written for |
| --- | --- | --- |
| `crates/<crate>-apple/` | A `staticlib` crate. Its `src/lib.rs` is one `framebind_apple::app!` line that names the app's `app()` | `ios` or `mac` |
| `apple/FramebindHost/` | The Swift shell, a copy of the framework's own, with the version of the tool that wrote it in `VERSION` | `ios` or `mac` |
| `apple/App/PrivacyInfo.xcprivacy` | The privacy manifest: Framebind's declarations between two marked comments, with room for the app's own | `ios` or `mac` |
| `apple/App/Assets.xcassets` | The `AppIcon` set, with a placeholder icon of one colour to replace | `ios` or `mac` |
| `apple/App/iOS/` | `AppDelegate.swift`, `SceneDelegate.swift` and `Info.plist` | `ios` |
| `apple/App/macOS/` | `AppDelegate.swift` and `Info.plist` | `mac` |
| `framebind-apple.properties` | The Apple settings, below | `ios` or `mac` |

`rust-toolchain.toml` lists the Rust targets of the app's platforms: `aarch64-apple-ios` and `aarch64-apple-ios-sim` for `ios`, `aarch64-apple-darwin` for `mac`. An app with no `android` has no `framebind-app.properties` and no `android/` folder, and its Cargo workspace is its own folder. The shell's files and the files under `apple/App/<platform>` compile as one Swift module named `App`. `framebind add <package>` puts a package whose name ends in `-apple`, a plugin's Apple half, in `crates/<crate>-apple`, and one whose name ends in `-desktop` in the crate that `desktop.crate` of `framebind-desktop.properties` names. For Framebind's published plugins (connectivity, file picker, HTTPS, [notifications](../../plugins/notifications/rust/README.md) and [secure store](../../plugins/secure-store/rust/README.md)) it prints the `.platform_half(..)` line that the crate's `app!` line needs, with what you change in it, and after such a plugin's Rust half the `framebind add` command for each of these two crates the app has. Any other package goes to the views crate. The crates are looked for in `crates/` of the app's Cargo workspace. A package with such a name that is no half is added with `cargo add` in the folder of the crate that needs it.

**`framebind-apple.properties`.** The file holds the Apple settings. Only the framebind tool reads it: the Gradle build never opens it, and the Apple build never opens `framebind-app.properties`.

| Key | Value |
| --- | --- |
| `apple.platforms` | `ios`, `mac` or `ios,mac`. `build ios` and `build ios-sim` need `ios` in the list, `build mac` needs `mac` |
| `apple.id` | The bundle identifier: two or more names joined by periods, each a letter, then letters, digits or hyphens. `create` writes the application id with each `_` as `-`, since Apple's identifiers hold no underscore |
| `apple.name` | The name under the icon, any label `create --name` accepts |
| `apple.team` | Empty, or a team id of 10 capital letters and digits. With `--profile`, a non-empty value must be one of the decoded profile's `TeamIdentifier` entries, or the build stops before `codesign` with exit 2 ([Signing and distributing an Apple app](apple-signing-and-distribution.md#what-the-tool-does-with-signing)). Empty, no check |
| `apple.crate` | The Cargo package that builds the static library, `<crate>-apple` as written |

The tool refuses a key it does not know, a key given twice, a key written with a backslash, a malformed `\u` escape, a continued line and a file that is not UTF-8. Each refusal is exit 2 and names the file and the key or line, never the value. A build writes `apple.id` and `apple.name` into each bundle's `Info.plist` as `CFBundleIdentifier`, `CFBundleDisplayName` and `CFBundleName`, so change them in this file. The `Info.plist` files under `apple/App` are the template for every other key: the bundle is a copy of one, and the build sets the iPhone's keys (`UIDeviceFamily` `[1, 2]`, `MinimumOSVersion` `16.0`, the supported orientations and a few more) over it. An id under `com.example` is refused by the app stores, so set your own here or run `create` again with `--id`.

**`apple/FramebindHost` is the tool's copy.** Do not edit it. The build compares its `VERSION` with the tool's version and refuses another one with exit 2 and a `cargo install framebind-cli --version <version> --locked` line. A missing or unreadable `VERSION` is exit 2 as well.

**What `doctor` checks.** `framebind doctor` inside the app's folder prints these Apple rows, after the Android ones:

| Row | Fails or warns when |
| --- | --- |
| Apple settings | `framebind-apple.properties` cannot be read (the row names the key; the other Apple rows still run) |
| Xcode | fails: no developer folder (`DEVELOPER_DIR`, else `xcode-select -p`), a folder that is gone, or only the Command Line Tools |
| Xcode version | fails below Xcode 26, the lowest the tool holds as accepted by App Store Connect (not verified) |
| Command-line tools | fails when `xcrun --find` does not find `swiftc`, `actool`, `codesign` or `lipo` |
| Apple SDKs | fails when `xcrun --show-sdk-path` finds none for `iphoneos` and `iphonesimulator` (for `ios`) or `macosx` (for `mac`) |
| Apple targets | fails when a Rust target of the app's platforms is not installed for the pinned toolchain |
| signing identities | warns when `security find-identity -v -p codesigning` lists none. It prints a count for `Apple Development`, `Apple Distribution`, `Developer ID Application` and other, never a name, a hash or a team id |
| simulator runtimes | warns when no iOS runtime is installed (for `ios` only; only `run ios-sim` needs one) |

Without a usable Xcode, the version, tools, SDKs and runtimes rows warn "not checked: needs Xcode". `doctor --fix` installs the missing Rust targets and nothing else on the Apple side. An app that has no `ios` or `mac` prints each row as not applicable. A warning does not fail `doctor`: an ad-hoc build, a Mac run and a simulator run need no identity.

**`build`.** From the app's folder:

| Command | Makes | Signed |
| --- | --- | --- |
| `framebind build ios [debug\|release]` | `target/apple/ios/<executable>.ipa` for `aarch64-apple-ios`, deployment target iOS 16.0 | ad hoc, or with `--sign <identity> --profile <file>` |
| `framebind build ios-sim [debug\|release]` | `target/apple/ios-sim/<executable>.zip`, the `.app` for the iOS Simulator, one `arm64` slice (`aarch64-apple-ios-sim`), iOS 16.0; no Intel slice is built, so the simulator needs an Apple silicon Mac | ad hoc only |
| `framebind build mac [debug\|release]` | `target/apple/mac/<executable>.app` for `aarch64-apple-darwin`, macOS 14.0; Apple silicon only | ad hoc, or with `--sign <identity>` (with the hardened runtime) |

`<executable>` is `CFBundleExecutable` of the platform's `Info.plist`, the crate's name with each `-` as `_`. A build prints an `ok <step>` line for each step and ends with `IPA:`, `ZIP:` or `APP:` and the absolute path of the file. It empties and writes `target/apple/<ios|ios-sim|mac>/` and nothing outside it but cargo's own target folder; a failed tool's output is in a log there. The build finds the Rust library through cargo's own report, so a `CARGO_TARGET_DIR` works. It links the frameworks the shell and the host need, and those a crate of the build names in its `Cargo.toml` under `[package.metadata.framebind.apple]` as `frameworks = ["Network"]`, since a Rust crate's own link line does not reach the app's link; a name that is not 1 to 64 ASCII letters and digits stops the build, and so do more than 64 frameworks. Every crate cargo builds for the app counts, a procedural macro and a build script's dependency too. The one list serves the iPhone and the Mac, so a crate cannot name a framework that only one of them has. It checks that the archive defines every function the shell's header declares, that on the two iPhone routes the Rust archive's `nm -u` names none of three accessibility symbols that exist only from iOS 17 (a static reference would stop the app at launch on iOS 16), the `otool -l` platform (2 for the iPhone, 7 for the simulator, 1 for the Mac) and minimum version, and the signature with `codesign --verify --deep --strict`. In a release it also looks for your home folder, Cargo's, rustup's and the app's in every file of the bundle, and fails when it finds one ([the paths of your machine](../security.md#no-path-of-the-machine-that-built-the-app)). The two iPhone routes add the privacy manifest and its check ([the privacy manifest](apple-signing-and-distribution.md#the-privacy-manifest)). An iPhone app that reads its own files, with `std::fs::read` for one, declares a reason for it, or the build fails; the manifest section says how. The `.ipa` declares the iPad family (`UIDeviceFamily` `[1, 2]`), and no run on an iPad exists. A build with a missing Rust target is exit 2 with `framebind doctor --fix` as the fix.

**`run`.** Every `run` builds first, then starts the app and follows its log. A run never reuses an earlier bundle: the build empties its folder, cargo does nothing when nothing changed, and a test of whether a bundle is current would be a guess that could start an old app. The cost is a few seconds of your machine on each run.

| Command | What it does | Limits |
| --- | --- | --- |
| `framebind run mac [debug\|release]` | Starts `log stream --level info --style compact --predicate 'subsystem == "dev.framebind.host" AND process == "<executable>"'`, then the app's executable, and follows the log. The app's own output reaches the terminal. Ctrl-C ends both; the run ends when the app ends | Apple silicon, macOS 14. `--device` is exit 64 |
| `framebind run ios-sim [--device <udid>]` | Reads `xcrun simctl list devices booted`, builds, then `simctl install`, `simctl launch --terminate-running-process` and `simctl spawn <udid> log stream` with the same predicate | Boots nothing: with no booted iOS simulator it exits 2 ("no iOS Simulator is booted; boot one (open -a Simulator, or xcrun simctl boot <name>) and run this again"). With several booted it needs `--device <udid>`. Only iOS simulators count. Apple silicon only. Ctrl-C ends the log and the tool; the app keeps running |
| `framebind run ios --device <name or identifier> --sign <identity> --profile <file>` | Builds the signed app, `xcrun devicectl device install app`, then `xcrun devicectl device process launch --terminate-existing --console` | An iPhone runs only a signed app, so with neither `--sign` nor `--profile` it exits 2 before anything runs, and with only one of them it exits 64. It always needs `--device` (`xcrun devicectl list devices` shows the names); the tool picks no device. `--console` shows the app's standard output and error only, and the shell's log lines do not reach the Mac, so a device run has no host log to follow. The iPhone must be unlocked, trust the Mac, have Developer Mode on and be in the provisioning profile |

In `run mac` the app is started in the app's folder with no standard input, directly and not through `open`. The tool has no signal handler: each followed tool runs in a process group of its own, and a small `/bin/sh` guard ends those groups when the tool ends in any way, so a signal sent to the tool alone ends the app and the log too. A tool that ignores SIGTERM is not ended. All of this is Unix only, as the Apple routes are.

What ran: `build ios`, `build ios-sim`, `build mac` and `run mac` were run for a created app on one Mac (Xcode 27.0, Rust 1.100.1), ad hoc signed. `run ios-sim` and `run ios` are proved by tests that stand in for the Apple tools: the Mac they ran on had no iOS Simulator runtime and no iPhone, so the line form of `simctl list devices booted` and both launch calls have not met the real tools. A named identity and a provisioning profile were never used in a build.

### 1.8 An app on Linux: the `.desktop` file

**An app that is given to Linux users ships two files beside its program: a `.desktop` file and an icon.** GNOME Shell shows notifications only of programs it knows from such a file (read in the source of versions 47 to 50).

**Without the file, on GNOME, the app's notifications and [Live Updates](../../plugins/live-update/desktop/README.md#on-linux) do not appear, and the app is not told:** the portal answers each one as posted. The app also has no entry in the menu, and its window no icon.

`framebind build linux` writes both files into the folder `share/` beside the program ([section 1.9](#19-an-app-for-linux-and-windows)), and a third one for an app with the notifications plugin. It installs none. This section says what they hold, and how to put them in place.

**1. Name the app** in `framebind-desktop.properties`: `desktop.title` and `desktop.id`. The app id has at least two parts split by dots, each a letter followed by letters, digits or `_`, 247 bytes at most. Take a domain you own, turned round, and the app's name. The Linux host gives the id to the window, and to the portal before the app's notifications go there. Do not change it after a release: GNOME keeps the user's notification settings by it, and the app's own folders have its name.

An app that is built by cargo alone gets no name from that file. It names itself in its code:

```rust
framebind_desktop::app!(|| {
    use framebind_desktop::{AppConfig, WindowIdentity};
    AppConfig::new(notes::app)
        .with_window_identity(WindowIdentity::new("Notes", "com.example.notes"))
});
```

A name in the code wins over the one in the file, for the window and the portal. The `.desktop` file still takes its values from `framebind-desktop.properties`, so keep the two the same or name the app in one place.

**2. The `.desktop` file.** Its name is the app id and `.desktop`, here `com.example.notes.desktop`:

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

| Key | Value | Where `framebind build linux` takes it from |
| --- | --- | --- |
| `Name` | The app's name in the menu and on its notifications | `desktop.title` |
| `Exec` | The program. **It must exist there, or GNOME ignores the whole file.** A path with a space or another reserved character goes in double quotes, which the tool writes: `Exec="/opt/My Notes/notes"`. A path with `=` or `%` does not work, and the specification allows ASCII only; the tool refuses both | `--exec <path>`. Without it a debug build names the program where it was built, and a release names the program alone, which a desktop finds only in a folder on `PATH` |
| `Icon` | The icon file's name without its ending: the app id | `desktop.id` |
| `StartupWMClass` | The app id, so that a desktop ties the window to this file | `desktop.id` |
| `Categories` | Where a menu puts the app, from the [registered categories](https://specifications.freedesktop.org/menu-spec/latest/category-registry.html) | `desktop.categories`. Without that key the file has no such line |

If you write the file yourself, leave out `Hidden=true`, with which the file counts as deleted, and `DBusActivatable=true`: with it the menu starts the app over the session bus and waits for an answer that an app gives only while it listens for taps. The rules are those of the [desktop entry specification](https://specifications.freedesktop.org/desktop-entry-spec/latest/).

**3. Put both files where the desktop looks.** `<share>` is `~/.local/share` for one user, and `/usr/share` or `/usr/local/share` for all:

| File | Place |
| --- | --- |
| `com.example.notes.desktop` | `<share>/applications/`, not in a folder below it: that changes the id |
| `com.example.notes.svg` | `<share>/icons/hicolor/scalable/apps/` |

The folder `share/` has this layout. After a debug build, this puts it in place for the current user, and its `Exec` is the program just built:

```sh
mkdir -p ~/.local/share
cp -R target/desktop/linux/debug/share/. ~/.local/share/
```

A package installs the files with the program, so its build names the program's later place: `framebind build linux release --exec /usr/bin/notes`. A package with the program in a folder named `bin` puts the app's `assets` folder at `../share/<app id>/assets` from there, here `/usr/share/com.example.notes/assets`.

**An app that listens for taps on its notifications** (`on_tap` of `framebind-plugin-notifications`) installs a third file, by which the session bus starts it for a tap when it does not run. Its name is the app id and `.service`, here `com.example.notes.service`, and its place `<share>/dbus-1/services/`:

```ini
[D-BUS Service]
Name=com.example.notes
Exec=/usr/bin/notes
```

`Name` is the app id, letter for letter. `Exec` is the program's absolute path, the one in the `.desktop` file, with no argument. `framebind build linux` writes this file into `share/` when the desktop crate depends on `framebind-plugin-notifications-desktop`. A release needs `--exec` for it: with a file that names no program, taps would be lost, so the build writes none and says so. The same holds for a path with a quote, a backslash, a backtick or `$`. Without the file the app is not told of a tap, and `abilities` says so. **Such an app calls `on_tap` at its start, before any unlock:** `dbus-daemon` ends a program that it started and that has not taken its name on the bus within two minutes, which the plugin does by itself where it can see who started the app. With `xdg-desktop-portal` before 1.19.4 no tap is told. The plugin itself is in [Notifications](#notifications), and what else holds on Linux in [its README](../../plugins/notifications/desktop/README.md#a-tap).

**4. See that it works,** on a GNOME desktop:

1. `desktop-file-validate ~/.local/share/applications/com.example.notes.desktop` prints nothing (the tool is in the package `desktop-file-utils`).
2. The app is in the menu under its name and icon. If it is not, look at the path in `Exec` first.
3. Start it from the menu and let it post a notification, for example a Live Update. It shows with the app's name.
4. Start it from a terminal and do the same. The app names itself to the portal, which takes the id from `xdg-desktop-portal` 1.19.4 on. With an older one a program from a terminal has no id, and its notifications do not appear on GNOME.

When step 3 shows nothing, check that the file's name is the app id, letter for letter, and that notifications are on for the app in GNOME's settings.

### 1.9 An app for Linux and Windows

On these two systems an app is one program, with no installer. `framebind create` writes the crate for it, and `framebind build` and `framebind run` build and start it on the system they run on. What an app can do there, and what it cannot (screen readers, for one), is in [the table of platforms](../status.md#platforms).

**What to install first.** `cargo install framebind-cli` links a program, so it needs the same linker as your app. Install it before the tool:

| System | Install | To run an app you also need |
| --- | --- | --- |
| Linux, x86_64 or aarch64 with glibc | a C compiler: `sudo apt install gcc` on Debian and Ubuntu, or your distribution's package | a Wayland session, a Vulkan driver, a font, and the libraries of Wayland, xkbcommon, fontconfig and the Vulkan loader (on Debian and Ubuntu `libwayland-client0`, `libxkbcommon0`, `libfontconfig1` and `libvulkan1`) |
| Windows 10 version 1809 or later, x86_64 or ARM64 | [Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) with "Desktop development with C++", which hold Microsoft's linker, and the Windows SDK; on ARM64 also its component "MSVC Build Tools for ARM64/ARM64EC" | nothing more: an app draws with Direct3D 11, which is a part of Windows |

An app draws its own screens and needs no web view.

From a new app to a running one:

```sh
framebind create notes --platforms linux,windows --id org.example.notes --name Notes
cd notes
framebind doctor
framebind run linux      # on Windows: framebind run windows
```

An app that has `android` too makes `doctor` look for the Android tools, and it exits 2 while they are missing. The desktop commands do not need them.

**What `create` writes.**

| Path | What it is | Written for |
| --- | --- | --- |
| `crates/notes-desktop/src/main.rs` | One `framebind_desktop::app!` line, which names the app's `app()` and writes `fn main`. In a release for Windows it opens no console window | `linux` or `windows` |
| `crates/notes-desktop/Cargo.toml` | The crate. Its program is called `notes`, as the app | `linux` or `windows` |
| `crates/notes-desktop/framebind-app.toml` | The reasons for the protections the app turns off. It names none | `linux` or `windows` |
| `crates/notes-desktop/icon.svg` | The icon on Linux, of one colour, to replace | `linux` |
| `crates/notes-desktop/icon.ico` | The icon on Windows, of one colour, to replace; at most 1 MiB | `windows` |
| `crates/notes-desktop/build.rs` | Hands Microsoft's linker the DLL rule below and the resource file with the icon, the version and the manifest | `windows` |
| `.cargo/config.toml` | Puts Microsoft's C runtime inside the program | `windows` |
| `framebind-desktop.properties` | The settings, below | `linux` or `windows` |

**`framebind-desktop.properties`.** Only the framebind tool reads it.

| Key | Value |
| --- | --- |
| `desktop.platforms` | `linux`, `windows` or `linux,windows` |
| `desktop.crate` | The Cargo package of the program, `notes-desktop` as written |
| `desktop.title` | The window's title: 1 to 50 printable ASCII characters with no `<`, `>`, `&`, quote or backslash, not starting with `@` or `?`, and with no space at either end |
| `desktop.id` | The app id: 3 to 247 bytes, two or more names joined by dots, each a letter followed by letters, digits or `_`. It names the `.desktop` file ([section 1.8](#18-an-app-on-linux-the-desktop-file)). On Windows it is the process's app id, which notifications and the taskbar's groups go by, when it has at most 128 characters. On both systems it names the app's own folders ([Files and folders](#files-and-folders)), so an app with another id finds none of its files |
| `desktop.categories` | May be left out. Where a Linux menu lists the app: names joined by `;` |

The tool refuses a key it does not know, a key given twice and a backslash. Each refusal is exit 2 and names the file and the key or line, never the value. The title and the id reach the program as it is compiled, through the tool. A program built by `cargo build` alone has its file name as the window's title.

**`build`.** From the app's folder:

| Command | Makes |
| --- | --- |
| `framebind build linux [debug\|release] [--exec <path>] [--allow-screenshots]` | The folder `target/desktop/linux/<debug\|release>/`: the program, the app's `assets` folder, and in `share/` its `.desktop` file and icon. A release also gives `target/desktop/linux/notes-<version>-linux-<processor>.tar.gz` with that folder |
| `framebind build windows [debug\|release] [--allow-screenshots]` | The folder `target/desktop/windows/<debug\|release>/` with the program and the app's `assets` folder. A release also gives `target/desktop/windows/notes-<version>-windows-<processor>.zip` with that folder |

- **Without a word** `build` makes a debug build. `<version>` is the version of the desktop crate, and `<processor>` is `x86_64` or `aarch64`: a build is for the processor of the machine it runs on.
- **`--exec <path>`** (Linux) is the absolute path a package installs the program at. It goes into the `.desktop` file ([section 1.8](#18-an-app-on-linux-the-desktop-file)).
- **`--allow-screenshots`** on Windows makes a debug build whose window shows in screen captures, for tests; a release refuses it. On Linux nothing blocks captures, so it changes nothing.
- **The output** ends with the program's size in bytes, `APP:` with its path and, for a release, `ARCHIVE:` with that of the archive. Nothing is installed.
- **A failed build** leaves the folder of the last good build as it was.
- **Compiler flags** for these commands go into `.cargo/config.toml`. The `RUSTFLAGS` variables of your shell, and on Windows `LINK` and `_LINK_`, do not reach the build; a note names those that are set. In a build by cargo alone a `RUSTFLAGS` variable replaces the line in that file, so the program then needs Microsoft's C runtime on the PC it runs on.
- **Paths of your machine:** a release that still holds your home folder, Cargo's, rustup's or the app's gets a warning, since it may show your user name. The release profile of a new app removes the paths Rust writes (`trim-paths = "object"`); C code in a dependency can hold others. [What the check does not find](../security.md#no-path-of-the-machine-that-built-the-app).

**The oldest Linux it runs on.** A program does not start on a system whose glibc is older than the version it needs. That depends on the system you build on, so build a release on the oldest system you support. A release prints the version, for example `glibc: 2.39 or newer`. A program built on NixOS runs on NixOS only: `framebind run linux` starts it there, and `framebind build linux` refuses it.

**What the build checks on Linux.** The program may name only glibc, `libgcc_s` and the system's dynamic loader. Another library, or a search path for libraries (`RPATH`, `RUNPATH`), fails the build: link the library into the program, or load it as the app runs.

**The DLL rules on Windows.** A Windows program can take a DLL that lies beside it in place of Windows' own. So the program is linked with a flag (`/DEPENDENTLOADFLAG:0x800`) by which the DLLs it names come from Windows' `System32` only, and the build reads the finished program:

- It fails without that flag, or when the program names a DLL by a path, delay-loads one, or needs one of Microsoft's C and C++ runtime.
- It fails when the program needs a DLL that this PC's `System32` lacks, and warns about any other DLL that the tool does not know as a part of Windows.
- It also fails when the version information or the manifest is missing, and when a release opens a console window or names the folder of its PDB file.
- **It does not see a library your code loads as the app runs.** Load it with `LOAD_LIBRARY_SEARCH_SYSTEM32`; a plain `LoadLibrary` looks beside the program first.

The build uses Rust's MSVC target, also when your toolchain is the GNU one; `framebind doctor --fix` installs the target. A program that cargo alone builds with the GNU toolchain has neither the flag nor the C runtime inside, and that build warns.

**The program is not signed, on either system.** On Windows, SmartScreen warns before it starts an unsigned program it does not know. The tool has no option to sign, and it makes no installer or package (MSI, MSIX, Flatpak, AppImage).

**`run`.** `framebind run linux [debug|release] [--check]` and `framebind run windows [debug|release] [--check]` build, make no archive, and start the program in the app's folder with its log on the terminal. The app gets your shell's environment. When it ends with an error, the tool says what its exit code means and exits 1. `--check` starts the app, waits for its first frame and for rest, and ends: it fails when no frame was presented, when the app draws or uses the processor at rest, and after 20 seconds.

**Stopping it.** On Linux the app ends with the tool, by Ctrl-C and also when only the tool is stopped, as an editor's stop button does. On Windows that is not so:

| On Windows | A debug build | A release build |
| --- | --- | --- |
| Ctrl-C in the terminal | ends with the tool | goes on, as it has no console: close its window |
| Only the tool is stopped | goes on | goes on |

An app that goes on and prints with `println!` or `eprintln!` panics, as nobody reads its lines. Close the app before the next build: Windows may not let the build replace the folder of a program that runs. This table follows from how Windows works; nobody has seen it on a PC.

**X11 is not supported.** An app needs a Wayland session. On a desktop with X11 only it exits with code 4, and `framebind run linux` says so. X11 is planned for a 0.1.x release ([D-OSS-21](../decisions.md#d-oss-21)).

**No cross-building: a Linux app is built on Linux, and a Windows app on Windows.** On another system the command exits 2. The reasons:

- A Windows app needs Microsoft's linker, C runtime and SDK. To build one elsewhere, the tool would have to download the last two and accept Microsoft's licence for you, and it accepts no licence ([D-OSS-19](../decisions.md#d-oss-19)).
- A Linux app is linked with the glibc of the machine that builds it. On another system it would need a linker and a glibc for Linux, which the tool does not bring.

From a Mac, use a Linux or a Windows machine, your own or one of a build service. The Android half of the same app builds on all three.

**What `doctor` checks.** Inside the app's folder it prints the row "desktop settings", which fails when `framebind-desktop.properties` is wrong, and the rows of the system it runs on. The other system's rows read "not applicable".

| On Linux | Fails or warns when |
| --- | --- |
| C library | fails: the Rust toolchain is not one for glibc on x86_64 or aarch64 |
| C linker | fails: no `cc` |
| Wayland session | warns: none, or an X11 session |
| compositor | never: it names GNOME, KDE, sway, weston, Hyprland or "other" |
| runtime libraries | warns: one of the four libraries is missing |
| Vulkan driver | warns: no driver, no graphics device, or only Mesa's software driver, which draws on the processor |
| fonts | warns: none |
| loader variables | warns: a variable that changes where libraries or Vulkan drivers load from is set, such as `LD_PRELOAD` |

| On Windows | Fails or warns when |
| --- | --- |
| Windows version | fails: older than Windows 10 version 1809 |
| MSVC target | fails: the Rust target is not installed |
| C++ build tools | fails: not found |
| Windows SDK | fails: none with the libraries for the processor; warns when Rust links with another version that lacks them |
| Direct3D 11 | warns: missing, so an app draws with Vulkan |
| Vulkan runtime, Vulkan drivers | warns: `vulkan-1.dll` or an entry of a driver is missing, and Direct3D 11 is too |
| Vulkan variables | warns: a variable that changes where Vulkan drivers load from is set |
| long paths | warns: long paths are off in Windows |
| archive tool | warns: no `tar.exe`, which only a release build needs |

`doctor --fix` installs the MSVC target, and nothing else for the desktop: no system package, driver, font, build tools or SDK. Under each row that fails, and under a warning that has a fix, it prints what to do.

**What ran, and what did not** (2026-12-27):

- **Linux:** a new app was built, packed, checked with `run linux --check`, and started from its unpacked archive, on one x86_64 machine. That machine has a test compositor (weston, with no screen) and a software Vulkan driver. Nothing of this ran in a GNOME or KDE session, on a graphics card or on aarch64.
- **Windows:** `doctor` checked GitHub's Windows Server 2025 machine, and a new app was built there 22 times in a row, packed, checked with `run windows --check` and started from its unpacked archive beside false DLLs. That machine has Microsoft's build tools, the Windows SDK and a software Vulkan driver. Nothing of this ran on Windows 10 or 11, on a graphics card or on arm64. `doctor --fix` was not run there: its tests use made-up answers of Windows' tools.

### 1.10 An app inside the framework's own workspace

This is for people who work on Framebind, and want a small app beside the gallery to try a change. An app of your own starts at section 1.1. The tools are in [Working on the framework](working-on-the-framework.md#toolchain).

**1. The views crate.** `crates/notes/Cargo.toml`:

```toml
[package]
name = "notes"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
publish.workspace = true
license.workspace = true

[dependencies]
framebind-core = { path = "../framebind-core" }
framebind-widgets = { path = "../framebind-widgets" }

[dev-dependencies]
framebind-test = { path = "../framebind-test" }
```

`crates/notes/src/lib.rs` starts with `#![forbid(unsafe_code)]` and exports one function that returns the root view, for example `pub fn app() -> impl View`.

**2. The `cdylib` crate.** `crates/notes-android/Cargo.toml`, as `crates/framebind-gallery-android/Cargo.toml`:

```toml
[package]
name = "notes-android"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
publish.workspace = true
license.workspace = true

[lib]
name = "notes_android"
crate-type = ["cdylib"]

[dependencies]
framebind-android = { path = "../framebind-android" }
notes = { path = "../notes" }
```

Its `src/lib.rs` is the `app!` line of section 1.3. Its `build.rs` is a copy of `crates/framebind-gallery-android/build.rs`. Without that file a crate that forgets `app!` still links and then fails on the phone at `System.loadLibrary`; with it, that is a link error:

```rust
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg-cdylib=-Wl,--no-undefined");
    }
}
```

**3. The workspace.** Add `"crates/notes"` and `"crates/notes-android"` to `members` in the framework's `Cargo.toml`, then check the views crate on the host:

```sh
CARGO_INCREMENTAL=0 cargo check -p notes --tests
```

**4. The gallery's Android app, with your library in it.** The Gradle project has one app module, `android/gallery`. For your trial, set `nativeLibrary = "notes_android"` in its `MainActivity.kt` and `app.rust.crate = notes-android` in its `framebind-app.properties`. `scripts/build-android.sh debug` then builds the APK. These two files are the gallery's: do not commit the change. An app in a folder of its own edits neither of them (section 1.6).

Limits to know:

- `scripts/measure.sh` is specific to the gallery: it starts `dev.framebind.gallery/.MainActivity` and opens the List page with Tab and Enter. It does not measure another app.
- `scripts/build-android.sh --app <folder>` builds the app whose `framebind-app.properties` is in `<folder>`: the script reads `app.android.project` (the Gradle root), `app.android.module` (the app module, `:app` by default) and `app.rust.workspace` from it, and names the APK `<module>-<profile>.apk`.
- Without a phone, use an `x86_64` emulator of API 30 or later and build with `--abi x86_64`. No emulator steps are written down beyond that.

## 2. The mental model in ten lines

1. A view's `build` runs once. It makes elements and attaches bindings, then it is done.
2. Nothing is rebuilt when state changes. A changed signal re-runs only the bindings that read it.
3. So put everything that changes inside a closure: `text(move || count.get().to_string())`, not `text(|| count_now)`.
4. Bindings read signals; handlers (`on_tap`, field actions) write them.
5. Everything you make belongs to the scope it was made in: a screen's signals go when the screen is popped.
6. Layout, colours, text and accessibility each have their own binding, so a theme switch repaints colours without laying anything out again.
7. Sizes are dp. Colours, type and spacing come from theme roles and tokens, not raw values.
8. At rest the app draws nothing and asks for no frame. Animations ask for frames only while they move.
9. The host talks to the app through `Env` signals (dark mode, safe area, font scale, foreground).
10. Platform features (anything the system does for you) come through plugins, called from handlers or builds, answered later on the UI thread.

The counter on the gallery's home screen is the whole idea (`crates/framebind-gallery/src/home.rs`):

```rust
let count = signal(0_u32);
row((
    text(move || count.get().to_string()).style(TypeRole::Title),
    button(|| "+1".to_owned()).on_tap(move || count.set(count.get_untracked().saturating_add(1))),
    button(|| "Reset".to_owned())
        .variant(ButtonVariant::Tonal)
        .on_tap(move || count.set(0)),
))
.align(Align::Center)
.gap(SPACE.s)
```

## 3. State

### Signals

`signal(value)` makes a `Signal<T>`. It is `Copy`, so closures capture it by value.

| Call | Use |
| --- | --- |
| `s.get()` | A clone of the value, subscribing the binding, memo or effect that runs it. |
| `s.with(\|v\| ...)` | Read by reference, subscribing; use it for `String`, `Vec` and buffers instead of cloning. |
| `s.get_untracked()` | A clone without subscribing. Use it in handlers. |
| `s.set(v)` | Replace; dependants run at the next flush. |
| `s.update(\|v\| ...)` | Change in place. Panics if the closure reads the same signal. |
| `s.try_get()`, `s.try_set(v)`, `s.try_update(...)` | Do nothing (return `None`) when the signal is gone. Use them in code that may outlive the signal's scope, such as a timer callback. |
| `s.is_alive()` | Whether the signal still exists. |

### Memos and effects

`memo(f)` derives a value and notifies its readers only when the new value differs (`T: PartialEq`). Use one when a binding needs a coarse fact from a busy signal: the sign-in screen in section 16 shows a spinner while `memo(move || status.get() == Status::Checking)` is true, so a change from one error message to another does not rebuild the button.

`effect(f)` runs `f` now, then again at each flush after something it read changed. Use effects for side effects that are not a binding (starting a ticker, writing another signal). An effect created inside a scope stops when the scope is disposed. `on_cleanup(f)` registers `f` to run before the effect's next run and when its scope goes.

Effects and bindings run at a flush, not at the `set`. Inside the app the flush comes after each event, frame or `App::update`; in a test, a `set` inside `App::update` reaches effects only when that `update` returns.

### Scopes and cleanup

You rarely make scopes yourself: the app root, each navigator screen, each virtual-list row and each `bind_children` build has one, and handler calls get a fresh one each call. When you need one (a listener that must stop before its screen goes, say):

```rust
let scope = create_scope(None); // a child of the current owner
scope.run(|| {
    effect(move || {
        let _n = length.get(); // tracked: a new length runs the effect again
        on_cleanup(|| { /* runs before the next run, and on dispose */ });
    });
});
// later
scope.dispose(); // frees everything made inside, effects stop
```

### Values a subtree inherits

`provide(value, || view)` gives a value to one view and to everything in it, and `inherited::<T>()` finds the nearest one of type `T` from anywhere inside, however deep, with no argument passed down. It is what Compose's `CompositionLocalProvider` and Flutter's `InheritedWidget` are for: a setting, a form's state or a service that many views of one part of the app read. Nothing outside that view finds the value.

```rust
/// How many columns this part of the app lays out in. A type of its own: the type is the key.
struct Columns(Signal<u32>);

fn page() -> impl View {
    provide(Columns(signal(2)), || column((text("Photos"), grid())))
}

fn grid() -> impl View {
    let columns = inherited::<Columns>().map(|found| found.0);
    text(move || columns.map_or(1, |columns| columns.get()).to_string())
}
```

- **Make the view inside the closure.** A view made before the call and moved in has run its function's body already, so a lookup there missed the value.
- **Provide a signal for a value that changes.** A lookup subscribes to nothing. A binding that reads the signal follows it.
- **The nearest value of a type wins.** A `provide` inside another one of the same type hides the outer value from its own view only. An `Rc<Service>` is found as `inherited::<Rc<Service>>()`. For several values, nest the calls or provide one struct.
- **Look once, while building.** A lookup costs no heap, but it walks the scopes up to the value. Keep the signal it gives.
- **Where a lookup starts.** A view's function and its build, an effect, a memo and a handler look from where they were made, and so do an `after` timer, a `spawn`'s `done` and a `ui_channel`'s receiver. A screen pushed on a navigator looks from where the navigator is, not from the screen that pushed it, and a snackbar's button from the snackbar host. An `on_cleanup` callback finds nothing.
- **Do not provide key material.** The value drops when its view goes, and a lock does not clear it: `wipe_sensitive` reaches neither a provided value nor the app's signals. Provide a handle to a store that the lock clears, or provide below the part of the screen that the lock replaces. For secret text, provide a `Signal` of an `EditBuffer::new_secret()` and set it to a new one at the lock: the old buffer wipes itself as it drops. An `Rc` from `inherited` that a handler still holds keeps the value alive after its view is gone.

State of the whole app that code finds with no handle goes in `app_local` ([`extending.md`](extending.md) §3.9).

### What not to do

- **Do not read a value once and close over the copy.** `let n = count.get(); text(move || n.to_string())` never changes. Read inside the closure.
- **Do not make signals that a binding reads inside a handler or an effect run.** A handler call's scope is disposed before the next call, so the signal dies under the binding. Make them in the view's build (or above it), then write them from the handler. A debug build checks this for semantics bindings and canvases.
- **Do not use `get` in handlers by habit.** It does no harm there, but `get_untracked` says what you mean and stays correct if the code moves into a binding.
- **Do not `update` a signal from inside its own `with`.** It panics.
- **Do not write a signal every frame in a steady animation.** Each write goes through the runtime and touches the heap; see section 12.

## 4. Views and layout

### Building blocks

`column(children)` stacks children top to bottom, `row(children)` side by side, `card(children)` is a raised column with padding `SPACE.l`. Children are a tuple of up to 12 views or a `Vec` of one view type. Each returns a `Flex` with these options:

| Option | Effect |
| --- | --- |
| `.gap(dp)` | Space between children (and between wrapped lines). |
| `.padding(dp)`, `.padding_xy(h, v)` | Inner space. |
| `.align(Align::Center)` | Cross-axis alignment (`Start`, `Center`, `End`, `Stretch`, the default). |
| `.justify(Justify::SpaceBetween)` | Main-axis distribution (`Start`, `Center`, `End`, `SpaceBetween`, `SpaceAround`, `SpaceEvenly`). |
| `.grow(1.0)` | Takes that share of the parent's free space. Give a screen's root `.grow(1.0)` to fill the height. |
| `.wrap()` | A row wraps its children onto more lines, as words do. Does nothing on a column. |
| `.background(ColorRole)`, `.radius(dp)`, `.shadow()` | A filled, rounded, shadowed box. |

`spacer()` takes the free space on the main axis (push a button to the end of a row). `divider()` is a 1 dp `Outline` line.

### Spacing tokens

Use `SPACE` for every gap and padding and `RADIUS` for corners:

| Token | dp |
| --- | --- |
| `SPACE.xs`, `.s`, `.m`, `.l`, `.xl` | 4, 8, 12, 16, 24 |
| `RADIUS.s`, `.m`, `.l`, `.full` | 8, 12, 16, 999 (a pill) |

### Your own boxes: `LayoutStyle`

Screens are built from widgets. A view closure works one level lower, on `BuildCx`, the element layer that every widget is built with ([D-VIEW-12](../decisions.md#d-view-12)). It is supported and kept stable for app code, for the pieces a screen needs that no widget gives: a box with a layout `Flex` lacks (below), accessibility on a composed view and a tappable row that is not a button ([section 15](#15-accessibility-in-screens)), content shown while a signal holds (`submit_row` in [section 16](#16-a-complete-small-app)), and a drawing ([section 14](#14-custom-drawing)). A closure view writes its argument's type, `|cx: &mut BuildCx|`; [section 18](#18-what-the-compiler-says) shows what the compiler says without it.

When `Flex` has no option for what you need (a fixed height, a maximum width, absolute placement), write a view closure and bind a `LayoutStyle`. Build it with struct-update syntax, never by listing every field: new fields are added from time to time.

```rust
fn space(dp: f32) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}
```

The defaults are a column (`direction: Direction::Column`) that does not wrap, `shrink: 1.0`, `align_items: Align::Stretch`, and every size `Dimension::Auto`. Sizes are `Dimension::Dp(dp)`, `Dimension::Percent(0..=100)` or `Dimension::Auto`. `padding` and `margin` are `Edges { top, end, bottom, start }` (`Edges::all(dp)`, `Edges::ZERO`). `position: Position::Absolute` with `inset: Offsets { top: Some(..), .. }` places a box against its parent.

A view closure that has children calls `cx.set_children(parent, &[a, b])` with the ids of views it built with `.build(cx)`. A wrapping row with no width of its own may stay on one line where CSS would wrap; give such a row a width (see the contract's [wrapping rows](../component-contract.md#layout-wrapping-rows)).

### Aspect ratio and width classes

`Flex::aspect_ratio(ratio)` (and `LayoutStyle::aspect_ratio` in a view closure) sizes a box by its width over its height. In a column, the box is as wide as the column and as tall as the ratio gives; in a row, its height follows the width the row gives it. A box with a ratio is not stretched across its parent: that side follows the ratio too.

```rust
column((text("Preview"),))
    .aspect_ratio(16.0 / 9.0)
    .background(ColorRole::Surface)
```

To pick a layout by the window's width, use `width_layout(make)`: it calls `make` with the window's width class, builds the view it returns, and builds it again only when the class changes, so a resize within one class rebuilds nothing. `WindowSize::width_class` gives Material 3's five classes: `Compact` under 600 dp, `Medium` from 600, `Expanded` from 840, `Large` from 1,200 and `ExtraLarge` from 1,600 (the constants `MIN_MEDIUM_WIDTH_DP` and the others). The classes are ordered, so `class >= WidthClass::Medium` reads "medium or wider".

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

A rebuild disposes what the old child built, its signals and timers included: keep state that must survive a class change in signals made outside `make`, and read them in the child's own bindings. Here a count is made in the enclosing view's build, outside `make`, so it keeps its value when the window crosses a class:

```rust
fn tally() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        // Outside `make`: a class change does not reset it.
        let taps = signal(0_u32);
        width_layout(move |class| {
            let shown = text(move || format!("Taps: {}", taps.get()));
            let add = button("Add").on_tap(move || taps.set(taps.get_untracked() + 1));
            if class >= WidthClass::Medium {
                row((shown, add))
            } else {
                column((shown, add))
            }
        })
        .build(cx)
    }
}
```

`make` runs untracked, so a signal it reads does not rebuild the child: read other signals in the child's own bindings, as `tally` reads `taps` in its text. A focused element that a rebuild removes loses the focus, as any removed element does, and a screen reader's focus goes to the window. The first build reads a window of 0 by 0, which is `Compact`, and the host's first `set_viewport` then rebuilds once if the window is wider. The builder is a plain column around the child: give it `.grow(1.0)` at a screen's root, so a child that grows fills the screen.

`width_layout` is the recipe written once: a `memo` of `Env::window_size`'s width class read by `bind_children` (the test `the_layout_rebuilds_only_on_class_change` in `framebind-widgets/src/tests/aspect.rs` builds it by hand). A class change runs that binding before any reader of the window size inside the old child, so the old child is gone before it could see the new width. Its tests are in `framebind-widgets/src/tests/width_layout.rs`; `tally` is its doc-test.

### The safe area

The app's root fills the window, under the status bar, the navigation bar and the keyboard. `Env::safe_area` (a `Signal<Edges>`, in dp) says how much each side covers, the keyboard included. `Flex::safe_area` pads a box by it, on top of the box's own padding, and lays the box out again when the bars or the keyboard change, without a rebuild. Give it to the root once, as the gallery's shell does; the background fills the part under the bars:

```rust
column((screens,))
    .grow(1.0)
    .safe_area()
    .background(ColorRole::Background)
```

Each box that has `safe_area` adds the whole area, so a box inside another counts the bars twice.

## 5. Text and theme

`text(content)` shows what `content` returns, in `Body` type and `OnSurface` colour. Change them with `.style(TypeRole)` and `.color(ColorRole)`; `.max_lines(n)` cuts with an ellipsis.

| `TypeRole` | Size (dp) | For | Read by screen readers as |
| --- | --- | --- | --- |
| `Title` | 22 | Screen titles | heading |
| `Headline` | 18 | Section and card titles | heading |
| `Body` | 16 | Running text (the default) | label |
| `Label` | 14 | Buttons, tabs, controls | label |
| `Caption` | 12 | Hints, metadata | label |

| `ColorRole` | For |
| --- | --- |
| `Background` | Behind everything |
| `Surface`, `SurfacePressed` | Cards, fields; pressed |
| `OnSurface`, `OnSurfaceMuted` | Text and icons; secondary text |
| `Primary`, `PrimaryPressed`, `OnPrimary` | The accent, its pressed state, text on it |
| `Outline` | Borders, dividers |
| `Danger` | Errors, destructive actions |
| `Scrim` | The shade behind a dialog |

The values come from `theme_source(cx)`, taken while building; its `get()` returns a `Theme` with `colors` (`Colors::get(role)` or the fields such as `colors.primary`), `type_scale` (`TypeScale::get(role)` gives a `TypeStyle`; `.text_style()` makes the text engine's `TextStyle`), `space` and `radius`.

**Dark mode.** `Env::dark` is the theme in use. Resolve a role inside a binding, so a switch repaints without a rebuild: `cx.bind_visual(e, move || Visual::default().background(source.get().colors.surface))`, with `let source = theme_source(cx);` while building. `default_theme(dark)` is the default look's theme alone, for a test or a painter with no element tree. The widgets do this already. `Env::system_dark` is the phone's setting; write `Env::dark_override` (`Some(true)`, `Some(false)`, or `None` to follow the system) for an in-app theme switch, as the gallery's theme card does.

**A theme for one widget or one part of the screen.** `theme_override(adjust, child)` draws `child` with the theme around it passed through `adjust`, a plain function `fn(LookInput, Theme) -> Theme`, and changes nothing outside `child`. Wrap one widget to theme it alone, or a part of the screen to theme all of it:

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

Dark mode, the density and a look switch reach the themed part with no rebuild, an override inside another applies after it, and a touch target set under the density's floor is raised to it. What is built inside later (a `show_when`, a list's rows, a dialog) takes the override's theme; a screen pushed on a navigator and a snackbar take the theme where the navigator or the snackbar host was built. Your own widgets follow an override when they take `theme_source(cx)` while building and call its `get()` inside their bindings, not `default_theme(dark)`. The framework checks no colour pair `adjust` sets: give a fill the label colour that goes on it (`OnPrimary` with `PrimaryFill`, as above) and check their contrast yourself, and honour `input.increase_contrast` and `input.reduce_transparency` in `adjust`, which runs after the look's function. The gallery's Drawing page shows one button in ink beside a plain one (its Theme override card).

**Font scale and bold text.** Text follows the user's text size (`Env::font_scale`, 0.5 to 3) and the bold-text setting by itself. Do not give rows that hold text a fixed height in dp; let the text drive the height. Read `font_scale` only to adapt something else to large text.

## 6. Widget reference

All from `framebind_widgets`. Labels and texts take a `TextValue`: a fixed text (`"Save"`, or a `String`), or a closure (`impl Fn() -> String`) that follows the signals it reads. A snackbar's message and button label take a closure too, but read it once, when the snackbar shows, and do not follow it.

| Widget | For | Constructor and main options | Example |
| --- | --- | --- | --- |
| `button` | A pill button with a label | `button(label)`, `.variant(ButtonVariant::Filled \| Tonal \| Plain)`, `.on_tap(f)`, `.selected(f)` (tells screen readers it is the chosen one of a set), `.enabled(Signal<bool> or Memo<bool>)` (dimmed and stopped on every path while false). Without `enabled`, disabled for screen readers while it has no `on_tap`. | `button(\|\| "Save".to_owned()).on_tap(move \|\| save())` |
| `text` | A line or paragraph | `text(content)`, `.style(TypeRole)`, `.color(ColorRole)`, `.max_lines(n)` | `text(move \|\| name.get()).style(TypeRole::Headline)` |
| `column`, `row`, `card` | Layout boxes (section 4) | `Flex` options: `gap`, `padding`, `padding_xy`, `align`, `justify`, `grow`, `wrap`, `background`, `radius`, `shadow` | `card((title, body)).gap(SPACE.s)` |
| `spacer`, `divider` | Free space; a 1 dp line | no options; both hidden from screen readers | `row((title, spacer(), close))` |
| `checkbox` | A box with its label, checked, empty or mixed | `checkbox(label)`, `.toggled(f)`, `.mixed(f)` (a minus, for a box over a set of which only some items are checked), `.on_change(\|on\| ..)` (`true` from a mixed box), `.enabled(..)`, `.box_only()` (the label is for screen readers only). Without `on_change` it is disabled. | `checkbox("Remember me").toggled(move \|\| keep.get()).on_change(move \|on\| keep.set(on))` |
| `radio_group`, `radio` | A column of radios, at most one chosen | `radio_group([radio(label), ..])` (`radio(label).enabled(..)` disables one), `.selected(\|\| Option<usize>)` (none, or an index past the last, chooses none), `.on_change(\|index\| ..)` (not called for the chosen radio), `.label(..)` (the group's name for screen readers), `.enabled(..)`. At most `MAX_RADIOS` radios; without `on_change` the group is disabled. One Tab stop: Tab enters at the chosen radio, the arrows move, Enter and Space choose. | `radio_group([radio("Daily"), radio("Weekly")]).selected(move \|\| pick.get()).on_change(move \|i\| pick.set(Some(i))).label("Repeat")` |
| `slider` | One thumb on a track, for a value between two ends | `slider(label)` (the label is for screen readers; the slider draws no text), `.value(f)`, `.on_change(\|v\| ..)` (each new value, clamped and snapped), `.on_change_end(\|v\| ..)` (once at the release, and after each key and service step), `.range(min, max)` (0 to 1 without it), `.step(step)` (continuous without it), `.value_text(\|v\| ..)` (what screen readers say; a percent without it), `.enabled(..)`. Without `on_change` it is disabled. A Tab stop: the arrows step, Home and End reach the ends, Page Up and Page Down move a tenth; a drag that starts up or down scrolls the page instead. | `slider("Volume").value(move \|\| volume.get()).on_change(move \|v\| volume.set(v))` |
| `text_field` | One-line or multi-line text input | `text_field(Signal<EditBuffer>)`, `.placeholder(s)`, `.kind(InputKind::Email \| Url \| Number)`, `.capitalize(Capitalize::Words)`, `.multiline(min, Some(max))`, `.on_enter(EnterAction::Next, f)`, `.on_change(\|text\| ..)`, `.enabled(..)`, `.error(\|\| ..)`, `.focus_handle(&h)`, `.allow_copy(false)` (section 10) | `text_field(email).placeholder("Email").kind(InputKind::Email)` |
| `secret_field` | A password or other secret (section 10) | `secret_field(Signal<EditBuffer>)` with the same options; masked, with a Show button; `.reveal_label(s)` names that button for screen readers and `.reveal_text(show, hide)` sets its two visible words ("Show" and "Hide" by default) | `secret_field(password).placeholder("Password")` |
| `scroll_view` | Scrolls content longer than the screen | `scroll_view(children)`, `.offset(Signal<f32>)` (read or jump), `.horizontal()`, `.fit()` (as long as its content, inside another scroll), `.extent(dp)` (a fixed length), `.refresh(r)` (section 9) | `scroll_view((column((a, b)).padding(SPACE.l),))` |
| `virtual_list` | Thousands of rows (section 9) | `virtual_list(len, row_height_dp, row)`, `.measured()`, `.key(f)`, `.offset(Signal<f32>)`, `.handle(ScrollHandle)`, `.extent(dp)`, `.refresh(r)`, `.sticky_rows(f)`, `.on_phase(f)` | `virtual_list(move \|\| items.with(Vec::len), 56.0, move \|i\| row_view(i))` |
| `virtual_grid` | Thousands of tiles in columns | `virtual_grid(len, GridColumns::Fixed(3), cell_height_dp, cell)` or `GridColumns::Adaptive { min_dp }`, `.square()`, `.gap(dp)`, and the options of `virtual_list` but `.measured()` | `virtual_grid(\|\| 500, GridColumns::Adaptive { min_dp: 96.0 }, 0.0, tile).square()` |
| `grid` | A few children in equal columns, inside a page | `grid(columns, children)`, `.gap(dp)` | `grid(2, (card_a, card_b)).gap(SPACE.s)` |
| `swipe_row` | A row swiped to an edge to act on it | `swipe_row(content)`, `.on_swipe(SwipeEdge::End, f)` (End is a swipe to the right; the framework lays out left to right only), `.button_label(edge, label)` (the same action for screen readers and the keyboard), `.background(edge, role)` (a colour shown only where a swipe towards `edge` uncovers the row) | `swipe_row(row).on_swipe(SwipeEdge::End, delete).button_label(SwipeEdge::End, \|\| "Delete".into()).background(SwipeEdge::End, ColorRole::Danger)` |
| `navigator` | A screen stack with Back (section 7) | `let (nav, view) = navigator(root)`; `nav.push(f)`, `nav.pop()`, `nav.depth()`, `nav.can_pop()` | `nav.push(move \|\| details(id))` |
| `icon` | A 24 dp icon | `icon(icons::STAR)`, `.size(dp)`, `.color(ColorRole)`, `.label(f)` (without a label it is decoration, hidden from screen readers) | `icon(icons::INFO).color(ColorRole::Primary)` |
| `image` | A picture: an asset, a file, bytes or pixels in memory, or a loader (see [Images](#images)) | `image(Image)`, `.aspect_ratio(ratio)`, `.content_fit(ImageFit::Cover \| Contain \| Fill)` (`Cover` by default), `.radius(dp)`, `.circle()`, `.label(f)` (without a label it is decoration, hidden from screen readers), `.placeholder_color(ColorRole)` (`Fill` by default, shown while it loads or fails), `.on_state(\|state\| ..)` | `image(Image::from_asset("images/beach.jpg")?).aspect_ratio(16.0 / 9.0)` |
| `icon_button` | An icon in a round button of `Controls::min_target` (48 dp at `Touch` in the default look) | `icon_button(icon, label)`, `.variant(..)` (`Plain` by default), `.on_tap(f)`, `.enabled(Signal<bool>)` | `icon_button(icons::TRASH, \|\| "Delete".to_owned()).on_tap(remove)` |
| `icons` | The bundled Lucide icons | constants such as `icons::CHECK`, `icons::SEARCH`, `icons::EYE_OFF`; `icons::ALL` lists all 40 | `icons::PLUS` |
| `spinner` | Work under way, no measure | `spinner()`, `.size(dp)`, `.label(f)` ("Loading" by default) | `spinner().label(\|\| "Signing in".to_owned())` |
| `progress_bar` | Work under way, with or without a measure | `progress_bar(\|\| Some(0.4))` (0..=1, or `None` for a sweep), `.label(f)` | `progress_bar(move \|\| upload.get()).label(\|\| "Upload".to_owned())` |
| `dialog` | A modal question | `dialog(open: Signal<bool>, title, body)`, `.button(label, f)` (up to three; a tap closes it, then runs `f`), `.dismissible(false)`, `.animated(false)` (no motion), `.motion(DialogMotion::Island)` (the card grows out of a pill; the default is the platform's fade and slide), `.island_spring(SpringConfig)` (the island's spring; stiffness 60 and damping ratio 0.7 by default) | see below |
| `snackbar_host`, `show_snackbar`, `snackbar` | A short message at the bottom | Wrap a screen in `snackbar_host(content)`; then `show_snackbar("Saved")`, or `snackbar("Archived").button("Undo", f).show()` | see below |
| `MIN_TOUCH_DP` | The default look's 48 dp touch target at `Touch`, for your own widgets; `theme_source(cx).get().controls.min_target` is the installed look's | a constant | `min_height: Dimension::Dp(MIN_TOUCH_DP)` |
| `theme_source`, `SPACE`, `RADIUS` and the role types | Tokens (section 5) | | `theme_source(cx).get().colors.danger` |

`Children` (implemented for tuples and `Vec`) and the builder structs (`Button`, `Checkbox`, `RadioGroup`, `Slider`, `Flex`, `TextField`, `ScrollView`, `VirtualList`, `SwipeRow`, `Navigator`, `Icon`, `IconButton`, `ImageView`, `Spinner`, `ProgressBar`, `Dialog`, `Snackbar`, `SnackbarHost`, `Text`) are the types these functions return.

**A dialog**, from `crates/framebind-gallery/src/widgets.rs`. Build it in the screen's root column, outside any scroll view. Its scrim covers the whole window, under the system bars too, also when the column pads the safe area; inside a scroll view it would go with the content that is scrolled out of view.

```rust
let open = signal(false);
snackbar_host(
    column((
        top_bar,
        scroll_view((content,)),
        dialog(
            open,
            || "Delete note?".to_owned(),
            text(|| "The note is gone for good.".to_owned()),
        )
        .button(|| "Cancel".to_owned(), || {})
        .button(|| "Delete".to_owned(), move || {
            snackbar("Note deleted")
                .button("Undo", || show_snackbar("Note restored"))
                .show();
        }),
    ))
    .grow(1.0),
)
```

A button elsewhere opens it with `open.set(true)`. Back and a tap on the scrim close it unless `.dismissible(false)`.

The dialog fades and slides in as Android's Material dialog does. `.motion(DialogMotion::Island)` on one dialog makes its card grow out of a pill at the top of the screen instead; it is an Apple-style option, not Android's, longer than the default (about 1 s), and each dialog chooses it for itself; `.island_spring(SpringConfig::new(stiffness, damping_ratio))` sets its spring. [The reference](../reference/framebind-widgets.md#the-island-motion) lists what it costs and limits.

**Snackbars.** `show_snackbar` goes to the snackbar host built last that is still alive, so give each screen that shows snackbars a host of its own, and do not show one while a dialog is open (it paints above the scrim but keyboard and screen-reader users cannot reach it). Show it from the dialog's action, which runs after the dialog has closed, as above.

### Images

`image(picture)` shows an `Image` from `framebind_core`. Make one from where the picture is:

- `Image::from_asset("images/beach.jpg")`: the app's own pictures, here the file `assets/images/beach.jpg` in the app's root folder ([below](#the-apps-own-pictures));
- `Image::from_static(include_bytes!(..))`: bytes in the app's library;
- `Image::from_file(path)`: a file the app can read;
- `Image::from_bytes(bytes)`: encoded bytes the app holds, such as a downloaded or picked photo;
- `Image::from_rgba(width, height, pixels)`: pixels the app made;
- `Image::from_loader(key, loader)`: the app's own fetch, run off the UI thread.

Each returns a `Result`: a path that climbs out of the assets folder, or bytes past the cap, are refused when the image is made. The picture is decoded off the UI thread at about the size it is drawn, and the frame after it arrives draws it. Until then, and when it fails, the box shows the placeholder colour. Clones of one `Image` share one decoded picture, so make the image once (in the view's build or in your state) and clone it where it is shown.

#### The app's own pictures

Put them into a folder `assets` in the app's root folder, beside `Cargo.toml`. You make the folder; an app without one builds as before. Every `build` and `run` packs all of it, hidden files too, so keep nothing else there. Only `.DS_Store`, `Thumbs.db` and `desktop.ini`, which Finder and Explorer leave in folders, stay out on Apple systems, Linux and Windows:

| System | Where it ends up |
| --- | --- |
| Android | the APK's `assets/`, with what is in `android/app/src/main/assets` |
| iPhone, iOS Simulator | `assets/` in the bundle |
| Mac | `Contents/Resources/assets/` in the bundle |
| Linux, Windows | `assets` beside the program, and in the archive of a release |

The Apple, Linux and Windows builds stop, and name the path, at a symbolic link, at anything else that is no file and no folder, at a name with a control character, `:` or `\`, at a path over 1,024 bytes, and at two paths that differ only in ASCII case or that the disk takes for one. Gradle packs the APK without these checks.

A picture has no size of its own. Give it a ratio, and it takes its column's width and the height the ratio gives; without one it fills its parent, which then needs a size:

```rust
fn hero(beach: Image) -> impl View {
    column((
        image(beach).aspect_ratio(16.0 / 9.0).radius(RADIUS.m).label("A beach at dawn"),
        text("Dawn").style(TypeRole::Title),
    ))
    .gap(SPACE.s)
}
```

**On Linux and Windows** the app brings its own decoder, for PNG, JPEG, WebP and the first frame of a GIF. HEIF and AVIF fail with `ImageError::Unsupported`. An app that shows no picture file leaves the decoder out, about 0.8 MB, with `default-features = false` on `framebind-desktop` in its `Cargo.toml`: a picture file then fails with `ImageError::Unavailable`, and `Image::from_rgba` still shows.

Three across: put each picture in a growing column, and the ratio gives each its height.

```rust
fn thumbnails(pictures: [Image; 3]) -> impl View {
    let cells: Vec<_> = pictures
        .into_iter()
        .map(|p| column((image(p).aspect_ratio(1.0).radius(RADIUS.s),)).grow(1.0))
        .collect();
    row(cells).gap(SPACE.s)
}
```

**A picture from the network.** `framebind_plugin_https::image_loader(&https, url, user_agent)` makes an `Image` whose loader sends a `GET` of `url` through the HTTPS plugin's `Https::send`, on the image pool, with the job's cancel token. The URL alone is the image's key, wiped when the last clone drops, and no `Debug` shows it. Images of one URL share one picture, and the first loader of that key fetches it: a later image of the URL with another client or `user_agent`, or an `Image::from_loader` of the same key, shows the same picture. With `Some(user_agent)` every fetch sends it as the `User-Agent` header (a value outside printable ASCII and tab, or longer than the plugin's header cap, is refused `ImageError::Malformed` when the image is made). With `None` the request carries no header and the platform adds its own: on Android a `User-Agent` naming the device's model and build, sent to the picture's host. A status of 200 to 299 gives the body as the encoded bytes; any other status, and every other plugin error, fails `ImageError::Load`, except `Cancelled`, and `TooLarge` when the platform reports a body over the client's `max_body_bytes` (a reply that carries one anyway is refused by the plugin's reply decoder, so `Load`). A failed picture is not fetched again while any clone of its `Image` lives: to retry, drop every clone and make a new `Image`, which fetches again from the next frame that draws it. Nothing is kept on disk: a picture read again (after a new surface, or after the cache let it go) is fetched again, and fails offline, unless the app keeps encoded pictures in memory (`App::set_keep_pictures_in_background`) and no lock has dropped them. A picture behind an `Authorization` header is fetched with `Image::from_loader` and the app's own `Https::send`.

```rust
use framebind_core::image::{ImageError, Zeroizing};
use framebind_core::{Image, View};
use framebind_plugin_https::{Https, image_loader};
use framebind_widgets::image;

// Made once, in the app's state or the screen's build, and cloned where it is shown. `https` is
// the app's client, made on the UI thread with `img.example.com` allowed.
fn beach_photo(https: &Https) -> Result<Image, ImageError> {
    let url = Zeroizing::new("https://img.example.com/beach.jpg".to_owned());
    image_loader(https, url, Some("ExampleApp/1.0"))
}

fn beach(photo: Image) -> impl View {
    image(photo).aspect_ratio(4.0 / 3.0).label("A beach at dawn")
}
```

`.on_state(|state| ..)` hears `ImageState::Shown` and `ImageState::Failed(error)`, for a retry button or a message. An avatar takes a picture too: `avatar("AB").picture(photo)` shows the initials until the photo is shown. A screen at rest with pictures on it asks for no frame and allocates nothing.

## 7. Navigation

`navigator(root)` returns a `Navigator` handle (`Copy`) and the view that shows the stack. `root` receives that same handle when it builds the root screen, so the root screen can push. `push` slides a new screen in and `pop` slides it out; the system Back gesture (predictive on Android 14 and later) pops too, and on the root screen it goes to the system, which leaves the app.

```rust
// `home(nav: Navigator) -> impl View`: the root screen gets the handle `navigator` returns.
let (nav, screens) = navigator(|nav| home(nav));
```

- `nav.push(move || details(nav, id))`: the closure runs once when the screen is built, in the screen's own scope, and returns any view (return a `Box<dyn View>` when pages are different types). Whatever it makes (signals, listeners, plugin calls) is freed when the screen is popped.
- **Passing state.** Pass what a screen needs as arguments: an id, or a `Signal` owned by a screen below (it lives as long as that screen, so it outlives the one you push). A popped screen's own signals are gone; do not keep them elsewhere.
- **Back on a screen of your own.** `cx.on_back(element, enabled, f)` makes `f` the back handler while the element lives. One handler is active: the one registered last whose element is alive. The navigator registers its own before it builds any screen, so a screen's handler always wins over it, on the root screen too. While yours is active the navigator gets no back event, and `enabled` alone decides whether Back comes to the app (`App::can_go_back`): when it is false, Back goes to the platform, which on Android leaves the app, even on a pushed screen. So give a pushed screen a signal that stays true, and pop yourself when there is nothing to ask about:

  ```rust
  let handles_back = signal(true);
  cx.on_back(e, handles_back, move |event| {
      if event == BackEvent::Invoked {
          if dirty.get_untracked() {
              ask.set(true); // opens a "Discard changes?" dialog
          } else {
              nav.pop();
          }
      }
      true // handled
  });
  ```

  This handler replaces the navigator's predictive back animation on that screen. When the element goes (the screen is popped), the navigator's handler is active again.

- One navigator per app: nested navigators are not supported.
- `nav.can_pop()` is a `Signal<bool>` for a Back button that shows only when there is somewhere to go back to.

## 8. Scroll views

Wrap a screen's content in `scroll_view((column((..)).padding(SPACE.l),))` and give the screen's column `.grow(1.0)`: a scroll view takes the space its parent gives it. Inside another scroll view it would get no height, so there use `.fit()` or `.extent(dp)`. `.offset(signal)` keeps the position (the gallery's home screen keeps its scroll position across pushes this way) and `signal.set(y)` jumps.

### Choosing the fling curve on Android

A scroll view that is released while moving glides on. On Android the host runs that glide with the phone's own scroller (`android.widget.OverScroller`) by default, so your lists glide as the phone's own lists do. If the phone's maker tuned its scroller, your lists follow the tuning. The other choice is the framework's own copy of stock Android's `OverScroller` formula, the curve Jetpack Compose follows, which is the same on every phone.

- **What they feel like.** Fast flings travel alike on both. A slow swipe differs on a phone with a tuned scroller: on the Poco X8 Pro the phone's scroller keeps a card feed moving about 2.0 s after a 300 ms swipe, and the spline about 0.7 s.
- **What it costs.** A longer glide draws more frames. On the Poco the card feed drew 3.4 times as many frames as the Compose twin's feed, each frame cheaper, and used about twice the CPU over the measured window ([results](../../benchmarks/results/android/2026-12-01-poco-feed-vs-compose.md)). The gallery on the spline has not been measured against the twin.
- **How to choose.** Keep the default when you want your lists to feel like the phone's own. Choose the spline when you want the same glide on every phone, or fewer frames on a phone with a long glide.

```rust
use framebind_android::AppConfig;
use framebind_core::FlingCurve;

let config = AppConfig::new(notes::app).with_fling_curve(FlingCurve::Spline);
```

`FlingCurve::Host`, or no call, is the default. The platform's minimum and maximum fling speeds apply with either curve. To compare the two on a phone without a rebuild, use the gallery, which is built with the lab: it takes `fling=spline` in `debug.framebind.renderer` ([reference](../reference/framebind-android.md)).

## 9. Lists with thousands of rows

`virtual_list` builds only the rows in view and four more on each side, each in its own scope, and frees a row's scope when it leaves that range. Rows have one fixed height, or their content's with `.measured()` (below). From `crates/framebind-gallery/src/list.rs` (10 000 rows):

```rust
let list = virtual_list(
    move || items.with(Vec::len),
    ROW_HEIGHT,
    move |i| list_row(items.with(|v| v.get(i).cloned()), s),
)
.key(move |i| items.with(|v| v.get(i).map(|item| item.id)))
.offset(s.offset);
```

- `len` is tracked: removing an item updates the list.
- `row(i)` is called untracked, once per built row. A row whose data can change reads it inside its own bindings.
- Without `.key`, rows are keyed by index: after an insert or a delete, the rows below keep the scope (and the item) they were built with. When items move, key by item id, as above.
- **Rows of different heights:** add `.measured()`. Each row is then as tall as its content, and `ROW_HEIGHT` is the estimate for rows the list has not built, so give a typical height. The rows on screen stay where they are when rows above them are measured or change. Scroll to a row with a `ScrollHandle` (`.handle(h)`, then `h.jump_to_row(i)`, or `h.animate_to_row(i)`), not by `i * ROW_HEIGHT`. With `.key`, the item at the top of the screen also stays there when items are added or removed above it.
- **Pull to refresh:** `.refresh(refresh(on_refresh).refreshing(move || loading.get()))`, on a list, a `virtual_grid` or a `scroll_view`. `on_refresh` starts the work and sets `loading`; set it back to false when the work ends, also when it fails, or the indicator turns for ever. A keyboard has no way to pull: where one is expected, add a refresh button that does the same.
- **Section headers that stay at the top:** `.sticky_rows(|i| is_header(i))`, with a row for each header in the list. Give the header's row a fill, and keep its state outside the row: what stays is a second build of it. A jump to a row brings it to rest right below its header.
- **When the list moves:** `.on_phase(|phase| ..)` hears each change between `Idle`, `Dragging`, `Flinging`, `Bouncing` and `Animating` (`ScrollPhase`), never each frame.
- The list fills its parent's free space; inside another scroll view give it `.extent(dp)`. There is no `fit`: a list as long as its content would build every row.
- Content is at most `MAX_DP` dp tall; rows past that are cut, with a `ListRowsCut` warning in the log.
- Make a row tappable with `cx.on_tap(e, ..)` on its element, and give it `Semantics { role: Role::Button, label: Some(title), .. }` (see `list_row` in the same file).

## 10. Forms

A field edits a `Signal<EditBuffer>`. Make the buffers in the screen's scope, so they go when the screen goes:

```rust
let email = signal(EditBuffer::new(""));
let password = signal(EditBuffer::new_secret()); // wiped when replaced or dropped
```

**Reading.** `email.with(|b| b.text().contains('@'))`. To react to each change, `.on_change(|text| ..)` gets a copy of the text after each edit.

**Focus order and keyboard actions.** Tab and the D-pad move through fields and buttons in tree order. The keyboard's Enter key shows the action you give with `.on_enter(EnterAction::Next | Done | Go | Search | Send, f)`. To move to the next field on Next, give that field a `FocusHandle` and call its `focus()` (the doc example of `TextField::focus_handle`; the gallery's Fields page does the same):

```rust
let password_handle = FocusHandle::new(); // in the screen's scope, like a signal
let email_field = text_field(email)
    .placeholder("Email")
    .kind(InputKind::Email)
    .on_enter(EnterAction::Next, move || password_handle.focus());
let password_field = secret_field(password)
    .placeholder("Password")
    .focus_handle(&password_handle);
```

`focus()` moves the focus as a tap does (the keyboard starts for the field) in the flush after the handler, and does nothing for a field that is disabled, gone, hidden or behind a modal dialog. `handle.is_focused()` turns true after that flush. `focus.set(None)` on `Env::focus` closes the keyboard (the gallery does that on Done).

**Filtering and limiting input.** The core's `EditFilter` says which characters a field takes and how many characters it holds, counted as a person sees them (an emoji or an accented letter is one). Every insertion of the user's text runs it: typing, the keyboard's suggestions and compositions, and paste; your own writes to the buffer do not. `text_field`, `secret_field` and `search_field` take it as two options, `accept` and `max_chars`:

```rust
let code_field = text_field(code).placeholder("Code").accept(|c| c.is_ascii_digit()).max_chars(6);
let nickname_field = text_field(nickname).placeholder("Nickname").max_chars(20);
```

A field built on `BuildCx::text_input` takes the filter itself through `BuildCx::set_edit_filter(field, EditFilter::new().with_accept(..).with_max_chars(6))`. The characters `accept` refuses are left out first, then the rest is cut to the room that is left, so a paste fills the field up to its limit. A counter is yours to show, from a memo over the buffer:

```rust
// `graphemes` is `unicode_segmentation::UnicodeSegmentation`'s, the count the limit uses.
let used = memo(move || nickname.with(|b| b.text().graphemes(true).count()));
let counter = text(move || format!("{} / 20", used.get()));
```

`accept` sees one character at a time, by value. The framework keeps no copy; keep none in your closure, and a filter on a secret field holds no copy of the secret. A filter that rewrites text (spaces in a card number) is an `on_change` that writes the buffer.

**Autofill.** Never hint a master password or a vault entry: a hint tells the password manager the user chose that the field is on the screen, and lets it write into the field. For the sign-in form of an app that is not a vault, one hint per field is all it takes:

```rust
let user_field = text_field(email)
    .placeholder("Email")
    .kind(InputKind::Email)
    .autofill(AutofillHint::Username);
let password_field = secret_field(password)
    .placeholder("Password")
    .autofill(AutofillHint::Password);
```

The user's password manager then offers to fill both on Android, and on the iPhone one field at a time (built, not checked on a device). On the iPhone the offers for your own app need your website: [Passwords on the iPhone](apple-signing-and-distribution.md#passwords-on-the-iphone-your-website). On Windows and Linux a password manager types: the user name, Tab, the password. So put the password right after the user name, with nothing between that takes the focus. An email address used to sign in is `Username` with `InputKind::Email`. A new account's password is `NewPassword`. A code from a message is `OneTimeCode` on one field with `.max_chars(6)`, not on a field for each digit. A field that a security key or a barcode scanner types into gets no hint: Android's menu would lose some of its keys. A fill goes through `accept`, `max_chars` and `on_change` as a paste does, never submits the form, and tints the field until its next edit. Saving a new password into the manager is not offered. A lock or a sheet you draw yourself over a form must have `modal: true` in its `Semantics` (the framework's dialogs have it), or hide or remove the form: otherwise a password manager can fill the form behind it, and a screen reader reads it. An app with secrets of its own keeps a test that walks its screens and checks that `App::autofill_fields` stays empty. What the service learns, and what Android keeps: [security.md](../security.md#autofill).

**Validation messages.** Give the field `.error(|| ..)`: while the closure returns `Some(message)`, the field shows it under its box in `ColorRole::Danger`, gives it to screen readers as the field's error, and announces it once when it appears or changes. Validate on submit, not on every keystroke, and send the focus back to the field at fault with its handle:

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

The message is your text, never the field's: do not echo what the user typed, and on a secret field say nothing that hints at the secret. The field takes room for the message only while there is one, so what is below moves down when it appears.

**Disabled while a request runs.** `Button::enabled` and `TextField::enabled` take a `Signal<bool>` or a `Memo<bool>`. A disabled control runs nothing by touch, keyboard or screen reader, is skipped by Tab and drawn at 38 % opacity; a disabled field also gives up the focus (the keyboard hides) and keeps its text. Derive the button's value with a `memo`, so no effect has to keep a signal in step:

```rust
let running = signal(false);
let idle = memo(move || !running.get());
let ready = memo(move || {
    !running.get() && email.with(|b| !b.text().is_empty()) && password.with(|b| !b.text().is_empty())
});
let email_field = text_field(email).placeholder("Email").enabled(idle);
let sign_in = button(|| "Sign in".to_owned()).enabled(ready).on_tap(submit);
```

A memo reads only whether each buffer is empty, so nothing of the password leaves it.

**Secrets.** `secret_field` masks the text, offers a Show button, masks again when the focus leaves or the app goes to the background, and never copies a masked secret. In the accessibility tree a masked secret is bullets; a shown one is there with its text, for the services that may read the app ([which ones](../security.md#accessibility-services)). `.reveal_label("Show code")` names the Show button for screen readers when the secret is not a password (the default name is "Show password"); it takes a text or a closure, as every text option does. In another language, set the button's visible words too, with `.reveal_text("Mostrar", "Ocultar")`, and its name with `.reveal_label(..)`; the eye widens to fit the longer word. `.allow_copy(false)` refuses copy and cut on the field, even revealed (the menu, Ctrl+C and Ctrl+X, the keyboard's Copy), so the secret never reaches the clipboard; paste still works. On the Mac and on GNOME a revealed secret has no Copy, since the clipboard there cannot be cleared; [the security page](../security.md#the-clipboard-on-linux) has the reason and the switch. Your part:

- Never log a secret, never put it in a `Debug` print, an error message, a snackbar or a label.
- Do not copy it into a `String` that outlives the moment you need it. Read it inside `password.with(|b| ..)` and write it straight into where it goes (for a plugin call, a `Writer::sensitive()`; see the plugin guide).
- Do not give a secret field an `on_change` that stores the text. (The copy `on_change` receives is wiped after the call, but what you keep is yours to wipe.)
- Clear the buffer once used: `password.update(|b| b.set_text(""))` wipes the old bytes of a secret buffer.
- Say what else on the screen is a secret, so no glass bar or sheet shows it through: `text(move || code.get()).sensitive()` for one you show as text, `cx.mark_secret(e)` for a code drawn on a canvas, a picture, or a copy in plain text. A secret field needs neither. On an iPhone the same marks also decide what is covered in the background when the app turned the privacy cover off ([security](../security.md#screen-capture-on-apple-platforms)).
- The same marks decide what an iPhone hides while its screen is recorded, mirrored or shared: marked things are a solid shape then, and what is not marked shows. Give a marked thing a size of its own, so that its width does not tell how long it is. `secret_field(..).reveal_blocked_text("Not shown while the screen is recorded or shared")` says why its Show button does nothing. `AppConfig::hide_in_capture(CaptureHiding::App)` hides the whole app in its place; `CaptureHiding` comes from your platform's crate, as `AppConfig` does.
- A marked thing shows again when the capture ends. If your app reveals it on demand, close it when `Env::secrets_hidden` turns true. A snackbar, an error text or a dialog that repeats the value is not marked and shows.
- Mark the value, not the card around it: a menu or a sheet built inside a marked card is unseen in a capture and still takes touches.
- Give each secret a copy button that needs no reveal. If iOS wrongly says that the screen is captured, a secret field can be neither revealed nor copied from its menu, and the button is the way out.
- A buffer is secret when made with `EditBuffer::new_secret()`; a widget treats text as secret when its kind or its buffer says so (`InputKind::holds_secret`, rule 7 of the contract). So `text_field` over such a buffer is a password field too: masked, with the Show button and a password keyboard, whatever `.kind(..)` says. For a PIN of digits, use `secret_field(pin).accept(|c| c.is_ascii_digit())`.

## 11. Async work and plugins

Platform features come from plugins: a Rust crate with a typed API, and a Kotlin class (see [writing-a-plugin.md](writing-a-plugin.md)). A call is made on the UI thread and answered later, in a callback on the UI thread. The pattern for one result with pending, success and failure states, from `examples/widget-pack/src/badge.rs`:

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

- **Cancelling when the screen goes** is automatic: a call belongs to the scope it was made in (made in a handler, to the scope the handler was registered in), and the end of that scope cancels it; its callback then never runs. To cancel earlier (a Cancel button, a second tap), keep the `CallHandle` and call `cancel()`, as `crates/framebind-gallery/src/plugins/mod.rs` does.
- **Pending state.** Set it before the call and replace it in the callback. Show a `spinner` or a text; swap views with `cx.bind_children` driven by a `memo` (section 16).
- **Failures.** `PluginError::Missing` means the native half is not registered (an app without the plugin in `HostActivity.plugins`); `Plugin { code, message }` is the plugin's own error; `BadMessage`, `TooLarge`, `UnknownMethod`, `HostGone` and `TimedOut` are listed in the plugin guide. Do not show `message` to users as is.
- **A result as a signal.** `CHANNEL.call_signal(method, payload)` returns a `Signal<Option<Result<Payload, PluginError>>>`: `None` while pending.
- **Events.** A plugin's `on_*` function (such as `framebind_plugin_demo::on_tick`) listens for as long as the calling scope lives. Call it in a screen's build, not in a handler that runs on every tap (each call adds a listener).

## 12. Timers and animation

All time comes from the frames the host draws. Nothing here uses threads or sleeps.

**One-shot timers.** `after(ms, f)` runs `f` once, at the first frame at least `ms` later, and returns a `Timer` (`cancel()`, `is_pending()`). It belongs to the current scope (in a handler, the scope the handler was registered in), so a popped screen drops its timers. In the callback use `try_set` on signals that may be gone.

**Springs and tweens.** `spring(target, spec)` and `tween(target, Tween::new(duration_ms, easing))` return an `Animated` that follows `target()` and reads like a signal (`get`, `get_untracked`). Bind it to a transform:

```rust
let down = signal(false);
let y = spring(move || if down.get() { 100.0 } else { 0.0 }, SpringConfig::SNAPPY);
cx.bind_transform(e, move || Transform::translate(0.0, y.get()));
```

Spring presets: `SpringConfig::SNAPPY`, `GENTLE`, `BOUNCY`. Easings: `Easing::Linear`, `EaseOut`, `EaseInOut`, `Standard`, `StandardAccelerate`, `FastOutSlowIn`. `Animated::set_position`, `set_velocity` and `snap_to_target` hand a drag over to a spring (see `drag_area` in `crates/framebind-gallery/src/gestures.rs`). `Transform` is a uniform scale about a pivot and a translation (`Transform::scale(0.9)`, `Transform::scale_about(0.5, (0.0, 0.0))`, `.then_translate(dx, dy)`); a scale is painted, and input and accessibility follow it: a child is hit and its accessibility bounds are where it is drawn, a handler's position is in the element's own dp, an editor's caret, selection menu, text runs and scroll-into-view use the drawn box. A pan's `dx`, `dy`, `vx` and `vy` stay in screen dp, and `PanEvent::zoom` is what to divide them by to move content by the finger. There is no rotation.

**Showing, hiding, swapping and resizing with motion.** The crate `framebind-motion` has them, so an app writes no tween for them (add it to the app's `Cargo.toml` beside `framebind-widgets`). `animated_show(cond, make)` is `show_when` with motion: the child fades in and its height grows from 0 when `cond` turns true, so what follows it slides along, and it is disposed when it has faded and shrunk away again. `.expand(false)` leaves the height out and `.fade(false)` the fade. `cross_fade(key, make)` shows one child per key and fades from the old one to the new one. `animated_size(child)` moves a box to its child's new size when that changes, and clips the child to the box:

```rust
use framebind_motion::{animated_show, animated_size, cross_fade};

column((
    button("Details").on_tap(move || open.update(|o| *o = !*o)),
    animated_show(move || open.get(), || text("Last synced today")),
    cross_fade(move || tab.get(), |tab| text(move || format!("Page {tab}"))),
    animated_size(text(move || note.get())),
))
```

All take `.duration_ms(ms)`; the defaults are Compose's (a spring for `animated_show` and `animated_size`, 300 ms for `cross_fade`), and the two with a spring run a tween with `.duration_ms(ms)` or `.easing(..)`. All ask for no frame at rest and change at once while `Env::reduce_motion` is true. A child that is leaving is still there: it takes taps, keeps the focus and stays in the accessibility tree until it has faded, as in Compose, so a handler that must not run twice checks its own state. The rules are in [`framebind-motion`'s reference](../reference/framebind-motion.md).

**Tickers.** `ticker(f)` calls `f(dt_ms)` every frame once started (`start()`, `stop()`), until `f` returns false. For motion that changes in steps, let it sleep between steps with `Ticker::sleep(ms)`: the app then asks for a frame only when the picture changes, and the host schedules one at `App::next_deadline_ns`. A dot that blinks twice a second:

```rust
fn blinking_dot() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let env = cx.env();
        let on = Rc::new(Cell::new(true));
        let me: Rc<Cell<Option<Ticker>>> = Rc::default();
        let (flip, handle) = (Rc::clone(&on), Rc::clone(&me));
        let blink = ticker(move |_dt_ms| {
            if !env.foreground.get_untracked() {
                return false; // stops; the effect below starts it again
            }
            flip.set(!flip.get());
            if let Some(t) = handle.get() {
                t.sleep(500);
            }
            true
        });
        me.set(Some(blink));
        effect(move || {
            if env.foreground.get() {
                blink.start();
                blink.sleep(500);
            }
        });
        let style = LayoutStyle {
            width: Dimension::Dp(12.0),
            height: Dimension::Dp(12.0),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        let source = theme_source(cx);
        let e = cx.canvas(style, move |p| {
            let c = source.get().colors;
            let (w, h) = p.size();
            let ink = if on.get() { c.primary } else { c.outline };
            p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [w / 2.0; 4], ink);
        });
        cx.bind_semantics(e, || Semantics { hidden: true, ..Semantics::default() });
        e
    }
}
```

The phase lives in a `Cell`, not a signal: a frame in which a ticker runs repaints anyway, and a signal write per step would touch the heap. The framework's spinner (`crates/framebind-widgets/src/progress.rs`, `PaintedClock`) goes one step further and stops its ticker when it is no longer painted (scrolled away, covered by another screen).

**The rule:** an animation asks for frames only when its picture changes. A spring or tween stops asking once settled; a ticker either returns false or sleeps. An app at rest draws nothing (`App::frame` returns `None`). While `Env::power_saving` is true, animate at a lower step rate or not at all, but never change what the screen means.

`frame_time()` is a signal of the current frame's time in ns, for code that needs the clock itself.

## 13. Host state in `Env`

`cx.env()` returns the `Env`, a `Copy` set of signals the host writes. Read them inside bindings to follow changes.

| Field | What it says |
| --- | --- |
| `dark` | The theme to paint with. |
| `system_dark`, `dark_override` | The phone's dark setting; the app's own choice (`None` follows the system). |
| `safe_area` | Edges covered by system bars and the keyboard, in dp. |
| `font_scale` | The user's text size, 0.5 to 3. |
| `foreground` | False while the app is in the background. Hide what should not stay on screen; stop motion. |
| `lifecycle` | `Active` (shown, taking input), `Inactive` (shown under a system dialog or in the recent-apps screen) or `Background` (not shown). |
| `locale` | The device's language and region as a checked tag (`Locale`: `tag()`, `language()`, `script()`, `region()`); `und` when the host gave none. |
| `system_accent` | The platform's accent colour for both themes (`Option<SystemAccent>`), `None` where the platform has none. |
| `power_saving` | True while battery saver is on or the device is a low-memory one: use less (lower animation rates). |
| `reduce_motion` | True while the user's "remove animations" setting is on (Android: animator duration scale 0; iPhone and Mac: Reduce Motion), or while the app set `reduce_motion_override` to `Some(true)`: show and hide at once. `reduce_motion_override` (`None` at start, follows the system) is the app's own switch and wins over the system. Read it untracked where an animation starts. |
| `focus` | The element with the keyboard focus, `None` for none. Writing it moves the focus. |
| `press` | The element of the latest press anywhere, to learn that the user acted elsewhere. |
| `scale` | Physical pixels per dp. |
| `window_size` | The window in dp (`WindowSize`: `width`, `height`); `width_class()` gives its Material 3 width class (section 4, "Aspect ratio and width classes"). |
| `color_emoji` | Whether emoji draw in colour (`None` until one is drawn). |
| `frame_stats`, `frame_report`, `show_frame_stats` | A debug statistics line and, when the app asked for it (`RendererConfig::with_frame_report`), the frame report: the frame's times and cost as numbers. Set `show_frame_stats` true to receive them. |

### Language, lifecycle and the system accent

`env.locale` holds the device's language as the host read it at start, so the root's build can pick its strings, and changes when the user changes the language. The framework ships no translations: the app maps the tag to its own strings. Compare the language subtag, not the whole tag, so "en-GB" and "en-US" both find English. The fallback fonts keep the order of the locale read at start until the next start.

```rust
fn greeting(cx: &BuildCx) -> impl Fn() -> String + 'static {
    let locale = cx.env().locale;
    move || {
        if locale.with(|l| l.language() == "de") {
            "Hallo".to_owned()
        } else {
            "Hello".to_owned()
        }
    }
}
```

`env.lifecycle` tells a shown app that cannot take input (`Inactive`: a system dialog over it, the recent-apps screen) from one in use (`Active`) and one not shown (`Background`). Pause what the user watches (a video, a countdown) on anything but `Active`. The background's safety steps (masking, wiping, dropping announcements and flings) run on `Background` whatever the app does; `Inactive` changes nothing on its own.

```rust
let env = cx.env();
// A countdown's ticker reads it and stops while it is false.
let watching = memo(move || env.lifecycle.get() == Lifecycle::Active);
```

`env.system_accent` is the platform's accent colour (on Android 12 and later, the wallpaper's accent), for an app that follows it. A look uses it only when the app passes it on:

```rust
use framebind_widgets::{DEFAULT_LOOK, set_look};

let env = cx.env();
effect(move || match env.system_accent.get() {
    Some(accent) => set_look(DEFAULT_LOOK.with_accent(accent.into())),
    None => set_look(DEFAULT_LOOK),
});
```

The host refuses an accent that is not opaque, so the look's contrast holds. The Android host sends all three (the accent from Android 12). The Apple and desktop hosts send none of them: there `locale` stays `und`, `lifecycle` follows only the foreground, and `system_accent` stays `None`.

### Files and folders

`app_folders()` gives the app's own folders as the host read them at start, before the root is built, so the root's build can load the app's files before the first screen. `device_info()` (OS name, version and level, maker, model) and `app_version()` (name and build number) work the same way. Each answers `None` when the host gave no value or refused it. The Android host sets all three. The Linux and Windows hosts set the folders of an app that has an app id (`desktop.id`), and neither of the other two. The Apple host sets none. Call them on the UI thread (the root's build, a handler, an effect), once, and keep the clone.

```rust
use framebind_core::app_folders;

fn root() -> impl View {
    // In the root's build: the folders are known before the first screen.
    let notes = app_folders().map(|folders| folders.no_backup().join("notes"));
    move |cx: &mut BuildCx| notes_screen(cx, notes)
}
```

- **`None` is not a new install.** The app may have files that this start cannot reach. Say to the user that nothing is kept, and do not greet them as a new one or make a new key for old data.
- **Which folder.** `no_backup()` for the app's own data: it is left out of the platform's automatic backup, where the platform has one (Android). `cache()` for what the app can make again: the system may delete it when space is short. `files()` is kept until the app is uninstalled and is part of a platform backup when the app allows backups (an Android app built with the Gradle plugin must set `allowBackup="false"`).
- **Where they are on Linux and Windows.** The host makes them at start. When it cannot, when it refuses one, or when the app has no app id, `app_folders()` is `None` and the log says `limit=folders`. An app built by cargo alone has no app id, unless its config names one with `with_window_identity`: use `framebind run`.

  | | `files()` | `no_backup()` | `cache()` |
  | --- | --- | --- | --- |
  | Linux | `$XDG_DATA_HOME/<app id>/files` (`~/.local/share`) | `$XDG_STATE_HOME/<app id>` (`~/.local/state`) | `$XDG_CACHE_HOME/<app id>` (`~/.cache`) |
  | Windows | `%LOCALAPPDATA%\<app id>\files` | `%LOCALAPPDATA%\<app id>\no_backup` | `%LOCALAPPDATA%\<app id>\cache` |

  - On neither system is there a folder that every backup leaves out, `no_backup()` included.
  - On Linux a variable that holds no absolute path is not used. A new folder is for its owner only (mode 0700). An app folder that is a symbolic link, another user's, or one that everyone can write is refused; a link above it is followed. The three have to be apart: two in one place, or one inside another, are refused, since emptying the cache would take the files too.
  - On Linux a program that runs as root (`sudo`) gets folders only where everything above them is root's. With a user's `HOME` it gets none, and leaves nothing in that home.
  - On Windows the folder has the app id in lower case, with a `_` in front when its first part is a device's name (`com1.example.app`), and it does not go to the user's other PCs. It gets the access list it inherits.
  - **Whoever starts the program chooses the folders:** on Linux through these variables, on Windows through the program's variable `USERPROFILE`, which Windows itself follows when it names the local app data. Started with another one, the app finds none of its files there and begins anew.
- **Relative paths only.** The host reads the folders at every start, since the platform may move them (Android moves them with an app moved to adopted storage). Keep a path relative to a folder, and join it to the folder read at this start; never store an absolute path.
- **`std::fs` does the rest.** Read and write from a worker thread: `AppFolders` is `Send`, so `spawn` takes a clone. Write a new file under a temporary name and rename it over the old one, so a crash leaves the old file whole.
- **Every file is plaintext at rest.** The framework does not encrypt files: a file under any of the three folders is protected by the platform's own storage encryption only, and is readable by a backup where the app allows backups and by anyone with root on the device. Never write a key, a token or a secret to a file: keep it with the [secure store plugin](#secrets), whose table says what each platform protects, or encrypt it first with a key kept there.

### Settings

The crate `framebind-settings` keeps switches, numbers and short texts in one file (add it to the app's `Cargo.toml` beside `framebind-widgets`). **Never put a password, a key, a token or any other secret in it:** the file is plain. [Secrets](#secrets) says where they go.

```rust
use framebind_settings::{Settings, SettingsError};

fn root() -> impl View {
    // In the root's build: the first screen already has the user's choice.
    let settings = match Settings::open("app") {
        // The file is damaged: start again. It stays as it is until the first save.
        Err(SettingsError::Corrupt) => Settings::open_empty("app"),
        opened => opened,
    }
    .ok();
    let sounds = signal(settings.as_ref().and_then(|s| s.bool("sounds")).unwrap_or(true));
    // With no settings the switch works and nothing is kept: say so before the user relies on it.
    let kept = signal(settings.is_some());
    column((
        button("Sounds").on_tap(move || {
            let on = !sounds.get_untracked();
            sounds.set(on);
            // Refused only for a bad key or when the settings are full.
            let set = settings.as_ref().is_some_and(|s| s.set_bool("sounds", on).is_ok());
            kept.set(set);
        }),
        text(move || {
            let note = if kept.get() { "" } else { "Your choices are not saved on this device." };
            note.to_owned()
        }),
    ))
}
```

- **Where it works.** The file is `framebind-settings/<name>.settings` in the `no_backup()` folder. Where the host gives no folders (Apple's systems, and a Linux or Windows app with no app id), `open` answers `NoFolders`; `Settings::open_in(folder, name)` takes a folder of your own. On an iPhone make that folder first: a save makes none there and fails with `Io` ([why](apple-signing-and-distribution.md#the-privacy-manifest)).
- **When it is saved.** A change is there at once and the thread `framebind-settings` writes the file. A save that fails is tried twice more. A change made while the app closes can be lost, and no call prevents that. For a change that must not be lost, call `settings.flush()` in a `spawn` job when it is made. Never flush on the UI thread: it waits for the disk. Settings from `open` panic there in a debug build; settings from `open_in` cannot know the UI thread and only hold the app up. Set a slider's value when the drag ends, not at each step.
- **A refused file stays on disk** until the first save after `open_empty`. An `UnknownVersion` file was written by a newer version of the app, so replace it only when the user may lose what is in it.
- **One state for each file.** Clones and every other open of the same file in the process share it, on any thread. `open_empty` on settings that are open clears them. Between two processes the last save wins.
- **Settings are no signal.** Keep what a view follows in a signal, as above.
- **Limits:** 512 settings, keys of 64 bytes (`a-z0-9._-`), texts of 4,096 bytes, a file of 64 KiB.

### Secrets

The plugin `framebind-plugin-secure-store` keeps small secrets, a token or an encrypted key, by name in the system's own store. What that store protects differs a lot between the systems, so the app says what it accepts.

#### Add it

`framebind add framebind-plugin-secure-store` adds the Rust half to the views crate. It then prints what is left to do, and writes none of it:

- **Android:** the dependency line for `build.gradle.kts`, two lines for `framebind-app.properties`, and `SecureStorePlugin()` for the `plugins` list. No permission is needed.
- **iPhone and Mac:** run `framebind add framebind-plugin-secure-store-apple`, and put the `.platform_half(..)` line that it prints into the `app!` line of `crates/notes-apple`. A Mac app also needs [a signature with a profile](#sign-a-mac-app-for-the-store).
- **Linux and Windows:** run `framebind add framebind-plugin-secure-store-desktop`, and put its line into the `app!` line of `crates/notes-desktop`. Replace the id in it with the value of `desktop.id`. Nothing compares the two, and under another id the app finds none of its secrets.

On a system with no half registered every call answers `Unavailable`.

#### Read a token at the start

```rust
use framebind_core::plugin::CancelToken;
use framebind_core::{Signal, View, after, signal, spawn};
use framebind_plugin_secure_store::{Secret, SecureStore, SecureStoreError};
use framebind_widgets::text;

const TOKEN: &str = "refresh-token";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Start { Waiting, SignedIn, SignIn, TryLater, UpdateApp }

/// Only for a token that the server can take back: on Linux and Windows other programs can read it.
fn token_store() -> SecureStore {
    if cfg!(any(target_os = "linux", target_os = "windows")) {
        SecureStore::any_strength()
    } else {
        SecureStore::app_only()
    }
}

pub fn app() -> impl View {
    let store = token_store();
    let start = signal(Start::Waiting);
    // At the first frame: while the root is built nothing can answer.
    after(0, move || read_token(store, start));
    text(move || {
        let line = match start.get() {
            Start::Waiting => "Opening…",
            Start::SignedIn => "Signed in",
            Start::SignIn => "Sign in",
            Start::TryLater => "The secure store does not answer. Try again, or sign in.",
            Start::UpdateApp => "Update the app to use what is stored.",
        };
        line.to_owned()
    })
}

fn read_token(store: SecureStore, start: Signal<Start>) {
    let is_queued = spawn(
        move || next_step(store.get(TOKEN, &CancelToken::new())),
        move |next| start.set(next),
    );
    if !is_queued {
        start.set(Start::TryLater);
    }
}

/// On a worker thread, so the secret never comes to the UI thread.
fn next_step(found: Result<Option<Secret>, SecureStoreError>) -> Start {
    match found {
        // Check its form as any input's, then hand `token.expose()` to the code that talks to the
        // server. `token` wipes itself when it drops.
        Ok(Some(token)) if token.expose().len() == 32 => Start::SignedIn,
        Ok(_) => Start::SignIn,
        Err(SecureStoreError::TooWeak | SecureStoreError::KeyLost | SecureStoreError::Corrupt) => {
            Start::SignIn
        }
        Err(SecureStoreError::UnknownVersion) => Start::UpdateApp,
        Err(_) => Start::TryLater,
    }
}
```

- **Make the store on the UI thread, and call it on a worker thread.** A clone goes to each worker. In a debug build a call on the UI thread panics. Each call waits 10 seconds at most, `unlock` alone without an end.
- **After a sign-in** `store.put(TOKEN, &bytes, &cancel)` keeps the new token. **At sign-out** `store.clear(&cancel)` deletes every secret of the app. When it fails, call it again, at the next start at the latest.
- **`Locked` on Linux** is usual at a start. Offer a button that runs `store.unlock(&cancel)` on a worker thread: it asks the user and waits for them. When it answers `Refused`, go on without the secret. KeePassXC can ask at a `put` and a `delete` too. On the other systems `unlock` shows no window; try again when the user is back.
- **Names** have 1 to 64 bytes of `a-z0-9._-` and do not start with a dot. They are not encrypted, so a name holds no address and no account. A secret has at most 16 KiB, and an app keeps at most 256. For more data, encrypt it yourself, keep it in a file and keep the key here.

#### Which strength to ask for

| | Stores where | Use it for |
| --- | --- | --- |
| `SecureStore::app_only()` | no other program of the user can read it: Android, the iPhone, a signed Mac app | a key, a token. **Start here** |
| `SecureStore::any_strength()` | every system with a store | a token that the server can take back, when you accept that other programs can read it on Linux and Windows |
| `.in_hardware()` on either | hardware holds the key | a secret that a copy of the disk must not give away. It keeps no program out |

A system that gives less refuses the `put` and the `get` (`TooWeak`, `NoHardware`), and stores nothing. No call falls back to a weaker way by itself.

#### What each system protects

| | Android | iPhone | Mac, signed with a profile | Linux | Windows |
| --- | --- | --- | --- | --- | --- |
| Where a secret is | a file of the app, encrypted with a key in the Keystore | the Keychain | the data protection keychain | the user's keyring: GNOME Keyring, KWallet, KeePassXC | a file of the app that Windows encrypts for the signed-in user |
| Another program of the user reads it | no | no | no | **yes, while the keyring is open** | **yes** |
| `app_only()` | stores | stores | stores | `TooWeak` | `TooWeak` |
| `in_hardware()` | stores where the phone's hardware holds the key, else `NoHardware` | stores | stores | `NoHardware` | `NoHardware` |
| After an uninstall | gone | erased at the first call of the next install | stays | stays | stays |

Windows has no protection with the PC's security chip: `in_hardware()` answers `NoHardware` on every PC. A Mac app without a profile gets `NotSigned` from every call, and a Linux session without a keyring `Unavailable`. No system protects a secret from an administrator or from code inside the app. In the iOS simulator `app_only()` works and protects nothing.

#### Three rules

1. **`Ok(None)` while the app has data that needs the secret means that the secret is lost.** It is not a first start. Ask for the password, and make no new key for the old data.
2. **Do not overwrite a secret that has no other copy,** not after `None` and not after `KeyLost` or `Corrupt`. It can become readable again, for example once an old Windows password is set again. No error deletes anything; a `put` does.
3. **What `get` returns on Linux and Windows is input from outside.** Another program can have put it there. Check its length and form. Check a key against data of the account before you encrypt with it. With no data to check it against, make a new one. Take no server's address from the store, and show which account a token signed in.

The crate's docs have a whole example of a key that is checked so, and what to do with each error: `cargo doc --open -p framebind-plugin-secure-store`.

#### A vault on Linux and Windows

**A vault keeps no key there that opens it by itself.** Any program that the user runs could read it. Keep the key only encrypted under the user's password or PIN, or keep nothing and ask at each start, which is what `app_only()` leads to.

An uninstall leaves the secrets, and a backup can hold them after a `clear`. So offer "Delete my data", which calls `clear`, and have the server take the token back at sign-out.

#### When a secret is gone

| System | What happened | The app gets |
| --- | --- | --- |
| iPhone, Mac | The app's data came to another device from a backup. The secrets do not come along | `None` |
| iPhone | The file `secure-store-installed` in Application Support is missing, because the app emptied that folder or the phone was restored without it. The next call takes this for a new install and erases the secrets | `None` |
| iPhone, Mac | A later version of the app no longer has the keychain group that was its first | `None` |
| Android | The phone can no longer use the key. `clear` gives up every secret and lets the next `put` make a new key | `Unavailable` until then |
| Windows | An administrator set a new password for the account | `KeyLost`, until the old password is set again |
| Windows | Windows signed in with a temporary profile, or the program was started with another `USERPROFILE` | `None` |
| Linux | Another keyring program answers, or the KeePassXC database is not open | `None` |
| Mac, Linux, Windows | The app has another id | `None` |

**KeePassXC refuses some values.** A secret that holds one of its references, such as `{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}`, is `Refused`, and the old one stays. If your secrets are free text, encode them first, in Base64 for example. GNOME Keyring and KWallet take every value.

#### Sign a Mac app for the store

The store uses only the keychain that macOS opens to apps with a provisioning profile. `framebind run mac` and `framebind build mac` add none, with or without `--sign`. So sign the built app again:

1. In your Apple Developer account make a Mac provisioning profile for `apple.id`.
2. Copy it to `Contents/embedded.provisionprofile` in the app.
3. Write an entitlements file with `com.apple.application-identifier` (`<team>.<apple.id>`) and `com.apple.developer.team-identifier` (`<team>`), and `keychain-access-groups` if the app has groups.
4. Sign with the hardened runtime, and read back what the app carries:

   ```sh
   codesign --force --options runtime --entitlements notes.entitlements --sign "<identity>" <app>
   codesign -d --entitlements - <app>
   ```

macOS ends an app at its start when the profile does not allow its entitlements. Without the hardened runtime another program can run its code inside the app and read the secrets.

#### What ran, and what did not

- **Android:** the Kotlin half passed its test app on two virtual phones and a Pixel 8. Not tried: a locked phone and a changed screen lock.
- **iPhone and Mac:** the half ran in the iOS simulator. In an unsigned Mac app each call was `NotSigned`. **It never ran on an iPhone or in a Mac app with a profile, so the signing steps above are untried.**
- **Linux:** put, get and delete ran with GNOME Keyring 48.0, KWallet 6.13.0 and KeePassXC 2.7.10. Nobody has answered a keyring's window, so `unlock` with a person is untried.
- **Windows:** the tests passed on Windows Server 2022 and 2025 and Windows 11 on Arm. Not tried: Windows 10, Windows 11 on an Intel or AMD PC, a company's domain, a Microsoft account.

More on each system: the READMEs of the [Apple half](../../plugins/secure-store/apple/README.md) and of the [Linux and Windows half](../../plugins/secure-store/desktop/README.md), and [the security page](../security.md#the-secure-store).

### Notifications

The plugin `framebind-plugin-notifications` shows, replaces, removes and schedules local notifications, and tells the app which one was tapped. It has no push messages from a server.

#### Add it

`framebind add framebind-plugin-notifications` adds the Rust half to the views crate. It then prints what is left to do, and writes none of it:

- **Android:** the dependency line for `build.gradle.kts`, two lines for `framebind-app.properties` with the key `permission.android.permission.POST_NOTIFICATIONS = true`, and `NotificationsPlugin()` for the `plugins` list. The small icon is a ring around a dot until the app [names its own](../../plugins/notifications/rust/README.md#registering-the-plugin-in-an-android-app).
- **iPhone and Mac:** run `framebind add framebind-plugin-notifications-apple`, and put the `.platform_half(..)` line that it prints into the `app!` line of `crates/notes-apple`.
- **Linux and Windows:** run `framebind add framebind-plugin-notifications-desktop`, and put its line into the `app!` line of `crates/notes-desktop`. Each system needs [a little more](#what-the-app-installs-on-linux-and-windows).

On a system with no half registered every call answers `Unavailable`.

#### Ask, show, listen, clear

```rust
use framebind_core::{View, signal};
use framebind_plugin_notifications::{
    Notification, NotificationId, PermissionState, Place, clear, on_tap, request_access, show,
};
use framebind_widgets::{button, column, text};

const SYNC_DONE: NotificationId = NotificationId::new(0); // 0 to 23
const INBOX: Place = Place::new(1); // a number the app gives a meaning

pub fn app() -> impl View {
    let line = signal("Locked");
    // This app starts locked: what an earlier run left goes first.
    clear(|_| {});
    on_tap(move |tap| {
        if tap.place == INBOX {
            line.set("Unlock to open the inbox"); // a tap opens no lock
        }
    });
    column((
        text(move || line.get().to_owned()),
        button("Tell me when a sync is done").on_tap(move || {
            request_access(move |answer| {
                line.set(match answer {
                    Ok(PermissionState::Granted) => "You are told after each sync",
                    Ok(PermissionState::Blocked) => "Turn notifications on in the settings",
                    _ => "No notifications",
                });
            });
        }),
        button("Sync").on_tap(move || {
            show(SYNC_DONE, Notification::fixed("Sync finished").place(INBOX), move |result| {
                if result.is_err() {
                    line.set("The system did not take the notification");
                }
            });
        }),
        button("Lock").on_tap(move || {
            line.set("Locked");
            clear(|_| {});
        }),
    ))
}
```

- **Ask from a tap of the user's,** on a screen that says what for. On Android 13 and later, the iPhone and the Mac nothing shows before the user allowed it, and the plugin does not ask by itself.
- **Call `on_tap` once, in the root view.** It hears the tap that started the app too. A tap is a wish to go somewhere and no proof: on Linux and Windows any program of the user can make one.
- **A `show` of the same id replaces the old notification.** There are 24 ids. `on_result` comes over a second after the post, so nothing on screen waits for it.
- **`schedule(id, after_ms, notification, ..)`** hands a notification to the system for later, 30 days ahead at most. It can come late: on Android up to three quarters of its delay, an hour at most from Android 12 on, and later while the phone idles.

#### What works where

| | Android | iPhone | Mac | Linux | Windows |
| --- | --- | --- | --- | --- | --- |
| The user has to allow it first | from Android 13 | yes | yes | no | no |
| `LockScreen::Hidden` keeps it off a locked screen | yes, with a secure lock | **no: title** | **no: title** | **no: title** | **no: title** |
| `schedule` while the app is closed | yes; a restart of the phone drops it | yes | yes | no: `NotOnThisSystem` | yes |
| `on_tap` says which one | yes | yes; a tap that starts the app may tell nothing | yes | with a `.service` file and `xdg-desktop-portal` 1.19.4 or later | yes |
| `show` says that the user turned them off | yes | yes | yes | no | yes |
| `open_settings` opens a page | yes | yes | no | no | yes |

`abilities(..)` answers most of this as the app runs, so a screen can leave out what the system cannot do.

#### What a vault puts in one

**Everything in a notification leaves the app.** It can be read on a locked screen, by apps with notification access, in the system's history, on a paired watch. GNOME writes the title and the text to the disk until the notification is removed, and you should count on the same on Windows.

- **Use `Notification::fixed`,** with a sentence of the app's own: "Sync finished", "A device asks for access". It takes no `String`. The time of it alone can tell something.
- **`Notification::with_user_text`** is the way for the user's words, a reminder's title for example. A vault puts no title, name or value of an entry there.
- **A `Place` stands for a screen,** never for a record. The app finds the record itself after its lock.
- **Leave `LockScreen::Hidden`,** the default. Only Android can keep a notification off the locked screen. Elsewhere `Hidden` posts the title and leaves the text out, on the unlocked screen too. So a title that must not show on a locked screen does not go in a notification. `Shown` and `ShownUnlessUserHidesContent` add the text.

#### At lock, at sign-out and at the start

```rust
fn take_everything_away() {
    framebind_plugin_notifications::clear(|_| {});
    framebind_plugin_live_update::end_all(); // in an app that has live updates
}
```

`clear` removes every notification of this plugin, shown, scheduled and waiting, from earlier runs too. It does not touch the Live Updates plugin's, and `end_all` does not touch these: an app with both calls both.

**An app that starts locked calls them at its start as well.** A new run removes nothing by itself, and a crash or a kill can have left something. After an error there is nothing to do: the plugin tries again while the app runs.

What `clear` does not reach: a copy in the system's history or on a watch, and on Linux what the app posted under another app id. An app for the Mac that is signed ad hoc does not reach what an older build of it posted.

#### An Apple app with its own delegate

The notification center of an Apple app has one delegate. The plugin sets its own when the app has none. When your code sets one, for its own notifications or for push messages, yours stays, and then:

- no tap reaches `on_tap`, and `abilities` says so;
- your delegate decides whether the plugin's notifications show while the app is in front. Their identifiers start with `dev.framebind.notifications.`.

Apple keeps 64 scheduled notifications of an app, yours and the plugin's together, and drops the oldest without a word.

#### What the app installs on Linux and Windows

**Linux: two files.** GNOME shows nothing of an app that has no `.desktop` file, and `show` answers `Ok` all the same. An app that uses `on_tap` also installs `<app id>.service`, by which the session bus starts it for a tap. [Section 1.8](#18-an-app-on-linux-the-desktop-file) shows both. `framebind build linux` writes both, the second in a release only with `--exec`. Without the second no tap is told.

**Windows: an app id, and two registry keys.** The app has an id when `desktop.id` is set and has at most 128 characters. Without one every post is `Unavailable`. The first notification writes two keys below `HKEY_CURRENT_USER\Software\Classes`: `AppUserModelId\<app id>` with the app's name, and `CLSID\{..}` with the program's path, by which Windows starts the app for a click. They hold no text of a notification.

A program that is deleted by hand leaves both behind. Your uninstaller runs the app once with a word of your own, and the app calls `forget_registration`, which removes the keys and the notifications:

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

#### Limits

A title has at most 96 bytes, a text 192. An app has at most 8 channels (`NotificationChannel`, which on Android the user can turn off one by one). One `show` goes out every 1.25 seconds, and at most 8 wait; the next one answers `Busy`. There are no pictures, buttons or answers in a notification.

#### What ran, and what did not

- **Android:** the Kotlin half passed its test app on virtual phones with Android 11, 14, 16 and 17, without the Rust half. Nobody has looked at it on a phone or at a locked screen.
- **Mac:** a person saw notifications come, change and go. A test app checked the system's lists. Nobody has looked at a tap, a locked screen or the settings.
- **iPhone:** a test app ran in the simulator. **Never on a real iPhone.**
- **Linux:** the half ran in its tests, over a portal of the tests' own. **No app has shown a notification on a real desktop with it.**
- **Windows:** a small app posted one on Windows Server 2022 and 2025 and Windows 11 on Arm, and a click made by a program reached it. A person has seen one on a Windows 10 PC. **Nobody has reported a click with a mouse or a locked screen.** The window did not come to the front each time.

More on each system: the READMEs of the [Rust half](../../plugins/notifications/rust/README.md), the [Apple half](../../plugins/notifications/apple/README.md) and the [Linux and Windows half](../../plugins/notifications/desktop/README.md).

## 14. Custom drawing

`cx.canvas(style, paint)` makes an element that draws itself with a `Painter` (`fill_rect`, `stroke_rect`, `line`, `polyline`, `shadow`, `text`, `measure_text`, `icon`, `with_clip`). Coordinates are dp from the element's top-left; `p.size()` is its size. A bar `level` full:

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

The paint callback may only read signals (never create or set one), repaints when what it read changes, and must not allocate on a steady repaint (no `format!` there). The canvas rules and a full worked example (with text, an icon and accessibility) are in the contract's [custom-drawn widget section](../component-contract.md#how-to-write-a-custom-drawn-widget). To write a reusable widget, follow the contract's [How to write a widget](../component-contract.md#how-to-write-a-widget).

## 15. Accessibility in screens

The widgets label themselves. What a screen adds:

- A line that changes on its own and matters (a result, a count) gets `Semantics { role: Role::Label, value: Some(text), live: LiveRegion::Polite, .. }` on its element, so screen readers announce it. A `text` does this itself: `text(..).live(LiveRegion::Polite)`, and `.name("Connectivity")` to have it read as "name, value" (the plugin cards in `crates/framebind-gallery/src/plugins/`). Use `LiveRegion::Off` for something that changes every second.
- Something tappable that you built yourself needs `on_tap` (it then also takes the keyboard focus and Enter) and `Semantics { role: Role::Button, label: Some(..), .. }`.
- Hide decoration with `Semantics { hidden: true, ..Semantics::default() }`.
- A card or a row a screen reader reads as one thing (a title over a subtitle, an icon and its count) takes `cx.set_merge_semantics(e, true)`: `e` becomes one node named by its texts in reading order, "Title, Subtitle", with no hidden copies to keep in step. A label you bind on `e` wins. What a user acts on inside it (a button, a field, a slider) keeps its own node below `e` and its text out of `e`'s name, and so do a sensitive text and a set such as a radio group. With `on_tap` on `e` it is one button named by what it holds, as Compose's clickable row.
- A control of your own takes the role of the standard control it acts as, so a screen reader names its kind and state: `Role::Checkbox` with `toggled` (and `mixed: true` for a box over a set of which only some are checked); `Role::RadioGroup` with `set_size`, around `Role::Radio`s with `toggled` (the chosen one) and `position`; `Role::Slider` with `range: Some(RangeValue::new(value, min, max).with_step(step))` and the spoken `value`; `Role::TabList` around `Role::Tab`s with `selected`; `Role::Menu` around `Role::MenuItem`s; `Role::ListBox` around `Role::ListBoxOption`s with `selected`. The [core reference](../reference/framebind-core.md#role) lists each role's states. On Android, the patched adapter keeps a slider's range beside its `value` and gives the `value` as the state description; it reports a `mixed` box as partly checked, and the Apple mapping gives it the value of a mixed checkbox; a `Tab` gets the role description "Tab". The core reference's `range` and `mixed` rows say how, per API level.
- A control a user raises or lowers (a slider, a stepper, a rating) takes `cx.on_adjust(e, f)` beside its `Role::Slider` and `range`. `f` gets an `Adjust`: `Increment` and `Decrement` from a screen reader's swipe up and down (on Android, its scroll forward and back) and from Right, Up, Left and Down while the control has the focus, and `Set(v)` from a screen reader's set value (clamped into the range), Home, End, Page Up and Page Down (a tenth of the range). The control takes the keyboard focus. How far a step goes is yours; keep `range` and `value` following the value, since the keys and the clamp read them. A key claim (`cx.on_key`) on the control or around it is asked before these keys.
- Gestures that screen readers cannot do (a drag, a long press) need an alternative: `cx.on_activate(e, f)` runs `f` on a screen reader's click and on Enter (see `crates/framebind-gallery/src/gestures.rs`).

A live line built from a text: semantics on the box, the text inside hidden so it is read once.

```rust
/// A count that changes on its own. A screen reader reads it once, as a label, and announces
/// each change.
fn count_line(count: Signal<u32>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        let line = text(move || count.get().to_string())
            .style(TypeRole::Title)
            .build(cx);
        cx.set_children(e, &[line]);
        cx.bind_semantics(e, move || Semantics {
            role: Role::Label,
            value: Some(format!("{} notes", count.get())),
            live: LiveRegion::Polite,
            ..Semantics::default()
        });
        // The box is read; the text inside it is not read a second time.
        cx.bind_semantics(line, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}
```

A tappable row that is not a button: `on_tap` (which also gives it the keyboard focus and Enter), `on_press_change` and `bind_visual` for the pressed look, and a `Role::Button` with a label.

```rust
/// A row that opens a note: its background follows the press, and a screen reader reads it
/// as a button named by its title.
fn note_row(title: &'static str, opened: Signal<Option<&'static str>>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let source = theme_source(cx);
        let pressed = signal(false);
        let e = cx.element();
        let line = text(title).max_lines(1).build(cx);
        cx.set_children(e, &[line]);
        cx.bind_layout(e, || LayoutStyle {
            padding: Edges::all(SPACE.l),
            // The touch target, also at the smallest font scale.
            min_height: Dimension::Dp(MIN_TOUCH_DP),
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || {
            let c = source.get().colors;
            Visual::default().background(if pressed.get() {
                c.surface_pressed
            } else {
                c.surface
            })
        });
        cx.on_press_change(e, move |down| pressed.set(down));
        cx.on_tap(e, move || opened.set(Some(title)));
        cx.bind_semantics(e, move || Semantics {
            role: Role::Button,
            label: Some(title.to_owned()),
            ..Semantics::default()
        });
        cx.bind_semantics(line, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}
```

Both were compiled on 2026-11-23. On 2026-11-24 the text was renamed by name, not compiled again: `Live` became `LiveRegion`, `Dimension::Px` became `Dimension::Dp`, `left` and `right` became `start` and `end`, and the binding methods became the `bind_*` and `on_*` forms. The imports as they read now are `BuildCx`, `Dimension`, `Edges`, `ElementId`, `LayoutStyle`, `LiveRegion`, `Role`, `Semantics`, `Signal`, `View`, `Visual` and `signal` from `framebind_core`, and `MIN_TOUCH_DP` (named `MIN_TOUCH` on 2026-11-23), `SPACE`, `TypeRole`, `text` and `theme` from `framebind_widgets`; `theme` is now `default_theme`, and the snippets read `theme_source(cx)` in its place.

An adjustable control: a rating of 0 to 5 stars, one step a star, read as "3 of 5 stars".

```rust
/// A star rating: a screen reader's swipe and the arrows move it a star, Home and End to the
/// ends, and its set value lands on the nearest star.
fn rating(stars: Signal<u8>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            width: Dimension::Dp(200.0),
            min_height: Dimension::Dp(MIN_TOUCH_DP),
            ..LayoutStyle::default()
        });
        cx.on_adjust(e, move |adjust| {
            stars.update(|n| {
                *n = match adjust {
                    Adjust::Increment => (*n + 1).min(5),
                    Adjust::Decrement => n.saturating_sub(1),
                    // Core clamps `v` into 0 to 5. Rounded away from the value it had,
                    // so a page step (half a star) moves at least one star.
                    Adjust::Set(v) if v < f32::from(*n) => v.floor() as u8,
                    Adjust::Set(v) => (v.ceil() as u8).min(5),
                    _ => *n,
                }
            });
        });
        cx.bind_semantics(e, move || Semantics {
            role: Role::Slider,
            label: Some("Rating".to_owned()),
            value: Some(format!("{} of 5 stars", stars.get())),
            range: Some(RangeValue::new(f32::from(stars.get()), 0.0, 5.0).with_step(1.0)),
            ..Semantics::default()
        });
        e
    }
}
```

It was compiled on 2026-12-14, with `Adjust`, `BuildCx`, `Dimension`, `ElementId`, `LayoutStyle`, `RangeValue`, `Role`, `Semantics`, `Signal` and `View` from `framebind_core` and `MIN_TOUCH_DP` from `framebind_widgets`.

## 16. A complete small app

A sign-in screen with two fields, a button that turns into a spinner while the check runs, and an error message on the email field; then a list screen of 2,000 notes with a Sign out button. The check is a stand-in timer: replace it with a plugin call (section 11). The version before milestone 2.5 part E was compiled and driven in a test (typing, Enter, the pending state, the push, the list). With its part E lines (`FocusHandle`, `.error`, `.enabled`) and part K's root (`.safe_area()`, and a navigator root that receives its handle) the whole example was compiled on 2026-11-19 in a scratch test (`cargo test` and `cargo clippy -- -D warnings`: no error, no warning); it was not driven in a test since.

```rust
use framebind_core::{
    Align, BuildCx, EditBuffer, ElementId, EnterAction, FocusHandle, InputKind, Memo, Signal,
    View, after, memo, signal,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, Navigator, SPACE, TypeRole, button, card, column, divider,
    navigator, row, secret_field, spinner, text, text_field, virtual_list,
};

/// Each list row's height, in dp.
const ROW: f32 = 56.0;

/// The app's root: a screen stack inside the safe area, on the theme's background.
pub fn app() -> impl View {
    // The root screen gets the navigator's own handle.
    let (_, screens) = navigator(sign_in);
    column((screens,))
        .grow(1.0)
        .safe_area()
        .background(ColorRole::Background)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    Idle,
    Checking,
    Failed(&'static str),
}

/// Runs in the screen's own scope: its signals go when it is popped.
fn sign_in(nav: Navigator) -> impl View {
    let email = signal(EditBuffer::new(""));
    let password = signal(EditBuffer::new_secret());
    let status = signal(Status::Idle);
    let email_handle = FocusHandle::new();
    let password_handle = FocusHandle::new();
    // The fields take no input while the check runs; Sign in also waits for both fields.
    let idle = memo(move || status.get() != Status::Checking);
    let ready = memo(move || {
        idle.get()
            && email.with(|b| !b.text().is_empty())
            && password.with(|b| !b.text().is_empty())
    });
    let submit = move || {
        if !ready.get_untracked() {
            return;
        }
        if !email.with(|b| b.text().contains('@')) {
            // The field shows and announces it, and the focus goes back to it.
            status.set(Status::Failed("Enter an email address."));
            email_handle.focus();
            return;
        }
        status.set(Status::Checking);
        // A stand-in for the real check (a plugin call; see section 11).
        after(800, move || {
            password.update(|b| b.set_text("")); // wiped: the buffer is secret
            status.set(Status::Idle);
            nav.push(move || notes(nav));
        });
    };
    move |cx: &mut BuildCx| -> ElementId {
        let email_field = text_field(email)
            .placeholder("Email")
            .kind(InputKind::Email)
            .enabled(idle)
            .focus_handle(&email_handle)
            .error(move || match status.get() {
                Status::Failed(message) => Some(message.to_owned()),
                _ => None,
            })
            .on_enter(EnterAction::Next, move || password_handle.focus());
        let password_field = secret_field(password)
            .placeholder("Password")
            .enabled(idle)
            .focus_handle(&password_handle)
            .on_enter(EnterAction::Go, submit);
        column((card((
            text(|| "Sign in".to_owned()).style(TypeRole::Title),
            email_field,
            password_field,
            submit_row(status, ready, submit),
        ))
        .gap(SPACE.s),))
        .padding(SPACE.l)
        .grow(1.0)
        .build(cx)
    }
}

/// The Sign in button (enabled while `ready`), or a spinner while the check runs.
fn submit_row(
    status: Signal<Status>,
    ready: Memo<bool>,
    submit: impl FnMut() + Copy + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let checking = memo(move || status.get() == Status::Checking);
        let e = cx.element();
        cx.bind_children(e, move |cx| {
            let shown = if checking.get() {
                row((
                    spinner().label(|| "Signing in".to_owned()),
                    text(|| "Signing in…".to_owned()),
                ))
                .align(Align::Center)
                .gap(SPACE.s)
                .build(cx)
            } else {
                button(|| "Sign in".to_owned())
                    .enabled(ready)
                    .on_tap(submit)
                    .build(cx)
            };
            vec![shown]
        });
        e
    }
}

/// A list of 2,000 notes; only the rows on screen are built.
fn notes(nav: Navigator) -> impl View {
    let items: Signal<Vec<String>> = signal((1..=2_000).map(|i| format!("Note {i}")).collect());
    let top_bar = row((
        button(|| "Sign out".to_owned())
            .variant(ButtonVariant::Tonal)
            .on_tap(move || {
                nav.pop();
            }),
        text(|| "Notes".to_owned()).style(TypeRole::Headline),
    ))
    .align(Align::Center)
    .gap(SPACE.m)
    .padding_xy(SPACE.l, SPACE.s);
    let list = virtual_list(
        move || items.with(Vec::len),
        ROW,
        move |i| {
            column((
                text(move || items.with(|v| v.get(i).cloned().unwrap_or_default()))
                    .max_lines(1),
                divider(),
            ))
            .gap(SPACE.m)
            .padding_xy(SPACE.l, SPACE.m)
        },
    );
    column((top_bar, list)).grow(1.0)
}
```

Points worth noticing:

- `submit` captures only `Copy` values (signals, memos, focus handles and the `Navigator`), so the same closure serves the button and the keyboard's Go key. It checks `ready` itself, because the Go key is not the button.
- `bind_children` rebuilds its children whenever what it reads changes; reading the `memo` instead of `status` limits that to the switch between button and spinner.
- `idle` and `ready` are memos: the fields and the button follow them with no effect and no rebuild. `ready` reads only whether each buffer is empty, so nothing of the password leaves it.
- The error is the email field's own `.error(..)`. It shows under the field only while there is one (the field then takes room for it, so the rows below move down), screen readers get it as the field's error, and the field announces it once, so the screen calls no `announce` of its own. `email_handle.focus()` sends the focus back to the field at fault.
- The secret buffer is cleared once used; nothing copies the password out of it.
- The second screen's 2,000 strings belong to its scope and are freed when Sign out pops it.

To test it, see [testing.md](testing.md): build it with `App::new(painter, app)`, press `Key::Tab` and type with `Key::Char`, draw frames until idle, and read `App::accessibility_tree()`.

## 17. Do and don't

| Do | Don't |
| --- | --- |
| Read signals inside the closures you give to widgets and bindings. | Read a value once at build time and expect it to change. |
| Make the signals a binding reads in the view's build or above. | Make them in a handler or an effect run: that scope is disposed at the next call. |
| Use theme roles, `SPACE` and `RADIUS`; resolve colours inside a binding that reads `Env::dark`. | Write `Rgba(..)` or bare dp numbers in screens. |
| Give the root `.safe_area()`, once. | Put content under the status bar or the keyboard. |
| Give a screen's root `.grow(1.0)`; use `.fit()` or `.extent(dp)` for a scroll view inside a scroll view. | Nest a scroll view or a virtual list in a scroll view without a length: it gets 0. |
| Use `virtual_list` for long data, keyed by item id when items move. | Put thousands of rows in a column in a scroll view. |
| Build a dialog in the screen's root column. | Build a dialog inside a scroll view. |
| Give each screen that shows snackbars its own `snackbar_host`; show one after a dialog closes. | Show a snackbar while a dialog is open. |
| Make plugin calls and listeners in a build, or a call per tap that you cancel first. | Call a plugin's `on_*` listener in a handler that runs on every tap. |
| Keep a step animation's phase in a `Cell` and let its ticker sleep. | Write a signal every frame, or ask for frames when nothing changes. |
| Use `try_set` and `try_get` in timer callbacks that may outlive their signals. | Call `set` on a signal whose scope may be gone (it panics). |
| Read a secret inside `with` and pass it on at once; clear the buffer after use. | Log a secret, show it in an error, or keep it in a `String`. |
| Build `LayoutStyle`, `Semantics` and `Edges` with `..Default::default()`. | List every field: new ones get added. |
| Give a custom tappable element `on_tap` and a `Role::Button` with a label. | Rely on `Semantics::disabled` to block taps: it does not stop `on_tap`. |
| Use one navigator for the app. | Nest navigators. |

## 18. What the compiler says

The mistakes a first screen meets most, each with the key line of the compiler's message and the fix. Each message was seen on 2026-11-23 (the `Navigator::push` one on 2026-11-24) with Rust 1.100.0, in a crate outside the workspace that depends on `framebind-core` and `framebind-widgets` by path; the line numbers and paths around them differ in your code.

**A closure view without its argument's type.** `fn space() -> impl View { move |cx| cx.element() }`:

```text
error[E0282]: type annotations needed
help: consider giving this closure parameter an explicit type
```

A closure is a view through `View`'s impl for every `FnOnce(&mut BuildCx) -> ElementId`, and the compiler does not infer a closure's argument type from such an impl. Write `move |cx: &mut BuildCx| ...`. The return type may be left out (`move |cx: &mut BuildCx| cx.element()` compiles); the guides write `-> ElementId` so the closure reads as a view. The framework has no helper that removes the annotation ([D-VIEW-12](../decisions.md#d-view-12)).

**A closure that borrows a local.** Every closure a widget or a binding keeps is `'static`. `let name = String::from("Ada"); text(|| format!("Hello, {name}"))`:

```text
error[E0373]: closure may outlive the current function, but it borrows `name`, which is owned by the current function
help: to force the closure to take ownership of `name` (and any other referenced variables), use the `move` keyword
```

The same closure inside a view closure that owns `name` gives `error: lifetime may not live long enough`, with ``note: closure implements `Fn`, so references to captured variables can't escape the closure``. In both, write `move ||`. Signals, memos and `Env` are `Copy`, so a `move` closure copies them and the original stays usable; clone a `String` before the closure when you need it again after.

**Children of different types in a `Vec`.** `row(vec![text("Name"), button("Save")])`:

```text
error[E0308]: mismatched types
expected `Text`, found `Button`
```

A `Vec` holds one view type. Use a tuple, `row((text("Name"), button("Save")))`, or box each child: `let children: Vec<Box<dyn View>> = vec![Box::new(text("Name")), Box::new(button("Save"))];`.

**More than 12 children in a tuple.** `column((text("1"), .., text("13")))`:

```text
error[E0277]: the trait bound `(Text, Text, Text, Text, Text, Text, Text, Text, Text, Text, Text, Text, Text): Children` is not satisfied
(T₁, T₂, …, Tₙ) for tuples of arity 1 up to and including 12
```

`Children` is implemented for tuples of 1 to 12 views and for a `Vec` of one view type. Put the rest in a nested `column` or `row`, or use a `Vec<Box<dyn View>>`.

**A borrowed `&str` as a widget's text.** `fn title(name: String) -> impl View { text(name.as_str()) }`:

```text
error[E0597]: `name` does not live long enough
argument requires that `name` is borrowed for `'static`
```

A text argument (`TextValue`) is a `&'static str`, a `String` or a closure. Pass the `String` itself (`text(name)`), or `name.to_owned()` from a `&str`.

**A closure that returns `&str`.** `text(|| "Notes")`:

```text
error[E0271]: expected `{closure@...}` to return `String`, but it returns `&str`
```

A text closure returns a `String`. A fixed text needs no closure: `text("Notes")`. For a closure, `|| "Notes".to_owned()`.

**A `Box::new(page)` in `Navigator::push`.** `nav.push(|| Box::new(page()))` with `fn page() -> impl View`:

```text
error[E0277]: expected an `FnOnce(&mut BuildCx<'_>)` closure, found `impl View`
note: required for `Box<impl View>` to implement `View`
```

`push` takes a closure that returns any view, and only `Box<dyn View>` is a view among the boxes, so a `Box` of a concrete type is not one. Return the page itself, `nav.push(|| page())`, or, when the pages are different types, give the closure the return type `Box<dyn View>`: `nav.push(|| -> Box<dyn View> { Box::new(page()) })`.

**`.enabled(true)`.** `button("Save").enabled(true)`:

```text
error[E0277]: the trait bound `EnabledValue: From<bool>` is not satisfied
```

`enabled` takes a `Signal<bool>` or a `Memo<bool>`, so the widget follows it without a rebuild (`EnabledValue`). A button, an icon button and a text field are enabled without the call: leave it out, or pass the signal or memo that decides it, `.enabled(ready)`.

**`Signal::get` on a value that is not `Clone`.** `draft.get().0.len()` with `struct Draft(Vec<u8>)`:

```text
error[E0277]: the trait bound `Draft: Clone` is not satisfied
```

`get` returns a clone. Read by reference with `with`: `draft.with(|d| d.0.len())`. That is also the way for a large value or a secret buffer, which you do not want copied.

**A memo of a type without `PartialEq`.** `memo(move || Summary { words: count.get() })`:

```text
error[E0277]: can't compare `Summary` with `Summary`
help: the trait `PartialEq` is not implemented for `Summary`
```

A memo compares each new value with the last to decide whether its readers run again. Derive `PartialEq` on the type.
