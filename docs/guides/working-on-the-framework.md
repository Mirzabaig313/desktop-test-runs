# Working on the framework

For people who change Framebind itself. To build an app you need none of this: read [Building an app](building-an-app.md).

[`AGENTS.md`](../../AGENTS.md) holds the full map, every command and the numbered rules. It is written for coding agents and is as true for people. Run the commands below from the folder that holds `Cargo.toml`. The scripts in `scripts/` need bash: on Windows, Git Bash or WSL.

## Toolchain

- Rust 1.101.0, pinned by `rust-toolchain.toml` with its Android, iOS and desktop targets. rustup installs them on first use.
- JDK 17, with `JAVA_HOME` pointing at it.
- The Android SDK. It is usually in `$HOME/Library/Android/sdk` on a Mac, `$HOME/Android/Sdk` on Linux and `%LOCALAPPDATA%\Android\Sdk` on Windows. The commands here use the Mac's folder; put yours in its place.
- Android NDK 30.0.16248370. Pass `--sdk_root`, because Homebrew's `sdkmanager` otherwise installs into its own SDK:

  ```sh
  sdkmanager --sdk_root="$HOME/Library/Android/sdk" "ndk;30.0.16248370"
  ```

- `cargo ndk` 4.1.2: `cargo install cargo-ndk --version 4.1.2 --locked`.
- Gradle comes from the wrapper in `android/`. Write the SDK's absolute path there once: `echo "sdk.dir=$HOME/Library/Android/sdk" > android/local.properties`.
- [Bun](https://bun.sh) for the TypeScript scripts, ShellCheck 0.12.0 for the shell scripts, and cargo-deny 0.20.2.

Gradle checks a SHA-256 for every artifact it downloads (`android/gradle/verification-metadata.xml`). After you change a Gradle dependency or plugin version, regenerate the file with the command in `AGENTS.md`, "Gradle dependency checksums", and read the diff.

## Build

The Android build of the gallery, the sample app:

```sh
scripts/build-android.sh debug --codegen llvm     # or: release
scripts/build-android.sh release --allow-screenshots --codegen llvm   # local test build only: no FLAG_SECURE, version "-screenshots"
```

The APK is `android/gallery/build/outputs/apk/<debug|release>/gallery-<debug|release>.apk`. It holds `arm64-v8a` by default; `--abi x86_64` builds for the emulator, `--abi all` both, `--abi device` asks the attached device. The release build is signed with the debug key; signing for a store is not set up.

- Without `--codegen`, the script compiles the arm64 library with forge, a codegen backend pinned in `scripts/forge/pin.txt`. `scripts/forge-pin.sh install` installs it. `--codegen llvm` needs nothing.
- A debug APK's Rust uses the `android-dev` profile: optimised, with debug assertions and overflow checks on. Take performance numbers from a release build.
- A crate with no `framebind_android::app!` line fails the build, at link time or in the `checkNativeLibrary` task.

The other systems:

```sh
DEVELOPER_DIR="$(xcode-select -p)" scripts/build-apple.sh mac --check --codegen llvm
scripts/build-desktop.sh linux --check
```

`build-apple.sh` also builds for the iPhone, the Simulator and Mac Catalyst. Its default `DEVELOPER_DIR` is Xcode-beta's. `build-desktop.sh` builds Linux on Linux and, with `windows`, the Windows programs.

## The gallery

`crates/framebind-gallery` is the sample app, and the Android, Apple and desktop crates beside it start it on each system. Its home screen has a counter, a theme control, a Reduce motion switch and the list of pages: List, Lists, Gestures, Motion, Text, Fields, Plugins, Drawing, Widgets, Lab, Desktop and Images. The Lab page holds the renderer's scene set and the frame report.

Every control of the gallery has a role and a label, checked by automated tests, and works with Tab, the arrows, Enter and Space. No TalkBack walk-through was run.

## Checks

Before a pull request, run these and report a failure exactly as printed. ["Verify a change"](../../AGENTS.md#verify-a-change-before-calling-it-done) is the full list, with the extra steps for changes to Metal, the Apple, Windows or Linux code, the accessibility adapter and the scripts.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
for c in framebind-render framebind-core framebind-look-glass framebind-host framebind-android framebind-apple framebind-linux framebind-windows framebind-desktop; do cargo clippy -p $c -- -D warnings || break; done
cargo test --workspace
CLIPPY_CONF_DIR=lints cargo clippy --workspace --exclude framebind-accesskit-android --no-deps -- -D clippy::too_many_lines -D clippy::excessive_nesting -D clippy::cognitive_complexity
ANDROID_NDK_HOME="$HOME/Library/Android/sdk/ndk/30.0.16248370" \
  cargo ndk -t arm64-v8a clippy -p framebind-android -p framebind-host -p framebind-render -p framebind-gallery-android --all-targets -- -D warnings
RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps
cargo deny check
for f in scripts/*.sh; do bash -n "$f"; done
shellcheck scripts/*.sh scripts/app-size/*.sh
scripts/check-size.sh
scripts/check-doc-facts.sh
scripts/check-target-deps.sh
bun test scripts/
(cd android && ./gradlew :host:testDebugUnitTest :plugin-demo:testDebugUnitTest :plugin-live-update:testDebugUnitTest :plugin-https:testDebugUnitTest :plugin-connectivity:testDebugUnitTest :plugin-file-picker:testDebugUnitTest :plugin-secure-store:testDebugUnitTest :plugin-notifications:testDebugUnitTest :gallery:testDebugUnitTest)
scripts/build-android.sh debug --codegen llvm
```

- `CARGO_INCREMENTAL=0` keeps `target/` from growing by several GB.
- The loop over single crates builds each published crate as an app gets it. A workspace build turns the `lab` feature on, so code that needs it by accident fails only there.
- The `cargo ndk` line is the only check that compiles the `cfg(target_os = "android")` test code.
- The `CLIPPY_CONF_DIR=lints` line holds the limits on function length and nesting.
- `cargo deny check` needs the network for the advisories, and so does Gradle's first run.

If a public item changed, regenerate `docs/public-api/*.txt` as part of the change (see [Testing](testing.md#10-the-recorded-public-api)). If a public signature changed, search `docs` and `CHANGELOG.md` for the old form. Every change comes with tests: [Testing](testing.md).

## Measure on a device

Frame times and memory are measured with `scripts/measure.sh`, and accessibility with `scripts/a11y-check.sh`: see [Testing](testing.md#14-measuring-on-a-device). What a user pastes into a performance report is in [Reading the renderer's numbers](renderer-numbers.md).

## Vulkan validation on a device

Debug builds enable `VK_LAYER_KHRONOS_validation` when the layer is available. Android does not ship it.

1. Download the Android zip from [KhronosGroup/Vulkan-ValidationLayers releases](https://github.com/KhronosGroup/Vulkan-ValidationLayers/releases) and take `libVkLayer_khronos_validation.so` for the phone's ABI. Do not add it to the repository.
2. Install the debug APK, then copy the layer into the app's data folder:

   ```sh
   adb push libVkLayer_khronos_validation.so /data/local/tmp/
   adb shell run-as dev.framebind.gallery cp /data/local/tmp/libVkLayer_khronos_validation.so .
   ```

3. Turn it on for this app only:

   ```sh
   adb shell settings put global enable_gpu_debug_layers 1
   adb shell settings put global gpu_debug_app dev.framebind.gallery
   adb shell settings put global gpu_debug_layers VK_LAYER_KHRONOS_validation
   ```

4. Start the app and watch the log. A clean run has no `VALIDATION` errors while it animates, rotates, and goes home and back. The two log tags have not been checked on a device.

   ```sh
   adb logcat -c && adb logcat -s VALIDATION vulkan Framebind
   ```

5. Turn it off and remove the layer:

   ```sh
   adb shell settings delete global enable_gpu_debug_layers
   adb shell settings delete global gpu_debug_app
   adb shell settings delete global gpu_debug_layers
   adb shell run-as dev.framebind.gallery rm libVkLayer_khronos_validation.so
   adb shell rm /data/local/tmp/libVkLayer_khronos_validation.so
   ```

## Layout

The full table of folders is the [repository map](../../AGENTS.md#repository-map). How the pieces fit is in [`architecture.md`](../architecture.md), and what every host must do in [`host-contract.md`](../host-contract.md).

| Folder | What it holds |
| --- | --- |
| `crates/framebind-core`, `-layout`, `-render`, `-text`, `-widgets` | The UI framework. It holds no JNI and no app. Dependencies run one way: widgets, core, then layout and text, then render. |
| `crates/framebind-host` | The host code all systems share: `AppConfig`, the UI-thread core, the render thread, the plugin queue. |
| `crates/framebind-android`, `-apple`, `-linux`, `-windows`, `-desktop` | The platform layers. |
| `crates/framebind-gallery*` | The sample app and its per-system crates. |
| `crates/framebind-test` | The test harness. A dev-dependency only. |
| `crates/framebind-cli` | The `framebind` tool. |
| `android/`, `apple/` | The Kotlin and Swift shells. `android/build-logic` is the Gradle plugin `dev.framebind.app`, which also checks the app's permissions. |
| `plugins/` | Each plugin's Rust crate and platform halves. To write one: [Writing a plugin](writing-a-plugin.md). |
| `examples/widget-pack` | Widgets built from the public API only, as an outside author would. |
| `vendor/accesskit_android` | A fork of AccessKit's Android adapter; see its `PATCHES.md`. |
| `docs/`, `scripts/`, `fuzz/` | Documentation, build and check scripts, fuzz targets. |

The framework is licensed `MIT OR Apache-2.0` ([`LICENSE-MIT`](../../LICENSE-MIT), [`LICENSE-APACHE`](../../LICENSE-APACHE)), and each published crate holds both files. Two parts differ: the Lucide icons are ISC, with the few from Feather MIT ([licence](../../crates/framebind-widgets/assets/lucide/LICENSE)), and `vendor/accesskit_android` is `(MIT OR Apache-2.0) AND BSD-3-Clause`, with its licence files in that folder.

The rules every widget meets are in [the component contract](../component-contract.md).

## Icons

An icon (`framebind_core::IconData`) is SVG path data in a square view box, stroked or filled. It is rasterised like a glyph into the glyph atlas and tinted, so it adds no GPU resource. `BuildCx::icon` makes an icon element; a canvas draws one with `Painter::icon`. An icon too big for the atlas, or with malformed or oversized path data, draws nothing and raises one warning (`IconTooBig` or `IconMalformed`).

The framework bundles 53 [Lucide](https://lucide.dev) icons (release 1.73.0) as constants in `framebind_widgets::icons`; a build compiles in only those it uses. To add one, put Lucide's `icons/<name>.svg` from that release in `crates/framebind-widgets/assets/lucide` and run `bun scripts/gen-icons.ts`. A test fails while the generated file is stale.
