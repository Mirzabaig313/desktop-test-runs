# The Compose twin

Pages of the gallery written with Jetpack Compose and Material 3, as an Android developer writes a
Compose app. `scripts/compare.sh` measures it against the gallery. It is the native comparison on
Android. The platform-views twin in `../android-views` covers only Home, List and Fields. Compose is
a dependency of this app only, never of the framework.

- Application id `dev.framebind.composetwin`, one activity, never published.
- A standalone Gradle project. The framework's build does not build it.
- The same toolchain and release setup as the platform-views twin: `compileSdk` and `targetSdk` 36,
  `minSdk` 30, JDK 17, R8 with resource shrinking, a debug-signed release, and `FLAG_SECURE` unless
  built with `-Pframebind.allowScreenshots=true`.
- One ABI, `arm64-v8a`.
- Permissions: the two notification permissions of the Live update page, `INTERNET` for the HTTPS
  page and `ACCESS_NETWORK_STATE` for the Platform page. `allowBackup="false"`.
- The network security config allows system CAs only and no clear text. A build made with
  `-Pframebind.labHttpsCa=<pem>` also trusts that certificate, for `localhost` alone.
- It logs nothing but the Images page's statistics line (counts and times).

## Pages

An intent string extra `open` makes a page the first and only screen:

```sh
adb shell am start -n dev.framebind.composetwin/.MainActivity --es open sheets
```

The values are `feed`, `sheets`, `sheets-island`, `transition`, `live-update`, `clipboard`,
`overlay`, `controls`, `https`, `platform`, `images`, `glass`, `mixed`, `refresh`, `grid` and
`sections`. Any other value starts on Home. The extra is read once, so stop the app before the next
run (`adb shell am force-stop dev.framebind.composetwin`).

Home, Pages and List are reached from the tab shell. The Fields and Lab tabs show a title only.

The JVM tests read the gallery's Rust sources and fail when a fixture, a text or a token differs.
There are no instrumented tests and no Compose UI tests.

## Build

From `android/`, with the framework's wrapper (the first build needs the network):

```sh
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
./gradlew -p ../benchmarks/android-compose :app:testDebugUnitTest :app:assembleDebug :app:assembleRelease
```

APKs: `benchmarks/android-compose/app/build/outputs/apk/{debug,release}/`.

## Dependencies

All pinned. The BOM 2026.06.01 is the newest whose libraries compile against SDK 36, the twin's `compileSdk`: the Compose 1.12 libraries of later BOMs ask for 37. The app compiles with AGP 9.5.1's built-in Kotlin 2.2.10, and `kotlin-stdlib` resolves to 2.2.10 in the release classpath.

| Dependency | Version | Modules it brings (its whole tree, itself not counted) |
| --- | --- | --- |
| Compose compiler Gradle plugin `org.jetbrains.kotlin.plugin.compose` | 2.2.10 (build only, not in the APK) | |
| `androidx.compose:compose-bom` | 2026.06.01 (pins the three below) | 0 |
| `androidx.activity:activity-compose` | 1.13.0 | 90 |
| `androidx.compose.ui:ui` | 1.11.4 | 87 |
| `androidx.compose.foundation:foundation` | 1.11.4 | 95 |
| `androidx.compose.material3:material3` | 1.4.0 | 103 |
| `junit:junit` (tests only) | 4.13.2 | |

The trees overlap: the release runtime classpath holds 105 modules in all, with `kotlin-stdlib` 2.2.10, `kotlinx-coroutines` 1.9.0, `androidx.core` 1.18.0, `lifecycle` 2.9.4, `emoji2` 1.4.0, `profileinstaller` 1.4.0, `startup-runtime` 1.1.1 and `graphics-path` 1.0.1 among them (`./gradlew -p ../benchmarks/android-compose :app:dependencies --configuration releaseRuntimeClasspath`).

What the libraries add to the merged manifest: the `androidx.startup` provider with the emoji2, process-lifecycle and profile-installer initializers, and the profile installer's receiver (exported, guarded by the system's `DUMP` permission). `androidx.core`'s own signature permission and its `uses-permission` are removed in the manifest (`tools:node="remove"`): this app registers no receiver, so `aapt2 dump permissions` shows the package line, the two notification permissions, `INTERNET` and `ACCESS_NETWORK_STATE`.

## Differences from the gallery

The differences that can move a measured number or change what is on screen. The platform-views
twin's table (`../README.md`) applies to everything not listed here.

| Where | Difference |
| --- | --- |
| Look and motion | Buttons, checkbox, radio, slider, segmented row, large top bar, list items and ripples are Material's, with their own sizes and animations, in the gallery's colors |
| Baseline profile | Compose ships one, and `profileinstaller` writes it a few seconds after the first launch after an install. This can widen the spread of the first run |
| Scrolling | Compose's fling decay, not the phone's `OverScroller`, so the same swipe may travel a different distance |
| Lazy lists | Feed and lists compose only what is near the screen; the gallery builds all 12 feed cards |
| Swipe to delete | `SwipeToDismissBox` with its own fling threshold, and no resisted drag to the left |
| Push and pop | A spring slide with the gallery's dim as a black layer. The gallery darkens the page's own colors |
| Shadows | The island and the dialog use Compose's shadow, not the gallery's Gaussian one |
| Footer | Writing it asks for a frame, so it can add one frame after a motion |
| Emoji | Compose uses `emoji2`, set up at start by `androidx.startup` |
| Live update | The gallery's calls also cross JNI and the plugin channel; that cost is what the page measures |
| Lists screens | Each opens alone, so the bar's arrow leaves the app. The gallery keeps Home and Lists under it |
| Pull to refresh | Material's indicator; no accessibility action besides "Refresh now" |
| Glass | The bar is a blur, a tint and a rim. The gallery also bends and tones what is under it, so the twin does less work |
| Images | Platform `ImageDecoder` and `LruCache` with the gallery's limits; the gallery's page of hostile files is not built |
| Platform | A permission refusal is remembered only until the process ends |
| Reduce motion | The switch keeps its state and nothing follows it |

Not checked on a device: the Lists screens, the keyboard hiding the tab bar, and keyboard focus
order in the radio group and the tab bar.
