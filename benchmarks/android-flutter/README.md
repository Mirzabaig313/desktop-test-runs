# The Flutter twin

Pages of the gallery written in Flutter with Material 3, as Flutter's documentation teaches: the tab
shell, Home, Pages, List, Controls, Feed, Sheets and Transition. `scripts/compare.sh` can measure it
against the gallery for comparison. The bar for features is the native app,
[`../android-compose`](../android-compose/README.md), whose scope, sizes, colors and type this one
follows. Flutter is a dependency of this app only.

- Application id `dev.framebind.fluttertwin`, one `FlutterActivity`, never published. Android only.
- Release: one `arm64-v8a` APK with R8, signed with the debug key, `FLAG_SECURE` unless built with
  `--android-project-arg framebind.allowScreenshots=true`.
- No permission in the release manifest, `allowBackup="false"`, content capture off and the window
  out of autofill. Neither Dart nor Kotlin logs.
- Renderer: Flutter's default, Impeller on Vulkan, or OpenGL ES without suitable Vulkan. The engine's
  logcat line `Using the Impeller rendering backend` says which.

## Pages

An intent string extra `open` (`feed`, `sheets`, `transition` or `controls`) makes that page the
first and only screen:

```sh
adb shell am start -n dev.framebind.fluttertwin/.MainActivity --es open feed
```

Without it the app starts on Home in the tab shell. Stop the app before the next run
(`am force-stop`), as a running activity keeps its screen.

The Fields and Lab tabs show a title and one line only, and on Home only the List row opens a page.

## Build and test

From this folder (the first `flutter pub get` and Gradle build need the network):

```sh
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
flutter analyze && flutter test
flutter build apk --release --target-platform android-arm64 --split-per-abi
```

APK: `build/app/outputs/flutter-apk/app-arm64-v8a-release.apk`. Set
`FLUTTER_SUPPRESS_ANALYTICS=true` to turn off the tool's reporting for one command.

The tests read the gallery's Rust sources and fail when a fixture, a text or a token differs.

## Dependencies and tools

| What | Version |
| --- | --- |
| Flutter (framework, engine, tool) | 3.50.1 stable, framework `ae9b586f34`, engine `4d35714800` |
| Dart | 3.14.0 |
| `material_ui` (the Flutter team's Material package; `package:flutter/material.dart` is deprecated since 3.47, and the 3.50.1 template adds this package) | 1.11.1, pinned |
| What `material_ui` brings | `cupertino_ui` 1.1.7, `flutter_localizations` (SDK), `intl` 0.20.3, `listen` 1.0.1, `material_color_utilities` 0.13.0, plus the SDK-pinned `characters` 1.4.1, `collection` 1.19.1, `meta` 1.19.0, `vector_math` 2.4.3 |
| `flutter_test` (tests only, SDK) | with Flutter 3.50.1 |
| Android Gradle plugin / Gradle / Kotlin Gradle plugin (as Flutter's template sets them, this app only) | 9.3.1 / 9.5.0 / 2.4.20 |
| `compileSdk` / `targetSdk` / `minSdk` (Flutter's defaults) | 36 / 36 / 24 |
| NDK | 30.0.16248370, the framework's (AGP only strips the prebuilt libraries with it). `android.builder.sdkDownload=false`: a missing SDK part fails the build instead of being downloaded |
| JDK | 17 |

`pubspec.lock` holds every package's version and hash. No `cupertino_icons`, no `flutter_lints`, no other package.

## Differences from the gallery

The Compose twin's table ([`../android-compose/README.md`](../android-compose/README.md)) applies to
everything not listed here.

| Where | Difference |
| --- | --- |
| Renderer | Draws into a `SurfaceView`, not through HWUI. `compare.sh` reads that layer's frames, and there are no `gfx_*` rows |
| Start-up | The start time includes starting the engine and the Dart VM, up to Flutter's first frame |
| Scrolling | Flutter's own fling, so the same swipe may travel a different distance |
| Feed | `ListView` builds only the cards near the screen |
| Swipe to delete | `Dismissible` with its own fling threshold |
| Semantics | Built only while an accessibility service is on, so not in a measured window |
| Push and pop | Flutter's default Android transition, plus the gallery's dim as a black layer |
| Dialog | Flutter's default fade |
| Controls | Material widgets with their own sizes and ripples; the switch is drawn by hand. No checkbox, radio or slider card |
| Large title | A 152 dp `SliverAppBar.large` that never collapses |
| Footer | Timings arrive in batches, and writing the line can add one frame after a motion |
| `minSdk` | Flutter's default 24 |
| Reduce motion | Sets `disableAnimations`, which the page transition and the switch spring ignore |

## Measure

```sh
scripts/compare.sh layers --apps flutter                # the layer it reads, app in front
scripts/compare.sh run settled --apps gallery,flutter   # launch, rest, background, page:list, size
```

`compare.sh build` does not build this app: build it as above. Raw rows go to
`benchmarks/results/android/raw/`. `--layer flutter=<name>` or `FLUTTER_LAYER` overrides the layer.
