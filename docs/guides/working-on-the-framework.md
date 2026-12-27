# Working on the framework

For people who change Framebind itself: the tools to install, how to build and look at the gallery, the checks, measuring on a phone, and what lies where. To build an app you need none of this: read [Building an app](building-an-app.md).

[`AGENTS.md`](../../AGENTS.md) holds the full map, every command and the numbered rules. It is written for coding agents and is as true for people. Run every command below from the folder that holds `Cargo.toml` and `AGENTS.md`. The scripts in `scripts/` need bash: on Windows, Git Bash or WSL.

## Toolchain

- Rust 1.101.0, pinned by `rust-toolchain.toml` (with the Android targets `aarch64-linux-android` and `x86_64-linux-android`, the iOS targets `aarch64-apple-ios`, `aarch64-apple-ios-macabi`, `aarch64-apple-ios-sim` and `x86_64-apple-ios`, and the desktop targets `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, which rustup adds for that toolchain on first use). `rust-version` in `Cargo.toml` matches it.
- JDK 17 (required by AGP 9), with `JAVA_HOME` pointing at it: `brew install openjdk@17` on a Mac, your distribution's package on Linux (`openjdk-17-jdk` on Debian and Ubuntu), an installer of your choice on Windows.
- The Android SDK. Its usual folder is `$HOME/Library/Android/sdk` on a Mac, `$HOME/Android/Sdk` on Linux and `%LOCALAPPDATA%\Android\Sdk` on Windows. The commands here and in `AGENTS.md` name the Mac's: put yours in its place, or `$ANDROID_HOME` where you have set it.
- Android NDK 30.0.16248370, installed in the SDK's folder `ndk/`:

  ```sh
  sdkmanager --sdk_root="$HOME/Library/Android/sdk" "ndk;30.0.16248370"
  ```

  Homebrew's `sdkmanager` installs into its own SDK root unless you pass `--sdk_root`, so always pass it.

- `cargo ndk` 4.1.2: `cargo install cargo-ndk --version 4.1.2 --locked`.
- Gradle project in `android/` (wrapper 9.9.0, AGP 9.5.1). Create `android/local.properties` with the SDK's absolute path (Gradle does not expand `$HOME`): `echo "sdk.dir=$HOME/Library/Android/sdk" > android/local.properties` (it is gitignored).
- Gradle dependency checksums: `android/gradle/verification-metadata.xml` holds a SHA-256 for every artifact the `android/` build downloads, and Gradle fails a build whose artifact differs from it. After a change to a Gradle dependency or plugin version, regenerate the file with the command in [`AGENTS.md`](../../AGENTS.md) ("Gradle dependency checksums") and review the diff. Builds with their own Gradle root are not covered: the two native twins in `benchmarks/`, an app root built with `scripts/build-android.sh --app <folder>`, and the TestKit fixture builds of `android/build-logic`.

## Build

This is the Android build of the gallery. `scripts/build-apple.sh` builds it for the iPhone, the simulator and the Mac, and `scripts/build-desktop.sh` for Linux; their lines are in [`AGENTS.md`](../../AGENTS.md#commands).

```sh
scripts/build-android.sh debug --codegen llvm     # or: release
scripts/build-android.sh release --allow-screenshots --codegen llvm   # local test build only: no FLAG_SECURE, version "-screenshots"
```

**The compiler, and forge.** `--codegen llvm` builds with the compiler that comes with Rust, as an app you make is built. Without the option the script takes the value of `codegen=` in `scripts/forge/pin.txt`, which is `forge`: the gallery's arm64 library is then compiled by [forge](https://github.com/0xtlt/forge), another code generator for Rust, and the script stops when forge is not installed. You do not need forge to work on Framebind. To try it, `scripts/forge-pin.sh install` downloads the pinned version, checks its signatures and puts it into `~/.forge`. `scripts/build-apple.sh` has the same option and the same default.

**Which Xcode.** `scripts/build-apple.sh` uses the Xcode that the variable `DEVELOPER_DIR` names, and without it `/Applications/Xcode-beta.app`. With the Xcode you have selected, the Mac gallery is built and checked by:

```sh
DEVELOPER_DIR="$(xcode-select -p)" scripts/build-apple.sh mac --check --codegen llvm
```

The Android script builds the app's Rust library for one processor type (`arm64-v8a` by default; `--abi x86_64` for the emulator, `--abi all` for both, `--abi device` to ask the attached device; [D-PERF-07](../decisions.md#d-perf-07)). The script reads the app's `framebind-app.properties` (the gallery's by default; `--app <folder>` names another app's) and runs Gradle in the app's Gradle root (`:gallery`, which pulls in `:host`). The Gradle plugin `dev.framebind.app` runs `cargo ndk` (the gallery's crate `framebind-gallery-android` links `framebind-android`) into `android/gallery/build/jniLibs/<variant>` as `libframebind_gallery_android.so`, and clears the source sets' own `jniLibs` folders so no older library is packaged. The app crate's `build.rs` links its Android library with `-Wl,--no-undefined`, so a crate without its `framebind_android::app!` line fails to link instead of failing at `System.loadLibrary` on the phone; every app crate needs the same three-line build script (see the `app!` docs). After the Rust build the plugin's `checkNativeLibrary<Variant>` task checks, with the NDK's `llvm-nm`, that each ABI's library exports `Java_dev_framebind_host_RustBridge_nativeCreate`, and the build fails if not: a crate with no `app!` line and no other use of `framebind_android` links none of the host, which `--no-undefined` cannot catch. The build also fails when `llvm-nm` is missing from the NDK. The plugin sets the module's `ndkVersion` and gives cargo that NDK. The APK ends up at `android/gallery/build/outputs/apk/<debug|release>/gallery-<debug|release>.apk`, and the script then checks its alignment with `zipalign`. The release build is debug-signed so it can be installed locally. Signing for a store is not set up.

A debug APK's Rust is built with the `android-dev` profile (`Cargo.toml`): optimised at `opt-level = 2`, with debug assertions and overflow checks still on, so it runs at close to release speed and still catches bugs. Profile a debug build for where the time goes, but take the budget numbers from a release build. Host `cargo build` and `cargo test` keep the normal `dev` profile. The debug APK's libraries are built in `target/<triple>/android-dev/`, and `cargo ndk` copies them from there.

## The gallery on Android

The sample app shows the widget gallery (`crates/framebind-gallery`), a screen stack. The home screen scrolls (so landscape works) and shows, from the top, a large title, a counter, a theme control (System, Light, Dark) with a Reduce motion switch, and the Pages as a grouped list that opens the gallery's pages (`Page::ALL`). Each page has a Back button (the system back gesture, predictive on Android 14 and later, pops them too):

- **List:** 10 000 rows of 72 dp in a virtual list. A tap names the row in the header line; a swipe to the right deletes it, and the count follows.
- **Lists:** four screens and a fixed grid of six tiles: 10,000 notes of different heights, a list that refreshes when it is pulled down at its top, 10,000 square tiles in three columns, and 10,000 rows under hour headers that stay at the top.
- **Gestures:** a tap counter, a long-press target that shows "long-pressed" for a second, and a card to drag anywhere that springs back when let go.
- **Motion:** the SNAPPY, GENTLE and BOUNCY springs side by side, and the Linear, EaseOut, EaseInOut and Standard tweens; then the helpers of `framebind-motion`: a panel that Show shows and hides, three panels that Next fades between, and a text that Grow makes long and short again.
- **Text:** Latin, Japanese, Chinese, Korean, digits, Arabic and emoji (ZWJ sequences, flags) from the system fonts, a long mixed paragraph, and a line saying whether emoji draw in color (a phone whose emoji font is COLRv1-only draws them monochrome; the log then has `warning=EmojiWithoutColor`).
- **Fields:** name, email, password and note fields on the system keyboard, with a line that echoes what the app reads from them. The password is masked until shown, and masks itself again when it loses the focus or the app goes to the background.
- **Plugins:** the demo plugin (`plugins/demo`): Device info shows the phone's model, Android version and the app's version; Fail shows the plugin's error; Slow (5 s) waits on the native side and Cancel cancels it; a ticks line counts the plugin's events, once a second while the page shows, and starts again from 0 when the page comes back. The Live Updates plugin (`plugins/live-update`) has a card on the same page: Start, Start journey and Start countdown ask for the notification permission and then start a live update with fixed text; Advance steps its bar, or "Advance every second" does until the end; the lock picker sets what the lock screen shows; End and End all end it; Check access, Allow notifications and Promotion settings show what the phone allows.
- **Drawing:** custom-drawn widgets on the canvas element: a line chart fed by a signal, a row of shapes, and the bundled icons at two sizes in two colours.
- **Widgets:** icons and icon buttons, a spinner (shown by a toggle) and a progress bar (Step, Unknown), two modal dialogs (Open dialog with the platform motion, Open island dialog with the island motion; Back or the scrim closes either), snackbars with and without an action, a card "From an outside crate" with the widgets of `examples/widget-pack`, and at the end of the page a card "Shared value": two panels that each read the value provided to that panel alone, and Change first, which changes the first one's.
- **Lab:** the renderer's scene set and calibration scenes, one frame at a time (S2 to S13 and the calibration scenes fill the screen and run 20 frames, then rest; S1 opens the List page inside the shell; the system back gesture returns to the list), the frame report's numbers and a run of 20 frames for the lab's replay mode; not compared against the native twins.

The whole gallery is built for screen readers and for a hardware keyboard or D-pad: every control has a role and a label in the accessibility tree (checked by automated tests; no TalkBack walk-through was run, [D-A11Y-04](../decisions.md#d-a11y-04)), Tab, Shift+Tab and the arrows move the focus, and Enter or Space activates.

The Lab page shows a line of frame statistics (`ui … ms · render … ms · gpu … ms`, refreshed at most once per second and only while frames are drawn) under the frame report's numbers; no other page has it. Frames are drawn only while something changes, animates, scrolls or is touched: none while idle.

The Kotlin side passes plain values to Rust, which checks every one: the display density, the user's font scale, bold text (`fontWeightAdjustment`, from Android 12) and the system night mode (`nativeConfig`, at start and on every configuration change; `uiMode`, `fontScale`, `density` and `fontWeightAdjustment` are in `configChanges`), the system bar insets in px (`nativeInsets`; the page keeps its content inside them), the soft keyboard's height alone in px (`nativeKeyboardInset`, after `nativeInsets`, which holds the keyboard too; the app reads it as `Env::keyboard_inset`), whether to use less (`nativePowerSaving`: the battery saver is on or the device is of a low-memory class, read at start, on each `onStart` and on each battery-saver change; the progress bar's sweep then draws 16 times a second instead of 32), whether the user turned animations off (`nativeReduceMotion`: the animator duration scale is 0, which "Remove animations" sets, read at start, on each `onStart` and on each change of the setting; the dialog then opens and closes in one frame), and every pointer of a touch event with its pointer id, tool type and event time (`nativeTouch`; only the first pointer presses, and each new gesture's first `Down` cancels whatever the last one left pressed). It sends a cancel on pause, on focus loss and when the surface goes away.

## Checks

["Verify a change" in `AGENTS.md`](../../AGENTS.md#verify-a-change-before-calling-it-done) is the list of checks, each with its case, and [its command table](../../AGENTS.md#commands) has every line. The ones that need no device and no Mac:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps
scripts/check-size.sh
scripts/check-doc-facts.sh
cargo deny check
```

Setting `CARGO_INCREMENTAL=0` on the cargo commands keeps `target/` from growing by several GB of incremental cache. What some of the checks are for:

The `cargo doc` line builds the item-level API docs (into `target/doc/`) and fails on a broken doc link. The `public_api` test of each published crate compares the items an app can reach, with their signatures, with `docs/public-api/<crate>.txt`. After a deliberate API change, regenerate the crate's list and review its diff (see [the component contract](../component-contract.md#the-public-surface-is-recorded)); [`AGENTS.md`](../../AGENTS.md#commands) has the line for every crate:

```sh
UPDATE_PUBLIC_API=1 cargo test -p <crate> --test public_api
```

The NDK clippy line ("Lint Android-only code") matters: the JNI layer in `framebind-android` (with the call to the app's `app!` function) and the Android constructor in `framebind-render` are `cfg(target_os = "android")`, so the host `cargo clippy` never compiles them. Clippy misreads every `thread_local!` on Android as "can be made `const`", so the crates that have one allow that lint there, and only there; the host line still checks it.

The Gradle line ("Kotlin unit tests") runs the `:host` module's JVM unit tests (JUnit 4, no device): the plugin codec against the shared vectors in `plugins/codec-vectors.txt`, the same file the Rust codec's tests read, and the plugin bridge against a fake native side. The same line runs the JVM tests of the plugin modules, which read the vectors in `plugins/<name>/wire-vectors.txt`, as the Rust crates' tests do. Gradle fetches JUnit once, so the first run needs the network.

The Gradle build also checks the app's permissions. `checkPermissions<Variant>`, from the plugin `dev.framebind.app` (`android/build-logic`), runs on the variant's merged manifest, so every task that packages the variant runs it first, and fails the build, naming each permission, when the merged manifest (the app's, its plugins' and their libraries') requests one that no `permission.*` key of `android/gallery/framebind-app.properties` lists. `checkFinalManifest<Variant>` runs the same permission check, with the merged-manifest rules, on the final manifest after every later transform. Five keys are listed: `POST_NOTIFICATIONS` and `POST_PROMOTED_NOTIFICATIONS` for the Live Updates plugin, `HIDE_OVERLAY_WINDOWS`, `INTERNET` for the HTTPS plugin, and `ACCESS_NETWORK_STATE` for the connectivity plugin.

`cargo deny check` (cargo-deny 0.20.2, config in `deny.toml`), checks licences, banned crates, sources and RustSec advisories. The advisories check fetches the database, so it needs the network.

## Measure on a device

Connect a phone with USB debugging (or start an `x86_64` API 36 emulator and build with `--abi x86_64`), build the APK, then:

```sh
scripts/measure.sh [debug|release]
```

Compare a build with a baseline of the same kind. The baselines of the debug APK are 102 MB PSS, 82 MB GPU memory and `ui_avg_us` under 1,000 (`measure.sh debug`; [`AGENTS.md`](../../AGENTS.md#verify-a-change-before-calling-it-done), step 11). A release run of 2026-11-20 is in [`docs/status.md`](../status.md#measured-on-the-test-phone).

The gallery draws only while something changes, and the host logs a `frames=` stats line only after a second of unbroken frames: a resting finger draws nothing, and a slow drag draws one frame per move. So the script measures flings on the List page:

1. It installs the APK, starts `dev.framebind.gallery/.MainActivity`, and waits for the first frame (`am start -W`). Before every input it sends (the keys, each fling, the long press) it checks with `dumpsys window` that the app is the focused window, and stops with an error naming the focused window if it is not.
2. It opens the List page with keys: five Tabs reach the Pages list's List row (the counter's two buttons, the theme control, the Reduce motion row, then the row) and Enter opens it. It then clears the log, so only the flings' lines count.
3. It flings the 10 000 rows upwards (`adb shell input swipe` over half the screen in 100 ms), 3 s apart, until logcat tag `Framebind` holds 10 `frames=` lines, or for at most 15 flings. If no line appears after 3 flings it stops with an error: check that the List page opened.
4. It records TOTAL PSS and the `EGL mtrack` and `GL mtrack` rows of `dumpsys meminfo` during one more fling.
5. It waits until the log stops growing (the last fling has ended). For the idle check it then holds a long press on a row for 3 s (`adb shell input swipe x y x y 3000`), then waits 1 s. No `frames=` line may appear in that window (`idle = no frames: PASS|FAIL`; a FAIL is reported, not fatal). It records TOTAL PSS, `EGL mtrack` and `GL mtrack` at the end of the window, and the app's GPU memory from `dumpsys gpu --gpumem` (the `Proc <pid> total:` line, Android 12 and later).
6. It prints the graphics rows, the GPU memory (bytes and MiB, or "not reported"), any crashes from `adb logcat -b crash`, and a one-line summary: `SUMMARY <profile>: ui_p99_us=… render_p99_us=… pss_animating_kb=… pss_idle_kb=… egl_mtrack_idle_kb=… gl_mtrack_idle_kb=… gpu_idle_bytes=… gpu_idle_mib=… apk_bytes=… idle_no_frames=PASS|FAIL` (`none` for GPU memory a device does not report).

The gallery's id is `dev.framebind.gallery`.

It fails fast when `adb devices` lists no device, and when several are attached unless `ANDROID_SERIAL` is set. However it ends, it stops the app; the APK stays installed. The focus check and the graphics and GPU readings were added on 2026-11-15; `scripts/measure-test.sh` checks their parsers on sample `dumpsys` output, and they ran on the test phone once the same day (results in [`docs/status.md`](../status.md)). Its memory readings are taken on the List page, not in the settled state the budget uses (see [`AGENTS.md`](../../AGENTS.md#verify-a-change-before-calling-it-done), step 11).

Stats line format: `frames=<n> ui_avg_us=<a> ui_p99_us=<b> render_avg_us=<c> render_p99_us=<d> atlas=<side>`.

## Vulkan validation on a device

Debug builds enable `VK_LAYER_KHRONOS_validation` when the layer is available. Android does not ship it, so for a validation run put the layer next to the debug APK (it must be debuggable for `run-as` and the GPU debug settings to apply):

1. Download the Android release zip (`android-binaries-*.zip`) from [KhronosGroup/Vulkan-ValidationLayers releases](https://github.com/KhronosGroup/Vulkan-ValidationLayers/releases) and take `libVkLayer_khronos_validation.so` for the phone's ABI (`arm64-v8a`; `x86_64` for the emulator). Never add it to the repo.
2. Install the debug APK (`scripts/build-android.sh debug --codegen llvm`, then `adb install -r android/gallery/build/outputs/apk/debug/gallery-debug.apk`) and copy the layer into the app's data directory, where the loader looks for the debug app's layers:

   ```sh
   adb push libVkLayer_khronos_validation.so /data/local/tmp/
   adb shell run-as dev.framebind.gallery cp /data/local/tmp/libVkLayer_khronos_validation.so .
   ```

3. Turn the layer on for this app only:

   ```sh
   adb shell settings put global enable_gpu_debug_layers 1
   adb shell settings put global gpu_debug_app dev.framebind.gallery
   adb shell settings put global gpu_debug_layers VK_LAYER_KHRONOS_validation
   ```

4. Start the app and watch logcat. The layer logs its messages under the tag `VALIDATION` and the Vulkan loader reports which layers it loaded under `vulkan` (both tags from the layer and loader sources; verify on the device):

   ```sh
   adb logcat -c && adb logcat -s VALIDATION vulkan Framebind
   ```

   A clean run shows the loader picking up the layer and no `VALIDATION` errors while animating, rotating, and going to the home screen and back.

5. Turn it off again and remove the layer:

   ```sh
   adb shell settings delete global enable_gpu_debug_layers
   adb shell settings delete global gpu_debug_app
   adb shell settings delete global gpu_debug_layers
   adb shell run-as dev.framebind.gallery rm libVkLayer_khronos_validation.so
   adb shell rm /data/local/tmp/libVkLayer_khronos_validation.so
   ```

## Layout

There is a reference page in [`docs/reference/`](../README.md#reference) for the main ones, and [`docs/architecture.md`](../architecture.md) shows how they fit together. The table of every crate and folder, the hosts for Apple systems, Linux and Windows included, is the [repository map in `AGENTS.md`](../../AGENTS.md#repository-map).

- `crates/framebind-core`, `framebind-layout`, `framebind-render`, `framebind-text`, `framebind-widgets`: the UI framework, with `framebind-gallery` as its sample app. They must stay free of JNI, of any app and of Android; one Android piece remains by decision (fling tests that compare with Android's physics, [D-OSS-06](../decisions.md#d-oss-06)). The Vulkan backend reaches a window through a host's `PlatformSurface`; Android's is in `framebind-android`. Dependencies run one way: `framebind-widgets` → `framebind-core` → `framebind-layout`, `framebind-text` → `framebind-render`.
- `crates/framebind-test`: the test harness for app, widget and plugin crates (`TestApp`, finders, taps and drags in dp, `assert_steady`, an opt-in counting allocator). Add it under `[dev-dependencies]` only; it carries a fixture font and test code.
- `examples/widget-pack`: crate `framebind-widget-pack-example`, a strength meter, a sparkline and a plugin wrapper built only from the public API, as an outside author would; the gallery's Widgets page shows them.
- `crates/framebind-host`: the host code every platform shares, a library (`rlib`): `AppConfig`, `HostCore` (the platform-free core of the UI-thread host), the render thread, the surface slot, the plugin queue, mapped font files and strict UTF-16 decoding; a platform layer builds on it.
- `crates/framebind-android`: the generic Android platform layer, a library (`rlib`) with the JNI entry points and Android's wrapper of the UI-thread host; it builds on `crates/framebind-host`; it runs whatever root view an app declares with `framebind_android::app!`, and knows nothing of any app. It maps the system font files read-only (`mapped_file/mod.rs`) instead of reading them into memory. `crates/framebind-gallery-android`: the gallery's Android library (`cdylib`, `libframebind_gallery_android.so`), which links the host, so exports its JNI entry points, and declares the gallery as the app in one `app!` line.
- Licences: the framework is licensed `MIT OR Apache-2.0` (the `license` field in each manifest; the texts are [`LICENSE-MIT`](../../LICENSE-MIT) and [`LICENSE-APACHE`](../../LICENSE-APACHE)) ([D-OSS-17](../decisions.md#d-oss-17)). That covers the `framebind-*` crates, the plugin crates and the example crate (`examples/widget-pack`). Each published crate holds a copy of both files. One bundled asset carries its own licence: the Lucide icons in `crates/framebind-widgets/assets/lucide` (and the constants generated from them, `framebind_widgets::icons`) are ISC, the few Lucide took from Feather MIT, both texts in that folder's [`LICENSE`](../../crates/framebind-widgets/assets/lucide/LICENSE) (see Icons). An asset is not a crate, so `cargo deny` does not see it; its licence note is that file.
- `vendor/accesskit_android` is `framebind-accesskit-android`, a fork of AccessKit's Android adapter. It is AccessKit's code, under `(MIT OR Apache-2.0) AND BSD-3-Clause` (parts are derived from Chromium and the Flutter engine); its licence files are in that folder.
- `android/`: the Kotlin shell, two Gradle modules of its own, besides one for each plugin. `:host` (`android/host`, package `dev.framebind.host`) is the generic host: `HostActivity`, which loads the app's native library and runs it, `RustBridge`, `HostView`, the keyboard connection and the clipboard. The renderer draws into the activity window's own surface (`Window.takeSurface`), not a `SurfaceView`, so the window keeps one layer and one set of buffers; `HostView`, the content view, never draws, and keeps the focus, the keyboard's input connection, the accessibility nodes and the insets. The page is laid out edge to edge on every Android version and shows under both system bars, which have no background of their own (below Android 15 the window's views used to draw one); the page keeps its content inside the safe area, and the bar icons are made light or dark to match the page's background (the app's own theme choice included). The window is shown only once its first frame is presented (or after 500 ms at most); a surface the system replaces while valid is followed to its new native window. An app's manifest declares its `HostActivity` subclass with `android:hardwareAccelerated="false"` (Android's own renderer would draw nothing, yet would keep a GPU context of about 10 MB), `configChanges` that include at least `orientation|screenSize|smallestScreenSize|screenLayout`, and `windowSoftInputMode="stateHidden|adjustResize"`; a debuggable build fails at start without the first two (see `HostActivity`). `:gallery` (`android/gallery`, `dev.framebind.gallery`) is the gallery app: its manifest, its `framebind-app.properties` (the app's manifest file, read by the Gradle plugin `dev.framebind.app` from the included build `android/build-logic`; its `permission.*` keys list every permission the app may request) and a `MainActivity` that extends `HostActivity`, names `framebind_gallery_android` and lists the gallery's five plugins.
- `plugins/`: the demo, Live Updates, HTTPS, connectivity and file picker plugins, each a Rust crate (`rust/`), a Gradle module (`android/`), and a crate for Apple systems (`apple/`) and one for Linux and Windows (`desktop/`); and the vectors that the tests of the halves share. `vendor/accesskit_android`: the crate `framebind-accesskit-android`, a fork of AccessKit's Android adapter (see its `PATCHES.md`).
- `docs/`: [the component contract](../component-contract.md) (the rules every widget meets and how to write one with the public API), the recorded public API (`docs/public-api/`), the guides and the per-crate reference ([index](../README.md)). `scripts/`: build, measure and icon-generation scripts.

## Plugins

A plugin gives the Rust app something only the platform has (a permission prompt, the Keystore, an HTTPS stack). It is a named **channel** (`framebind.<name>`) with two halves, described here for Android (on the other systems the platform half is Rust), that speak a small binary message format (`framebind_core::plugin::codec` and its Kotlin twin, kept identical by `plugins/codec-vectors.txt`):

- **Rust** (`framebind_core::plugin`, no JNI): the app calls a method with a payload and gets one reply, listens for events, or cancels a call it no longer wants. A plugin's Rust crate wraps its channel in a typed API.
- **Kotlin** (`dev.framebind.host.plugin` in `:host`): a class that implements `Plugin`, with the same channel name. `onCall` gets a `PluginCall` to answer once, from any thread; `PluginHost` (given in `onAttach`) emits events while Rust listens, and reaches the activity, runtime permissions and activity results. A plugin's calls run on the main thread, or on the bridge's background thread when `runsOnMain` is false. The plugin never touches `RustBridge`: the bridge's pump thread takes Rust's messages, and replies and events go back through it. A call for a channel no plugin serves is answered "missing"; a plugin that throws in `onCall` is answered with a plugin error naming only the exception's class. Nothing is logged.

An app lists its plugins once, in its activity: `override val plugins = listOf(BiometricsPlugin())`, and adds each plugin's Gradle module and Rust crate. Two plugins with one channel name (or an empty name, or a negative `maxMessage`) fail the start.

Both halves describe the channel the same way, and must agree: the Kotlin `Plugin`'s `maxMessage` (1 MiB by default) equals the limit the Rust `Channel` sets with `max_message` (1 MiB by default), and its `sensitive`, which has no default, is true for a channel made with `Channel::secret` and false for one made with `Channel::plain`. A call whose two halves differ in it is refused with `PluginError::BadMessage`, its payload wiped. Both halves refuse a message over the limit: on the Kotlin side a call over it is answered "too large" without reaching `onCall`, a reply over it is not sent (the call is answered "too large", reply status 6), and an event over it is dropped. On a sensitive channel both halves wipe every buffer that held a payload once it is handed on (on the Kotlin side: the message from Rust, each call's payload and reply; an array given to `PluginHost.emit` is wiped on every channel, sent or dropped, so pass `emit` a copy if you still need the bytes), and a payload is never written to disk.

A step-by-step guide is in [`docs/guides/writing-a-plugin.md`](writing-a-plugin.md). `plugins/demo` is the example to copy: `plugins/demo/rust` is the Rust half, crate `framebind-plugin-demo` (`framebind-core` only, a typed API over channel `framebind.demo`, tested against `TestNative`), and `plugins/demo/android` the Kotlin half, Gradle module `:plugin-demo` (`dev.framebind.plugin.demo.DemoPlugin`, which depends on `:host`). The gallery's Plugins page uses it, and `MainActivity` lists it. `plugins/live-update` is a second, real plugin: crate `framebind-plugin-live-update` and module `:plugin-live-update` (`dev.framebind.plugin.liveupdate.LiveUpdatePlugin`), with two permissions, a sensitive channel, answers delayed through `PluginHost.schedule`, and a handle that ends its live update when it drops; the gallery's Plugins page has its card, and `MainActivity` lists it too. A plugin's manifest declares the permissions it needs; they are merged into the app's, where a `permission.*` key in the app's `framebind-app.properties` must list each one (see Checks).

## Icons

An icon (`framebind_core::IconData`) is SVG path data in a square view box, stroked or filled. It is drawn like a glyph: rasterised once per pixel size (rounded up to an even number of pixels) into the glyph atlas as an 8-bit mask by `framebind-text` (`zeno` turns its strokes into outlines), then tinted with a colour, so it follows the atlas's eviction and wiping rules and adds no GPU resource. `BuildCx::icon(icon, size, color)` makes an icon element, and a canvas draws one with `Painter::icon`. An icon too big for the atlas (over a quarter of its largest side) or with malformed path data (or over 4 096 commands or 64 KiB of it) draws nothing and raises one `IconTooBig` or `IconMalformed` warning, once per icon whatever the size.

The framework bundles 53 [Lucide](https://lucide.dev) icons (release 1.73.0) as constants in `framebind_widgets::icons` (`CHECK`, `TRASH`, `ELLIPSIS_VERTICAL`, …, and `ALL`); only the ones a build uses are compiled in. Their SVG sources and licence are in `crates/framebind-widgets/assets/lucide` (see its `README.md`, which also lists the icons renamed in Lucide 1.x). `crates/framebind-widgets/src/icons/mod.rs` is generated from them: to add an icon, put Lucide's `icons/<name>.svg` from the same release in that folder and run `bun scripts/gen-icons.ts` (Bun, no npm package). A test fails while the generated file is out of date with the sources or the script. Licence: ISC (Lucide), with the Feather-derived icons under MIT; both texts are in `assets/lucide/LICENSE`, which ships with the icons.
