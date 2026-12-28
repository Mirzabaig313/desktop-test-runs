# AGENTS.md: start here

The map of the repository, its commands and the rules of a change, for coding agents and for people. [`CONTRIBUTING.md`](CONTRIBUTING.md) is the short way in.

## What Framebind is

Framebind is a UI framework in Rust for apps on Android, iPhone, Mac, Linux and Windows that draws its own UI on the GPU: Vulkan on Android and Linux, Metal on Apple systems, Direct3D 11 on Windows with Vulkan after it. A thin host connects it to each system: Kotlin on Android, Swift on Apple systems, Rust on Linux and Windows. It is one Cargo workspace, licensed `MIT OR Apache-2.0`.

The priorities, in this order. A change that costs one of them says so and why.

1. Security.
2. Efficiency: memory, app size, CPU and battery over hours of use.
3. Native feel: the look, behaviour and platform access of a native app.
4. Ease for developers: setup without configuration traps, clear APIs, sensible defaults, tests without a device, checks at build time.

## Repository map

Crates, in `crates/`:

| Folder | What it holds |
| --- | --- |
| `framebind-layout` | Flexbox subset, no dependencies |
| `framebind-text` | Fonts, shaping, line breaking, glyph atlases, editing |
| `framebind-render` | The display list, the Vulkan, Metal and Direct3D 11 backends, a CPU reference renderer |
| `framebind-core` | Reactive runtime, elements, input, frames, accessibility, the plugin channel |
| `framebind-widgets` | Theme and widgets |
| `framebind-motion` | Animated show, cross-fade, animated size |
| `framebind-look-glass` | The Glass look |
| `framebind-host` | What all hosts share: the app config, the UI-thread host, the render thread, the plugin queue |
| `framebind-android` | The Android host (JNI) |
| `framebind-apple` | The host for iPhone and Mac |
| `framebind-linux` | The Linux (Wayland) host |
| `framebind-windows` | The Windows host |
| `framebind-desktop` | The one crate a Windows or Linux app depends on |
| `framebind-image-decoder` | The picture decoder of the desktop hosts |
| `framebind-settings` | A plain settings file, never for secrets |
| `framebind-portal` | The Linux desktop portal connection |
| `framebind-notice-center` | The Apple notification centre |
| `framebind-test` | The test harness, a dev-dependency only |
| `framebind-cli` | The `framebind` tool: create, check, build and run an app |
| `framebind-gallery` | The sample app |
| `framebind-gallery-android`, `-apple`, `-desktop` | The crates that start the sample app on each system |

Everything else:

| Folder | What it holds |
| --- | --- |
| `plugins/` | One folder for each plugin: the Rust half and the platform halves; test vectors for both sides of the channel |
| `android/` | The Kotlin host, the gallery, the Gradle plugin (`build-logic/`) and the energy probe app (`lab-energy/`) |
| `apple/` | The Swift shell (`FramebindHost/`) and the gallery's Apple app files (`Gallery/`) |
| `examples/notes` | Notes, an app for all five systems from the public API only: files, settings and a password in the secure store |
| `examples/widget-pack` | Widgets built from the public API only, as an outside author would |
| `benchmarks/` | The same screens built with native toolkits and Flutter, one dashboard in five desktop frameworks (`desktop/`), and recorded results |
| `docs/` | Guides, architecture, the host contract, the component contract, security, the recorded public API (`public-api/`); [index](docs/README.md) |
| `scripts/` | Build, check, measure and release scripts |
| `fuzz/` | cargo-fuzz targets for the decoders of outside input |
| `lints/` | The thresholds of the function limits |
| `vendor/accesskit_android` | A patched fork of AccessKit's Android adapter; see its `PATCHES.md` |
| `screenshots/reference` | The golden hashes and costs of the gallery's scene set |

How the pieces fit: [`docs/architecture.md`](docs/architecture.md). What a host must do: [`docs/host-contract.md`](docs/host-contract.md).

## Commands

Run from the repository's root. The scripts need bash (on Windows, Git Bash or WSL). `CARGO_INCREMENTAL=0` keeps `target/` from growing by several GB. Toolchain: Rust 1.101.0 (`rust-toolchain.toml`); the rest is in [Toolchain](docs/guides/working-on-the-framework.md#toolchain). NDK commands name the SDK where a Mac has it; put yours in its place.

| Task | Command | Explained in |
| --- | --- | --- |
| Format | `cargo fmt` (check: `cargo fmt --check`) | [Checks](docs/guides/working-on-the-framework.md#checks) |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | [Checks](docs/guides/working-on-the-framework.md#checks) |
| Test | `cargo test --workspace` (one crate: `-p framebind-core`) | [Testing](docs/guides/testing.md) |
| Android lint | `ANDROID_NDK_HOME="$HOME/Library/Android/sdk/ndk/30.0.16248370" cargo ndk -t arm64-v8a clippy -p framebind-android -p framebind-host -p framebind-render -p framebind-gallery-android --all-targets -- -D warnings` | [Checks](docs/guides/working-on-the-framework.md#checks) |
| Function limits | `CLIPPY_CONF_DIR=lints cargo clippy --workspace --exclude framebind-accesskit-android --no-deps -- -D clippy::too_many_lines -D clippy::excessive_nesting -D clippy::cognitive_complexity` | [Checks](docs/guides/working-on-the-framework.md#checks) |
| File length | `scripts/check-size.sh` | rules below |
| Limits table against code | `scripts/check-doc-facts.sh` | [architecture §14](docs/architecture.md#14-limits-and-invariants) |
| Dependencies of each target | `scripts/check-target-deps.sh` | the script's head |
| App size (Linux) | `scripts/check-app-size.sh` | the script's head |
| API docs | `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps` | [Checks](docs/guides/working-on-the-framework.md#checks) |
| Licenses, bans, advisories | `cargo deny check` (cargo-deny 0.20.2; needs the network) | [Checks](docs/guides/working-on-the-framework.md#checks) |
| Android build | `scripts/build-android.sh debug --codegen llvm` | [Build](docs/guides/working-on-the-framework.md#build) |
| Apple build (Mac) | `DEVELOPER_DIR="$(xcode-select -p)" scripts/build-apple.sh mac --check --codegen llvm` | [Build](docs/guides/working-on-the-framework.md#build), [Catalyst](docs/guides/testing.md#17-the-catalyst-run-on-a-mac) |
| Linux build | `scripts/build-desktop.sh linux --check`; in a container: `scripts/desktop/run-container.sh <command>` | [Linux](docs/guides/testing.md#18-linux-and-the-container) |
| Windows lint | `scripts/build-desktop.sh windows` | [Build](docs/guides/working-on-the-framework.md#build) |
| Metal scene set (Mac) | `cargo test -p framebind-gallery every_frame_stays_within_the_metal_bound -- --ignored` | [Metal tests](docs/guides/testing.md#16-metal-tests-on-a-mac) |
| Measure on a phone | `scripts/measure.sh debug` | [Measuring](docs/guides/testing.md#14-measuring-on-a-device) |
| Accessibility on a phone | `scripts/a11y-check.sh` | [Measuring](docs/guides/testing.md#14-measuring-on-a-device) |
| Fuzz a decoder | `(cd fuzz && cargo fuzz run <target> -- -max_total_time=600 -timeout=30)` | [Fuzzing](docs/guides/testing.md#15-fuzzing) |
| Icons | `bun scripts/gen-icons.ts` | [Icons](docs/guides/working-on-the-framework.md#icons) |
| Release | | [Releasing](docs/guides/releasing.md) |

Regenerate public-API lists ([why](docs/guides/testing.md#10-the-recorded-public-api)), then read the diff:

```sh
for c in framebind-core framebind-widgets framebind-layout framebind-text framebind-render framebind-test framebind-look-glass framebind-motion framebind-notice-center framebind-portal framebind-settings framebind-image-decoder framebind-host framebind-android framebind-apple framebind-desktop framebind-linux framebind-windows framebind-accesskit-android framebind-plugin-https framebind-plugin-https-apple framebind-plugin-https-desktop framebind-plugin-connectivity framebind-plugin-connectivity-apple framebind-plugin-connectivity-desktop framebind-plugin-file-picker framebind-plugin-file-picker-apple framebind-plugin-file-picker-desktop framebind-plugin-notifications framebind-plugin-notifications-apple framebind-plugin-notifications-desktop framebind-plugin-secure-store framebind-plugin-secure-store-apple framebind-plugin-secure-store-desktop; do UPDATE_PUBLIC_API=1 cargo test -p $c --test public_api; done
```

### Gradle dependency checksums

Gradle fails a build whose artifact differs from, or is missing in, `android/gradle/verification-metadata.xml`. After a change of a Gradle dependency, plugin or AGP version, regenerate the file:

```sh
(cd android && ./gradlew --write-verification-metadata sha256 --refresh-dependencies --rerun-tasks assembleDebug assembleRelease :lab-energy:assembleDebugAndroidTest :host:testDebugUnitTest :plugin-demo:testDebugUnitTest :plugin-live-update:testDebugUnitTest :plugin-https:testDebugUnitTest :plugin-connectivity:testDebugUnitTest :plugin-file-picker:testDebugUnitTest :plugin-secure-store:testDebugUnitTest :plugin-notifications:testDebugUnitTest :gallery:testDebugUnitTest :build-logic:test)
```

- Read the diff. An entry that nobody declared is a finding. Never edit a checksum to get past a failure.
- The command adds entries and removes none. To drop stale ones, move the file aside, run the command again, compare, and put the hand-added aapt2 entries back.
- A regeneration adds the aapt2 jar of your own system only. After a new AGP version, add the other two of `-osx`, `-linux` and `-windows` by hand, under the same `<component>`: download each from `https://dl.google.com/dl/android/maven2/com/android/tools/build/aapt2/<version>/`, compare `shasum -a 256` with the `.sha256` file beside it, and mark the entry `origin="Added by hand: ..."`.
- Builds with their own Gradle root are not checked: the twins in `benchmarks/`, an app of your own, and the TestKit fixtures.

## Verify a change before calling it done

Run what applies. Each must pass. Report failures as printed, and say what you could not run.

Every change:

1. `cargo fmt --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. Each published crate as an app gets it, without the `lab` feature a workspace build turns on: `for c in framebind-render framebind-core framebind-look-glass framebind-host framebind-android framebind-apple framebind-linux framebind-windows framebind-desktop; do cargo clippy -p $c -- -D warnings || break; done`
4. `cargo test --workspace`
5. The Android lint line and the function limits (see [Commands](#commands)). Run the limits for Android code too: the same flags on `cargo ndk -t arm64-v8a clippy` with the Android lint line's packages and `--no-deps`.
6. `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`, and again with `-p framebind-render -p framebind-host` in place of `--workspace`, so no doc links to a lab item
7. `cargo deny check`
8. `for f in scripts/*.sh; do bash -n "$f"; done`, `shellcheck scripts/*.sh scripts/app-size/*.sh`, `scripts/check-size.sh`, `scripts/check-doc-facts.sh`, `scripts/check-target-deps.sh`, `bun test scripts/`, and the `*-test.sh` beside each script you changed
9. The Kotlin tests: `(cd android && ./gradlew :host:testDebugUnitTest :plugin-demo:testDebugUnitTest :plugin-live-update:testDebugUnitTest :plugin-https:testDebugUnitTest :plugin-connectivity:testDebugUnitTest :plugin-file-picker:testDebugUnitTest :plugin-secure-store:testDebugUnitTest :plugin-notifications:testDebugUnitTest :gallery:testDebugUnitTest)`
10. `scripts/build-android.sh debug --codegen llvm`

When the change touches that part:

- **Metal drawing** (Metal code, shaders, instance or scene code, the CPU reference, the gallery's scene set), on a Mac: the Metal scene set, and `cargo test -p framebind-render --release a_steady_frame_allocates_nothing`.
- **Apple host, Swift shell or `build-apple.sh`**, on a Mac: `scripts/build-apple.sh catalyst --check` and, for the macOS shell or `Common/`, `scripts/build-apple.sh mac --check`; then open the app and look, since `--check` does not judge the picture. Lint: `for t in aarch64-apple-ios-macabi aarch64-apple-ios; do cargo clippy --target $t -p framebind-render -p framebind-host -p framebind-apple -p framebind-gallery-apple -p framebind-plugin-https-apple -p framebind-plugin-connectivity-apple -p framebind-plugin-file-picker-apple -p framebind-plugin-demo-apple -p framebind-plugin-live-update-apple -p framebind-plugin-notifications-apple -p framebind-notice-center -p framebind-plugin-secure-store-apple --all-targets -- -D warnings; done`
- **Live Updates' Swift side**, on a Mac: `swift test --package-path plugins/live-update/apple --scratch-path target/apple/live-update/tests` and `plugins/live-update/apple/swift/build-live-activity-test.sh`.
- **Windows code:** `scripts/build-desktop.sh windows`.
- **Linux code:** lint, test and `scripts/build-desktop.sh linux --check`, on Linux or in the container.
- **`android/build-logic`:** `(cd android && ./gradlew --offline :build-logic:compileJava :build-logic:test --rerun)`
- **A native twin:** `(cd android && ./gradlew -p ../benchmarks/android-compose :app:testDebugUnitTest :app:assembleDebug)`, or `android-views` in its place.
- **A new feature or dependency:** `scripts/check-app-size.sh` on Linux.
- **A public item:** the regenerated `docs/public-api/*.txt`, a `CHANGELOG.md` entry, and every guide example that shows the old form. No check compiles most of the guides' code.
- **Frame or memory behaviour**, with a phone: compare `scripts/measure.sh debug` before and after.
- **Android accessibility** (`vendor/accesskit_android`, the `jni` version, `crates/framebind-android/src/accessibility/`, `HostView.kt`), with a phone: `scripts/a11y-check.sh`.

At the end, `git status` shows only the changes you meant.

## Rules that bind a change

### Security

1. Never log user text, payloads, keys, tokens or secrets, on either side of JNI or of the Swift boundary. `Debug` of anything that holds a payload or text is written by hand and prints lengths and counts only: no text, glyph ids, offsets, or sizes measured from text. Kotlin never logs: a failure goes back to Rust as a reply status or to the uncaught-exception handler. Only the apps in `benchmarks/` log, counts and times. A Gradle plugin failure names the file and the key, never the value.
2. A secret is masked by default and wiped (`zeroize`) when dropped or replaced. `InputKind::holds_secret` or `Channel::secret` decides what is secret; add no other flag. Evicted glyph and icon pixels are wiped. Kotlin zero-fills a sensitive byte array once it is handed on and keeps no field with user text or a key.
3. Input from the platform shell, files, fonts, plugin messages and users is hostile. Rust checks range, length, id and enum value before it reaches the `App`, and refuses what fails; it never unwraps it. Kotlin holds no app logic and keeps no keys.
4. A plugin's halves talk only through their `Channel` and the codec, with the same `max_message` and `sensitive` on both sides.
5. A crate that forbids `unsafe` keeps forbidding it. `unsafe fn` marks only a function whose caller carries a duty, named in a `# Safety` section. Each `unsafe` block has a `// SAFETY:` comment that states only what is true: the duty or invariant, and the code that keeps it.
6. Lab code is behind the Cargo feature `lab`. A switch that weakens security goes under `cfg(framebind_lab)` instead.
7. Open an issue and wait for an answer before you change cryptography, key handling, an encrypted format, or the build, CI, release or Gradle configuration, and before you add a dependency, tool or third-party asset. `deny.toml` ignores no advisory.

### Frames and memory

8. A steady frame does no heap operation on the UI thread, and an app at rest asks for no frame. A new per-frame path has a heap-count test and a no-frame-at-rest test. One known exception: a library under the Linux host's frame callback frees two small blocks per frame.
9. On a per-frame or per-event path, reuse buffers (`clear()` keeps room), borrow instead of cloning, and keep `format!`, `Box`, `Rc::new` and collection growth off it.
10. Only `App::wants_frame` and `next_deadline_ns` ask for frames. Work finished on another thread wakes the host through the wake hook.
11. Every queue, pool, cache, timer list and retry has a named constant for its bound, a stated behaviour at the bound, a row in [`docs/architecture.md`](docs/architecture.md) §14, and cleans up on close and drop.
12. The UI thread owns the `App`; reactive handles stay `!Send`. Other threads reach it only by message, and what is meant for the UI thread is run and dropped there.
13. The UI thread waits on another thread only where [architecture §2](docs/architecture.md#2-threads-and-ownership) lists it; a new wait needs a bound and a line there. A framework thread has a name, a bound on how many exist, and an end.
14. Hold no `RefCell` borrow while user code runs. Run no callback, user code or `Drop` of a user value under a lock. Where two locks can be held at once, the module docs state the order. A poisoned lock is recovered only where no user code runs under it.
15. Every thread entry, JNI export and loop that runs foreign code catches panics, and drops the payload with `framebind_text::unwind::drop_panic_payload`. A count a thread keeps in shared state is put right by a drop guard.
16. A feature is compared with a native version of itself on Android and iOS: a twin in `benchmarks/` (Jetpack Compose on Android) and a recorded results file, release against release. A measure behind native is an open defect. A feature is not done without this.

### API

17. Dependencies point inward: layout and render use no framework crate, text uses render, core uses those three, widgets use core, hosts sit on top. No framework crate depends on an app, a host or a plugin, and `framebind-test` is only a dev-dependency. [Architecture](docs/architecture.md#crates) has the crates.
18. Core, widgets, layout and text have no platform type, platform name or platform branch in their logic or API. Core reaches a platform only through its ports (`NativeSide`, `Backend`, `PlatformRequest`). A widget uses core's public API only. A platform service is reached from Rust where it can be, and through Kotlin only where Android offers it in Java alone.
19. Framework names begin with Framebind (`framebind-*`, `dev.framebind.*`); the channel prefix `framebind.` is reserved. No framework name, log line or doc holds the name of an app built on it.
20. Every widget meets the [component contract](docs/component-contract.md).
21. A name is public only when an outside crate needs it. A public item has a doc comment. A change to the public API updates `docs/public-api/` and `CHANGELOG.md`. What a version may change: [`framebind-core`'s crate doc](crates/framebind-core/src/lib.rs), "What is promised".
22. Change the API by adding. A public struct that may grow is `#[non_exhaustive]` with a constructor; so is a new public enum, unless a host must handle every case of it. The plain field structs (`LayoutStyle`, `Semantics`) are built with `..Default::default()`.
23. A fallible public function returns the crate's own error enum (`Display` with a fixed sentence, `std::error::Error`, no derive crate). Panic only on a caller's programming error, with a `# Panics` section, and offer `try_*` where the caller cannot know.
24. Every limit is a named `const`; its Rust and Kotlin twins carry one name and point to each other in their docs.
25. Widgets keep no per-app state in a thread-local: use signals, or `app_local` with a private key type. A public type has no method that exists only for tests.
26. Names follow what is there:
    - `set_<property>` sets once, `bind_<property>` follows signals, `on_<event>` registers a callback. No `get_` prefix. `try_`, `take_`, `is_`, `has_`, `can_` mean what they mean in the standard library.
    - A widget starts from a noun function (`button(..)`). An option is named for what it sets, without `set_` or `with_`, and has the same name and type on every widget. Text a user sees takes `impl Into<TextValue>`.
    - No abbreviations in public or file names, except `id`, `ime`, `rgba`, `dp`, `px`, `ms`, `ns`, `utf16` and names a standard uses (`colr`, `mmap`, `jni`, `io`, `xml`).
    - Errors end in `Error`, events in `Event`, phases in `Phase`, parameter bags in `Config`.
    - Constants: limits start with `MAX_` or `MIN_`; lengths, sizes and times end in their unit (`_DP`, `_PX`, `_NS`, `_MS`, `_BYTES`). Never say `px` for a value in dp.
    - "Native" means the platform side (Kotlin, Swift), never the Rust side.

### Code

27. No bare `#[allow]`: use `#[expect(lint, reason = "…")]` or a `cfg` gate, and do not spread an allow to more crates.
28. No `unwrap()` outside tests. `expect("…")` only on an invariant the code has just established, and the message names it. A `debug_assert!` is never the only check on outside input.
29. A file has at most 3,500 lines; a source file aims at 1,500. A test module is a file of its own (`mod tests;`), never inline. A module with children is a folder with `mod.rs`.
30. A new or changed function outside tests has at most 100 lines, 4 levels of blocks below its body, 7 arguments and a cognitive complexity of 25. Existing code is brought within these when it is rewritten, not for its own sake.
31. Fix a thing once: when the same change is needed in two places, merge them first. Use the narrowest visibility that compiles.
32. Stay in scope. Mention other problems; do not fix them in the same change. A refactor that moves code is a change of its own, with no other edit inside.
33. A Rust dependency is written `"1.2.3"`; `=` only for a version that was checked for something a newer one can change. Framework crates depend on each other with `=`.
34. Kotlin: every `external fun`'s KDoc names its thread; every executor has a name, a fixed thread count and a bounded queue. Java (`build-logic`): compiles with `-Xlint:all -Werror`, configures lazily and stays configuration-cache safe. Shell: `set -euo pipefail`, and a `*-test.sh` for a script with decisions in it.

### Tests

35. Write the test first and see it fail. A bug fix has a regression test. Never weaken, ignore or delete a test to make it pass.
36. A test must be able to fail when the code it guards is broken. Each rejection has a negative test. A hot path's heap operations are pinned at the exact number.
37. Test behaviour through `App`, `TestNative`, the scene and the accessibility tree. No sleeps and no wall clock; assert what is promised, never what the scheduler chose. A test name is a sentence of at most 8 words; a shared helper is defined once per crate. Patterns: [Testing](docs/guides/testing.md).

### Documents

38. A change updates every document that describes what it changes, and each sentence is checked against the code. A new thread, limit or place to change goes in [`docs/architecture.md`](docs/architecture.md) (§2, §14, §15).
39. Comments say why, or what must stay true. Write plain present-tense statements of what is: no "will", "soon" or "should" for facts, no marketing words, no internal review or task names.
