# The Framebind framework

## What it is

**Framebind** is a UI framework written in Rust. It is cross-platform: Android, iPhone, Mac, Linux and Windows. It draws every pixel itself on the GPU, with Metal on Apple systems, with Direct3D 11 on Windows (else Vulkan), and with Vulkan on Android and Linux. It is an alternative to Flutter, open source under the licence `MIT OR Apache-2.0`. Every source identifier uses the name since 2026-11-16 ([D-OSS-11](decisions.md#d-oss-11)): crates `framebind-*`, Kotlin package `dev.framebind.host`, Swift package `FramebindHost`, plugin channels `framebind.<name>`.

Its first user is a private app of the maintainer's, "the first-party app" in these documents. Today the framework's Android sample app is a widget gallery (`dev.framebind.gallery`, "Framebind Gallery"). Version 0.1.0 is the framework's first public version, and no app built on it is in a store.

How it grows (decided 2026-11-15, [D-SCOPE-12](decisions.md#d-scope-12) and [D-SCOPE-14](decisions.md#d-scope-14)): a small core holds what nearly every app needs and what only the framework can do; everything else is an opt-in package, so an app pays only for what it uses. The framework team builds every missing capability itself, ranked by priority: what the first-party app needs now, then what a typical product app needs, then the rest ([`roadmap.md`](roadmap.md) §4.7). For an app developer that means: the framework will build it; if you need it sooner, build it yourself ([`guides/extending.md`](guides/extending.md)); if your package meets the six criteria (roadmap §2.1, [D-SCOPE-18](decisions.md#d-scope-18)), the framework lists it and stops planning its own. Widgets that are pure composition (an app bar, chips, pickers) ship as opt-in packages, for app size ([D-SCOPE-17](decisions.md#d-scope-17)). The first public release, version 0.1.0, ships Android, the iPhone, the Mac, Linux and Windows ([D-OSS-21](decisions.md#d-oss-21)).

Terms used on this page:

| Term | Meaning |
| --- | --- |
| host | The platform layer that owns the window, the threads and input, and runs the app: `framebind-android` with the Kotlin module `:host`, `framebind-apple` with the Swift package `FramebindHost`, `framebind-linux` and `framebind-windows`. What they share is in `framebind-host`. |
| signal | A reactive value. A closure that reads it runs again when it changes. |
| binding | A closure attached to an element (its layout, look, text or accessibility) that reruns when a signal it read changes. |
| steady frame | A frame drawn while nothing is created or removed (an animation step, a repaint). A fling or a spring still writes a signal each frame and allocates; an allocation-free `Signal::set` is a backlog item. |
| at rest | Nothing moves and no input arrives. |
| test phone | Xiaomi 2511FPC34I, 1268 × 2756, 120 Hz: the phone every number on this page was measured on, with Android 16 (figures of 2026-12-26 and later: Android 17). |

## The target: the same as native, or better

The target: the same as native, or better. An app built on this framework should use no more memory, CPU and battery than the same screen written as a native Android app (Kotlin with the platform's own views), and less where it can. Flutter and React Native are not the bar; the native app is. Since 2026-11-20 the standing native comparison on Android is a Jetpack Compose app (`benchmarks/android-compose`), because Compose is what Android developers write today; the platform-views twin (`benchmarks/android-views`) stays as a frozen reference of the leanest native app ([D-TEST-09](decisions.md#d-test-09)).

The maintainer's four pillars (2026-11-21, fourth added 2026-12-01; [D-SCOPE-23](decisions.md#d-scope-23)): (1) security; (2) efficiency: memory, app size, CPU and battery over hours of use; (3) native feel: the look, behaviour and platform access of a native app; (4) developer-friendly, for both new and migrating developers: one-step setup and migration without configuration traps, clear APIs, sensible defaults with opt-in choices, device-free tests and build-time checks. Cold-start time is a recorded gap of low priority.

### Scorecard against the native Kotlin app

The native reference is a minimal Kotlin app built for the comparison (not in the repository): one `Activity` with a platform `ListView` of 10,000 two-line rows, no libraries, debug build. This framework's app is the widget gallery, debug APK on the `android-dev` profile (optimised, debug checks on). Both ran on the test phone with the same swipes. "Settled" means after opening the List page, flinging it, and returning to the home screen.

| Measure | Native Kotlin | This framework | Verdict | Source |
| --- | --- | --- | --- | --- |
| Settled total memory (PSS) | 111 MB | 102 MB (retest); 99.3–104.1 MB over three passes (Task 8) | ahead | memory plan, retest table; P2 Task 8 |
| Just-launched total memory (PSS) | 114 MB | 131 MB (retest); 134–137 MB (Task 8) | behind on the reading, but an accounting effect, not extra memory: Android charges the swapchain images to the app until each has been presented once (GPU memory is constant from the first second); native shows the same effect, but less of it. Nothing to fix | memory plan, retest table and "open items" §1; P2 Task 8 |
| Graphics memory (EGL + GL mtrack), settled | 50 MB | 37.5 MB (23.4 + 14.1) | ahead | memory plan, retest table; P2 Task 8 |
| GPU memory (`dumpsys gpu --gpumem`), settled | 95 MB | 82.4 MB | ahead | memory plan, retest table; P2 Task 8 |
| Background total memory (PSS) | 68 MB | 69 MB | level: already at parity, with 0 MB of graphics in the background; no change made | memory plan, retest table and "open items" §3 |
| CPU while flinging the list | 69% of one core | 58% | ahead in this setup (ours optimised, native debuggable; one run each); not compared release against release | memory plan, retest table |
| CPU at rest | not measured | 0 (home screen: 0–1 ticks in 20 s, 0 in 60 s) | not compared | memory plan, retest table; P2 Task 8 |
| Battery, app's CPU, 1 min fling + 1 min idle | 1.16 mAh | 0.85 mAh | ahead in this setup (ours optimised, native debuggable; one run each); not compared release against release | memory plan, retest table |
| Battery, screen, the same two minutes | 8.35 mAh | 8.35 mAh (build before P1) | level | memory plan, "App size and battery" |
| Frame rate and frame time on the List fling | not measured | 120 frames a second on the compositor's own record (2026-11-16, one fling: 218 frames, none dropped, 213 intervals of 8 ms and 5 of 16 ms). UI-thread work per frame: `ui_avg_us` 816–930, `ui_p99_us` 1949–2499; render thread `render_avg_us` 309–370 (P2 Task 8). The log's `frames=120` is the size of its statistics window, not a rate | not compared | P2 Task 8; frame-rate hint spec §8.1 |
| Release app size for one phone (arm64) | 21 KB (R8, no libraries) | 10.34 MB (the gallery, 2026-12-26, its 36 photos 2.84 MB of it; 4.84 MB on 2026-11-15) | behind: the app ships its own renderer, text engine and widgets as a native library; that is a fixed cost a platform-views app does not pay | [app size](../benchmarks/results/android/2026-12-26-app-size.md) |

Conditions: one phone, one simple list app, one or a few runs per number. Both apps were debug builds (ours on the optimised `android-dev` profile), except the size row, which compares release builds. Not compared: start-up time against native, complex screens, text-heavy screens, other phones, frame times of the native app.

### How the target is pursued

These exist in the code today:

- **No frames at rest.** The app asks the host for a frame only when a signal changed, an animation runs, or input arrives. Tests check it (`the_widgets_ask_for_nothing_at_rest` in `framebind-widgets`).
- **Zero UI-thread heap operations per steady frame** (a repaint or a stepped animation's step). Host tests count them for a repainted canvas, a running ticker, a spinner and a sweeping progress bar (`a_steady_canvas_touches_the_heap_on_neither_thread` and others in `framebind-android`). A fling or a spring still allocates, because each frame writes a signal; an allocation-free `Signal::set` is a backlog item.
- **Stepped animations ask for a frame only when the picture changes** (`Ticker::sleep`). On the test phone a showing spinner went from 516 CPU ticks in 10 s (`frames=120`) to 66 ticks in 10 s. The indeterminate progress bar took 268 ticks in 5 s at the display's rate, about 54% of a core, and 241 ticks in 10 s at 32 frames a second, about 24%.
- **A lower animation rate while the device saves power** (`Env::power_saving`): the bar's sweep drops to 16 frames a second. Measured: 87 ticks in 10 s with the phone's battery saver on, about 9% of a core.
- **Drawing into the window's own surface** (`Window.takeSurface`), with Android's own renderer off for the activity (`hardwareAccelerated="false"`), and asking Vulkan for the driver's minimum swapchain image count.
- **System fonts mapped read-only** (`mmap`) instead of copied onto the heap. The 32 MB CJK collection and the 2.8 MB emoji font are no longer copied; the pages read show as shared, clean file memory.
- **Text caches dropped under memory pressure** (`onTrimMemory`), kept while the app is merely hidden.

Planned toward it:

- A frame-rate hint for the display, so a variable-refresh panel can slow down with a stepped animation: **planned** (roadmap item 11 in `2026-11-13-components-plugins-future`). The test phone's panel has four fixed modes; without a hint it stays at 120 Hz while a spinner or a bar shows, and drops to 60 Hz by itself at rest (measured 2026-11-16).

Investigated and closed (memory plan, "The open items, investigated"):

- Trimming memory in the background: **no change planned**. It is already level with native (69 MB against 68 MB, 0 MB of graphics). The host drops its text caches under memory pressure and keeps them on `UI_HIDDEN` on purpose; dropping more there would save a few MB and cost a slower return to the app.
- Memory just after launch: **nothing to fix**. The higher reading is an accounting effect that settles once every swapchain image has been shown. The GPU memory itself is mostly the driver's minimum of 5 swapchain images; holding fewer needs a presentation path without a Vulkan swapchain, and that spike was tried and dropped (memory plan, "The own-buffers experiment").

## Design choices and what each buys

| Choice | What it buys |
| --- | --- |
| Build once, bind to signals. A view's `build` runs once; text, layout, look and accessibility are bindings that rerun when the signals they read change. | No rebuild of a widget tree on change; a theme or font-size switch repaints without rebuilding. |
| Zero UI-thread heap operations per steady frame. | No allocator work in repaints and stepped animations (tested); flings and springs still allocate per frame (backlog). |
| No frames at rest. | About 0% CPU at rest (0–1 ticks in 20 s and 0 in 60 s on the settled home screen; a fresh launch spent 5 ticks in its first minute, not traced). |
| Stepped animations sleep between steps. | A spinner costs 8 frames a second, not 120. |
| Drawing into the window's own surface. | One layer and one set of buffers, not a `SurfaceView` plus the window's. |
| System fonts mapped read-only. | Fonts cost shared, reclaimable file pages, not heap. |
| A typed plugin channel for platform features. | Platform code (Kotlin) is reached by message, with a size limit and a sensitive flag on both sides; no app-specific JNI. |
| Accessibility through AccessKit. | One accessibility tree in Rust, mapped to Android by AccessKit's adapter (a patched copy in `vendor/`). |
| Secret text masked and wiped. | Password fields show bullets by default; secret bytes are zeroed when dropped or replaced; glyph and icon pixels are wiped when evicted. The [security page](security.md) lists every protection with its default and its switch, and what the framework cannot protect. |
| Content kept out of screenshots (`FLAG_SECURE`) by default. | The app's screens never appear in screenshots or the recents thumbnail. |

## Features

Status: **done** (in the code, tested), **partial** (in the code with stated gaps), **planned** (in a spec or the backlog, not in the code).

| Area | Feature | Status |
| --- | --- | --- |
| Reactivity | Signals, memos, effects, scopes; build once and bind | done |
| Reactivity | Keyed and dynamic children | done |
| Layout | Flexbox subset in dp: direction, grow, shrink, basis, gap, padding, align, justify, absolute position | done |
| Layout | Wrapping rows | done |
| Layout | Wrapping columns | planned |
| Layout | Right-to-left layout and bidirectional text | planned: logical start and end edges before the first release (tier 1), mirrored layout and bidi text in tier 2 (R-CORE-18, D-LAYOUT-04) |
| Rendering | Renderers on Vulkan 1.1, Metal and Direct3D 11: rounded boxes with borders, shadows, lines, grey and colour glyphs, clips | done; neither the Vulkan renderer on a computer nor the Direct3D 11 one has run on a real graphics card |
| Rendering | Glass surfaces that blur what is behind them (the Glass look) | done on Metal and Vulkan; on Direct3D 11, so on most Windows PCs, each is a solid surface |
| Rendering | Canvas for custom drawing (filled and stroked rects, lines, polylines, shadows, text, icons, clips) | done |
| Rendering | Arcs and paths on the canvas | planned |
| Rendering | Images, decoded by the platform's own decoders, on Linux and Windows by decoders in Rust (PNG, JPEG, WebP, the first frame of a GIF) | built; on Linux and Windows run in tests only |
| Rendering | Transforms: a uniform scale and a move, which touch and accessibility follow; no rotation | partial (R-CORE-13) |
| Text | Shaping, line breaking, ellipsis, font fallback through the system's `fonts.xml` | done |
| Text | Colour emoji (COLRv1) | done |
| Text | Font scale and bold text, followed without a rebuild | done |
| Text | Text editing: caret, selection, handles, menu, IME, hardware keyboard, dead keys | done |
| Text | Secret fields: masked, wiped, copy as sensitive, no cut | done |
| Text | Localised strings (the menu and Show/Hide labels are English) | planned |
| Text | Paragraph alignment (start, end, center, justify) | planned, tier 1 (R-CORE-29) |
| Text | An app's own font, as an opt-in (system fonts stay the default) | planned (R-CORE-16, D-TEXT-08) |
| Widgets | Text, row, column, card, spacer, divider, button, text field, secret field, scroll view, virtual list, swipe row, navigator, icon, icon button, spinner, progress bar, dialog, snackbar | done |
| Widgets | Lists: rows as tall as their content, pull to refresh, a lazy grid and a fixed grid, sticky section headers, scroll phases, jumps and animated scrolls to a row | done; measured on the phone 2026-12-26 |
| Widgets | 53 Lucide icons | done |
| Widgets | Checkbox, radio buttons, slider, switch, chips, segmented control, tab bar, search field, avatar, image | built |
| Widgets | Date and time pickers (as a package) | planned (R-OFF-6) |
| Widgets | Window-level overlay layer for dialogs, snackbars and menus | planned |
| Widgets | Looks (`set_look`) and a changed theme for a part of the screen (`theme_override`) | built |
| Motion | Springs, tweens, tickers on the frame clock; overscroll with a bounce; fling from the platform's scroller on Android (stock Android's spline where no host runs flings) | done, except the platform's fling: built, and proven on the phone with debug builds (2026-11-17); the release-against-release comparison is open (R-DX-7), so by rule 17 it is not done (D-ANIM-06) |
| Motion | Stepped animation and a lower rate while saving power | done |
| Motion | The system's setting for less motion | done on Android, Linux and Windows; the iPhone and the Mac do not pass it on |
| Motion | Frame-rate hint for the display | planned (roadmap item 11) |
| Navigation | Screen stack with predictive back | done |
| Navigation | Nested navigators (tabs with a stack each) | planned, tier 1 (R-CORE-19) |
| Input | Touch gestures: tap, double tap, long press, pan, with a gesture arena | done |
| Input | Keyboard focus: Tab, D-pad, Enter, Space, context-menu key | done |
| Input | Mouse hover, buttons and wheel | built on the Mac, Linux and Windows |
| Accessibility | Roles, labels, values, actions, live regions, modal, headings, list positions through AccessKit | done |
| Accessibility | Numeric ranges (progress, meters, sliders) | done |
| Accessibility | VoiceOver on the iPhone and the Mac, through Framebind's own adapter in `framebind-apple` | built, not checked on a real iPhone |
| Platform | Typed plugin channel with a Rust half and a platform half, in Kotlin on Android and in Rust on the others; permission allowlist checked at build | done |
| Platform | Per-plugin executors and cancel path for background plugins | done |
| Platform | Code generator for plugin interfaces | planned (roadmap item 3) |
| Platform | Embedded native views (WebView, maps, video) | planned (roadmap item 4) |
| Platform | Camera, image picker, permissions plugins | planned (roadmap item 5) |
| Platform | Notifications plugin (`framebind-plugin-notifications`) | partial: the app's half, the half for Android in Kotlin, which ran on Test Lab's virtual phones only, and the half for Linux and Windows in Rust. On Linux it ran in its tests only, over a private bus; on Windows Server and a Windows 11 on Arm also in a small app, whose notification a click reached. A person has seen one on a Windows 10 PC, and none on Linux. The half for the iPhone and the Mac, in Rust, was seen in part by a person on a Mac, and a test app read the system's lists on a Mac and in a simulator. On Windows every post of an app with no app id answers `Unavailable` |
| Platform | Secure store plugin (`framebind-plugin-secure-store`): small secrets kept by name at a strength the app states, on Android, the iPhone and a Mac app signed with a profile for the app alone; on Linux and Windows any program of the user can read them | built, with a half for each platform; ran in tests: on Test Lab's phones, in a simulator, with GNOME Keyring, KWallet and KeePassXC in a Debian of their own, and on Windows Server and a Windows 11 on Arm. The gallery's Plugins page has a card for it. It ran in no signed app of Apple's; a key in a PC's security chip is not built |
| Platform | Connectivity plugin and file picker plugin, with a half for each platform | built, not measured |
| Platform | Live Updates plugin: a live status (progress, a journey, a countdown) in the notification shade, the status chip and a phone maker's island; by default its text stays off the lock screen, and Android hides all of it there, while an iPhone, a Mac and a Linux desktop can show its title and progress; a module for platform halves written in Rust | built (D-PLUGIN-16, D-SEC-19); its comparison with a Compose twin and its check on the phone are not done |
| Platform | HTTPS plugin (`framebind-plugin-https`): requests from a worker thread with a cancel token, over the platform's own HTTPS client and trust (`HttpsURLConnection` on Android, `NSURLSession` on Apple systems, the system's libcurl on Linux, WinHTTP on Windows), to the hosts the app allows, no redirects, caches or cookies, a connect bound, a deadline and a body cap, a sensitive channel, nothing logged | built for all five platforms (D-PLUGIN-19, D-PLUGIN-20); compared with a direct platform call on Android only |
| Platform | An app as an Android autofill provider for other apps (a package) | planned, tier 2 (R-OFF-23, D-PLUGIN-10) |
| Platform | Clipboard with sensitive copies cleared after 60 s | done, with limits: a phone that lets only the app in front write to the clipboard refuses the clear, and the Mac and GNOME copy no secret at all ([security](security.md#the-clipboard)) |
| Host | Dark mode, insets, keyboard insets, rotation without recreating the activity | done |
| Host | Host that survives activity recreation | planned |
| Platforms | The iPhone and the Mac (built, not measured), Linux (built without screen reader support) and Windows, both run with software graphics drivers only and not measured | [status](status.md#platforms) |
| Release | Version 0.1.0 of every framework crate, on all five platforms | 0.1.0 is the first release (D-OSS-21, D-API-12) |
| Tooling | Fast restart, then a hot-reload attempt after a feasibility spike | planned (R-DX-4, D-SCOPE-15) |
| Tooling | CI for the public repository | set up: the checks for each pull request, the advisories once a day, fuzzing and the size of an app once a week (R-OSS-8, D-TEST-08) |

## Compared with Flutter and React Native

Native Android is the target; Flutter and React Native are shown for context. Flutter is the parity reference for the phone platforms only: [`flutter-parity.md`](flutter-parity.md) counts 399 capabilities, of which 121 are Done, 97 Partial, 63 Planned, 108 Not planned and 10 Not applicable (2026-12-27). Desktop will be measured against desktop frameworks, in a map of its own written before the first desktop work: Qt for features, GPUI for measured performance, Flutter's desktop support, Electron, and .NET through WPF, Avalonia UI and WinUI 3, aiming at a batteries-included widget kit ([D-SCOPE-13](decisions.md#d-scope-13)).

### Architecture and features

| Topic | This framework | Flutter | React Native |
| --- | --- | --- | --- |
| Language for app code | Rust | Dart | JavaScript or TypeScript |
| How the UI is drawn | Own renderer: Metal on Apple systems, Direct3D 11 or Vulkan on Windows, Vulkan 1.1 on Android and Linux, with no fallback there: a device without working Vulkan 1.1 cannot run the app (the OpenGL fallback, D-RENDER-05, is not scheduled since 2026-11-19) | Own renderer: Impeller by default on iOS and on Android API 29+; on Android without Vulkan it falls back to OpenGL | Platform views, through the Fabric renderer |
| UI update model | Build once; bindings rerun when signals change | Widgets rebuilt on state change; the framework updates its element and render trees | React renders a tree; the renderer reconciles it and mounts changes to native views |
| Threads | Android UI thread runs the app, layout and paint into a display list; a render thread records and submits Vulkan; a plugin pump thread; a font-reading thread | Platform, UI, raster and I/O threads | UI (main) thread and JavaScript thread; the render pipeline runs mostly on the JavaScript thread |
| Layout model | Flexbox subset in dp, with wrapping rows | Box constraints passed down, sizes passed up | Flexbox (Yoga) |
| Text and fonts | Own layout, rasteriser and colour glyph painter over harfrust (shaping) and read-fonts (font reading), system fonts mapped read-only, COLRv1 emoji | Own text layout in the engine | Platform text views |
| Animation and frames | Springs, tweens and tickers on the frame clock; frames only when something changes; stepped animations sleep between steps | Animation controllers ticked once per frame while running | `Animated` API (with an optional native driver); libraries add more |
| Accessibility | AccessKit tree mapped to Android | Semantics tree mapped to platform accessibility | The native views' own accessibility |
| Platform features | Typed plugin channel (Rust and Kotlin halves) | Platform channels, Pigeon, `dart:ffi` | Native modules and Turbo Modules (through JSI) |
| Hot reload | None; fast restart and a hot-reload attempt planned (R-DX-4) | Stateful hot reload in debug builds | Fast Refresh |
| Platforms today | Android 11 and later (measured); iPhone from iOS 16 and Mac from macOS 14 (built, not measured); Linux on Wayland (built without screen reader support) and Windows 10 1809 and later, neither measured. 0.1.0 ships all five (D-OSS-21) | Android (API 24 to 37), iOS (15 to 27), web, Windows, macOS, Linux (as of 3.50) | Android and iOS in core; Windows and macOS (Microsoft), visionOS, tvOS and web out of tree |
| Widget set | The widgets under "Features" above and 53 icons | Material and Cupertino libraries | Core components; libraries add more |
| Package ecosystem | None | pub.dev | npm |
| Tooling and devtools | None; a once-a-second frame statistics log line | Flutter DevTools | React Native DevTools |
| Maturity and production use | First public version 0.1.0; one public app (a widget gallery) | Stable since 1.0 (December 2018); used in production apps | Released 2015; "powers production apps by Meta" (React Native docs) |
| Licence | `MIT OR Apache-2.0` | BSD-3-Clause | MIT |
| Release app size, one phone | 10.34 MB measured (the gallery, 2026-12-26, its 36 photos 2.84 MB of it) | 14.8 MB measured (a 10,000-row list, Flutter 3.47.1, 2026-11-14) | not measured here |
| Memory and CPU for a simple list | See the measured table | See the measured table | not measured here |

Facts about Flutter and React Native as of 2026-11, from these pages (fetched 2026-11-15):

- Flutter supported platforms, "As of Flutter 3.50": <https://docs.flutter.dev/reference/supported-platforms>
- Flutter Impeller: <https://docs.flutter.dev/perf/impeller>
- Flutter SDK archive (says 3.50 is live): <https://docs.flutter.dev/install/archive>
- React Native versions (lists 0.88 as the latest stable): <https://reactnative.dev/versions>
- React Native New Architecture (default since 0.76): <https://reactnative.dev/architecture/landing-page>
- React Native threading model: <https://reactnative.dev/architecture/threading-model>
- React Native out-of-tree platforms: <https://reactnative.dev/docs/out-of-tree-platforms>

The other Flutter and React Native cells are general knowledge of both projects; they were not checked against their documentation.

### Measured on the test phone

Conditions (from `2026-11-14-memory-optimisation`, 2026-11-14): the test phone; each app shows a list of 10,000 two-line rows (ours: the gallery's List page); the same swipes for all. Native Kotlin: a platform `ListView`, debug build. This framework: the gallery's debug APK on the `android-dev` profile. Flutter: 3.47.1, `ListView.builder`, release build. Our debug-profile build is compared with a release build of Flutter. All figures are of 2026-11-14; the raw rows are not published.

| Measure | Native Kotlin | This framework | Flutter (release) |
| --- | --- | --- | --- |
| Just launched: total PSS | 114 MB | 131 MB | 183 MB |
| Settled: total PSS | 111 MB | 102 MB | 174 MB |
| Settled: graphics | 50 MB | 37.5 MB | 77 MB |
| Settled: GPU memory | 95 MB | 82 MB | 132 MB |
| Settled: native heap | 12 MB | 14 MB | 29 MB |
| Background: total PSS | 68 MB | 69 MB | 112 MB |
| Flinging the list: CPU | 69% of one core | 58% | 81% |
| Idle CPU | not measured | 0 | about 2% (16 ticks in 8 s, measured while dumps ran) |
| Battery, app CPU, 1 min fling + 1 min idle | 1.16 mAh | 0.85 mAh | 0.96 mAh |
| Release size for one phone (arm64) | 21 KB | about 4.2 MB | 14.8 MB |

React Native was not measured on this phone.

The newest figures for this framework (P2 Task 8, 2026-11-15, same phone and method): settled total PSS 99.3–104.1 MB, graphics 37.5 MB, GPU memory 82.4 MB, just launched 134–137 MB, release size 4.84 MB. The gallery has grown since, with more pages and 36 photos: 10.34 MB on 2026-12-26 ([app size](../benchmarks/results/android/2026-12-26-app-size.md)).

What this test does not show: one simple list app on one phone; no complex or text-heavy screens; one or a few runs per number; no raw rows to check them by. Start-up time was recorded only for some apps (ours: cold start 560 ms with cleared data, warm start 176 ms), with different methods, so it is not compared.

## Supported platforms and versions

| Item | Value | Where it is set |
| --- | --- | --- |
| Android | API 30 (Android 11) and later; built against API 36 | `minSdk = 30`, `compileSdk = 36`, `targetSdk = 36` in `android/gallery/build.gradle.kts` |
| GPU | Windows: Direct3D 11 on the GPU, then Vulkan, then Direct3D 11 on the CPU. Android and Linux: Vulkan (1.1 on Android; a newer version is used when present: the test phone reports `vulkan=1.3`). iPhone and Mac: Metal. Outside Windows there is no fallback renderer: the OpenGL fallback (D-RENDER-05) is not scheduled since 2026-11-19 | `uses-feature android.hardware.vulkan.version 0x401000` in the Android manifest; `crates/framebind-render` |
| ABIs | `arm64-v8a`, `x86_64` | `abiFilters` and `scripts/build-android.sh` |
| Rust | 1.101.0, targets `aarch64-linux-android` and `x86_64-linux-android` | `rust-toolchain.toml`; `rust-version = "1.101"` in `Cargo.toml` |
| Android NDK | 30.0.16248370 | `ndkVersion`, `build-android.sh` |
| JDK | 17 | `compileOptions` in the Gradle files |
| iPhone | iOS 16 and later, Metal, in Swift and Rust; run on two Firebase Test Lab iPhones by scripted tests, and on a Mac through Mac Catalyst; not measured | `apple/FramebindHost`, `crates/framebind-apple`, `scripts/build-apple.sh` |
| Mac | macOS 14 and later on Apple silicon, Metal, a native AppKit app | the same; `build-apple.sh mac` |
| Linux | Wayland, Vulkan; no screen reader support; run with a test display and a software driver only. X11 follows in a 0.1.x release | `crates/framebind-linux`; an app is built with `framebind build linux`, the gallery with `scripts/build-desktop.sh` |
| Windows | Windows 10 version 1809 and later, Direct3D 11, else Vulkan; screen reader support not tried with Narrator; run on GitHub's Windows Server and its Windows 11 on Arm only, with software drivers | `crates/framebind-windows`; an app is built with `framebind build windows` |

Web is not a target. Each platform's dependencies stay out of every other platform's build: Apple-only crates are never compiled for Android, and the Vulkan crate (`ash`) is not in an iOS build; `scripts/check-target-deps.sh` proves it for each target ([`decisions.md`](decisions.md#d-scope-11)). The platform-neutral parts of a host are in the crate `framebind-host`, which every host uses.

## The crates

| Crate | What it is |
| --- | --- |
| `framebind-render` | The display list (`Scene`), its instance types, and the Vulkan, Metal and Direct3D 11 backends. |
| `framebind-layout` | A flexbox subset in dp, with wrapping rows. |
| `framebind-text` | Fonts, shaping, line breaking, rasterising, the glyph atlas, the editing buffer, icons. |
| `framebind-core` | Signals and scopes, the element tree, layout and paint walks, gestures, animation, accessibility, the canvas, the plugin channel. |
| `framebind-widgets` | Theme tokens, the widgets and the bundled icons. |
| `framebind-gallery` | The demo app: a screen stack of the pages in `Page::ALL`, the lab page among them. |
| `framebind-android` | The Android host: JNI entry points, UI and render threads, keyboard, accessibility bridge, mapped fonts, the `app!` macro. |
| `framebind-host` | What every host shares: the UI-thread host without its platform, the render thread, the desktop driver, the plugin queue, mapped font files. |
| `framebind-apple` | The iPhone's and the Mac's host in Rust: the C functions the Swift package `apple/FramebindHost` calls, Metal's layer, text input, accessibility. |
| `framebind-linux`, `framebind-windows` | The Linux host (Wayland) and the Windows host (Win32). |
| `framebind-desktop` | The desktop entry: `app!` and `run` for Linux and Windows. |
| `framebind-cli` | The `framebind` tool: `create`, `build`, `run`, `doctor`, `add`, for all five platforms. |
| `framebind-gallery-android` | The gallery as an Android native library: one `framebind_android::app!` line. |
| `framebind-plugin-demo` | The Rust half of the demo plugin (channel `framebind.demo`). |
| `framebind-plugin-live-update` | The Rust half of the Live Updates plugin (channel `framebind.live_update`, sensitive): the content and its checks, the `LiveUpdate` handle, the wire and the pacing. Its Kotlin half is the Gradle module `:plugin-live-update`. |
| `framebind-plugin-https` | The Rust half of the HTTPS plugin (channel `framebind.https`, sensitive): the allowed hosts and limits, the request checks, the wire, the strict reply decoder, `Https::send`. |
| `framebind-widget-pack-example` | Widgets built from the public API only, as an outside author would. |

Dependencies point one way: `framebind-widgets` → `framebind-core` → `framebind-layout`, `framebind-text` → `framebind-render`. No `framebind-*` crate depends on an app.

## What it does not do

- Run on every platform equally well yet: Linux has no screen reader support, neither Linux nor Windows has run on a real graphics card, and nothing outside Android is measured ([status](status.md#platforms)). Web is not a target.
- Decode a HEIF or AVIF picture on Linux or Windows, embed native views, or offer date and time pickers.
- Lay out right to left (planned: tier 2; the layout API's start and end names are built), or translate its built-in strings.
- Follow the system's setting for less motion on the iPhone or the Mac (it does on Android, Linux and Windows).
- Hot reload (fast restart first, then an attempt after a feasibility spike), or offer developer tools beyond a frame statistics log line.
- Let an app ship its own font (planned as an opt-in).
- Fill other apps' forms as an autofill provider (a package, planned in tier 2), or offer a new password to one for saving (a field with an autofill hint is filled on Android and on the iPhone; built, not checked on a device).
- Survive the activity being recreated without losing state (a configuration change that the manifest does not list recreates it).
- Clear a sensitive clipboard copy from the background on every phone: one that lets only the app in front write to the clipboard refuses the clear ([security](security.md)).

## Reading map

| Read | For |
| --- | --- |
| [`../AGENTS.md`](../AGENTS.md) | Start here: the repository map, commands and rules |
| [`status.md`](status.md) | What is done, in progress and next |
| [`roadmap.md`](roadmap.md) | The one ordered plan: every item by track and phase, the core work that unblocks the most, everything still to build ranked in three tiers, and the decisions the maintainer needs to make |
| [`flutter-parity.md`](flutter-parity.md) | 399 capabilities a Flutter team relies on, with this framework's status on the phone platforms |
| [`parity-triage.md`](parity-triage.md) | Where each Not planned capability belongs (core, package, app, tooling, declined, desktop) and what the core must provide first |
| [`parity-completion.md`](parity-completion.md) | What finishing each Partial and Planned capability takes, with the corrections applied to the parity map |
| [`architecture.md`](architecture.md) | Threads, the frame pipeline, the host, plugins |
| [`host-contract.md`](host-contract.md) | What every platform host must do, and how each platform does it |
| [`decisions.md`](decisions.md) | Every decision, with its reason and date, and the open ones |
| [`guides/building-an-app.md`](guides/building-an-app.md) | A new app on the framework |
| [`guides/writing-a-plugin.md`](guides/writing-a-plugin.md) | A plugin: Rust crate plus Kotlin module |
| [`guides/testing.md`](guides/testing.md) | Test patterns: allocation counts, fake clock, plugin test doubles, public-API lists |
| [`component-contract.md`](component-contract.md) | The rules every widget meets |
| [`reference/framebind-core.md`](reference/framebind-core.md) | `framebind-core` reference |
| [`reference/framebind-widgets.md`](reference/framebind-widgets.md) | `framebind-widgets` reference: theme and widgets |
| [`reference/framebind-layout.md`](reference/framebind-layout.md) | `framebind-layout` reference |
| [`reference/framebind-text.md`](reference/framebind-text.md) | `framebind-text` reference |
| [`reference/framebind-render.md`](reference/framebind-render.md) | `framebind-render` reference |
| [`reference/framebind-android.md`](reference/framebind-android.md) | The Android host for an app author |
| [`README.md`](README.md) | The full index of `docs/` |
