# Decisions

The decision record for Framebind (the `framebind-*` crates; the placeholder name `ui` until 2026-11-16) and its hosts. Each entry says what was decided, when, why, what was rejected, what it costs, whether it still holds, and where the detail lives.

How to read it:

- **Ids** are `D-<AREA>-<nn>`. They never change; a decision that is replaced is marked "superseded by" and stays.
- **Status** is one of: *in force*; *planned* (decided, not built); *superseded by D-…*; *assumption* (written down, never confirmed by the maintainer).
- **"Reason not recorded"** means no source gives one. **"Date not recorded"** means no source dates it. Nothing here is guessed.
- **Paths** are relative to `docs/` unless they start with `crates/`, `android/`, `plugins/`, `vendor/` or `scripts/` (relative to the repository's root). Until 2026-11-16 the framework had the placeholder name `ui`; entries keep their decisions as made, but name crates and paths as they are now. [D-OSS-14](#d-oss-14) lists every old name with its new one. The designs, plans and reviews an entry names are working papers of the private repository the framework was built in, and are not published; the entry itself says what was decided and why. Commit ids are that repository's too. "The first-party app" is a private app, Framebind's first user. "Spec" alone means the first design. "Components design" means `2026-11-13-components-plugins-design`. "Roadmap" means `2026-11-13-components-plugins-future`. "Backlog" means the list of review findings.
- **iOS detail** is in `2026-11-15-ios-host-design`; what every host must provide is in [`host-contract.md`](host-contract.md). Both are written separately; this file records only the decisions.
- "The maintainer" is the project's owner, who approves designs and commits.

## Summary: the decisions a newcomer needs first

| Id | Date | Decision |
| --- | --- | --- |
| [D-SCOPE-01](#d-scope-01) | 2026-11-09 | Mobile and desktop apps are Rust on our own GPU UI framework. No React Native, Flutter or webview. |
| [D-SCOPE-02](#d-scope-02) | 2026-11-09 | Android first: API 30 and later, Vulkan 1.1 floor. |
| [D-SCOPE-04](#d-scope-04) | 2026-11-11 | Targets: Android, iOS, Windows, macOS, Linux. No web. The framework is to grow into a general alternative to Flutter. |
| [D-SCOPE-06](#d-scope-06) | 2026-11-11 | Keep our own framework; switching to Slint was considered and rejected. |
| [D-SCOPE-08](#d-scope-08) | 2026-11-15 | After Android v1: iOS, then macOS, then Windows and Linux. Changed 2026-12-05: iOS starts now, beside the Android track. |
| [D-SCOPE-11](#d-scope-11) | 2026-11-15 | Each platform's dependencies never reach another platform's build; a per-target check proves it. |
| [D-SCOPE-12](#d-scope-12) | 2026-11-15 | A small core and opt-in packages; self-extension is a first-class path for others. |
| [D-SCOPE-13](#d-scope-13) | 2026-11-15 | Flutter is the parity reference for phones only; desktop is measured against Qt, GPUI, Flutter's desktop support, Electron and .NET (WPF, Avalonia UI, WinUI 3), in its own map. |
| [D-SCOPE-14](#d-scope-14) | 2026-11-15 | The team builds everything, ranked by priority; an item leaves the list only when a package covers it. |
| [D-SCOPE-17](#d-scope-17) | 2026-11-16 | Pure-composition widgets live in opt-in packages built by the team, for app size. |
| [D-SCOPE-20](#d-scope-20) | 2026-11-16 | Tier 1 is the first-party app's Android v1 needs and their core work, plus images, variable row heights, nested navigators and paragraph alignment. |
| [D-SCOPE-15](#d-scope-15) | 2026-11-16 | Hot reload: a feasibility spike, with fast restart as the fallback and first deliverable. |
| [D-REUSE-01](#d-reuse-01) | 2026-11-09 | Build what decides look, feel and speed; reuse correctness-heavy, standards-bound parts (harfrust, read-fonts, AccessKit). |
| [D-RENDER-01](#d-render-01) | 2026-11-09 | Own Vulkan and Metal backends, no `wgpu`; WGSL compiled at build time with naga. |
| [D-RENDER-05](#d-render-05) | 2026-11-11 | Own OpenGL backend as the fallback beside Vulkan (not on Apple platforms). Not scheduled since 2026-11-19: lowest priority, looked at again only when a real device or user shows Vulkan missing or broken. |
| [D-RENDER-11](#d-render-11) | 2026-11-16 | Images use the platform's own decoders by default; decoding in Rust is an experiment first. |
| [D-LAYOUT-04](#d-layout-04) | 2026-11-16 | Full right-to-left support in tier 2, with the start and end API before 0.1.0. |
| [D-VIEW-01](#d-view-01) | 2026-11-09 | Fine-grained signals: a view's build runs once; bindings rerun on change. No virtual DOM. |
| [D-PERF-02](#d-perf-02) | 2026-11-14 | The performance target is "the same as native, or better", measured against a native Kotlin app. |
| [D-PERF-04](#d-perf-04) | date not recorded | Zero UI-thread heap operations per steady frame; no frame at rest. |
| [D-ANIM-04](#d-anim-04) | 2026-11-15 | Stepped animations ask for a frame only when their picture changes (`Ticker::sleep`). |
| [D-MEM-01](#d-mem-01) | 2026-11-14 | Draw into the window's own surface; minimum swapchain image count; hardware acceleration off for the activity. |
| [D-A11Y-04](#d-a11y-04) | 2026-11-12 | No TalkBack walk-throughs: accessibility is covered by automated tests. |
| [D-PLUGIN-01](#d-plugin-01) | 2026-11-13 | Platform features go through a named message channel with a Rust half and a Kotlin half; no JNI in plugins. |
| [D-PLUGIN-10](#d-plugin-10) | 2026-11-16 | The framework lets an app be an autofill provider for other apps (a package); fields receiving autofill is a low-priority item. |
| [D-API-25](#d-api-25) | 2026-12-27 | Where the public API departs from the Rust API Guidelines on purpose. |
| [D-API-24](#d-api-24) | 2026-12-26 | Framebind's own lab is a Cargo feature, off by default |
| [D-SEC-24](#d-sec-24) | 2026-12-25 | A text field is offered to the user's autofill service only with a hint, with no value and no save. |
| [D-ANDROID-03](#d-android-03) | 2026-11-13 | `framebind-android` is a generic host library; each app is a small `cdylib` that declares its root view with `app!`. |
| [D-API-01](#d-api-01) | 2026-11-14 | Field-bag structs stay `Default` and are built with `..Default::default()`; host-facing enums stay exhaustive. |
| [D-OSS-01](#d-oss-01) | 2026-11-11 | Open-source the framework only, as its own repository, under `MIT OR Apache-2.0`. Its timing (after Android v1) is replaced by [D-OSS-17](#d-oss-17). |
| [D-OSS-09](#d-oss-09) | 2026-11-16 | Replaced: the first public release, 0.1.0, comes before the first-party app's Android v1 ([D-OSS-17](#d-oss-17)), on Android, iPhone, Mac, Linux and Windows ([D-OSS-21](#d-oss-21)). |
| [D-API-12](#d-api-12) | 2026-11-16 | One version for all framework crates, from 0.1.0; before 1.0, breaking changes in minor versions with a changelog. When 1.0 comes is open. |
| [D-TEST-08](#d-test-08) | 2026-11-16 | CI for the public repository only, from the release. |
| [D-OSS-03](#d-oss-03) | 2026-11-13 | No app's name in framework names (the placeholder name `ui` is superseded by D-OSS-11). |
| [D-OSS-10](#d-oss-10) | 2026-11-15 | Framebind is the selected public brand (the name itself is decided in D-OSS-11). |
| [D-OSS-11](#d-oss-11) | 2026-11-16 | The name is Framebind. |
| [D-OSS-12](#d-oss-12) | 2026-11-16 | The framework is a workspace of its own. |
| [D-PROC-01](#d-proc-01) | date not recorded | Who commits in the private repository: not in the public record. |
| [D-PROC-06](#d-proc-06) | date not recorded | No new dependency, tool or third-party asset without asking. |

## Contents

1. [Scope and platforms](#scope-and-platforms)
2. [Language and reuse](#language-and-reuse)
3. [Rendering](#rendering)
4. [Text and fonts](#text-and-fonts)
5. [Layout](#layout)
6. [The reactive model and the view layer](#the-reactive-model-and-the-view-layer)
7. [Animation and frame scheduling](#animation-and-frame-scheduling)
8. [Performance targets and budgets](#performance-targets-and-budgets)
9. [Memory](#memory)
10. [Input and text entry](#input-and-text-entry)
11. [Accessibility](#accessibility)
12. [Plugins](#plugins)
13. [The Android host](#the-android-host)
14. [iOS](#ios)
15. [Desktop](#desktop)
16. [Security and privacy](#security-and-privacy)
17. [Public API and stability](#public-api-and-stability)
18. [Open source, naming and licence](#open-source-naming-and-licence)
19. [Testing and verification](#testing-and-verification)
20. [Process](#process)
21. [Open decisions](#open-decisions)

---

## Scope and platforms

<a id="d-scope-01"></a>
### D-SCOPE-01: Native clients in Rust on our own GPU UI framework

- **Date:** 2026-11-09.
- **Decision:** Mobile and desktop apps are written in Rust, on a UI framework of our own in the spirit of GPUI (Zed), not a fork of it.
- **Why:** Recorded as an assumption the maintainer did not correct: control over look, motion and resource use, with one Rust codebase for every native client (spec §1). The maintainer also wants low memory, high performance and no JavaScript runtime in native apps.
- **Rejected:** React Native, Flutter, a webview, a fork of GPUI.
- **Cost:** The whole framework (renderer, text, layout, widgets, accessibility, hosts) is ours to build and maintain.
- **Status:** In force. 2026-12-15: amended by [D-SCOPE-30](#d-scope-30): desktop apps use gpui-kit's components on Zed's `gpui`, with Framebind's hosts underneath. 2026-12-18: [D-SCOPE-31](#d-scope-31) makes gpui-kit the desktop option only until Framebind's own widgets cover an app's needs.
- **Detail:** Spec §1.

<a id="d-scope-02"></a>
### D-SCOPE-02: Android first

- **Date:** 2026-11-09.
- **Decision:** Android is the first platform: Android 11 (API 30) and later, Vulkan 1.1, `arm64-v8a` for phones and `x86_64` for the emulator.
- **Why:** Why Android came first is not recorded. API 30 rather than 29 because Keystore keys that accept either biometrics or the device PIN (`setUserAuthenticationParameters`) need API 30.
- **Rejected:** API 29.
- **Cost:** Android 10 and older phones, and phones without Vulkan 1.1, cannot install the app (the manifest requires Vulkan 1.1, D-RENDER-08).
- **Status:** In force for what Android needs (the versions, Vulkan 1.1, the processor types). Android is no longer the first platform to ship: since [D-OSS-21](#d-oss-21) (2026-12-19) 0.1.0 ships Android, iOS, the Mac, Linux and Windows together.
- **Detail:** Spec §1, §3 "Targets".

<a id="d-scope-03"></a>
### D-SCOPE-03: A choice of the first-party app

Not in the public record: it is about the private app that is Framebind's first user.

<a id="d-scope-04"></a>
### D-SCOPE-04: Target platforms, and the ambition

- **Date:** 2026-11-11.
- **Decision:** The targets are Android, iOS, Windows, macOS and Linux. Web is not a target. The framework is meant to grow into a general alternative to Flutter; the first-party app's Android v1 comes first.
- **Why:** The maintainer wants other developers to be able to build their own apps with it (components design §1). Reason for leaving out web: not recorded.
- **Rejected:** Web.
- **Cost:** The framework's public API, plugins and components must serve outside users, not only the first-party app (D-SCOPE-10).
- **Status:** In force.
- **Detail:** Spec §1 ("Added 2026-11-11"); components design §1.

<a id="d-scope-05"></a>
### D-SCOPE-05: A choice of the first-party app

Not in the public record: the order of work between the framework and the private app.

<a id="d-scope-06"></a>
### D-SCOPE-06: Keep our own framework rather than switch to Slint

- **Date:** 2026-11-11.
- **Decision:** Asked whether to switch to Slint, the maintainer decided to keep the own framework.
- **Why:** The extra work is accepted.
- **Rejected:** Slint.
- **Cost:** As D-SCOPE-01.
- **Status:** In force.
- **Detail:** No other document records it; this entry is the record.

<a id="d-scope-07"></a>
### D-SCOPE-07: P1 before milestone 2.5, and the phase order

- **Date:** 2026-11-13.
- **Decision:** The components-and-plugins work runs in phases: P1 (generic host and plugin channel), then P2 (component foundations), then milestone 2.5, then P3 (the second widget group) before milestone 3.
- **Why:** Milestone 2.5 is built on top of P1: it needs the generic host and the plugin channel (components design §6). No other reason recorded.
- **Rejected:** Nothing recorded.
- **Cost:** The first real slice waits for P1 and P2.
- **Status:** In force. P1 and P2 are done; P2 is committed (`1f3cd219`).
- **Detail:** Components design §6, §8.

<a id="d-scope-08"></a>
### D-SCOPE-08: Platform order after Android v1

- **Date:** 2026-11-15.
- **Decision:** After Android v1: iOS, then macOS, then Windows and Linux. Android Autofill is not a gate for iOS.
- **Why:** A framework meant as an alternative to Flutter needs both phone platforms early, and the Metal backend written for iOS is reused for macOS (maintainer, 2026-11-15).
- **Rejected:** The 2026-11-09 order (macOS, Windows and Linux, iOS last).
- **Cost:** Desktop waits for iOS.
- **Status:** Replaced as an order: the platforms are built side by side and ship together in 0.1.0 ([D-OSS-21](#d-oss-21), 2026-12-19). It superseded the order in spec §9 as written on 2026-11-09. The Autofill wording is clarified by D-PLUGIN-10 (2026-11-16): the framework provides an autofill provider package, after v1.
- **Changed 2026-12-05 (the maintainer):** iOS work starts now, in parallel with the Android track ([D-IOS-01](#d-ios-01)). The decision's "After Android v1" for iOS and the cost "Desktop waits for iOS" no longer describe the plan.
- **Detail:** Spec §9; `2026-11-15-ios-host-design`.

<a id="d-scope-09"></a>
### D-SCOPE-09: A choice of the first-party app

Not in the public record: it is not about the framework.

<a id="d-scope-10"></a>
### D-SCOPE-10: Components and plugins before any release

- **Date:** 2026-11-12.
- **Decision:** The framework must offer components (a reusable widget library others can use and restyle) and plugins (third-party widgets and platform features with Kotlin and later Swift sides), designed in a spec before they are built.
- **Why:** They shape the public API, so they come before the release; new public APIs stay open to extension.
- **Rejected:** Nothing recorded.
- **Cost:** P1 and P2 before milestone 2.5 (D-SCOPE-07).
- **Status:** In force; designed in the components design, built in P1 and P2.
- **Detail:** Backlog, "Open-source preparation"; components design.

<a id="d-scope-11"></a>
### D-SCOPE-11: Each platform's dependencies never reach another platform's build

- **Date:** 2026-11-15.
- **Decision:** A crate one platform needs is declared for that platform's targets only and is never compiled or linked for another. Apple-only crates are declared for Apple targets only and never reach the Android build: the `objc2` 0.6 family (D-IOS-08), which includes `objc2-ui-kit` 0.3 for the accessibility adapter (D-IOS-21; it replaced the plan of `accesskit_ios` with its `objc2` 0.5 family, D-IOS-15, on 2026-12-08, so no `objc2` 0.5 crate is used). The Vulkan crate (`ash`) is today an unconditional dependency of `framebind-render`: `ash` is excluded from iOS builds (`cfg(not(target_os = "ios"))`) when the Metal backend lands, so it never reaches the iOS build. It stays in macOS builds of the workspace for now, because the Vulkan frame logic's tests run on the development Mac. When the macOS app is built, its build must exclude `ash` the same way (the rule that each platform's dependencies never reach another platform's build stands); how is designed with the macOS host. A check lists the dependency tree per target and fails if a foreign crate appears (no Apple crate in the Android tree, no `ash` in the iOS tree); it runs with the other checks. `Cargo.lock` lists crates for all targets: that is a list, not code in the build.
- **Why:** App size and memory on each platform, and no dead platform code in a build.
- **Rejected:** Nothing recorded.
- **Cost:** Target-specific dependency sections in the manifests, and one more check to maintain.
- **Status:** In force. The per-target check and the iOS exclusion of `ash` come with the Metal backend; the macOS app build's exclusion is designed with the macOS host.
- **Changed 2026-12-06 ([D-RENDER-23](#d-render-23)):** the Android half of the check is `scripts/check-target-deps.sh` (with `scripts/check-target-deps-test.sh`, step 7a of "Verify a change"): `cargo tree --locked --target <t> -e all` for `aarch64-linux-android` and `x86_64-linux-android`, failing on an `objc2`, `objc2-*` or `block2` line. `framebind-render` declares the three `objc2` crates under `cfg(target_vendor = "apple")`. The `ash` exclusion from iOS builds and the check's iOS half are not built.
- **Changed 2026-12-07 (task 4 of the Metal window plan):** `ash` is out of every `target_os = "ios"` build: `framebind-render` declares it under `cfg(not(target_os = "ios"))` and `pub mod vulkan` carries the same `cfg`. Mac Catalyst (`aarch64-apple-ios-macabi`) has `target_os = "ios"`, so it is out too; macOS builds keep `ash`, because the Vulkan frame logic's tests run on the development Mac. `scripts/check-target-deps.sh` has its iOS half: `cargo tree --locked --target <t> -e all` for `aarch64-apple-ios` and `aarch64-apple-ios-macabi` fails on an `ash` line, and the script's success line names the four targets.
- **Detail:** `2026-11-15-ios-host-design`; [`host-contract.md`](host-contract.md).


<a id="d-scope-12"></a>
### D-SCOPE-12: A small core, opt-in packages, and self-extension as a first-class path

- **Date:** 2026-11-15.
- **Decision:** The core ships what nearly every app needs and what a package cannot do well by itself; everything else is a separate, opt-in package, so an app pays in size and API surface only for what it uses. Building a missing piece inside one's own app, or publishing it as a package, is a first-class path: the guides, the app-agent brief and the package path (roadmap track B) keep it easy. The maintainer also approved putting the package path at the front of the roadmap, before long lists of built-in widgets.
- **Why:** The maintainer's reasons: the team cannot build everything itself, at least not at once, and developers now write code with AI agents, so building a missing piece in their own app is practical.
- **Rejected:** A large core that holds every widget and plugin.
- **Cost:** A placement test for every capability ([`roadmap.md`](roadmap.md) §2.2); package tooling to build and maintain.
- **Status:** In force for where code lives and for self-extension. Superseded in part by D-SCOPE-14 the same day: "the package path at the front, because others will fill the gaps" no longer holds; the team builds everything, ranked.
- **Detail:** [`roadmap.md`](roadmap.md) §2.1, §2.2, §5.1; [`guides/extending.md`](guides/extending.md).

<a id="d-scope-13"></a>
### D-SCOPE-13: Flutter is the parity reference for phones only; desktop gets its own map

- **Date:** 2026-11-15.
- **Decision:** Parity with Flutter is measured for the phone platforms only: Android, then iOS ([`flutter-parity.md`](flutter-parity.md)). Desktop parity is measured against desktop frameworks, in a desktop parity map of its own, written before the first desktop work (roadmap R-DESK-5). The references the maintainer named: Qt for features, GPUI for measured performance, Flutter's desktop support, Electron, and .NET through WPF, Avalonia UI and WinUI 3. The aim on desktop is a batteries-included widget kit: a complete built-in widget set, since desktop apps expect one. macOS, then Windows and Linux, remain later platforms (D-DESKTOP-01).
- **Why:** Desktop apps are judged against desktop toolkits, not against a phone framework's desktop support; and a desktop app expects a full widget set.
- **Rejected:** Measuring desktop against Flutter's desktop support alone.
- **Cost:** A second parity map to write and keep. Rows of the phone map that are desktop-only are marked "desktop: deferred to the desktop parity map" (11 rows, and the desktop parts of 7 more).
- **Status:** In force. The desktop map is [`desktop-parity.md`](desktop-parity.md). 2026-12-15: the desktop aim is amended by [D-SCOPE-30](#d-scope-30): on the desktop the complete widget set is gpui-kit's (Longbridge's, third-party, Apache-2.0), on Zed's `gpui` with Framebind's hosts underneath; Framebind builds no desktop widget set of its own, and the desktop parity map rates the kit on Framebind's platform. 2026-12-18: [D-SCOPE-31](#d-scope-31) undoes that part: Framebind builds its own complete desktop widget set, and gpui-kit is the option until it covers an app.
- **Detail:** [`flutter-parity.md`](flutter-parity.md) §1 "Desktop rows"; [`roadmap.md`](roadmap.md) §2.1, R-DESK-5.

<a id="d-scope-14"></a>
### D-SCOPE-14: The team builds everything, ranked by priority; an item leaves the list only when covered

- **Date:** 2026-11-15.
- **Decision:** Nothing waits for a community that does not exist yet. The framework team builds every capability itself, in priority order: tier 1 is what the first-party app needs for Android v1, with the core work it depends on and the cheap quick wins; tier 2 is what a typical product app needs, with the iOS host; tier 3 is everything else. No capability's plan is "wait for a community package". Packages (the former "official" and "community" placements) are built by the team; where code lives (core or an opt-in package) is still decided by D-SCOPE-12. A second rule, the same day: every capability stays on the team's ranked list until it is covered; if the community builds it first, the team drops it from its plan; if nobody builds it, the team builds it and supports it officially. A covering package must meet criteria (Proposed, for the maintainer: roadmap decision 7): public API only; the component contract or the plugin rules; tests without a device; every platform the framework supports at the time; a licence compatible with `MIT OR Apache-2.0`; maintained against the current framework version. Covering packages are recorded in the package listing (R-PKG-4); one that falls behind or is abandoned returns its items to the list at their old priority. Tier 1, and core work only the framework can provide, never leave the list this way.
- **Why:** Delivery must not depend on others; what is needed now comes first.
- **Rejected:** Leaving capabilities to community packages.
- **Cost:** The whole ranked list (247 rows on 2026-11-15) is the team's work. The package-path items that served only outside authors moved to the open-source release.
- **Status:** In force. Supersedes D-SCOPE-12 in part (the package path's place at the front). Self-extension stays a first-class path for others. The covering criteria were decided on 2026-11-16 (D-SCOPE-18).
- **Detail:** [`roadmap.md`](roadmap.md) §2.1, §4.6, §4.7, §5.1 conflict 7.

<a id="d-scope-15"></a>
### D-SCOPE-15: Hot reload: plan an attempt, with fast restart first

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** Hot reload is planned as an attempt, not declined. First a feasibility spike on what is technically possible for Rust native code on Android and iOS: reloading a dynamic library, an interpreter for the view layer, state restoration on a fast restart. Fast restart (rebuild only the Rust library, push it, restart the activity) is the fallback and the first deliverable. The spike sits in tier 3 unless something needs it earlier; the design stays open until its results are recorded.
- **Why:** Reason not recorded.
- **Rejected:** Declining stateful hot reload for now (the roadmap's recommendation of 2026-11-15, roadmap §8 question 11); deferring it.
- **Cost:** A spike and, if it finds a way, a large tool; fast restart in the command-line tool.
- **Status:** Planned. Supersedes the roadmap's earlier "hot reload declined for now" (R-DX-4 as written on 2026-11-15; no decision entry recorded it).
- **Detail:** [`roadmap.md`](roadmap.md) R-DX-4; [`flutter-parity.md`](flutter-parity.md) "Hot reload", "Hot restart".

<a id="d-scope-16"></a>
### D-SCOPE-16: Four core items in tier 1, as public API

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** Four items the parity checks found are planned in tier 1, as public core API for every app: delivering a background thread's result to the UI thread (R-CORE-2); accessibility roles and states for standard controls (R-CORE-24); scroll start and end events (R-CORE-25, the events; the public scroller core stays proposed); the window size and lifecycle states in `Env` (R-CORE-26, those two; the locale and high contrast stay proposed).
- **Why:** Reason not recorded. The roadmap's reasoning: no package can supply them, and they block the first-party app and P3 ([`roadmap.md`](roadmap.md) §4.6).
- **Rejected:** Keeping R-CORE-2 internal to the first-party app's core; leaving the four unplanned (roadmap §8 question 4).
- **Cost:** Four public APIs to design and keep before 0.1.0.
- **Status:** Planned.
- **Detail:** [`roadmap.md`](roadmap.md) R-CORE-2, R-CORE-24, R-CORE-25, R-CORE-26.

<a id="d-scope-17"></a>
### D-SCOPE-17: Pure-composition widgets live in opt-in packages

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** Widgets that are pure composition of public items (an app bar, chips, a search field, an empty state, a segmented control, date and time pickers and the like) live in separate opt-in packages built by the team, not in the core widget crate (`framebind-widgets`). P3 is split: its core part (R-CORE-11) and the common widgets package (R-OFF-7); the pickers are R-OFF-6.
- **Why:** App size: the gallery is at about 4.84 MB of the 5 MB per-phone budget.
- **Rejected:** Keeping them in `framebind-widgets` (CD §5.4 and roadmap item 2 as written).
- **Cost:** More packages to version and list; each still meets the component contract.
- **Status:** Planned. 2026-12-12: a lazy grid, a fixed grid and sticky headers are in `framebind-widgets` all the same ([D-VIEW-17](#d-view-17)).
- **2026-12-09 (the maintainer):** the redesign's basic controls (the segmented control, the switch, the grouped list, the tab bar, search, chips, the avatar and the large-title bar) live in `framebind-widgets`, not in an opt-in package. The look tokens they read (`Controls`, `Levels`, `Colors`) are in the same crate, and a package could not set them. The segmented control is the first (`segmented`, look plan). The pickers and the rest of R-OFF-6 and R-OFF-7 stay as decided above.
- **Detail:** [`roadmap.md`](roadmap.md) §2.3, §5.1 conflicts 1 and 5, R-CORE-11, R-OFF-6, R-OFF-7.

<a id="d-scope-18"></a>
### D-SCOPE-18: When a community package covers an item

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** A community package covers a ranked item when it meets all six criteria: it uses only the public API; it meets the component contract (widgets) or the plugin rules (plugins); it has tests that run without a device; it works on every platform the framework supports at that time; it has a licence compatible with `MIT OR Apache-2.0`; it is kept working against the current framework version. If it falls behind or is abandoned, the item returns to the team's list at its old priority. Tier 1, and core work only the framework can provide, never leave the list this way (D-SCOPE-14).
- **Why:** Reason not recorded.
- **Rejected:** Leaving the criteria as a proposal (roadmap §8 question 7).
- **Cost:** The listing (R-PKG-4) must record covering packages and check them against each framework version.
- **Status:** In force. Settles the criteria D-SCOPE-14 left as proposed.
- **Detail:** [`roadmap.md`](roadmap.md) §2.1 point 4, §4.7 "Covered by", R-PKG-4.

<a id="d-scope-19"></a>
### D-SCOPE-19: "Done" in the parity map means a ready-made, tested piece

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** The four borderline rows of the parity map are Partial: a non-scrolling grid (`GridView`), implicit animations, showing and hiding a view (`Visibility`), and the host contract for new platforms. A row is Done only when a ready-made, tested piece exists, not when it can be built on the public API. `Visibility` and the host contract move from Planned to Partial (the completion check's B6 and B7); `GridView` and implicit animations stay Partial (its B3 and B4 suggested Done).
- **Why:** Reason not recorded beyond the definition above.
- **Rejected:** Done for "possible on the public API" (roadmap §8 question 13).
- **Cost:** None.
- **Status:** In force.
- **Detail:** [`parity-completion.md`](parity-completion.md) §2.2; [`flutter-parity.md`](flutter-parity.md).

<a id="d-scope-20"></a>
### D-SCOPE-20: Tier 1 confirmed; images, variable row heights, nested navigators and paragraph alignment join it

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** Tier 1 is what the first-party app needs for Android v1 plus the core work it depends on (with the completion check's quick wins). Four more lines join it now: images (R-CORE-12, with the texture primitive and the decoder experiment), variable-height list rows (R-CORE-14), nested navigation, tabs with their own stacks (R-CORE-19), and paragraph alignment (R-CORE-29).
- **Why:** Reason not recorded.
- **Rejected:** Placing the four in tier 2 and deciding each from the screen designs (the roadmap's recommendation, §8 question 15).
- **Cost:** Tier 1 grows from 61 to 71 rows; images are large and come before milestone 3.
- **Status:** In force.
- **Detail:** [`roadmap.md`](roadmap.md) §4.7, §5 phases 2 and 3.

<a id="d-scope-21"></a>
### D-SCOPE-21: A choice of the first-party app

Not in the public record: a choice of the private app. What the framework gives every app is in [`security.md`](security.md).

<a id="d-scope-22"></a>
### D-SCOPE-22: A choice of the first-party app

Not in the public record: a choice of the private app. The framework wipes text from its caches whenever an app goes to the background ([D-SEC-10](#d-sec-10)).

---

<a id="d-scope-23"></a>
### D-SCOPE-23: Four pillars: security, efficiency, native feel, developer-friendly

- **Date:** 2026-11-21 (the maintainer; fourth pillar added 2026-12-01).
- **Decision:** The framework is judged on four pillars, in this order: (1) security; (2) efficiency: memory, app size, CPU and battery over hours of use; (3) native feel: the look, behaviour and platform access of a native app; (4) developer-friendly, for both new and migrating developers: one-step setup and migration without configuration traps, clear APIs, sensible defaults with opt-in choices, device-free tests and build-time checks. Cold-start time is a recorded gap of low priority.
- **Why:** Reason for the first three not recorded. Fourth pillar (the maintainer, 2026-12-01): neither a new developer starting from scratch nor a developer migrating from another framework (or an earlier version) may hit setup, build or configuration traps.
- **Rejected:** None recorded.
- **Cost:** The cold-start gap against the native twins (about 45 ms, release builds, 2026-11-20) stays open longer than the other gaps.
- **Status:** Decided.
- **Detail:** [`framework.md`](framework.md), "The target: the same as native, or better"; [`status.md`](status.md), "Measured on the test phone".

<a id="d-scope-24"></a>
### D-SCOPE-24: A choice of the first-party app

Not in the public record: choices of the private app. The framework offers every app `framebind_android::boot_time()`, a clock that counts the time a phone sleeps.

<a id="d-scope-25"></a>
### D-SCOPE-25: A choice of the first-party app

Not in the public record: code of the private app. The framework offers every app `framebind_android::boot_time()`, a clock that counts the time a phone sleeps and never goes back.

---

## Language and reuse


<a id="d-scope-26"></a>
### D-SCOPE-26: 0.1.0's scope is fixed; the app-builder essentials follow it, basic, then mid, then advanced

- **Date:** 2026-12-11 (the maintainer).
- **Decision:** The first release 0.1.0 holds what [D-OSS-17](#d-oss-17) to [D-OSS-19](#d-oss-19), [D-TEXT-10](#d-text-10), [D-TEXT-11](#d-text-11) and [D-PLUGIN-18](#d-plugin-18) put in it (the font move, the SDK, the HTTPS plugin, publishing) and nothing more. What a new or migrating developer needs to build a typical app (the inventory `2026-12-11-app-builder-essentials`) comes after 0.1.0, in three phases: basic, then mid, then advanced. The 0.1.0 release notes say what is not yet there.
- **Why:** The maintainer wants the release fast; the essentials are the order of work after it.
- **Rejected:** Growing 0.1.0 with the essentials.
- **Cost:** 0.1.0 ships without some capabilities a typical app expects; the release notes list them.
- **Status:** Replaced the same day by [D-SCOPE-27](#d-scope-27): basic and mid go into 0.1.0.

<a id="d-scope-27"></a>
### D-SCOPE-27: The app-builder essentials at basic and mid level are built into 0.1.0; advanced follows

- **Date:** 2026-12-11 (the maintainer).
- **Decision:** Every basic and mid capability a new or migrating developer needs to build a typical app (the inventory `2026-12-11-app-builder-essentials`), where it is partial or missing, is built before the first release 0.1.0, beside the font move, the SDK, the HTTPS plugin and publishing. The advanced capabilities follow 0.1.0. The migration aids (guides, widget maps, a cookbook, samples) ship with 0.1.0.
- **Why:** The maintainer wants 0.1.0 to be enough to build a typical app (pillar 4).
- **Rejected:** 0.1.0 with its earlier scope only ([D-SCOPE-26](#d-scope-26)); basic only.
- **Cost:** 0.1.0 waits for the basic and mid tasks; their size is set by the inventory and the plans that follow it. Each new capability meets the framework's rules (rule 17's native comparison, the component contract, public-API records, tests first).
- **Status:** Decided. Replaces D-SCOPE-26. The release plan gains the essentials' tasks once the inventory is done.

<a id="d-scope-28"></a>
### D-SCOPE-28: How 0.1.0 builds the app-builder essentials: cheaper first forms, built-in actions plus small plugins, UI measured

- **Date:** 2026-12-11 (the maintainer, answering the inventory `2026-12-11-app-builder-essentials`).
- **Decision:** (1) The cheaper forms of the inventory's 0.1.0 build list (about 160 tasks): right-to-left layout, a database layer, push notifications, WebView and video, and work while the app is closed are not in 0.1.0, and the release notes say so. (2) Platform basics: one-shot actions that need no permission and return no result (open a link, share, haptics) are built in as host requests, added before 0.1.0 (the request enum is exhaustive, so a later addition breaks hosts); every capability that needs an Android permission or returns a result (permissions, notifications, secure storage and the rest) is its own small plugin, one per capability, so an app carries only the permissions of the plugins it adds (least privilege). (3) Rule 17 for the essentials: every new UI capability gets its Compose twin and its phone measure before 0.1.0; platform services get a test against a direct native call; anything not measured ships marked "built, not measured" in the release notes. (4) The roadmap's tier lists stay as they are; the inventory is the separate plan for 0.1.0.
- **Why:** The maintainer's choices on scope against date, least privilege and measuring effort.
- **Rejected:** all 194 tasks; one platform plugin; everything built in; measuring every service on the phone before 0.1.0; replacing the roadmap's tiers.
- **Cost:** Many small plugins to publish and keep in step (each a crate and a Kotlin artifact); the "built, not measured" list in the release notes.
- **Status:** Decided. Refines [D-SCOPE-27](#d-scope-27). Changed in part on 2026-12-12 by [D-SCOPE-29](#d-scope-29) (video, paths and radial gradients, the measures of network images).

<a id="d-scope-29"></a>
### D-SCOPE-29: The images and drawing work (E5, E10) as the maintainer answered them

- **Date:** 2026-12-12 (the maintainer, answering the questions of the images plan and the drawing plan, in rounds).
- **Decision:**
  1. **Two measured A/Bs before a choice.** The renderer builds both storages for pictures (one texture each, and an image atlas) and both colour forms (premultiplied sRGB bytes decoded in the shader, and an sRGB texture decoded by the GPU). It keeps the better of each after a phone measure.
  2. **Camera.** Photos and videos go to the phone's shared photo library. They are visible to other apps and backups. The Gradle plugin's rule against file grants stays whole. The library item is inserted already published, with a marker in its name, because a camera app cannot write a pending item it does not own (found by E5-0's desk check). The item is renamed on success and deleted on cancel, and the plugin sweeps marked leftovers in its own folder at the next start.
  3. **Video.** Camera video capture is in 0.1.0. In-app playback is its own spec, after core images, and joins 0.1.0 if it is ready. This changes D-SCOPE-28 (1) for video.
  4. **Disk cache.** An encrypted disk cache for network pictures is its own spec, after core images, on the Keystore work (E7). Images ship first with no disk cache.
  5. **Drawing scope.** Paths (as atlas masks) and radial gradients are in 0.1.0, which changes D-SCOPE-28 (1)'s cheaper form for row U12. Gradients have up to 8 stops. Rotated content clips exactly. Responsive layouts get a layout builder beside the aspect ratio and the width classes.
  6. **Pictures in the renderer.** Opaque pictures draw in pass A. Picture uploads damage only their own pictures. `Painter::image` is in E5. Apple decodes pictures through ImageIO in 0.1.0.
  7. **Background.** Pictures are dropped by default when the app goes to the background, and always on an app lock. An app's own switch, separate from `keep_text_in_background`, keeps them in the background.
  8. **Build changes (rule 4 yes).**
     - `cargo-ndk` builds for Android platform 30, and `ndk-sys` gains its `bitmap` feature, so the NDK image decoder links directly.
     - Two Gradle modules: `:plugin-photo-picker` and `:plugin-camera`.
     - A new crate, `framebind-motion`, for the motion helpers.
     - Bundled pictures load from the APK's `assets/` folder.
  9. **Budgets and rule 17.**
     - The gallery's test photos may pass its 5 MB size budget (the measured size is recorded).
     - Network images are measured. Only the brand-theme overrides and the responsive layouts (rows H3 and U13) ship "built, not measured".
- **Why:** The maintainer's answers, round by round. Measure before choosing where two designs are close (pillar 2); full features for images, video and drawing; a whole security rule over a narrow exception for the camera.
- **Rejected:** One storage or one colour form chosen on paper. A build-check exception for a camera file provider. Video left out. The cheaper drawing form without paths. The 1 MB photo cap. `dlsym` for the decoder.
- **Cost:** E5 and E10 grow well past the inventory's 16 and 14 tasks, and two more specs follow (the video player and the encrypted cache). A camera photo is readable by other apps on the phone. The gallery passes its size budget. One more crate to publish. A build change every app's library build shares (platform 30, already the template's `minSdk`).
- **Status:** Decided. The two plans carry the tasks.

<a id="d-scope-30"></a>
### D-SCOPE-30: Desktop apps use gpui-kit's components on Zed's `gpui`, with Framebind's hosts underneath; mobile keeps Framebind's own components

- **Date:** 2026-12-15 (the maintainer).
- **Decision:** On Android and iOS, apps use Framebind's own components, which this project builds and maintains. On the desktop (Mac, Windows, Linux), apps use gpui-kit's components (Longbridge's kit, Apache-2.0) through Zed's `gpui`, both as pinned crates.io dependencies, with Framebind's desktop hosts, renderer and text serving `gpui`'s platform seam (`Application::with_platform`). Every kit crate is in scope but `gpui-shell` (a JavaScript host). A spike runs now; the rest comes after 0.1.0. No `gpui` or gpui-kit code is copied into Framebind's `MIT OR Apache-2.0` crates.
- **Why:** gpui-kit has 75+ ready components, so desktop apps need no components of this project's own, while mobile keeps the control the security and efficiency pillars need: gpui-kit targets the desktop and the web, not phones, and its text input has no secret mode and its clipboard no sensitive marker.
- **Rejected:** gpui-kit as a design reference only; a shadcn/ui-style look package; re-implementing `gpui`'s API inside Framebind (about 90 to 120 tasks, and every `gpui` change copied by hand; Longbridge's GPUI Fast is a fork of `gpui`, not a re-implementation); gpui-kit on mobile; Zed's `gpui` on its own desktop platforms with no Framebind under it.
- **Cost:** Framebind's desktop hosts become the base of `gpui` on the desktop, so they serve two front ends. `gpui`'s dependency tree comes with desktop apps (its workspace lock lists 731 packages, gpui-kit's 1,216, against Framebind's 140; app size not measured). Rule 11 binds the bridge's code, not `gpui`'s own frame work. The secret-text and clipboard gaps need upstream changes in `gpui`. Desktop apps and mobile apps are written against two APIs.
- **Status:** Decided; amends [D-SCOPE-01](#d-scope-01), which stands for mobile and for Framebind's own API: Framebind is its own framework, not a fork of `gpui`, and on the desktop it also runs `gpui` and gpui-kit apps. The design is `2026-12-15-gpui-kit-design` (in review); the work on the Windows and Linux hosts continues (the hosts are the base under `gpui` on desktop), with the spec's host-seam design folded in once it is settled. Later the same day the maintainer kept that order rather than start on `gpui`'s own desktop platforms, and chose to decide whether 0.1.0 still ships the native Mac host ([D-OSS-20](#d-oss-20)) after the desktop spike. The spec's second round of questions, the same day (the maintainer): gpui-kit's web view stays in scope, after a security review and once the hosts serve a window handle; an exception to rule 11 for `gpui`'s own per-frame work (the bridge allocates nothing, no frame at rest holds in full); pull requests to `gpui` and a request to Longbridge; no raw window handle for the spike and the first slice. The spec's section 7.4 records the rest. After the spike's report (about 370 packages, 11 of them under licences `deny.toml` refuses), the maintainer decided the same day that none of it is shipped: no `gpui` or gpui-kit package enters this repository, its lock files, `deny.toml` or the published crates, and nothing here downloads them. This repository holds only the host seam, which names no `gpui` type. The proposal for the bridge's own code was a repository of its own, started after 0.1.0, so that only an app that chooses gpui-kit downloads it. gpui-kit stays supported and is not bundled: the app that uses it adds it itself, and the bridge is kept apart from the SDK. The host-seam spec's question 2, the same day (the maintainer): a copy made in a gpui-kit app is cleared after 60 s only when it is surely a password, and the docs say so. 2026-12-18: amended by [D-SCOPE-31](#d-scope-31): Framebind builds its own desktop widgets after all, and gpui-kit is the option for a desktop app until they cover its needs.

<a id="d-scope-31"></a>
### D-SCOPE-31: Framebind builds its own complete widget set, desktop included; gpui-kit is the desktop option until that set covers an app

- **Date:** 2026-12-18 (the maintainer).
- **Decision:** Framebind builds and maintains its own widgets for every platform, desktop included, the desktop-only widgets too (menus, context menus, tooltips, tables, trees, split panes and the like). gpui-kit's components are the design reference: their look, states and API shapes may be borrowed; no gpui-kit or `gpui` code is copied (D-SCOPE-30's licence rule stands). An app whose needs Framebind's widgets cover is built with them. Until the set covers a desktop app's needs, that app can use gpui-kit on Framebind's desktop hosts, as D-SCOPE-30 describes: supported, never bundled. One window runs one front end, so an app does not mix the two. The first-party app's desktop version is built with Framebind's widgets: it is not built until they cover its screens, so its screens are not written twice.
- **Why:** Security comes first: Framebind's fields keep secret text in wiped memory and mark a copied secret as sensitive; gpui-kit's do neither, and closing that gap needed changes in `gpui`, which this project does not control. One API on phones and desktop, so an app's screens are written once. Spike G1 counted about 370 packages under gpui-kit, 11 of them under licences `deny.toml` refuses.
- **Rejected:** gpui-kit as the only desktop widget set (D-SCOPE-30 as first decided); dropping gpui-kit support.
- **Cost:** This project builds and maintains a desktop widget set, the work D-SCOPE-30 set out to avoid. An app that starts on gpui-kit is rewritten when it moves to Framebind's widgets. The desktop hosts still serve two front ends.
- **Status:** Decided; amends [D-SCOPE-30](#d-scope-30) (gpui-kit becomes the option until the set covers an app) and [D-SCOPE-13](#d-scope-13)'s amendment of 2026-12-15 (Framebind builds a desktop widget set again). The widgets are ranked under [D-SCOPE-14](#d-scope-14), led by the first-party app's screens; the list and its order are in `2026-12-18-desktop-widgets-design`. The desktop widgets are built and checked first on the native Mac host, then Linux, then Windows.

<a id="d-reuse-01"></a>
### D-REUSE-01: Build what decides look, feel and speed; reuse what is standards-bound

- **Date:** 2026-11-09.
- **Decision:** We build the renderer, layout, widgets, signals, animation, gestures, text layout and the glyph atlas. We reuse correctness-heavy, standards-bound parts: rustybuzz (shaping) and swash (rasterising) for text, and AccessKit for accessibility.
- **Why:** The parts we build decide look, feel and speed; the reused ones are hard to get right and follow published standards.
- **Rejected:** "Own everything" and "reuse proven blocks" as pure strategies; the decision is a hybrid of both.
- **Cost:** Our code follows the reused crates' limits (for example, accesskit_android needed a patched copy, D-A11Y-03).
- **Status:** In force. Since 2026-12-21 the reused text crates are harfrust (shaping) and read-fonts (font reading); the rasteriser, the `COLR` painter and the PNG decoder are the framework's own ([D-TEXT-10](#d-text-10), [D-TEXT-11](#d-text-11)).
- **Detail:** Spec §1, §3.

<a id="d-reuse-02"></a>
### D-REUSE-02: A choice of the first-party app

Not in the public record: a choice of the private app. The framework has no cryptography of its own beyond wiping memory.

<a id="d-reuse-03"></a>
### D-REUSE-03: No async runtime

- **Date:** 2026-11-09.
- **Decision:** The core is plain blocking code on its own threads; threads talk through bounded channels.
- **Why:** Fewer dependencies, less memory, easy to reason about.
- **Rejected:** An async runtime.
- **Cost:** Blocking calls must never run on the UI thread (the plugin channel's blocking front end asserts it, D-PLUGIN-04).
- **Status:** In force. Relaxed on 2026-12-12 by [D-DESKTOP-06](#d-desktop-06) for the Linux accessibility adapter's own threads: `zbus`'s executor runs there, never on the UI or render thread. Widened on 2026-12-20 (the maintainer) to the Linux host's own D-Bus client: `zbus`'s executor runs inside `zbus::block_on` on the `framebind-dbus` thread, never on the UI or render thread, and the crates under it add `async-io`'s process-wide reactor thread and a `blocking` pool thread for the socket's connect (`docs/architecture.md` §2). Since 2026-12-26 the Linux halves of the connectivity, file picker and Live Updates plugins use both crates the same way: each has session bus connections of its own, made by `framebind-portal` with `internal_executor(false)` and driven by the thread that uses them, never the UI or render thread; the reactor thread is one per process. Changed on 2026-12-27 with `zbus` 6.9.0, which has no `internal_executor` any more: `framebind-portal` gives each connection a runtime of its own over `async-executor` and `async-io` (`src/runtime.rs`), so that it still does nothing unless its thread drives it. `zbus`'s own runtime, which starts a thread for that, is not built. The connect is not a blocking call any more, so there is no `blocking` pool thread.
- **Detail:** Spec §4.1, §4.3 "Keeping the APK small".

<a id="d-reuse-04"></a>
### D-REUSE-04: Android uses the platform HTTPS stack

- **Date:** 2026-11-10.
- **Decision:** On Android, an app's HTTPS requests go over the platform's stack (`HttpsURLConnection`), so no TLS code ships in the APK. Since 2026-11-13 the transport is a plugin on a sensitive channel with a 32 MiB limit.
- **Why:** Size: the `ureq`/rustls transport measured +1.50 MiB on the arm64 library, over the 1 MB per-milestone flag.
- **Rejected:** rustls in the APK.
- **Cost:** A Kotlin transport to write (milestone 2.5), and per-plugin executors before it (D-PLUGIN-07; built in milestone 2.5 part B, D-PLUGIN-11).
- **Status:** In force for the platform stack; the transport's placement with the app is replaced by [D-PLUGIN-18](#d-plugin-18), and its channel limit is 32 MiB + 64 KiB (33,619,968 bytes: the 32 MiB body cap and room for the rest of a message; the 2.5 spec's decision 24 (a)). Built, not measured: the framework plugin `framebind-plugin-https` over `HttpsURLConnection` ([D-PLUGIN-20](#d-plugin-20)).
- **Detail:** Spec §6.2; `2026-11-10-m1c-core-api-client`, "Execution notes"; components design §5.3.

<a id="d-reuse-05"></a>
### D-REUSE-05: A choice of the first-party app

Not in the public record: a choice of the private app. The HTTPS plugin uses each platform's own stack ([D-PLUGIN-20](#d-plugin-20)).

---

## Rendering

<a id="d-render-01"></a>
### D-RENDER-01: Own Vulkan and Metal backends, no `wgpu`

- **Date:** 2026-11-09.
- **Decision:** The renderer has its own backends behind a `Backend` trait: Vulkan through `ash` (thin generated bindings), Metal later. Allocation, pipelines, synchronisation and the swapchain are ours.
- **Why:** Lightest memory and best performance win over convenience.
- **Rejected:** `wgpu`.
- **Cost:** Each graphics API is a backend to write and maintain. `unsafe` lives in `framebind-render`'s Vulkan module.
- **Status:** In force. Vulkan built; Metal planned with iOS.
- **Changed 2026-12-06 ([D-RENDER-23](#d-render-23)):** Metal's first slice is built: a private module for Apple targets that draws the five position shaders off-screen and is tested against the CPU reference. It has no `Backend` implementation, layer or host.
- **Detail:** Spec §1, §4.2; `crates/framebind-render/src/vulkan/`.

<a id="d-render-02"></a>
### D-RENDER-02: WGSL shaders compiled at build time with naga

- **Date:** 2026-11-09.
- **Decision:** Shaders are written once in WGSL and compiled at build time by `naga` (a build dependency only) to SPIR-V for Vulkan, later to MSL for Metal and GLSL (ES 3.00 and 330 core) for OpenGL (not scheduled, see D-RENDER-05).
- **Why:** No shader compiler ships in the app.
- **Rejected:** Nothing recorded.
- **Cost:** WGSL has no combined image samplers, so the glyph atlas uses a separate texture and sampler (M0).
- **Status:** In force.
- **Detail:** Spec §4.2; `crates/framebind-render/build.rs`, `crates/framebind-render/shaders/`.

<a id="d-render-03"></a>
### D-RENDER-03: Signed-distance shapes, batched and instanced

- **Date:** 2026-11-09.
- **Decision:** The display list is batched by primitive kind and texture, each batch one instanced draw; rounded rects and shadows are signed-distance-field shaders (the GPUI technique). Primitives today: quads, shadows, lines (P2), grey glyphs, colour glyphs. Gradient fills, blur regions and images are not built.
- **Why:** Reason not recorded beyond "the GPUI technique".
- **Rejected:** Nothing recorded.
- **Cost:** A shape without a primitive (arc, path) cannot be drawn (backlog, "From P2").
- **Status:** In force. Images are roadmap item 1; gradients and blur have no plan.
- **Detail:** Spec §4.2; `crates/framebind-render/src/scene.rs`.

<a id="d-render-04"></a>
### D-RENDER-04: Layers split by overlap; primitives outside their clip are not stored

- **Date:** 2026-11-11.
- **Decision:** `Scene` splits layers by overlap, and a primitive entirely outside its clip is never stored; culling uses the shadows' 3σ reach.
- **Why:** The gallery needed 6 layers instead of 12.
- **Rejected:** About one layer per boxed widget after text (the M2a behaviour).
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** `2026-11-11-m2b-scroll-motion`, "Execution notes".

<a id="d-render-05"></a>
### D-RENDER-05: An own OpenGL backend as the fallback beside Vulkan

- **Date:** 2026-11-11.
- **Decision:** An OpenGL backend behind the same `Backend` trait, with shaders from the same WGSL: OpenGL ES 3.0 on Android, OpenGL 3.3 core on Windows and Linux. The renderer picks Vulkan first and falls back when device creation or the first frame fails. Apple platforms use Metal only.
- **Why:** Vulkan is missing or broken on older or buggy Android drivers, virtual machines, remote desktops and some Windows and Linux machines. Apple deprecated OpenGL.
- **Rejected:** OpenGL on Apple platforms.
- **Cost:** A third backend, and golden-image tests to keep backends pixel-identical.
- **Status:** A recorded option, not scheduled (since 2026-11-19). Until then: planned, with the recommended timing right after Android v1 and before desktop, and its own spec deciding the Android API floor it would allow.
- **Changed 2026-11-19 (the maintainer):** the fallback loses its place in the plan. It has the lowest priority, is not scheduled, and is not required for Android v1, the 0.1.0 release, iOS or desktop. It is looked at again only when a real device or a user shows that Vulkan is missing or broken there. It is not cancelled. Cost: a device without working Vulkan 1.1 cannot run an app built on the framework; the minimum stays Android 11 (API 30), 64-bit, with Vulkan 1.1 ([D-RENDER-08](#d-render-08), [D-SCOPE-02](#d-scope-02)).
- **Detail:** Spec §1 ("Added 2026-11-11"), §9 ("OpenGL").

<a id="d-render-06"></a>
### D-RENDER-06: Rotation by the compositor

- **Date:** 2026-11-09.
- **Decision:** The swapchain uses `preTransform = IDENTITY` (when supported), so the compositor rotates; no pre-rotation.
- **Why:** `currentTransform` without pre-rotating content drew rotated phones wrong. This superseded an earlier M0 ruling (`currentTransform`).
- **Rejected:** `currentTransform` without pre-rotation; pre-rotation (left for later).
- **Cost:** A slight compositor cost on rotated phones.
- **Status:** In force.
- **Detail:** `2026-11-09-rust-native-m0-vulkan-shell`, "Execution notes".

<a id="d-render-07"></a>
### D-RENDER-07: Bounded GPU waits

- **Date:** 2026-11-09.
- **Decision:** Acquire and per-frame fence waits time out after 1 s (`WAIT_TIMEOUT_NS`); a timeout skips the frame (not a device error), and the skipped frame is drawn again later (fixed in 2d-3).
- **Why:** Unbounded Vulkan waits could block `surfaceDestroyed` into an ANR.
- **Rejected:** Unbounded waits.
- **Cost:** A skipped frame under heavy GPU stalls. API 30–31 may ignore finite acquire timeouts.
- **Status:** In force.
- **Detail:** M0 plan, "Execution notes"; backlog O-I2.

<a id="d-render-08"></a>
### D-RENDER-08: Vulkan 1.1 required, newest used

- **Date:** 2026-11-10.
- **Decision:** The manifest requires `android.hardware.vulkan.version` 1.1, so the Play Store hides the app from phones without it. The renderer asks for the newest Vulkan the loader and device both have, up to 1.4, and logs `vulkan=<major>.<minor>`.
- **Why:** Maintainer request. No 1.2+ feature is used.
- **Rejected:** Nothing recorded; a GLES or CPU fallback stayed "a later option" (now D-RENDER-05).
- **Cost:** Phones without Vulkan 1.1 cannot install the app.
- **Status:** In force.
- **Detail:** M0 plan, "Execution notes" (2026-11-10).

<a id="d-render-09"></a>
### D-RENDER-09: Icons are drawn like glyphs

- **Date:** 2026-11-13.
- **Decision:** An icon is a vector outline rasterised once per pixel size into the glyph atlas as a mask (with `zeno`, already a dependency), then tinted with a theme colour. It follows the atlas's eviction and wiping rules and adds no GPU resource.
- **Why:** It is the same path a glyph takes; no new primitive or dependency.
- **Rejected:** Nothing recorded.
- **Cost:** Icons are single-colour.
- **Status:** In force (P2).
- **Detail:** Components design §5.4; `2026-11-14-p2-component-foundations`.

<a id="d-render-10"></a>
### D-RENDER-10: A line primitive, and no arc or path

- **Date:** 2026-11-14.
- **Decision:** P2 added one renderer primitive, a line segment with round caps, for the canvas. Arcs and paths are not added until a widget needs them.
- **Why:** Lines and strokes were the primitives the canvas lacked (components design §5.4).
- **Rejected:** Nothing recorded.
- **Cost:** The spinner is drawn as dots; a ring or a pie chart cannot be drawn.
- **Status:** In force; arc or path is a backlog item.
- **Detail:** P2 plan; backlog, "From P2".

<a id="d-render-11"></a>
### D-RENDER-11: Images use the platform's own decoders by default; decoding in Rust is an experiment first

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** Images are decoded by the platform's own decoders by default (Android's and iOS's, through the host), so no decoder ships in the app and the operating system keeps them patched. The core defines the decoding interface and the texture primitive. For decoding in Rust (platforms with no system decoder, or identical output everywhere), the method of the Apple bindings and VoiceOver adapter experiments applies: build our own, compare it side by side with the existing options (third-party crates, the platform decoders), measure, then decide. The experiment measures app size per format, memory, decode time, correctness on a test corpus, behaviour on malformed and hostile files (decoders are a security surface), and upkeep; its results are recorded in this file.
- **Why:** No decoder in the app, and patches from the OS (the maintainer's reasons as stated in the decision). App size: about 0.16 MB of the 5 MB per-phone budget is left (spec §4.3).
- **Rejected:** Decoders compiled into the core; a decoder trait with each Rust decoder an optional crate as the default (roadmap §8 question 6's recommendation).
- **Cost:** A decoding interface on each host; output may differ slightly between platforms; an experiment before any Rust decoder.
- **Status:** Planned. Settles the open question "Image decoders" (roadmap item 1). Which Rust decoders, if any, stays open until the experiment.
- **Detail:** [`roadmap.md`](roadmap.md) R-CORE-12; `2026-11-15-apple-bindings-experiment` and `2026-11-15-voiceover-adapter-experiment` for the method.

<a id="d-render-12"></a>
### D-RENDER-12: The scene drops a background in the clear colour with nothing under it

- **Date:** 2026-11-22 (fix 1 of the GPU energy investigation, after the maintainer's approval of its ranked fixes).
- **Decision:** `App::frame` takes the clear colour (`paint::clear_color`) before the paint, and the paint walk tells the scene (`Scene::set_clear_color`). The scene keeps one bounding box of every primitive it accepted since its last `clear` (every kind and layer; a shadow by its blurred extent). A quad filled with exactly the clear colour, fully opaque, with no border that shows (width 0, or a transparent colour), with no NaN or infinite number in its size, radii or border width (WGSL leaves infinities undefined, and for a -inf radius or an infinite size the shader's maths is NaN, so what it draws there is not the clear colour; a +inf radius gives finite maths and an infinite border width only clamps the coverage, and both are kept as the safe side; found by the fuzzer, D-TEST-12), whose clipped extent does not meet that box, is not stored: every pixel under it is already the clear colour, and stays so whatever its edges, corners or fractional position blend there. A dropped quad starts no layer and does not grow the box. `Scene::clear` forgets the colour and the box, so the second paint of a frame whose atlas repacked tells the scene again. The walk itself is unchanged: hits, semantics, the focus ring and layout are the same.
- **Why:** The meter (`framebind-gallery/src/tests/gpu_energy.rs`) showed three backgrounds in the clear colour (the shell, the navigator and the current page) covering 62.4% of a List scroll frame's draw area, 2.78 surfaces on top of the clear. Deciding by paint order needs no knowledge of the tree: during a navigation slide the lower page's content is in the box, so the upper page's background is kept, and at rest every screen's backgrounds go. The rule is checked per push in constant time and room.
- **Rejected:** Skipping only the root's background (removes 22.4% and leaves the navigator's and page's); deciding by tree parentage (an element whose ancestors all have the clear colour), which a slide over a shifted lower page breaks; a general occlusion pass over the scene (allocates, and decides by geometry the shaders' antialiasing makes inexact).
- **Cost:** The host's clear is part of the picture: a host that ignored `FrameOutput::clear` and relied on the root's quad now draws its own clear colour there. The Android host and the Vulkan backend clear to it, and every frame's `clear` travels in the same `FramePacket` as its scene. One bounding box errs towards keeping: a background in a gap between two earlier draws is kept.
- **Status:** In force. The energy effect is not measured on a phone.
- **Changed 2026-12-05 ([D-RENDER-22](#d-render-22)):** the drop runs only while the scene's darken is 0 (`self.darken == 0 && self.clear_color == Some(q.fill) && self.paints_nothing(&q)` in `Scene::push_quad`). A quad in the clear colour pushed under a darken above 0 is not the clear colour on screen, so it is kept, and it is stored with its darken. At darken 0 the rule is as written above. Tests: `a_darkened_clear_coloured_quad_is_kept`, `clear_coloured_quad_is_dropped_at_darken_zero` and `a_kept_darkened_quad_keeps_later_clear_quads` in `scene/tests/darken.rs`.
- **Detail:** `crates/framebind-render/src/scene.rs` (`Scene::set_clear_color`, `paints_nothing`); tests `scene/tests/clear_color.rs`, `framebind-core/src/tests/clear_color.rs`, the gallery's `tests/gpu_energy.rs`; `2026-11-21-gpu-energy-investigation`, "Part two: fixes 1 and 3".

<a id="d-render-13"></a>
### D-RENDER-13: GPU time per frame from two Vulkan timestamps, and the frame report that carries it

- **Date:** 2026-11-24 (stage 0 task 10 of `2026-11-22-renderer-stage-0`).
- **Decision:** The Vulkan backend writes two timestamps in each frame's command buffer: `TOP_OF_PIPE` right after the buffer begins (before the atlas uploads) and `BOTTOM_OF_PIPE` after the render pass ends, none inside the pass. A pool of `MAX_TIMESTAMP_QUERIES` (4) queries holds two for each frame in flight; each frame resets its own two with `cmd_reset_query_pool` (core 1.0; `VK_EXT_host_query_reset` is not enabled). Slot `fi`'s result is read after frame `fi`'s fence wait, when the slot is recorded again, with `get_query_pool_results` into a fixed `[u64; 2]` (`TYPE_64`, no `WAIT`), so it is the frame drawn two draws earlier. The pool exists only when the backend is told to measure (a crate-private flag of `VulkanBackend::from_gpu`; `new_android` passes false) and the draw queue family's `timestampValidBits` is non-zero and `timestampPeriod` is positive; otherwise there is no pool and no command differs from a backend without timestamps. A result is masked to the valid bits, wraps inside them, and becomes nanoseconds by the period, rounded to the nearest. A slot never submitted (a skipped frame, or a submit that failed; the slot is marked after `queue_submit` succeeds), a result not ready and a failed read give no number, never 0, and the last number stays. A pool that cannot be made does not stop the backend: it draws without timing and counts one `TimestampPoolFailed` warning. `VulkanBackend::last_gpu_ns` returns the number. The span starts when the command buffer starts, and the submit waits for the swapchain image only at the colour attachment output stage, so time the GPU spends waiting for the image can fall inside it; the wait stage is not changed. The frame report (stage 0 task 12) carries the number to the app. `FrameReport` (`framebind_render::report`, `#[non_exhaustive]`, `Copy`) holds the latest numbers the threads have, which are not all of one frame: `ui_ns` (the UI frame before the one being built), `render_ns` (the CPU time to record and submit the last submitted frame), `gpu_ns: Option<u64>` (`last_gpu_ns`, two draws behind) and `cost: FrameCost` (`Scene::cost` of the backend's kept scene on the swapchain's extent, which is a scene that was not drawn when its frame was skipped). `VulkanBackend::frame_report` makes the backend's part only when the config asked for it (`RendererConfig::wants_frame_report`, through `BackendChoices`); otherwise it returns `None` and the scene is not walked (the choice is `FrameReport::of_kept_frame`, which a test counts through `Scene::cost`). The render thread publishes it after each draw that succeeded, as a `Copy` value under a `Mutex` beside `last_render_us`. `Host::show_frame_stats` copies it, adds its UI time as `ui_ns`, and calls `App::set_frame_report`, in the statistics line's once-a-second step, on a frame drawn anyway and only while the app shows statistics (`Env::show_frame_stats`); `Env::frame_report` holds it. With `debug.framebind.frame_stats` on, a `report …` line follows each `frames=` line, with the same UI time. `Display` prints fixed keys and numbers only. The statistics line's string (`stats_text`) is written into one allocation of a fixed size, so the once-a-second write has an exact heap count.
- **Why:** GPU time is what a renderer stage changes; the footer's `gpu` figure was CPU time. Timestamps give the GPU's own duration for the frame, uploads included, with one fixed array on the render thread and nothing on the UI thread (rule 11). A slot's queries may be read only after a submission reset and wrote them, so the slot's state is tracked and an unsubmitted slot is never read. The number is the whole command buffer's span, so it can include the wait for the swapchain image; the final phone round compares it with the frame interval, and a third timestamp at the start of the render pass separates the wait if it shows. The report is one value because a developer reads and logs the latest numbers the threads have about frames together (they are not all of one frame), and a stage changes exactly these numbers. With the report off the render thread makes one call per draw that returns `None`, so rule 11 holds; with it on, the render thread allocates nothing and the UI thread pays two heap operations once a second.
- **Rejected:** A timestamp per draw (on a tiler a timestamp inside a render pass does not isolate one draw's cost; inference, not confirmed for Mali-G720); `WAIT` on the read (it would stall the render thread on a frame that is not done); `VK_EXT_host_query_reset` (an extension for a reset the command buffer does as well); a pool made whenever the device can (a pool and three commands in every frame of every app that never reads the number). For the report: writing it to the app every frame (a signal write costs two heap operations and wakes its readers at 60 Hz for a number read once a second); `ui_us`, `render_us` and `gpu_us` (`us` is not on rule 81's list); `instances`, `batches` and `draws` fields (`FrameCost` holds them, rule 20); more fields on `FrameStats` (a public struct with no `#[non_exhaustive]`, so a field breaks literal construction); computing the cost on the UI thread (it puts an O(instances) walk on the UI thread's frame; the render thread does the walk off that path).
- **Cost:** Three commands (one reset, two writes) and a pool of four queries per measured frame; the number lags the frame by two draws. A GPU clock that changes with load (DVFS) makes the time per frame understate a saving; the lab's replay mode (task 14) is the fix for that, not this decision. The device path (the pool, the reset, the writes, the read) is compiled by the NDK clippy line and runs first on a device in session P1a. With the report on and shown: two heap operations on the UI thread once a second (`Host::write_report_to_app`), none on the render thread, and an O(instances) cost walk per drawn frame on the render thread. The numbers come from different moments (above), so a developer reads them as trends, not as one frame's account. The real backend's part (`report_on`, the extent, `last_render_ns`) first runs on a device in session P1a.
- **Replay mode (task 14, 2026-11-25):** The lab can draw the scene R more times (1 to `MAX_REPLAY_PASSES`, 64) into an offscreen image each frame, timing each pass with its own two timestamps, so the GPU stays busy and time tracks work. The count reaches the backend through the existing config: `RendererConfig::with_replay_passes(u8)` (public; the lab property's `replay` key sets it through `LabProperty::apply`), mapped by `BackendChoices` to `replay_passes`, which is 0 unless the config also allows the lab override and the count is in range. The backend makes one `Lab` (render pass with `COLOR_ATTACHMENT_OPTIMAL` as its final layout (changed from `TRANSFER_SRC_OPTIMAL` by task 16: the end-of-pass change to a transfer layout was ordered only by the implicit external dependency, which names no stage, so the image barrier before a copy or the clear now does it), a pool of `MAX_REPLAY_QUERIES` (128) timestamps, one command buffer, one fence) when asked and the device gives GPU time, and a `Target` (the offscreen image, at most `MAX_REPLAY_TARGET_BYTES`, 64 MiB) inside each lab draw: the passes, a clear to zero and the existing bounded fence wait come before the image is freed. A window of the last `REPLAY_WINDOW_FRAMES` (20) frames' medians gives `FrameReport::replay_median_ns` and a numbers-only log line once for every 20 frames, handed to the render thread by `VulkanBackend::take_replay_line` (public) and `RenderBackend::take_replay_line`. The reason for a public `with_replay_passes` and `take_replay_line`: the config and the log live in different crates (the property parser is in `framebind-android`, the config in `framebind-render`, and the render crate has no logging), and no private route crosses a crate. Rejected: a second constant for the parser's 64 (one number, in the render crate, re-exported); a replay count as a parameter of `with_config` (changes a public signature); a lab cargo feature (Cargo configuration is ask-first, and the lab code is compiled in and inert); recording the passes in the frame's own command buffer (the image could not be cleared and freed inside the draw, and the acquire semaphore's wait would fall inside the first pass). Cost: replay frames make and free an image of the surface's size (13.98 MB on the Poco, at most 64 MiB) each, wait for the GPU inside the draw and add the passes' time to the frame, so the lab frame is slower than a real one by design; a lab failure turns replay off for the backend's life. When the lab's wait fails and the device cannot be waited idle, the lab and its image are kept in the backend's `stranded_lab` and destroyed by its drop after its idle wait; freed memory holds no rendered frame except after a lost device, where nothing ran to the clear. A lab frame allocates nothing on the Rust heap after the first, which looks up the image's memory type (the lab keeps the index). Departure from design §9.3, which reports "median ns per pass over 20 frames × R passes": the code reports the median of the 20 per-frame medians (and the 10th and 90th percentiles of those 20), as the plan says. Each frame counts once however many passes it draws, so a frame with a stall (a pass delayed by the compositor or a clock change) moves the number by one frame and no more, and the percentiles describe the spread from frame to frame, which is what a lab comparison needs; a median over all samples would need a 1,280-value array and a sort of it for each frame, which is possible and was not chosen. The Vulkan path has not run on a device.
- **Status:** In force for the pool, its read, the frame report and the footer (2026-11-25). The footer reads `ui … ms · render … ms · gpu … ms`: `render` is the render thread's CPU time (`RenderThread::last_render_us`), and `gpu` is the frame report's `gpu_ns` (two draws behind), shown as `--` when the device gives no timestamps or the app did not ask for the frame report. Replay mode is built; its Vulkan path has not run on a device, and the NDK clippy line compiles it.
- **Detail:** `crates/framebind-render/src/vulkan/timing.rs`, `timing/tests.rs`, `report.rs`, `report/tests.rs`; `crates/framebind-android/src/render_thread.rs`, `host.rs`, `host/tests/frame_report.rs`; `docs/architecture.md` §2, §7, §8, §11, §13 and §14; design §9.3 and §10.2. Occlusion queries: `vulkan/occlusion.rs`, `occlusion/tests.rs`, `vulkan/device.rs`.
- **Reports on frames a ticker paces (2026-11-27, found in the final round's sitting 2):** the frame report and the `frames=` log line are written on any frame drawn anyway: one the app or the previous frame asked for, or one that calls a sleeping ticker (`App::ticker_wake_due`, a public host-facing method approved by the maintainer on 2026-11-27; a timer's wake does not count, as a timer draws only when its callback changes something, so a statistics line never makes a timer's frame draw). The host clears its statistics window when no next frame is wanted and the app's next deadline (`App::next_deadline_ns`) is none or a second or more away. Limit: a ticker's last step may draw nothing, and a line due on it causes one draw. Before this, only frames the app or the previous frame asked for counted, so a spinner (the lab page's "Run S6 × 30") got no report and logged no `frames=` line on the phone; the host tests of the sequence fed reports to the app directly and could not see it. Rejected: counting every due deadline (a one-off timer that changes nothing, such as the 60 s clipboard clear, would then draw for the line).
- **Occlusion queries (2026-11-26, renderer stage 2 task 12):** the occlusion pool behind `FrameReport::hidden_pixels` (D-PERF-09) follows the timestamp pool's pattern: reset by the frame's command buffer outside the render pass, slot state set after a successful submit, the result read at the slot's next recording after the fence wait with `TYPE_64` and no `WAIT`. A slot that is not ready, failed or was never submitted gives no new number; the last number stays only while it is young (dropped after a sampling second with no depth frame of the app, and at `MAX_HIDDEN_AGE_NS`, 2 s). A pool that cannot be made counts `OcclusionPoolFailed`, and frames draw without it. The pool is made only with the report on and the depth mode on; `occlusionQueryPrecise` is enabled at device creation only with the report on and where the device lists it, and the backend tells the host whether it is (`VulkanBackend::occlusion_precise`, approved by the maintainer on 2026-11-26; logged as `occlusion_precise=1|0` on the `vulkan=` line beside `depth=`).

<a id="d-render-14"></a>
### D-RENDER-14: A renderer config, stage choices and a lab property that only a lab app honours

- **Date:** 2026-11-25 (stage 0 task 11 of `2026-11-22-renderer-stage-0`; the names were approved on 2026-11-24).
- **Decision:** An app asks the renderer for things with `RendererConfig` (`framebind_render::renderer_config`, re-exported by `framebind-core` and `framebind-android`): `#[non_exhaustive]`, `Copy`, built with `RendererConfig::new()` and the `with_stage(RendererStage, StageChoice)`, `with_frame_report(bool)` and `with_lab_override(bool)` copies, read with `stage_choice`, `is_stage_on`, `wants_frame_report` and `allows_lab_override`. `RendererStage` and `StageChoice` (`Default`, `On`, `Off`) are `#[non_exhaustive]`; stage 0 has one stage, `PositionCoordinates` (0b), in the Lab state, where `Default` means off. A stage is in one of four states (Lab, Default, Settled, Removed; the table is in `docs/reference/framebind-render.md`), and a choice exists only between two states that both keep every security property. `AppConfig::with_renderer` sets the config; the host keeps it and `SurfaceSlot::create` passes it to `VulkanBackend::with_config` (the `unsafe` constructor; `new_android` is `with_config` with `RendererConfig::new()`), which maps `report` to the GPU timestamps and `PositionCoordinates` to `use_position_pipelines`. If the device cannot make those pipelines the backend keeps today's, counts one `PositionPipelinesFailed` warning and the surface starts. The system property `debug.framebind.renderer` (keys `coordinates`, `report`, `replay`, `identity`) is read once in `nativeCreate` and merged into the config only when the app passed `with_lab_override(true)`; the gallery does, the first-party app does not. The parser is pure, allocation-free and strict (hostile input, guideline 38): a value of 92 bytes or more or with a byte outside printable ASCII is refused whole, an unknown key, a bad value or a repeated key is ignored, and the host logs `warning=RendererProp count=<n>` without the text.
- **Why:** The device comparison of a stage needs both code paths in one release binary, and the lab needs to switch them without a rebuild. A property anyone with `adb shell` can set must not change what a shipped app draws or measures, so the app opts in, in code, and a config that does not opt in never reads it. A new config turns nothing on, so a frame is drawn as before. Choosing a stage in Rust (`with_stage`) lets an app opt in or out of a stage once it is the default.
- **Rejected:** A Gradle or `framebind-app.properties` entry (Gradle configuration is ask-first, and run-time options there need generated Rust or a JNI read); a bare `Stage` and `Switch` (`Switch` reads as `Role::Switch`); a second property for replay (one property, one parser); an `overdraw_view` switch (not in stage 0); a cargo feature for the lab code (the lab code is compiled in and inert, decided 2026-11-22).
- **Cost:** The config, the choice enums and the property's parser are always compiled, about 350 lines with their docs. `replay` is read by the replay mode (D-RENDER-13) and `identity` by the readback check (D-RENDER-15). Anyone with `adb shell` on a lab build can switch a stage; the stages keep the security properties, so the effect is a different drawing path, not a leak. `framebind-android` re-exports three names of `framebind-render` so an app crate needs no dependency of its own for them.
- **Status:** In force (2026-11-25). The release start on the Poco with no property, then `report=1`, then `coordinates=1` waits for the final phone round.
- **Detail:** `crates/framebind-render/src/renderer_config.rs`, `renderer_config/tests.rs`; `crates/framebind-android/src/lab_property.rs`, `lab_property/tests.rs`, `app_config.rs`, `surface.rs`, `lib.rs`; `docs/reference/framebind-render.md` ("Renderer config", "Renderer stages"), `docs/reference/framebind-android.md`; design §10.1.

<a id="d-render-15"></a>
### D-RENDER-15: A readback check in the lab, and the bound stage 0b is held to

- **Date:** 2026-11-25 (stage 0 task 16 of `2026-11-22-renderer-stage-0`).
- **Decision:** The lab can compare two pipeline sets on the device. On each frame drawn the backend draws the scene twice into the lab's offscreen image, copies each result to a host-visible buffer, waits with the existing bounded fence wait, compares the two buffers on the render thread, and logs `identity stage=<name> differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0|1>` once for each wake of the render thread, for the latest check frame (a redraw is one too, and a failing verdict not yet taken is kept over a passing one): counts only, never a pixel, a hash or a position (design §10.4). The check is chosen by `identity=coordinates|self` in the lab property, which reaches the backend through `RendererConfig::with_identity_check(IdentityCheck)` (public; `IdentityCheck` is a `#[non_exhaustive]` enum) and `BackendChoices`, honoured only with the lab override, as `replay` is. `coordinates` compares today's interpolated pipelines (set A, by name, also while stage 0b is on) with stage 0b's position pipelines (set B); `self` compares set A with itself, which shows the readback adds no difference. The bound for stage 0b: no channel of any pixel differs by more than `MAX_CHANNEL_DELTA` (1) level, and at most `MAX_DIFFERING_PIXELS_PER_MILLE` (1) pixel of a thousand differs, 0.1%, per scene, per theme and per display configuration. The denominator is the surface's pixel count (3,494,608 on the Poco, so at most 3,494 pixels; 2,592,000 on the Pixel 6, so at most 2,592). "At most" holds exactly: the count is compared with the bound rounded down to a whole pixel, so a count equal to it passes and one more fails. Every later stage is compared against 0b byte for byte (`differing_pixels == 0`), which is what `self` already requires. The buffers are in `HOST_VISIBLE | HOST_CACHED` memory where the device has it (reading 2 × 14 MB from uncached memory can take hundreds of ms) and else in `HOST_VISIBLE | HOST_COHERENT` memory; a cached type that is not coherent is invalidated after the fence wait and flushed after the wipe, so the zeros reach the memory. Before each copy an image barrier (`COLOR_ATTACHMENT_OUTPUT` writes to `TRANSFER` reads) moves the image from `COLOR_ATTACHMENT_OPTIMAL`, the lab pass's final layout, to `TRANSFER_SRC_OPTIMAL`; the copies are followed by a `TRANSFER_WRITE` to `HOST_READ` barrier, and the render thread reads the two mappings in place. A verdict or a replay line that is due when a lab frame fails moves to the backend (`KeptLines`) before the lab goes, so a failing verdict is logged even when the same wake ends the lab. With replay and the check both asked for on a device without GPU time, the lab is made for the check alone. Both buffers hold the rendered frame, so they are wiped (the crate's `wipe` over the whole mapping, in `HostBuffer::destroy`) before they are freed, and the image is cleared to zero, all before the draw returns. When the wait fails and the device cannot be waited idle they are kept in the lab with the image, by the rule task 14 made for the image (`LabFailure::must_strand`), and destroyed by the backend's drop. The check shares the lab with replay (one render pass, command buffer, fence and `Target`), so a failed lab frame of either ends both; a lab for the check alone has no query pool and needs no GPU time. A check frame allocates, on the GPU, one image and two buffers of the surface's size (41.9 MB on the Poco), and on the Rust heap two `Vec`s for each check frame (the memory-type lookup of each buffer), plus the image's lookup on the first lab frame or when its requirements change (the lab caches it), and the line's text.
- **Why:** Stage 0b changes the maths of four shaders; whether the driver's own interpolation and the position-derived values give the same bytes can be known only on the device. The readback is the one way to count it without a screen capture, and counts are all that need leave the render thread. The check of a set against itself first shows that the harness, the copy and the compare add nothing of their own. One lab, not two, so the stranding rule, the render pass and the memory-type cache exist once (rule 20).
- **Rejected:** A bound in absolute pixels (it would not follow the surface's size); `<` for the count (the bound is "at most"); logging the first differing pixel (a position in the image, design §10.4); a screen capture (it needs the compositor and adds its own rounding); a second lab or readback object with its own stranded slot (a second path to keep in step); a pixel hash in the line (a hash of a frame says what was shown). A public `with_identity_check` without a reader mirrors `with_replay_passes`: the property parser is in `framebind-android` and the config in `framebind-render`, so no private route crosses the crate; `take_identity_line` is public for the same reason as `take_replay_line` (the render crate has no logging). `framebind-android`'s own `Identity` enum became the render crate's `IdentityCheck` with the same two variants (`Coordinates`, `SelfCheck`), so there is one enum; `lab_property` was private, so no outside path changed.
- **Cost:** A check frame makes, fills and frees three surface-sized allocations and waits for the GPU inside the draw, so a frame with the check on is slower than a real one by design; a failure ends the lab for the backend's life. `identity.rs` is compiled into every build (its constants and verdict functions, about 150 lines with their docs). The compare walks 3.5 million pixels on the render thread, in the lab only.
- **The device bound widened (the maintainer, 2026-11-27):** on the Poco X8 Pro (Mali-G720) `identity=coordinates` measured up to 2 levels (light theme) and 4 levels (dark) in a channel, on up to 0.132% of the pixels, over the 22 lab frames; the bound was 1 level and 0.1%. The device check now passes at most 4 levels in any channel on at most 0.15% of the pixels (`MAX_DEVICE_CHANNEL_DELTA`, `MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND` = 15 per 10,000), set from this one device; the CPU reference's own comparison keeps 1 level and 0.1% (`MAX_REFERENCE_*`), which it meets. Why: the difference sits on anti-aliased edge pixels and is not visible; stages 1 to 3 build on stage 0b and equal it byte for byte, so the old bound would have kept all of them off. Cost: a device with a larger difference fails the check until it is read; a second GPU has not been measured.
- **The default (the maintainer, 2026-11-28, stage 0 task 21):** stage 0b moved from the Lab state to the Default state: `StageChoice::Default` reads on, so `RendererConfig::new()` draws the quad, shadow, glyph and colour-glyph kinds with the position pipelines; `StageChoice::Off` (or the lab key `coordinates=0`) opts out and keeps the interpolating pipelines, which stay for that choice and for the readback checks. `ClampedClip` alone now clamps. Accepted on one device: the Poco X8 Pro measured at most 4 levels on at most 0.132% of the pixels against the interpolated coordinates (sittings 2 and 3), GPU time 0% to 42% lower with stage 1 on top, no memory change; no second GPU confirms it. The `CHANGELOG.md` entry says how to opt out.
- **Status:** In force (2026-11-25; the device bound since 2026-11-27; the Default state since 2026-11-28). The Vulkan path ran on the Poco in the final round's sitting 2 (2026-11-26 to 27): `identity=self` 0 failing in both themes; `identity=coordinates` within the widened bound.
- **Changed 2026-12-06 ([D-RENDER-23](#d-render-23)):** the device bound is not the bound of Metal against the CPU reference. It is for one GPU against itself, and `MAX_DEVICE_*` and `meets_coordinates_bound` are unchanged. The Metal comparison has its own bound (no pixel more than 4 levels apart, two classes of scene left out), set from a measurement in the amendment of 2026-12-06.
- **Detail:** `crates/framebind-render/src/identity.rs`, `identity/tests.rs`, `vulkan/lab/readback.rs`, `readback/tests.rs`, `vulkan/lab.rs`, `vulkan/frame.rs`, `renderer_config.rs`; `crates/framebind-android/src/lab_property.rs`, `render_thread.rs`; `docs/architecture.md` §7, §13 and §14; `docs/reference/framebind-render.md` ("Readback check (lab)"); design §5 item 3 and §10.4.

<a id="d-render-16"></a>
### D-RENDER-16: Present fences where the device has them (the EXT form of swapchain maintenance)

- **Date:** 2026-11-25 (stage 1 task 1 of `2026-11-24-renderer-stage-1`; task C11 of `2026-11-22-code-quality-to-grade-a`, moved here by its point E-1).
- **Decision:** On a device that has `VK_EXT_swapchain_maintenance1`, each present carries a fence of its own (`VkSwapchainPresentFenceInfoEXT`), and a swapchain that a new one replaces is destroyed only after the fences of its own presents signalled. Present fences exist only when all four conditions hold: the instance lists `VK_KHR_get_surface_capabilities2` and `VK_EXT_surface_maintenance1`, a physical device lists `VK_EXT_swapchain_maintenance1`, and its feature `swapchainMaintenance1` reads true. Otherwise no extension and no feature is enabled, no fence exists, and every command is what it was (a present passes no fence, and a replaced swapchain is destroyed after `vkDeviceWaitIdle` on the assumption that the presentation engine holds nothing then). The two instance extensions are chosen before a device can be asked, so an instance that lists them is first made with them as a probe and kept only when a physical device qualifies; otherwise it is made again without them. The fences come from a pool of `MAX_PRESENT_FENCES` (10, which is `(MAX_RETIRED_SWAPCHAINS + 1) * FRAMES_IN_FLIGHT`), made once. A swapchain holds at most `FRAMES_IN_FLIGHT` unsignalled fences: with that many, the next present waits for the oldest (at most `WAIT_TIMEOUT_NS`), resets it and takes it back; a fence returns to the pool only after it signalled and was reset. A replaced swapchain moves into a queue of at most `MAX_RETIRED_SWAPCHAINS` (4) entries with the fences of its own presents, and the new swapchain takes fresh fences, so an entry never waits on a fence a newer present reuses. Each present polls the queue and destroys each entry whose fences all signalled. A replace with the queue full waits for the oldest entry's fences first. An entry whose fence does not signal within `WAIT_TIMEOUT_NS` is leaked, not destroyed, with `warning=RetiredSwapchainLeak`, and the backend's drop then leaks the device too (after clearing the glyph atlases and wiping the ring and staging, since the device is idle). An entry waits for no fence after the first one that times out. When the pool is empty, or a swapchain's oldest fence did not signal in time, the present goes without a fence, `warning=PresentFencesEmpty` is counted once for that swapchain, it is replaced on the device wait, and it only polls its oldest fence from then on. A present that fails to enqueue (`ERROR_OUT_OF_HOST_MEMORY`, `ERROR_OUT_OF_DEVICE_MEMORY`) never submitted its fence, as the specification says such a call leaves every primitive it names unaffected, so the fence goes back to the pool. A present that returns out of date, surface lost or full-screen-exclusive lost counts as enqueued, and device lost cannot promise intact state: the fence stays, and whether it signals is not confirmed, so its entry waits for it with the timeout and is leaked if it does not. A fence list or pool that would overflow reports it instead of dropping a fence: the swapchain is replaced on the device wait and the drop leaks the device. An image acquired by a frame whose submit failed (finding U-2) first has its acquire's semaphore consumed: an empty batch waits on the frame's `image_available` and signals the frame's `in_flight` fence, which is waited on; only then is the image put back with `vkReleaseSwapchainImagesEXT` (`warning=AcquiredImageReleaseFailed` when a step fails, or there is no swapchain; without a swapchain only the release is skipped). The specification does not say whether the acquire's pending signal survives a release, so the release comes last: a release first could, on a driver that drops the signal, leave the batch waiting for ever. The backend's drop waits for every present fence before it destroys anything, and stops at the first that does not signal: at most one wait ends in a timeout, each wait that succeeds can take up to `WAIT_TIMEOUT_NS`, it waits for up to `MAX_PRESENT_FENCES` fences, and an entry on the device wait adds a `vkDeviceWaitIdle`, which has no timeout. Its steps are `drop_steps`, pure over `DropOps` and returned in a fixed array (no heap): the atlases are cleared after every successful idle wait, the leak caused by a present fence included, and not after a lost device; the clear's own idle wait counts (`teardown_after`), and one that fails other than by a lost device leaks the objects, with the ring and staging still wiped.
- **Why:** Finding I-5: `vkQueuePresentKHR` accepts no fence without the extension, so `vkDeviceWaitIdle` does not prove that the presentation engine is done with a present's wait semaphore or its image, and the old code destroyed them on an assumption the specification does not settle. A fence per present is the specification's own proof. One fence per present from a pool, moved with its swapchain, keeps a retired entry from waiting on a fence a newer present reset (the plan review's finding 2). A leak after a timed-out wait, not a destroy, is the rule of the backend's drop after a failed idle wait: a swapchain the presentation engine may still use is not destroyed under it. The probe makes "enabled only with the device extension and feature" true for the instance too. The specification's `vkQueuePresentKHR` page says a call that fails to enqueue leaves its primitives unaffected, so only that case may reuse a fence at once; for the other errors it says the request counts as enqueued, and it says nothing of the fence. Consuming the semaphore before the release does not rest on a point the specification leaves open. The atlases are cleared on a leak caused by a present fence because the device is idle and the leaked memory stays mapped in the process for as long as it runs (D-SEC-08).
- **Rejected:** The KHR form (`VK_KHR_swapchain_maintenance1`): it needs an `ash` newer than 0.38, so a new dependency version (rule 3); the EXT form covers both phones that list it. Enabling the two instance extensions whenever the instance lists them (it changes the instance on a device that cannot use them); one fence per frame in flight, reused (a retired entry would wait on a fence that a newer present resets, so it would time out and leak on every rotation); destroying after a timed-out wait (undefined behaviour if the presentation engine still uses the swapchain); a wait on every fence for every present (a stall on a stuck fence for each frame); dropping the device wait while any present went without a fence (the assumption would then be unstated).
- **Cost:** A fence pool of ten, a queue of at most four swapchains (each with its images, until its fences signal; a fence that never signals keeps its entry until the queue is full), a poll of the queue on each present while it is not empty, and one wait on the oldest fence when a swapchain holds two. On a phone whose instance lists the pair, one more instance creation and one round of device queries at start, even when fences end off; the probe assumes the device that draws is the one it found. A rotation whose out-of-date present never signals its fence costs one `WAIT_TIMEOUT_NS` and a leak when the queue is full, and a leak makes the drop leak the device; at most one wait of an entry, and of the drop, ends in a timeout, though each wait that succeeds can take up to `WAIT_TIMEOUT_NS` and the drop waits for up to `MAX_PRESENT_FENCES` fences. An empty submit and its wait, and a release, on a frame whose submit failed. A drop that leaks because of a present fence submits one more command buffer (the atlas clear) and waits for the device again.
- **Status:** In force (2026-11-25). The Vulkan path ran on the Poco X8 Pro in the final round's sitting 1 (2026-11-26, build `37eb7d8b`, [results](../benchmarks/results/android/2026-11-26-poco-round-sitting1.md)): the device lists `VK_EXT_swapchain_maintenance1` and the two instance extensions, so present fences are on; a release build made two rotations and a return from the background with no `RetiredSwapchainLeak` and no 1 s stall (the first frame 116 to 164 ms after the command); a debug build with the Khronos validation layer printed 0 messages through every page, two rotations and the return from the background. Open: no sitting showed a present returning out of date with a fence attached, so whether an out-of-date present's fence signals (the built rule: its entry waits for it, and is leaked only on a timeout) is not proved on a device, and neither is the out-of-date rule below; no leak happened, so the drop's leak path (the atlas clear and the wipe before a leak) did not run on a device (its step order is pure and tested). The out-of-date rule of the maintainer's answer of 2026-11-24 (out-of-date presents drop their fence and take the device wait) is not built: it is applied if a reading shows that an out-of-date present's fence never signals.
- **Detail:** `crates/framebind-render/src/vulkan/retire.rs`, `retire/gpu.rs`, `retire/tests.rs`, `vulkan/device.rs`, `device/tests.rs`, `vulkan/frame.rs`, `vulkan/flow.rs`, `vulkan/mod.rs`, `vulkan/swapchain.rs` (`destroy`'s two cases); `docs/architecture.md` §7 and §14 (`MAX_RETIRED_SWAPCHAINS`, `MAX_PRESENT_FENCES`); `docs/reference/framebind-render.md` (the three warnings).

<a id="d-render-17"></a>
### D-RENDER-17: The clip snapped to whole pixels, and a clamped routing in the reference

- **Date:** 2026-11-25 (stage 1 task 2 of `2026-11-24-renderer-stage-1`).
- **Decision:** `framebind-render` has one pure, allocation-free function, `clip::snap_clip(clip, surface) -> PixelRect` (crate-private), that gives the pixels a fragment shader's `outside_clip` keeps. The kept columns are `ceil(clip.x - 0.5)` up to, not including, `ceil(fl(clip.x + clip.w) - 0.5)`, each subtraction in `f32` and the sum rounded to `f32` first, as the shader computes `clip.xy + clip.zw`; the rows are the same on `y` and `h`; the result is intersected with `[0, width) x [0, height)`, so no coordinate limit is needed; a clip that snaps to nothing, a negative size and NaN give the empty rectangle. The reference renderer has a crate-private routing, `Routing::Clamped`, beside stage 0b's `Coordinates`: a quad, shadow, glyph and colour glyph draw only the covered pixels that the snapped clip holds, with no per-pixel clip test, and the images equal the clip test's (`differing_pixels == 0`, 10,000 fuzzed scenes). A line is routed (below). Stage 1 needs 0b: with `ClampedClip` on and `PositionCoordinates` off the clamped set is not used, and one `RendererStageNeeds` warning is counted when the app chose `ClampedClip` `On` (since 2026-11-29 the stage is on by default and, at its default, follows an opt-out of 0b without a warning). Stage 1's clamped pipeline set is a third set beside today's and 0b's, made only when `ClampedClip` is on with `PositionCoordinates` on, or when the lab asks for `identity=clamp`. Its quad, shadow, glyph and colour glyph shaders are the position variants with each corner clamped to the snapped clip in the vertex stage and no clip test in the fragment stage; its fifth shader is the line's (below). `snap_clip` is in `shaders/clamp.wgsl`, which `build.rs` prepends to the four clamped shaders only (`WITH_CLAMP`), not in `common.wgsl`: naga writes an unused function into the words of every shader that includes it, which changed all nine vertex stages when it was tried. `existing_spirv_words_are_unchanged` pins every earlier `.spv` by hash. The set is made only when the backend draws with it (stage on, 0b's pipelines in use) or the readback check `identity=clamp` asks for it. If the set cannot be made, or 0b's pipelines had failed, the backend keeps the set it had and counts one `ClampedPipelinesFailed` warning. Today's set goes when 0b is removed and the position set when stage 1 is removed. `identity=clamp` compares the position set with the clamped set and passes only on `differing_pixels == 0`. Static counts (Mali Offline Compiler, 2026-11-25): the clamped fragment stages report `Modifies coverage: false` and no late ZS update; fragment arithmetic and varying cycles fall on Mali-G78 and Mali-G720; the vertex stage's arithmetic rises (about 0.2 to 0.25 cycles on Mali-G720). Whether that pays on the phone is decided by the round's timestamps.
- **Decision (lines, stage 1 task 5):** A line is routed, not clamped: its quad is a turned rectangle, and an axis-aligned vertex clamp cannot express a clip on it. `lines::line_inside_clip` is true when the clip, snapped to whole pixels and to the surface, keeps a pixel and all four corners of the line's quad (the segment's rectangle grown by the half-width plus `LINE_FEATHER_PAD`, from `cost.rs`'s `line_quad`) are finite and lie in it. A side of the snapped clip that is not on the surface's edge is closed (a corner may lie on it, no further; safe, and conservative by up to half a pixel); a side on the surface's edge is open, because nothing past the surface is written (the scissor equals the render area, which lies inside the swapchain's extent), so a corner may lie past it by up to `MAX_LINE_OVERHANG_PX` (16,384 px; it keeps the `f32` corner arithmetic within half a pixel of the `f64` rule). A full-width divider under a full-width clip is inside. The surface the router is given covers every area the pass can shade (`record` and the lab pass the swapchain's extent; a damage `LOAD` area is smaller, the safe side). Such a line draws with `line_clamped.wgsl` (`line.wgsl` with no `outside_clip` and no `clip` varying); every other line, a NaN or infinite corner, a corner past the overhang bound and a clip that keeps no pixel included, draws with today's `line` pipeline and its test. A line batch under the clamped set draws as runs of one route in paint order (a line over another stays over it, so the lines are never sorted by route). A batch whose lines all route one way is one draw; each change of route adds one, which the frame report counts in `FrameCost::draws` for the lines the ring keeps. `LineRoutes` keeps one bit per kept line in a reused buffer, filled in `record` right after the instances are written, with the packed line count (so the ring's budget bounds it and a dropped line is not routed), only while the clamped set exists. `line_clamped.wgsl` needs no `snap_clip`, so it is not in `WITH_CLAMP` and every earlier `.spv` is unchanged (`existing_spirv_words_are_unchanged`). The clamped set has five pipelines, and today's `line` stays in it for the lines that cross their clip. Mali-G78 and Mali-G720 static counts: the clamped line's fragment stage has no `discard` (`Modifies coverage` false), 15 work registers against 20, and no count rises; its vertex stage has the same arithmetic and two load/store cycles fewer. The reference routes lines the same way and equals the clip test byte for byte over the fuzzer's scenes, and over the same scenes' lines redrawn under tight clips on a larger surface (666 lines within 1 px of a closed side).
- **Why:** Stage 1 removes `discard` from the fragment shaders of quads, shadows and glyphs, so the vertex shaders clamp each corner to the snapped clip. The clamp is exact only if the snapped rectangle is exactly the set of pixels the test keeps. One function, in the shader's order of operations, is that proof's subject. The reference renderer, the line router, the cost model under stage 1 (`Scene::cost_for`) and the tests use it. The tests compare it with the replica of `outside_clip` pixel by pixel: on every half pixel `k + 0.5` and its two `f32` neighbours, as left and right edge, for `k` from 0 to the Poco's height (columns up to its width) and for `k` from 8,190 to 8,194 and 16,318 to 16,383 on a 16,384 px surface; on a 1/64 px sweep of every left and right edge over a 64 px row and over the last 64 px before 16,384; on clips built through `Scene::push_clip`, whose stored width is rounded; and on 10,000 fuzzed scenes. The rounded sum matters: a clip whose exact right edge is a quarter `f32` step past a half pixel has its `f32` sum on the half pixel, and the shader drops that centre.
- **Rejected:** An exact `f64` sum for the right edge (it keeps a centre the shader drops); a coordinate limit such as `MAX_CLIP_PX` (the surface intersection makes it unneeded); reading a NaN clip as the surface (the scene never builds one, because `push_clip` intersects with `f32::max` and `f32::min`, and an empty rectangle is the safe reading); an integer scissor per clip run (design section 4.3: it costs one draw per clip run and cannot serve the opaque path, whose strips need the vertex clamp to the strip's rectangle; a scissor could express a line's clip, which a clamp cannot, since a line is not axis-aligned).
- **Cost:** About 120 lines of `clip.rs` with its doc, 100 lines of `clamped.rs`, and four `*_shade` functions that the existing `fs_main` replicas now call. The claim holds for surfaces under 2^23 px and for finite clips. The reference models the clamp, not a GPU's rasteriser holding a clamped edge exactly (that is the Poco's readback's question).
- **The default (stage 1 task 8, the maintainer's word on 2026-11-29, after gates A to D on the Poco):** stage 1 moved from the Lab state to the Default state: `StageChoice::Default` reads on, so `RendererConfig::new()` draws the quad, shadow, glyph and colour-glyph kinds with the clamped pipelines and the lines inside their clip with the clamped line shader. `StageChoice::Off` (or the lab key `clamp=0`) opts out and keeps stage 0b's position pipelines with the fragment clip test. The measured numbers:
  - **Gate A, identity:** `identity=clamp` found 0 failing of 2,241 checks on the Poco X8 Pro, in both themes, over the 22 lab frames (sitting 2 part a, `benchmarks/results/android/2026-11-27-poco-round-sitting2.md`): the clamped set draws byte for byte what stage 0b draws.
  - **Gate B, modelled cost, on the host:** `clamping_lowers_cost_where_area_was_clipped_out` (`crates/framebind-gallery/src/tests/scene_set/clamped.rs`) passes. Stage 1 against stage 0b alone, with the Poco's weights: S1 saves 7.47%, S2 1.92%, S3 0.98%, S4 2.04%, S5 0%, S6 1.21%, S7 1.27%.
  - **Gate D, memory, against stage 0b alone** ([2026-11-29 read](../benchmarks/results/android/2026-11-29-poco-clean-read.md), `scripts/measure.sh debug`, three alternating runs each): settled PSS 103,853 KB under stage 1 against 104,305 under stage 0b (−0.44 MiB), settled GPU memory 80.5 against 80.4 MiB, render time on the List flings 477 against 483 µs: within the gate's bounds. UI time 840 against 823 µs (+2%), with the same UI code in both arms.
  - **Gate D, memory, the earlier read** (`scripts/measure.sh debug`, sitting 2 part b, same file): the gate (design §9.5, row D, `2026-11-22-renderer-efficiency-design`) asks settled PSS and GPU memory within 0.5 MiB of the stage before, unless the stage's stated memory cost was accepted. The baseline measured is sitting 2's "every switch off" arm (the interpolating pipelines, build `37eb7d8b`), which is not stage 0b alone. Settled PSS is 107,163 KB with stage 1 against 106,476 KB with every switch off: +687 KB, +0.67 MiB, above the 0.5 MiB bound. Settled GPU memory is 80.5 against 80.4 MiB: within it. The same file records the PSS on the List page the other way (105,667 against 107,056 KB) and reads settled PSS as moving by under 0.7 MB between arms.
  - **Gate C** ([2026-11-29 read](../benchmarks/results/android/2026-11-29-poco-clean-read.md), GPU time per pass under replay at 8 passes, each frame's own windows, median over 5 runs, stage 1 against stage 0b alone): every frame falls, by 4.4% to 10.5% (S1's List flings 5.5%, S2's top 8.2%, S3's sheet 9.4% and dialog 10.5%, S4's top 4.6%, S5 7.3%, S6 8.7%, S7's feed 8.0% and text page 4.4%), against modelled savings of 0% to 1.5% a frame (S1 7.5% over its frames): each fall is above half the modelled saving, as a share and in µs. The calibration scenes at 32 passes ([2026-11-28 read](../benchmarks/results/android/2026-11-28-poco-weights.md)): the plain quad 341.0 µs under stage 1 against 393.2 under stage 0b, glyphs 186.8 against 194.7.
  - One device only: no second GPU measured any of these numbers. The `CHANGELOG.md` entry says how to opt out. Stage 1 at its default follows an opt-out of stage 0b off without a warning; the backend counts one `RendererStageNeeds` warning only when the app chose stage 1 `On` (`clamp=1`) with stage 0b opted out.
- **Status:** Tasks 2 to 6 are built on the host (2026-11-25): the snapped clip and the clamped routing in the reference, the stage and its lab keys, the clamped shader set, the line router with its fifth pipeline, and the cost model under stage 1 (D-PERF-08). The clamped set ran on the Poco in the final round's sitting 2 (2026-11-27): `identity=clamp` 0 failing in both themes. In force as the Default state since 2026-11-29 (task 8).
- **Detail:** `crates/framebind-render/src/clip.rs`, `clip/tests.rs`; `testing/reference.rs`, `testing/reference/clamped.rs`, `raster.rs`, `shaders.rs`, `fuzz.rs`, `tests/clamp.rs`, `tests/fuzz.rs`; design section 4.3; `src/lines.rs`, `lines/tests.rs`, `shaders/line_clamped.wgsl`, `vulkan/pipelines.rs`, `vulkan/frame.rs`, `pack.rs` (`kept_line_count`); `docs/architecture.md` §7 and §14 (`MAX_LINE_OVERHANG_PX`).

<a id="d-render-18"></a>
### D-RENDER-18: The opaque path: an interior drawn flat and strips drawn by the quad shader

- **Date:** 2026-11-25 (stage 2 task 2 of `2026-11-24-renderer-stage-2`).
- **Decision:** A quad whose fill alpha is 255, whose border alpha is 255 or whose border width is 0, whose width and height are positive, whose edges lie within `MAX_OPAQUE_COORD_PX` (16,384 px) of zero, whose radii are not negative or NaN and whose border width is finite, is cut by the pure, allocation-free function `pack::opaque::split_quad(quad, snapped_clip, surface) -> Split { interior, strips, strip_count }` (crate-private) into an interior and up to four strips. The covered pixels are `snap_clip` of the bounds within the snapped clip. The interior columns run from `ceil(x0 + bw + m)` to `floor(x1 - bw - m)` (end excluded), the rows likewise, with `m` = `INTERIOR_MARGIN_PX` (1/64 px) and a negative border width counted as 0 (it leaves `inner` at 1 wherever `outer` is 1). With a radius `r` (the largest of the four, each limited to half the shorter side) the interior is the larger, by pixel count within the covered area, of two bands that avoid the corners: the full-width band, rows inset by `max(bw, r - 1/2)` from the pixel's edge, or the full-height band, columns inset the same way; a wide quad gets the full-height band. An interior under `MIN_INTERIOR_PIXELS` (256) is dropped and the quad draws whole. The strips are the covered area grown by one pixel on every side, held to the snapped clip and the surface, less the interior, in the order top, bottom, left, right, each only when it holds a pixel. A strip is the original instance with its clip field replaced by the strip's rectangle (`strip_instance`), which the clamped quad shader draws, because the integer edges of a clip snap to themselves. The plan builds the rest in tasks 3 to 8: the interior is drawn flat opaque with blending off, and the order of paint between interiors, strips and other primitives is kept by depth (pass A interiors front to back, pass B the rest in order) or, without depth, by runs (task 4, below); D-RENDER-19 is reserved for the depth images, passes and memory (task 7).
- **Decision (sequence numbers and depth, stage 2 task 3):** The opaque path keeps paint order by depth. Depth is cleared to 1.0 and tested LESS, so a later primitive must be nearer. Primitives are numbered from 1 in the scene's draw order, layer by layer (not the order of the per-kind arrays); number `n` has depth `1 - 2n/65,535`, two steps of a 16-bit depth attachment for each number. Vulkan converts a float depth `d` as `convertFloatToUint(d * 65,535)`, which returns one of the two nearest integers (round-to-nearest is the usual rule, not a guarantee). Each number's target, `65,535 - 2n`, is an exact step and the float error is far below one step, so under round-to-nearest, or any rule that rounds every value the same way (floor or ceil), the stored values fall strictly with the number and no two numbers store one value. Under round-to-nearest the last number, `MAX_DEPTH_SEQUENCE` (32,767), stores one step above 0; under floor it stores 0, which does not change the order. Number 0 is depth 1.0, the clear value, which no draw passes, so it is never given. A shadow, a quad, a line and a colour glyph carry their number in the spare bytes of their instance (`sequence`, `pub(crate)`: quad offset 84, shadow 56, line 52, colour glyph 52; no stride change; no vertex attribute reads it). A grey glyph instance has no spare bytes: a batch of glyphs takes one number of its own from the push constants (`sequence_base`, offset 16 of a 32-byte block, `PUSH_CONSTANT_BYTES`), shared with a glyph batch that follows it with no numbered primitive between them (the packer sees instances, not batch boundaries). A quad's interior (`OpaqueInstance`, 32 bytes: `rect` as four `u16`, `fill`, `sequence`, padding) and strips share the quad's number, because a strip is a copy of the instance. `Sequencer` is the one rule for the packer (`pack_sequenced`, which writes in draw order through the same packer as the damage hashes) and the recorder. A frame whose highest number, a glyph batch's included, passes `MAX_DEPTH_SEQUENCE` cannot be ordered by depth: `frame_ordering` answers `Runs`, and the backend packs the frame without numbers and draws it in runs (task 8, below). The numbers are written only when `sequence_numbers_choice` says so (the stage, task 9, below); with it off the instance bytes and the commands are those of a frame with no opaque path, and a frame pushes the first 16 of the 32 bytes (a partial update Vulkan allows; the validation layer's reading of it is session Q2a's). A frame that does not fit its ring slice is packed without numbers. The damage hash covers an instance without its number.
- **Decision (runs and the split packer, stage 2 task 4):** `pack::pack_split` cuts each opaque quad as the packer writes it, in the scene's draw order: the strips, or the quad whole, go to the quad array in place of the quad, and the interior to a sixth ring array (`OPAQUE_ARRAY` of `OpaqueInstance`s, last, so the first five offsets stay), nearest quad first under depth (so LESS rejects what is behind) and in paint order under runs. Without depth a run draws its quads' interiors, then their strips and whole quads, and ends when a new interior overlaps a kept piece of the run, when the quad's pieces do not fit the list of `MAX_RUN_PIECES` (64) kept pieces, or at an instance of another kind. A piece is kept as the pixels it can write: a strip cut to its quad's extent (the bounds snapped out to whole pixels, within the snapped clip), and a quad drawn whole by its extent, so an earlier whole quad (a scrim) cannot draw over a later interior. Touching is not overlap. A review proved the order: inside a run only a later interior drawn before an earlier quad's piece changes order, and that pair is what the overlap test checks. Under depth the runs are still written and end only at another kind; they map each scene quad to its pieces, and nothing is tested for overlap. The pieces of a frame are counted before it is written; a split frame that does not fit the frame's ring slice (alignment included) is packed unsplit by the stage before's packer and `Packed::split_skipped` is set (its warning is `OpaqueSplitSkipped`, counted by the backend's `write_instances`), so `fit` never drops a strip while keeping its interior. The damage walk is given the scene's instances uncut and unnumbered at their scene draw positions, so a split frame hashes like an unsplit one; that rests on their pixels being equal, which stage 2's readback checks. The backend calls `pack_split` through `pack_frame` when the path is on (task 8, below).
- **Decision (the flat shader and the pipelines of each pass, stage 2 task 6):** `shaders/opaque.wgsl` (the 15th entry of `build.rs`'s list, approved 2026-11-25) draws an interior from an `OpaqueInstance`: the vertex stage places the rectangle with `to_clip` and writes `1 - 2 × sequence / 65,535` as its depth, in `sequence_depth`'s order of operations (a test holds the replica's bits equal to `sequence_depth`; Vulkan does not require an exact `OpFDiv`, so the device's value may differ by a few units in the last place, and the order holds with two D16 steps of margin); the fragment stage returns the fill with no clip test, coverage, `discard`, depth write or blending maths. Mali Offline Compiler on Mali-G78 and Mali-G720: no coverage change, no late ZS update, no arithmetic, 5 work registers. Whether blending at alpha 1 (stage 1's interior) equals blending off (stage 2's) on the device is shown by stage 2's readback. The pipelines of each pass are a pure table (`vulkan/pipelines/groups.rs`), and `create_pipeline` takes its blend and depth state from it (`fixed_state_parts`; a test holds today's, the position and the clamped sets at the state they had). The colour-only pass holds today's, the position and the clamped sets and `opaque_runs` (blend off, every channel written, no depth state), made whenever the opaque path is on, because the overflow frame and `depth=0` draw in that pass. The colour-plus-depth pass (task 7) holds `opaque_depth` (blend off, LESS with write: pass A) and pass B (blend on, LESS, no write), made only with the path on, depth mode on and `opaque_runs` made. Pass B cannot reuse the clamped set: every shader but `opaque.wgsl` writes depth 0 through `to_clip`, so its fragments would pass LESS against any interior and an earlier blended primitive would paint over a later interior. Pass B draws with six depth-writing vertex variants (`quad_depth`, `shadow_depth`, `glyph_depth`, `color_glyph_depth`, `line_clamped_depth`, `line_depth`; `build.rs` entries 16 to 21, approved by the maintainer on 2026-11-26, built in task 7). Each is its base (the clamped shader; `line.wgsl` for the clip-tested line) with a wrapper vertex stage that runs the base's and writes `z = 1 - 2n/65,535` (`sequence_z`, in `sequence_depth`'s order of operations). The quad, shadow, colour glyph and both lines read `n` from one more vertex attribute (`R32_UINT` at the instance's `sequence` offset, in the padding, so no stride changes); the grey glyph reads `sequence_base` from the push constants. The clamped variants keep the vertex clamp; the clip-tested line keeps its clip test and `discard`, which writes no depth. No shader maths is copied: `build.rs` copies each base's text and makes its vertex entry point a plain function by an exact text match, for the six only, and stops with a named error if a base no longer matches (the maintainer accepted this composition on 2026-11-26, rule 4; WGSL cannot call an entry point). The existing 15 modules' words were compared byte for byte (sha256 of 30 files) before and after, and two tests pin their hashes. Mali vertex counts per variant: A 0.12 to 0.19 and CVT 0.06 more on Mali-G78 (position variant), A 0.06 to 0.07 more on Mali-G720, and one more load/store cycle for the five that read an attribute; the fragment reports equal the bases'. `opaque_runs` is made only when `opaque_path_choice` says so (the stage, task 9, below).
- **Decision (the recording, stage 2 task 8):** The backend packs a frame split (`write_instances`, `choose_packing`, `pack_frame`) when the path is on (`sequence_numbers`), the frame is the app's own, the flat pipeline exists and the clamped set draws: with depth when the device has depth and the numbers fit `MAX_DEPTH_SEQUENCE`, in runs otherwise. `FrameLayout::of` (`vulkan/draw_plan.rs`) branches on `Packed::split` first: a frame not split (the path off, or the full-ring rule's overflow frame) is drawn in the colour-only pass as before the path; split and sequenced is a depth frame; split and not sequenced is a runs frame. A depth frame is one render pass: pass A draws the opaque array in one instanced draw (`opaque_depth`, nearest first), pass B draws every batch in the scene's order with the depth-testing variants (lines by route). A runs frame draws, in the colour-only pass, each run's interiors with `opaque_runs` and then its pieces. In a split frame a quad batch maps through `Run::source` and `Run::pieces`, not `batch.range`, and a run that reaches into the next quad batch draws once, at the first. The draws are a pure plan of steps (`plan_draws`: bind, glyph base, draw), which the tests read and `frame.rs` carries out, so the plain path and the split paths are one walk. The `Sequencer` is advanced first for every batch, before any skip, and each grey glyph batch pushes its `sequence_base` once. Every draw is held to the ring's kept counts. `DepthSequenceFull` is counted once a frame, only when numbers are wanted (a split frame drawn with depth; a frame that is not split draws plain and takes none); `OpaqueSplitSkipped` is counted by `write_instances`.
- **Decision (the stage and its keys, stage 2 task 9; names approved 2026-11-25, `RendererConfig::with_depth` and `IdentityCheck::Opaque` on 2026-11-26):** `RendererStage::OpaquePath` is a stage (in the Lab state when built; in the Default state since 2026-11-30, see the default above) with the lab keys `opaque=0|1` and `depth=0|1` and the readback name `identity=opaque` (`IdentityCheck::Opaque`). The stage needs stage 1, which needs stage 0b, because a strip is a clamped quad drawn by the clamped quad shader: with either off, the stage is not used and one `RendererStageNeeds` is counted (since 2026-11-30, at its default and chosen `On` alike: stage 2 always warns, the maintainer's decision). If the device could not make the clamped set, the path does not start and only stage 1's `ClampedPipelinesFailed` is counted. The flat pipeline, the sequence numbers and the split are one answer (`RendererConfig::opaque_path_plan`), so they are on together or not at all, and a failed flat pipeline clears the numbering. The stage needs no lab override, as `ClampedClip` and unlike `PartialRedraw`: the path relies on no unproved device property, since depth is chosen from what the device reports and runs need nothing. `depth=0` forces runs; `depth=1` asks for depth, and a device without depth ignores it and counts one `DepthModeFailed`; no key leaves the choice to the device and counts nothing. Both keys are read only with the lab override. `identity=opaque` compares, on the same app frame, stage 1's image (the scene packed unsplit, the clamped set, the colour-only pass) with stage 2's with depth (packed split and sequenced, pass A then pass B in the lab's depth pass) and in runs (packed split, not sequenced, the colour-only pass), each byte for byte (task 10 part b). It logs one line for each comparison (`identity stage=opaque order=depth|runs ...`, counts only); the two lines of one frame are one log string with a line break between them. It needs the opaque path started (`opaque_path_ready`: numbering on, the flat pipeline made, the clamped set in use; `split_surface` reads the same function), else one `IdentityUnavailable`. It is its own lab user and runs on every app frame, a depth frame included. The three packings go through the one packer with a forced `PackingAsk` for each mode, never the frame's own choice and never the damage tracker, with the frame's order read by the pure `frame_ordering` (not the counting `numbers_fit`); a mode whose packing is not the layout it means (depth on a frame past `MAX_DEPTH_SEQUENCE`, a split frame that fell back to unsplit, dropped instances) or does not fit gets no verdict and counts one `IdentityUnavailable` for the lab, and is never printed as a pass. The depth comparison needs the lab's depth pass and the backend's depth pipelines, read for each frame; in runs mode or with `depth=0` only runs is compared. The packings are written in the free tail of the app frame's own ring slice (after `write_instances`, before the frame's commands are recorded; the lab waits for its fence before the slot is reused), and the tail is wiped with the volatile wipe (`HostBuffer::wipe_range`) at the end of each check frame, or, when the lab ended with the GPU possibly still using it, right after the next successful wait on that slot's fence. Rejected: a lab-owned instance buffer (the walk would bind another buffer, and it needs its own wipe in the purge and the drop and a §14 row; the tail needs none of them, and the purge and the drop wipe the ring whole); two submissions with two buffers (one image and three buffers in one submission is simpler to prove, and costs 14 MB more at the Poco's size, lab only). Cost: lab only; per check frame one image (with a depth half in depth mode) and two or three surface-sized buffers (four times `MAX_REPLAY_TARGET_BYTES` at most); a frame whose own packing is above about a quarter of its 2 MiB slice gets the modes that fit, or none.
- **Why:** In the quad shader a pixel with `d + max(bw, 0) <= -0.5` has `outer = inner = 1`, so its output is `fill * 1 + border * 0 = fill`, and with alpha 1 the blend gives the source: the flat shader writes the same bytes. In a band the centre of a pixel lies at least `max(bw + 1/2, r) + m` inside on the corner's inset axis (the pixel's square is `bw + m` inside, the centre a further 1/2 px, which is the `r - 1/2`), so that component of `q = |local| - half_size + r` is at most `-m`, the corner term is inactive and `d` is the box distance; then `d + bw <= -1/2 - m`. The shader's longest `f32` path (the centre, the pixel centre less it, `|local| - half_size`, `+ r`, `length`, `- r`, `+ bw`) is six roundings of at most 1/2,048 px plus about 5 units of 1/1,024 px for `length`, which Vulkan does not require to be correctly rounded: about 1/128 px, half the margin. The 16,384 px limit keeps that bound true and makes every interior fit `[u16; 4]`. The growth of the strips is for the device: it snaps vertices to a sub-pixel grid, so a left or top edge at `n + 1/2 + e` with `e` below one grid step (1/512 with 8 sub-pixel bits, 1/32 at Vulkan's minimum of 4) covers pixel `n`, which the unsplit quad draws and a strip cut at the exact covered area would lose; the host reference cannot see it. Tests: the replica of `quad_position.wgsl` at every claimed interior pixel of 3,000 fuzzed scenes, of quads at the far end of the range and of 1,152 quads with band edges on the bound reads `outer == 1.0 && inner == 1.0` exactly; every covered pixel of every fuzzed quad is in exactly one piece; a strip instance drawn through the clamped routing writes the quad's own pixels inside its rectangle, and with the interior writes what the whole quad writes; dropping the margin fails at fuzzer seed 40 and a corner inset of `r - 1` fails at `r = 1.1`. No CPU test tells a margin of 1/1,024 from 1/64, and none sees a GPU's `length` error: the margin's size rests on the bound above.
- **Rejected:** Routing only pixel-aligned quads (scroll offsets are fractional, so almost no quad on a moving list is aligned; design section 4.1); the margin 0 (the fuzzer finds partial pixels at seed 40); picking the band before the intersection with the clip (it can drop a band that is mostly off the clip); a negative border width that grows the interior (it counts as 0); strips cut at the exact covered area (they lose the pixel a device's sub-pixel snap adds). For the numbers: a glyph batch sharing the next primitive's number (it makes the ordering of a glyph under a later interior depend on two shaders rounding one formula the same way); one number for each batch (quads of one batch overlap each other); a number in a vertex attribute of the glyph instance (a glyph has no spare bytes, and growing it grows every text frame); a second packer for the numbers (one body serves the hashes and the numbers, rule 20). For runs: every strip's whole rectangle in the list (with the one-pixel growth a row's strip reaches the next row's interior for half of all scroll offsets and ends the run at every row); whole quads left out of the list (a scrim would draw over the panel above it); an overlap rule under depth (depth orders the pieces); runs written only under the run ordering (the recorder could not map scene quads to pieces without cutting them again); letting `fit` cut a split frame (an interior would draw with a missing strip). For pass B (the maintainer, 2026-11-26): the clamped set built again with depth state (it writes depth 0); stage 1's five clamped shaders changed to write depth always (it changes proven words, so stage 1's Mali counts and device identity check would be redone); runs only, with no depth mode (it gives up the hidden work removed under opaque interiors).
- **Cost:** About 330 lines of `pack/opaque.rs` with its doc. One quad becomes up to five instances (design section 4.1), so a frame reaches `RING_BYTES` sooner (the full-ring rule of task 4); the one-pixel growth adds a strip on sides where the interior meets the covered area. A whole-pixel quad edge gives up one pixel row or column on each side to the margin, which the strips draw. The reference proves the maths, not a GPU's rasteriser, sub-pixel snap or blend precision for the interior with blending off (stage 2's readback decides). The numbers: every SPIR-V module changed once (the push constant block grew to 32 bytes; each module is 96 bytes longer, and the decoded instructions are the same apart from the block); `pack_sequenced` copies each numbered instance into a stack buffer to write its number; with numbering off nothing is copied. The runs: a quad is cut twice per frame, once to count and once to write (pure arithmetic, no heap); one more `Option` test per instance in the packer with the split off; a run holds at most 16 four-strip quads, so a list of more than 15 rows with a page fill takes a second run, one more draw. The flat shader adds two SPIR-V modules; pass B's six variants add twelve more in task 7.
- **Gate C is read in µs (the maintainer, 2026-11-29):** design §9.5's gate C ("on the stage's target scenes the median falls by at least half the modelled saving") is read as a fall in µs per pass against half the modelled saving in µs, not as a share of the frame. With that reading stage 2 with depth passes gate C on every target frame of the [2026-11-29 clean read](../benchmarks/results/android/2026-11-29-poco-clean-read.md), against stage 1: S1's List flings fall 209.2 µs against 71, S2's top 674.0 against 448.1, S3's sheet 911.0 against 604.8 and its dialog 1,457.1 against 726.8, S7's feed 675.1 against 448.1. Why: the List is a light frame, so the pass's fixed cost and the lower GPU clock of a light load weigh more in its total, and neither is in the model; a share would penalise light frames for costs the stage does not touch. Gate E was open when this was written: the first battery run ([sitting 4](../benchmarks/results/android/2026-11-29-poco-battery-opaque.md)) gave no verdict. The default followed on 2026-11-30 (next bullet).
- **The default (stage 2 task 14, the maintainer's word on 2026-11-30):** stage 2 moved from the Lab state to the Default state: `StageChoice::Default` reads on, so `RendererConfig::new()` draws each opaque quad's interior with the flat opaque pipeline and its edges as strips with the clamped quad shader. The depth choice is the device's: depth where it has D16 as a depth attachment and a lazily allocated memory type for a transient D16 image, runs elsewhere, with no warning (`DepthModeFailed` stays for a device that reported depth and failed to make it, and for `depth=1` on a device without it). `StageChoice::Off` (or the lab key `opaque=0`) opts out and keeps the clamped pipelines drawing each quad whole. The numbers:
  - **Gate A, identity:** `identity=opaque` found 0 failing of 5,091 checks on the Poco X8 Pro (1,394 and 1,404 with depth and in runs on the 22 lab frames, dark and light; 1,149 and 1,144 in runs only with `depth=0`), sitting 2 part a, `benchmarks/results/android/2026-11-27-poco-round-sitting2.md`: stage 2 draws byte for byte what stage 1 draws, in both orderings and both themes.
  - **Gate B, modelled cost, on the host:** `stage_two_lowers_its_targets_modelled_cost` (`crates/framebind-gallery/src/tests/scene_set/opaque.rs`) passes, with depth and in runs: no frame more than 0.5% dearer than under stage 1, and S1, S2, S3 and S7 save at least half the predicted saving.
  - **Gate C, in µs** ([2026-11-29 clean read](../benchmarks/results/android/2026-11-29-poco-clean-read.md), replay at 8 passes, each frame's own windows, stage 2 with depth against stage 1; fall in µs per pass against half the modelled saving in µs, the reading chosen on 2026-11-29): S1's List flings 209.2 µs against 71, S2's top 674.0 against 448.1, S3's sheet 911.0 against 604.8 and dialog 1,457.1 against 726.8, S7's feed 675.1 against 448.1. As a share of the frame the falls are 23.4%, 47.9%, 57.3%, 66.7% and 47.9%. No other frame rises beyond its spread (S4 +0.4% inside it).
  - **Gate D, memory** (`scripts/measure.sh debug`, sitting 2 part b, same file as gate A): settled GPU memory 80.5 MiB with depth against 80.4 with every switch off and 80.5 with stage 1, within the gate's 0.5 MiB; the depth images come from the lazily allocated type only. Settled PSS 106,364 KB with depth against 107,163 KB with stage 1 and 106,476 KB with every switch off.
  - **Gate E, battery:** reported, and not required by design §9.5. Two battery runs gave no verdict: sitting 4 ([2026-11-29](../benchmarks/results/android/2026-11-29-poco-battery-opaque.md)): arm A 73.0 mAh median (spread 28.0) against arm B 81.0 (spread 42.0), B minus A +8.0 mAh, inside the spread, with other activity on the phone during the run; the second ([2026-11-30, 5-minute arms](../benchmarks/results/android/2026-11-30-poco-battery-opaque-short.md)), airplane mode on: A 22.0 (spread 26.0) against B 29.5 (spread 23.0), +7.5 mAh, inside the spread. The same arm read 9 and 35 mAh over 5 minutes of the same work. The maintainer decided on 2026-11-30 that gate E is not measurable on this phone's charge counter within a run of reasonable length, and that stage 2 becomes the default on gates A to D. This replaces the plan's wait for gate E. A run with long arms stays possible and blocks nothing.
  - **Gate E, first reading (2026-11-30, reported, not required; design §9.5):** on a Pixel 8 in Firebase Test Lab, over 60 s windows of 20 List flings, stage 2 lowers the gallery's GPU power by 26% (12.6 to 9.3 mW, beyond both spreads) and the app parts (GPU, CPU, memory, display) by 1.6% (586.3 to 576.8 mW); no part rises ([results](../benchmarks/results/android/2026-11-30-pixel8-energy-ab.md)). The GPU is under 2% of the app parts there (about 9 mW against about 259 mW of CPU), so the remaining saving is in the CPU.
  - One device only: no second GPU measured any of these numbers. Stage 2 is off beside an opt-out of stage 1 or of stage 0b and always counts one `RendererStageNeeds` warning, at its default and chosen `On` alike (`RendererConfig::opaque_path_plan`; the maintainer's decision of 2026-11-30, where stage 1 follows an opt-out of stage 0b silently, the maintainer's choice of 2026-11-29); an app that opts out of stage 2 too counts none. The `CHANGELOG.md` entry says how to opt out.
  - **A cost of the default, for stage 3 and the lab checks (recorded 2026-11-30):** on a device with a lazily allocated memory type and D16, every app frame is a depth frame, and `FrameLayout::pass_plan` turns a depth frame into a full redraw (`PassPlan::Clear`, because the region pass has no depth attachment), so `partial=1` redraws the whole surface every frame while the packer still hashes the damage. Stage 3 is measured with `opaque=0` or `depth=0` until this is fixed ([D-RENDER-20](#d-render-20)). The lab checks that compare a frame against a full redraw skip a depth frame and count one `IdentityUnavailable`: `identity=coordinates|self|clamp` (two colour-only sets with no depth variants) and `identity=partial` (a depth frame is already a full redraw, so the comparison could not fail; it was drawn and logged `pass=1` before this fix). The fix, chosen by the maintainer on 2026-11-30 and not built yet: a frame that redraws only a region draws without depth, in runs (a second region pass with colour LOAD and depth CLEAR over the render area stays rejected, D-RENDER-19).
- **Status:** In force as the Default state since 2026-11-30 (task 14). The tasks were built on the host in 2026-11-25 and 2026-11-26, each in its own state then. Task 2: the split, its tests and the three limits (at that time nothing called `split_quad` outside tests). Task 3: the numbers, `OpaqueInstance`, the 32-byte push constants and the depth convention (at that time no shader read them and no pass drew with depth). Task 4: the split packer, the runs, the opaque array and the full-ring rule (at that time no backend code called them). Task 6: `opaque.wgsl`, the pipeline table and `opaque_runs`, the flat pipeline of the colour-only pass, which every config with the path on makes (`opaque_path_choice`): runs frames and the overflow frame draw their interiors with it, and so does depth mode when `depth=0` forces runs. Task 5 built on the host (2026-11-26): the reference draws the packer's output in stage 1's order, with depth and in runs, byte-equal over 10,000 fuzzed scenes with the clear-colour rule off and on, with exact numbering checks. Task 7 built on the host (2026-11-26): the depth pass, depth images and pass B's six variants (D-RENDER-19). Tasks 8 and 9 built on the host (2026-11-26): the recording of pass A and pass B, runs and the overflow frame, and the stage with its keys. Task 10 part b built on the host (2026-11-26): `identity=opaque`'s check. The path ran on the Poco X8 Pro in the final round's sitting 1 (2026-11-26, every gallery page in depth mode and in runs, no validation message, [results](../benchmarks/results/android/2026-11-26-poco-round-sitting1.md)) and sitting 2 (2026-11-27, `identity=opaque` in both modes and gate D, [results](../benchmarks/results/android/2026-11-27-poco-round-sitting2.md)), and in the clean read of 2026-11-29 (gate C); no second device has run it.
- **Detail:** `crates/framebind-render/src/pack.rs`, `pack/opaque.rs`, `pack/opaque/tests.rs`; `docs/architecture.md` section 14 (`MAX_OPAQUE_COORD_PX`, `INTERIOR_MARGIN_PX`, `MIN_INTERIOR_PIXELS`); design sections 4.1 and 6.2. For the numbers: `pack/opaque.rs` (`Sequencer`, `frame_ordering`, `sequence_depth`, `MAX_DEPTH_SEQUENCE`), `pack.rs` (`pack_sequenced`), `instances.rs` (`OpaqueInstance`), `shaders/common.wgsl`, `vulkan/pipelines.rs` (`PUSH_CONSTANT_BYTES`); `docs/architecture.md` §7 and §14; design section 6.3. For the recording: `vulkan/draw_plan.rs`, `draw_plan/tests.rs`, `vulkan/frame.rs`, `vulkan/flow/tests.rs`. For the stage: `renderer_config.rs`, `vulkan/choices.rs`, `crates/framebind-android/src/lab_property.rs`; `docs/reference/framebind-render.md`, `docs/reference/framebind-android.md`.

<a id="d-render-19"></a>
### D-RENDER-19: Depth images, the depth pass and their memory

- **Date:** 2026-11-26 (stage 2 task 7 of `2026-11-24-renderer-stage-2`).
- **Decision:** The opaque path keeps paint order by depth only where the device can hold a depth image at no physical cost. `depth_mode(memory_types, image_type_bits, d16_attachment)` chooses depth when D16 is a depth attachment format and a memory type with `LAZILY_ALLOCATED` lies in the `memoryTypeBits` of a transient D16 image; otherwise the packer splits batches into runs and no depth image exists. The mode is chosen once per device, when the opaque path starts, from a probe image of the swapchain's size that is made and destroyed (never bound). In depth mode each swapchain has one D16 image per swapchain image (`TRANSIENT_ATTACHMENT | DEPTH_STENCIL_ATTACHMENT`), made with the swapchain and destroyed with it on stage 1's retire path (`Swapchain::destroy`, D-RENDER-16), from the lazily allocated type only: `depth_memory_type` refuses a type that is not lazily allocated, past the device's types, or missing from the image's own `memoryTypeBits`, and `DepthTargets` allocates from the index it returns, so no depth image is ever allocated outside a lazily allocated type. The colour-plus-depth render pass has the swapchain's colour attachment as attachment 0 and D16 as attachment 1 (load CLEAR to 1.0, store DONT_CARE); its external dependency adds the early and late fragment-test stages with `DEPTH_STENCIL_ATTACHMENT_WRITE` to the colour dependency. Its framebuffers (colour view and depth view) sit beside the colour-only ones. `opaque_depth` (blend off, LESS with write) and pass B's six pipelines (blend over, LESS, no write) are made for that pass from a pure table (`DEPTH_GROUP_PLANS`), only with the path on, depth mode on and `opaque_runs` made, because the overflow frame draws in the colour-only pass with `opaque_runs`. The mode is logged as `depth=1|0` on the statistics form of the `vulkan=` line. A failure to make the pass, a pipeline or a swapchain's images leaves the mode at runs and counts `DepthModeFailed`.
- **Decision (depth frames and the other passes, stage 2 task 8; the lab's part as changed by task 10 part a, below):** A depth frame takes full damage under partial redraw (`FrameLayout::pass_plan`), because the region pass is colour-only with LOAD and cannot draw depth pipelines; plain and runs frames keep their region. The frame's damage hashes are those of the unsplit frame, so the history stays true. A lab user that cannot draw a depth frame skips it and counts one warning: the readback checks, whose two colour-only pipeline sets have no depth variants, count `IdentityUnavailable` once. In the partial check's rotation mode (no `TRANSFER_SRC`), an app frame the check does not record into its rotation image moves the swapchain image's history without it, so it marks that rotation image stale, and the next armed frame on it is a refresh: its rotation pass clears, and nothing is compared or noted for it. Without that, a later region frame on the image would load an older frame and report differences that are not partial redraw's. Rejected: a second region pass (colour LOAD, depth CLEAR over the render area), which needs its own pass and framebuffers and pass A's order inside a scissor. Cost: a depth frame redraws the whole surface.
- **Decision (the lab's depth, stage 2 task 10 part a):** In depth mode the lab has a colour-plus-depth pass, made with the lab and destroyed with it: the swapchain's depth plan (`depth_pass_plan_for`, one creation path for both) with the colour attachment ending in `COLOR_ATTACHMENT_OPTIMAL`, so the depth pipelines and the production depth framebuffers are compatible with it. The lab is made after the depth mode is chosen (`with_config` starts the opaque path before the lab), so a lab in depth mode has its depth pass; the skips of a lab without one stay as defensive fallbacks. A lab target that draws a depth frame has a D16 image, view and framebuffer of that pass, from the lazily allocated memory type only (`DepthImage`, shared with the swapchain's `DepthTargets`), made and freed with the target and not stored; a rotation image of the partial check has one while the lab has the pass and the mode is still depth (a later swapchain that loses its depth images moves the mode to runs), one for each image. Replay and, as built, the partial check draw depth frames (changed 2026-11-30: the partial check no longer arms for a depth frame, which is already a full redraw, and counts `IdentityUnavailable`, so only replay draws one; the swap and the rotation draw below are code nothing arms): the partial check swaps an armed depth frame's production depth pass for the lab's (swapchain source), draws the full redraw in the lab's depth pass, and in rotation mode draws the depth frame (full damage, a clear) into the image's depth framebuffer. `identity=opaque` (part b) draws its depth mode in the lab's depth pass on a target made with a depth half, and its two colour modes in the colour-only pass on the same target. Rejected: one depth image shared by the rotation images (it saves images and views, not framebuffers, and adds an ordering rule between draws); making the readback checks draw depth frames (it needs depth variants of the position and clamped sets, pipelines the production path does not use). Cost: lab only; per depth frame one lazily allocated image, view and framebuffer on the lab target; with `identity=partial` on a surface without `TRANSFER_SRC`, up to 8 more of each while the depth mode is depth.
- **Why:** a tile-based GPU keeps a transient depth attachment in tile memory, and a lazily allocated image has no physical memory behind it, so depth costs no GPU memory where the driver supports it (the Poco's behaviour is read in session Q2b). Without it the runs mode keeps painter's order with no hidden work removed. One image per swapchain image, the swapchain's actual image count (the driver may make more images than `choose_image_count` asks for), because a framebuffer is made for each swapchain image and a frame draws into the image it acquired; the external dependency (source: the late fragment tests' depth writes) orders a reused depth image's clear after the last frame's writes, since its first scope covers the commands submitted earlier on the queue.
- **Rejected:** a depth image from any other memory type (about 7 MB each on the Poco when the driver backs it; that case uses runs); fewer depth images than swapchain images (the framebuffers are per swapchain image, and a lazily allocated image costs nothing, so one for each is free where the mode is chosen); storing depth (nothing reads it after the pass).
- **Cost:** one probe image at start; per swapchain image a lazily allocated image, view and framebuffer (no physical bytes where the mode is depth); one render pass and seven pipelines more than stage 1, made only when the opaque path is on and the device has depth. The six pass B variants add vertex work: a quad's vertex stage on Mali-G720 goes from A 0.52 to 0.59 and LS 15 to 16 (the Mali results file has every row).
- **Status:** In force (2026-11-26), and it ran on the Poco X8 Pro. Sitting 1 (`benchmarks/results/android/2026-11-26-poco-round-sitting1.md`): the gallery started with stage 2 on in depth mode (`depth=1`) and in runs (`opaque=1,depth=0`), with no warning at start, and every page matched stage 1's. Sitting 2 (`2026-11-27-poco-round-sitting2.md`): settled GPU memory with depth 80.5 MiB against 80.5 MiB with stage 1, and `identity=opaque` 0 failing of 5,091 checks, in both modes and both themes. Stage 2 has been the default since 2026-11-30 (D-RENDER-18). Task 8 records frames in the depth pass, and task 10 part a gives the lab its depth pass.
- **Detail:** `crates/framebind-render/src/vulkan/depth.rs`, `depth/tests.rs`, `vulkan/pipelines/pass_b.rs`, `pass_b/tests.rs`, `vulkan/swapchain.rs`, `vulkan/mod.rs`; `docs/architecture.md` §7, §13 and §14 (`DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE`). The lab's depth: `vulkan/lab/depth.rs`, `lab/depth/tests.rs`, `vulkan/lab.rs`, `vulkan/lab/partial_check.rs`, `vulkan/draw_plan.rs`.

<a id="d-render-20"></a>
### D-RENDER-20: Partial redraw needs retention, and a lab check of it before any redraw is built on it

- **Date:** 2026-11-25 (stage 3 task 1 of `2026-11-24-renderer-stage-3`).
- **Decision:** Partial redraw (stage 3) draws into a swapchain image that holds an earlier frame, so whether an image keeps its content from its present to its next acquire is asked on each device first. The lab has a retention check, for the lab only. With `retain=1` the swapchain gets `TRANSFER_SRC` usage where the surface's `supportedUsageFlags` has it; the backend draws a marker frame (an empty scene cleared to magenta, or to green when the app's background is magenta), presents filler frames (an empty scene cleared to blue, or to yellow when the marker is blue, so never the marker's colour and never the app's scene) until the marker's image index is acquired again (never acquiring without presenting, since an app may hold only `imageCount - minImageCount` images), copies that image to a host buffer in its own command buffer before drawing into it (the copy waits at the colour attachment output stage, where the submit waits for the acquire semaphore, and moves the image from `PRESENT_SRC_KHR` to `TRANSFER_SRC_OPTIMAL` and back, never from `UNDEFINED`), compares it with the marker colour, wipes and frees the buffer, and logs `retention images=<n> usage=<flags> kept=<0|1|unknown> differing=<n>`; the copy frame draws the filler after the copy, and when the check ends the backend draws the app's scene once more, so the screen does not stay on the filler. Because the check's frames are never the app's scene, a lost image that comes back holding one of them (or the app's first frame, whose clear is never the marker's) cannot read as the marker; the residual case is garbage that is exactly the marker colour at every compared pixel. The loop is bounded by `MAX_RETENTION_FRAMES` (8), which holds for a swapchain of at most 8 images and is twice the image count for at most 4; the Poco's `minImageCount` is not recorded, so whether 8 is enough there is not verified until the round's `images=` reading; past it the line reads `kept=unknown`, as it does for a surface without `TRANSFER_SRC`, a frame that returns an error, a copy or barrier that cannot be set up (the frame is then drawn as an ordinary one), and an earlier copy buffer still stranded by a failed wait (no further check is made while it is). A frame that is only skipped is drawn again within `MAX_CHECK_DRAWS` (10). A swapchain made while the loop runs (a rotation) starts a new check with a fresh budget, at most `MAX_CHECK_REARMS` (2) times; the check runs only while a scene is kept. With `retain=look`, on the swapchain the app has (no `TRANSFER_SRC`), the backend draws the marker and then frames that load each image (a barrier from `PRESENT_SRC_KHR` to `COLOR_ATTACHMENT_OPTIMAL`, then a `LOAD` pass whose dependency is the production pass's, with a render area of one pixel) and draw nothing; nothing is captured, and the person at the phone looks once whether the marker colour stays on the screen; when it does not finish it logs `retention look images=<n> usage=<flags> frames=unknown reason=<word>`. One check runs on each swapchain, so a rotation and a return from the background each give a line. A device where the byte check reads `kept=0` or `unknown`, or where the look is wrong, keeps full redraw (the allow-list rule of task 10). Partial redraw's LOAD pass clears the colour over its whole render area, the region's bounding box, before it draws (stage 3 task 3's reference showed a LOAD without a colour clear leaves a moved part's old pixels); the reference models both the rectangles and the box, and both equal a full redraw.
- **Limit of the check (stated on purpose):** the byte check runs on a swapchain created with `TRANSFER_SRC` usage, which a driver can allocate differently from the production swapchain (compression, for example), so a device may keep its content with that usage and lose it without, or the reverse. The look check runs on the production swapchain but is seen by a person, once, on one scene, and captures nothing. Neither check proves retention under every condition: not after every kind of present, not under memory pressure, not on a device the lab has not seen. The allow-list rule of task 10 admits a device only when both checks passed on it.
- **Decision (damage):** Damage comes from the packed instances, not from the widget tree (`framebind-render/src/damage.rs`, pure code, no device). Each instance of a frame, in draw order, has a 64-bit FNV-1a hash of its kind and its bytes (which hold its clip), and an extent (its bounds snapped out to whole pixels and cut to its clip snapped to pixels). Both sit in fixed arrays of `MAX_DAMAGE_INSTANCES` (16,384): 128 KiB of hashes and 128 KiB of extents of four `u16`, since a surface side is at most `MAX_DAMAGE_SURFACE_PX` (16,384); they are made once and overwritten with zeros on a new swapchain, on a purge and when the tracker is dropped; they hold geometry and colours, never pixels. The next frame's instance at the same draw position is compared with the stored hash; a frame's damage is the union of the old and new extents of the instances that differ, in at most `MAX_DAMAGE_RECTS` (8) rectangles, a ninth merging into the one it enlarges least. The draw position is the identity, so a moved or reordered instance and a layer that splits are changes. The history holds the damage of the last `MAX_DAMAGE_FRAMES` (8) frames, the frame being drawn included, and an image redraws the union of every frame since it was last drawn. Full damage is the answer to everything the rules do not prove: the first frame, a new swapchain, a purge, a frame after one that failed or was left unfinished, a surface with a side of no pixel or past `MAX_DAMAGE_SURFACE_PX`, a new surface size, a new clear colour, an atlas upload, a frame of more than `MAX_DAMAGE_INSTANCES` instances, a changed instance count with a difference before its end, an image never drawn or more than 8 frames back, every image's region on a swapchain of more than 8 images (one `DamageHistoryShort` signal for each swapchain), and an image's region whose bounding box covers more than `MAX_DAMAGE_PERCENT` (50) of the surface (the bounding box is the `LOAD` pass's render area, and a `LOAD` pass that large probably costs more than a clear: an inference, not measured). A frame that fails after hashing advances neither the history nor the frame count, and the next frame is full damage. An instance with a NaN in its bounds or clip has the whole surface as its extent. The packer hashes each instance in the same draw-order walk that writes it to its kind's array, so an instance is built once (stage 3 task 4); a frame whose instances do not all fit the ring (some are dropped) or that has no slice is written kind by kind with no hash and is full damage, and so is the frame after it. A frame whose own damage passes `MAX_DAMAGE_PERCENT` while it is walked stops adding rectangles for the rest of the frame, still hashes and stores every remaining instance (so the next frame compares against it), and ends as full damage, because a region cut short would not hold every changed pixel (2026-11-29; before, such a frame's own damage was a large region and only the image's union became full). A frame in a skip run (below) is full damage, and so is the frame after it.
- **Decision (the region pass, stage 3 task 5):** a region redraws with a second render pass that loads (the production attachment with `LOAD`, initial layout `COLOR_ATTACHMENT_OPTIMAL`, the production external dependency byte for byte, so every pipeline and framebuffer stays compatible), entered through an image barrier from `PRESENT_SRC_KHR` (`COLOR_ATTACHMENT_READ | COLOR_ATTACHMENT_WRITE` at the colour attachment output stage, where the submit waits for the acquire semaphore); the render area and the scissor are the region's bounding box, the viewport and push constants stay the whole surface; the colour is cleared over that whole box with `cmd_clear_attachments`; every batch is then issued. An image takes a region only after a present of its frame went through; a failed frame, a failed or out-of-date present, a frame that is not the app's (the retention check's), a purge (before its presents and after its wipes), a new swapchain (the first included) and a change of pipeline set end in full damage; a region with no pixel keeps the image (the barrier and a one-pixel load, no clear, no batch). One damage tracker per backend (`vulkan/partial.rs`, `PartialRedraw`); the history of frame numbers per image sits in the swapchain. Until `RendererStage::PartialRedraw` exists (task 7), `partial_redraw_choice` reads off for every config, and with it off a frame records the commands it always did and hashes nothing. Two warnings: `PartialRedrawUnavailable` (the pass that loads could not be made) and `DamageHistoryShort` (noted once for each swapchain of more images than the history reaches back). Open alternative, not built: a pass with a `CLEAR` load operation limited to the render area (the load, store and resolve operations act only inside it), initial layout `PRESENT_SRC_KHR`, no barrier and no clear command, gives the same pixels with no read of the old tiles; session Q3b A/B tests it against `identity=partial`, and `LOAD` stays until then.
- **Decision (incremental present, stage 3 task 6):** When the lab key `present=1` (`with_incremental_present(true)`) is given with the lab override, partial redraw is on and the device lists `VK_KHR_incremental_present`, the device is made with the extension (no feature, no instance extension), and a present chains a `VkPresentRegionsKHR` beside the present fence's struct. The rectangles are this frame's own damage (`DamageTracker::frame_damage`, read before the frame commits): the pixels changed since the last image was presented, not the union the acquired image redraws. Each is cut to the swapchain's image extent, in the image's own pixels (the origin is in the 2026-11-30 sentence below), layer 0, in a fixed array of `MAX_DAMAGE_RECTS`. No region is passed for full damage (a frame whose change passes `MAX_DAMAGE_PERCENT` (50) of the surface is full damage), for a frame with no damage record, or for damage with no pixel left after the cut (zero rectangles mean the entire image changed). The specification words the rectangles as relative to the surface's `currentTransform`, which is read once when the swapchain is made and goes stale on a 180 degree turn (the extent stays, so no new swapchain is made); so a present passes a region only when the swapchain's pre-transform is `IDENTITY` and the swapchain's last present and this frame's acquire both returned plain success, not `SUBOPTIMAL` (`PresentSignal`; a plain present after a turn back upright gives the region back; a new swapchain's first present passes none). Android 10 and later return `SUBOPTIMAL` on every present while the pre-transform differs from the window's transform hint, the documented behaviour, not confirmed on a device. The selector is pure (`select_present_region`). The present is correct without the region. **Limits stated on purpose:** the first present after a turn can still carry a region when neither its acquire nor the present before it returned `SUBOPTIMAL`; and AOSP's swapchain may turn each rectangle into a bottom-left-origin one (not verified), which would mirror the rectangles vertically. Either would show as stale pixels, which can be private content, so only the lab key `present=1` (`RendererConfig::with_incremental_present(bool)`, a name the maintainer approved on 2026-11-29) turns the path on, with the lab override and partial redraw on, for session Q3b to read the damage the compositor receives (`dumpsys SurfaceFlinger`) in portrait and after a 90 and a 180 degree turn; a mirrored reading is fixed with a y-flip behind the Android surface adapter. Rejected: the history's union as the region (it is for the image's own redraw); a sticky gate after any `SUBOPTIMAL` (a turn back upright would withhold regions for the swapchain's life, and it misses the same first frame); reading the surface's transform on every present (a query each frame that can still miss a turn). **2026-11-30:** the Poco's SurfaceFlinger trace showed the region mirrored vertically (a spinner at y 625 to 703 of a 2,756 px image arrived at y 2,053 to 2,131), so on Android each rectangle's `y` is given from the image's bottom edge (`y' = image height - y - height`, after the cut to the image), because the platform loader passes it to `native_window_set_surface_damage`, which reads a bottom-left origin; every other target keeps the top-left origin (`RegionOrigin`, chosen in one place, `PLATFORM_ORIGIN`). The trace has not been read again with the flip.
- **Decision (the stage and its checks, stage 3 task 7; names approved 2026-11-25 and 2026-11-26):** `RendererStage::PartialRedraw` is in the Lab state (`partial=0|1`). `partial_redraw_choice` turns the path on only when the stage is `On` and the config allows the lab override, because the path draws over pixels the swapchain image kept and the retention check asks per device whether it does; the stage needs no other stage. `FrameReport::damage_pixels` is `None` with the stage off or the path not started, else the area of the last app frame's render pass. Incremental present has its own crate-private choice (`incremental_present_choice`), off with the stage on unless the lab key `present=1` is also given: a wrong region leaves stale pixels until session Q3b reads the compositor's damage. `IdentityCheck::Partial` (`identity=partial`) draws, in each app frame's own command buffer after its pass, the copy of what the backend drew and the same scene in full into the lab's offscreen image (the same pipeline set, ring offsets and atlases); after the submit the frame's fence is waited for, the two buffers are compared and wiped, and `identity stage=partial differing=<n> pixels=<n> pass=<0|1>` is noted (counts only). It passes only on equal images and needs the stage on, else `IdentityUnavailable`. With `TRANSFER_SRC` on the swapchain (lab only) the copy is of the presented image: the frame's pass is the lab's pass, which ends in `COLOR_ATTACHMENT_OPTIMAL`, so a barrier orders the copy after the pass and a second leaves the image in `PRESENT_SRC_KHR`; an armed frame whose copy cannot be recorded is put back in `PRESENT_SRC_KHR` and joins no history. That proves retention only on a swapchain made with `TRANSFER_SRC`, which a driver may allocate differently from production, so the allow-list still needs the `retain=look` check on the production swapchain (and `retain=look` beside a live partial check is dropped with one `RetentionUnavailable`). Without `TRANSFER_SRC`, one offscreen image per swapchain image (`MAX_ROTATION_IMAGES` = `MAX_DAMAGE_FRAMES`, 8) is drawn with the swapchain's own plan and compared: that proves LOAD, scissor and history, not retention, and one `IdentityRotation` warning for each swapchain marks it; the rotation images are cleared to zero before they are freed (new swapchain, end of the lab, drop, purge), and a failed clear after a purge ends the lab. With the check on, `render_ns` includes recording it. Rejected: a separate lab submit for the full redraw (it would sample an atlas without this frame's uploads); copying from `PRESENT_SRC_KHR` right after the production pass (the final-layout transition orders nothing after the pass); turning incremental present on with the stage. Cost with the check off: one `Option` test of the lab at four points of a frame; on (lab only): an image and two buffers of the surface's size per frame (41.9 MB on the Poco), a fence wait after each submit, and at most 8 rotation images (112 MB).
- **Decision (the S6 sequence on the lab page, stage 3 task 8):** The gallery's lab page has "Run S6 × 30": it shows S6 and draws its ten spinner steps 30 times, 300 frames, one at each of the spinner's own deadlines and no frame of its own, and keeps `sequence scene=6 frames=300 gpu_median_ns=<n> p90_ns=<n> damage_pixels=<n>`, shown on the page. The GPU numbers are of the frame reports that arrive after the report lag (the host writes at most one a second, so about 37 samples a run), nearest rank (the lower middle for an even count); `damage_pixels` is the sum over those samples (0 with the stage off), and a missing GPU time prints `--`. Gate C on live frames reads median and p90 of about 37 samples a run. The line reaches logcat as four warning lines (`SequenceFrames`, `SequenceGpuMedianNs`, `SequenceGpuP90Ns`, `SequenceDamagePixels`), because an app logs only through `framebind_core::warn`; the maintainer kept that form on 2026-11-26. Rejected: a log call in core for an app's own line (new public API, and a path from app code to logcat that rule 7 would have to police). On the Poco (sitting 2, 2026-11-27) the first runs got no report at all: the host wrote reports only on frames the previous frame asked for, which a spinner's are not; fixed in the host the same day (D-RENDER-13, "Reports on frames a ticker paces"). Read again on 2026-11-27 after the fix (sitting 3, five alternating runs): GPU median per frame 5.61 ms with partial redraw off and 0.126 ms on (−97.8%), about 5,800 px redrawn a frame.
- **Decision (gate E's rest arm, 2026-11-29; the maintainer approved the names and the `framebind-core` dependency of `framebind-gallery-android` that day):** the lab property gains `open=s6`. The host parses it into `framebind_android::LabScreen` (`#[non_exhaustive]`, four cases: `SmallChangeAtRest` for `open=s6`, `CardFeed` for `open=s2` added the same day, and `StackedSheets` for `open=s3` and `Transition` for `open=s7` added on 2026-11-30) and, in an app that allows the lab override and registered `AppConfig::with_lab_root`, builds that root with the screen; any other `open=` value, a repeated key, or a valid `open` value in an app without a lab root is ignored and counted (`warning=RendererProp count=<n>`, no text). The gallery's lab root maps `SmallChangeAtRest` to `framebind_gallery::gallery_on_small_change_at_rest` (S6's resting frame on the whole surface, as the Lab page shows it), `CardFeed` to `gallery_on_card_feed`, and an unknown case to `gallery()`. `scripts/battery-ab.sh run … --workload rest` appends `open=s6` to each gallery arm, sends no input, raises the screen timeout for the run and restores it on every exit, caps the last wait at the arm's end, and stops the run when an input-free UI dump before the first charge reading shows the Home or Lab page. Why: stage 3 saves energy where little changes, and S6 at rest is that workload; with the cable out nothing can tap through the Lab page. Rejected: a new `Env` field (a lab concept in every app), the renderer config carrying a screen (a non-renderer key in a renderer type, and the gallery does not depend on the render crate), an intent extra (a second lab channel and a JNI change). Checked on the Poco: `open=s6` starts on S6, Back opens the Lab page, `open=s7` is counted (on 2026-11-29; it has been a valid value since 2026-11-30), and the screen timeout setting takes effect. The key also takes `open=s2` for the card-feed workload of a fling battery A/B: `LabScreen::CardFeed`, and `framebind_gallery::gallery_on_card_feed` (the gallery on S2's feed at its top, which a drag or a fling scrolls), a case and a function the maintainer approved by name on 2026-11-29. On 2026-11-30 the maintainer approved two more by name, for benchmark workloads that need input: `open=s3` is `LabScreen::StackedSheets` and `framebind_gallery::gallery_on_stacked_sheets` (S3's frame "sheet", interactive: the sheet's "Done" opens the dialog and the dialog's "Close" closes it), and `open=s7` is `LabScreen::Transition` and `framebind_gallery::gallery_on_transition` (S7's frame "feed", interactive: each card's "Open" pushes the text page and the system back pops it). Only these two starts have working buttons: the scene builders the Lab page and the scene-set tests use keep their buttons without handlers, so the golden lines are unchanged. **The gallery's starts are one enum (2026-12-20, the plan `2026-12-20-merging-copies`, task G6):** the `framebind_gallery::gallery_on_*` functions named above (and their `_with_looks` twins) are replaced by `framebind_gallery::LabStart`, one case for each lab screen the gallery starts on, with `LabStart::root()` and `LabStart::root_with_looks(..)`. The gallery may not name the host's `LabScreen` (rule 22), so `framebind-gallery-android` and `framebind-gallery-desktop` each map it to a `LabStart` in one `match`; an unknown case still gets the plain gallery. Why: the two app crates had copied the mapping, and the desktop copy had lost the Images screen.
- **The production rule is an allow-list (the maintainer, 2026-11-29):** partial redraw, once it is the default, runs only on the devices an allow-list names, keyed on GPU name, driver version, device model and Android SDK level, which the host reads and never logs. An entry is added only for a device whose lab byte check (`retain=1`) and look check (`retain=look`) both passed. Every other device keeps full redraw, which is today's behaviour. An outside developer adds a device by a pull request that carries the `retention` line and the look result. The first entry is the Poco X8 Pro (Mali-G720, driver `0xc401000`, Android 16). The options were (a) this allow-list, (b) a self-check at each swapchain creation and (c) on everywhere. Why (a): it is the one option with no readback of the app's screen in release builds and no device the lab has not verified, so nothing that holds pixels is added to the release path (pillar 1), and the gain on a listed device is the measured one. Rejected: (b) puts `TRANSFER_SRC` usage on every swapchain image (on Mali this can turn off frame-buffer compression, a cost on every frame), adds a readback and a few frames at each start, new `unsafe` code in the release path and a copy of the screen in CPU memory that must be wiped, and sees bytes, not the compositor's look; (c) shows stale or black areas on any driver that drops a swapchain image's pixels between presents. Cost: a device is off until a lab result adds it, and the host does one lookup at start. The default itself (the plan's task 10) still waits for the whole-frame fix below, gate D read again and gate E.
- **The whole-frame cost (the maintainer, 2026-11-29):** on frames that change whole (the List's flings, the transition's frames) partial redraw saves no GPU time and costs the render thread 160 to 430 µs a frame (the hash of the packed instances and the region work), so gate D fails on whole-damage frames ([2026-11-29 checks](../benchmarks/results/android/2026-11-29-poco-stage3-checks.md): the render thread's time on S1's flings +312 µs, +68%, and on S7's frames +428 µs, +76%; `measure.sh debug` on the List +160 µs, +52%). Option A is chosen and built on the host (2026-11-29): the tracker stops hashing during runs of whole-damage frames, with a probe that resumes it and an exponential back-off. The state (`damage/skip.rs`): after `MIN_WHOLE_FRAMES_TO_SKIP` (2) compared frames in a row that are full damage, the next `MIN_SKIPPED_FRAMES` (4) frames are not hashed; each is packed as with the stage off (a plain frame kind by kind; the sequenced and split packers give the walk no instance work), is full damage for every image, and so is the frame after the run. After a run, frames are hashed until one is compared (the probe: at least two); a probe frame that is whole again doubles the next run, up to `MAX_SKIPPED_FRAMES` (32), and one with small damage ends the skipping, so partial redraw goes on. Only compared frames count toward the streak: the first frame after a run, an atlas upload or a colour change says nothing about content and neither counts nor breaks it; a frame with small damage resets it. The state resets on a new swapchain, a purge, a failed frame, a new surface size, and when a frame starts 50 ms or more (`MIN_IDLE_GAP_NS`, `vulkan/partial.rs`) after the frame before it, since a run counts frames and not time. Resume bound: with frames coming without a rest, a small change after a fling waits at most for the rest of a run (32 frames) and the probe (2); after a rest of 50 ms or more it waits for nothing. Host numbers on a 1,525-instance whole-damage list: the stage's cost fell from +82 µs to +3.8 µs a frame on average (an unhashed frame costs what the stage off costs; the 2 of every 34 hashed frames cost about 70 µs); on the Poco (2026-11-29, `d686f28b`, [results](../benchmarks/results/android/2026-11-29-poco-stage3-option-a.md)) the render thread's extra cost on S1's flings falls from 312 to 13.5 µs a frame and `measure.sh debug` reads +36 µs (+7.3%), inside gate D's bound; S7's transition frames keep 97 µs; "Run S6 × 30" after flings keeps −97.6% of the GPU time; `identity=partial` 0 failing in both themes.
- **The depth-frame cost of stage 2's default (recorded 2026-11-30):** stage 2 (the opaque path) is the Default state since 2026-11-30 ([D-RENDER-18](#d-render-18)), so on a device with a lazily allocated memory type and D16 every app frame is a depth frame, and `FrameLayout::pass_plan` makes a depth frame a full redraw (`PassPlan::Clear`; the region pass has no depth attachment). Under the default `partial=1` therefore redraws the whole surface every frame while the packer still hashes the damage: the gates and the open reads of stage 3 run with `opaque=0` or `depth=0` (runs frames keep their region) until this is fixed. `identity=partial` no longer checks a depth frame: a depth frame is already a full redraw, so the comparison would pass whatever partial redraw did; the check skips it and counts one `IdentityUnavailable`. The fix, chosen by the maintainer on 2026-11-30 and not built yet: a frame that redraws only a region draws without depth, in runs (a second region pass with colour LOAD and depth CLEAR over the render area stays rejected, D-RENDER-19).
- **Limit of the damage hash (stated on purpose):** the hash detects a change and protects nothing. Two different instances can share a 64-bit hash; if one does at a position that did not change otherwise, the frame shows the old pixels there until the next change at that position.
- **Why:** A missed retention failure shows stale pixels on screen, in the worst case what the screen showed before (design 4.5, "Wiping"). Whether a Vulkan swapchain image keeps its content on Android is not confirmed; the check answers it with numbers and one look, and nothing that holds pixels outlives the draw (design 10.4, rule 7). It reuses the purge's present loop, the lab's barrier function, the readback's host buffer, the `after_failed_wait` and stranding rules and the crate's `wipe` (rule 20).
- **Rejected:** Acquiring images until the marker's index returns without presenting them (an app may hold only `imageCount - minImageCount` images, so it can block or fail); submitting the copy separately (the acquire semaphore is binary, so the frame's own submit could not wait on it); copying from `UNDEFINED` (the contents become undefined); a second image or host buffer for the marker (more pixels held across frames, and a wipe path for each); logging a pixel, a hash or a position; capturing the screen for the look check (needs the compositor and adds its own rounding); a check that waits for the app's own frames (an app at rest sends none). For damage: a per-kind index (a layer split that swaps a quad and a glyph changes no array); storing hashes only (the old position of a moved instance is lost, so only the new one is damaged); keeping the old frame's scene to recompute old extents (more memory held, and the backend does not keep the previous frame's scene for this).
- **Cost:** A check pauses the render thread for about nine frames at the display's rate, once for each swapchain, in the lab only. The byte check makes one surface-sized buffer (13,978,432 bytes on the Poco) for one draw, and the swapchain is made again once at start. The code is compiled into every build (about 1,300 lines with docs and tests). With no key a production build runs the same Vulkan calls as before, and the frame path carries a few `Option` tests (`retention_begin_frame`, `retention_clear_for`, `retention_submitted`, `retention_presented`, `retention_frame_kind` twice in `record`, the kind and `hold_pass` lookups in `begin_frame_commands`, and `run_retention_check` after a draw or a redraw); the swapchain is made with the same usage. `retain=look` builds one render pass. A frame of the check that is not the app's own skips the replay and readback passes of the lab. An error from a frame of the check is returned in place of the app frame's `Ok`. Damage: 256 KiB of fixed arrays and one hash of at most 97 bytes for each instance for each frame the stage is on (not measured); a caret or any instance pushed in the middle of the draw order only while it shows makes the frame full damage.
- **Status:** In force (2026-11-25) for the check. The Poco's `kept=` and `usage=` lines at the swapchain's image count, after a rotation and after a return from the background, and the one look, are the final phone round's (sitting 1, R2). Built on the host (2026-11-25 and 2026-11-26): damage from instances (task 2), the frame sequences on the reference (task 3), hashing while packing (task 4) and the region pass with the per-image history (task 5), incremental present (task 6), the stage with its keys and `identity=partial` (task 7) and the S6 sequence on the lab page (task 8); the retention check, the region pass, the stage, `identity=partial` and the S6 sequence ran on the Poco in the final round (2026-11-26 to 27: the byte check `kept=1` and the look check held; `identity=partial` 0 failing in both themes; "Run S6 × 30" 97.8% less GPU time with the stage on). Incremental present ran on the Poco on 2026-11-30 with the lab key `present=1` ([results](../benchmarks/results/android/2026-11-30-poco-present-region.md)): the compositor first received the rows mirrored top to bottom, and with each rectangle's y measured from the image's bottom edge on Android (`af40d521`) it receives the spinner's own rows. It stays a lab key, off in every other config. The production rule (task 10) is decided on 2026-11-29 (the allow-list, above) and not built; gate D passes with option A on the Poco (2026-11-29, `d686f28b`). **Paused in the Lab state (the maintainer, 2026-11-30):** the GPU part of the renderer efficiency work is wrapped up and the work moves to CPU efficiency (the Pixel 8 reading of gate E, in [D-RENDER-18](#d-render-18), puts the GPU under 2% of the app parts). Stage 3 stays built and off by default (the lab key `partial=1` only); nothing more of it is built now. What stays recorded: option A (no damage hash during runs of whole frames) is built and gate D passes with it on the Poco (2026-11-29); the production rule is decided (the allow-list, 2026-11-29) and not built (stage 3 task 10); the fix for devices with depth is chosen (option 1: a frame that redraws only a region draws without depth, in runs; 2026-11-30) and not built; incremental present (`present=1`) ran on the Poco with the bottom-left fix (2026-11-30). Resuming needs the depth-device fix, then the reads that wait for it (gate D again, "Run S6 × 30", the fling-then-S6 resume, gate E and the allow-list's first run), the allow-list and the default (task 10) with the maintainer's word, and the closing docs and the whole-stage review (tasks 12 and 13).
- **Detail:** `crates/framebind-render/src/vulkan/lab/retention.rs`, `retention/sequence.rs`, `retention/tests.rs`, `vulkan/swapchain.rs`, `vulkan/select.rs`, `vulkan/pipelines.rs`, `vulkan/frame.rs`, `vulkan/mod.rs`, `renderer_config.rs`; `crates/framebind-android/src/lab_property.rs`, `render_thread.rs`; `docs/architecture.md` §7 and §14; `docs/reference/framebind-render.md` ("Retention check (lab)"); design §4.5 and §10.4; `crates/framebind-render/src/damage.rs`, `damage/skip.rs`, `damage/tests.rs`; `docs/architecture.md` §14 (five rows); `crates/framebind-render/src/vulkan/partial.rs`, `partial/tests.rs`, `vulkan/flow.rs`, `vulkan/purge.rs` (the region pass and the history, task 5); `crates/framebind-gallery/src/lab/sequence.rs`, `src/tests/lab_page/sequence.rs` (the S6 sequence, task 8).

<a id="d-render-22"></a>
### D-RENDER-22: The scene darkens each primitive's colour when it converts it to an instance

- **Date:** 2026-12-04 (the maintainer's decisions, design §14); built on 2026-12-05. The id was a label in the design and the plan; `docs/decisions.md` had no D-RENDER-21 and no D-RENDER-22 heading when it was recorded.
- **Decision:** `Scene::set_darken(f32)` sets the darken that every primitive pushed after it is stored with, until the next call or `clear`. The scene takes it in steps of 1/255 (`round(darken × 255)`, a `u8`; NaN and values below 0 are 0, values above 1 are 1), its default is 0, and `Clipped<T>` keeps the byte with each primitive. The one place that applies it is `instance_color` in `instances.rs`: the fill and border of a quad, the colour of a shadow, a line (before its thin-width scale) and a glyph have their premultiplied linear red, green and blue multiplied by `1 - byte / 255` (`darken_factor`, exactly 1.0 at byte 0), and their alpha is left as it is.
  - **Colour glyphs** have no colour field, so their instance carries the factor: `ColorGlyphInstance::color_factor`, a crate-private `f32` at byte 56 in place of the first padding word (the struct stays 64 bytes), the fifth vertex attribute (location 4) of `COLOR_GLYPH_LAYOUT`. The depth variant's paint-order number `sequence` (byte 52) moves from location 4 to location 5, and `COLOR_GLYPH_DEPTH_LAYOUT` lists it last. The four colour-glyph shaders (`color_glyph`, `color_glyph_position`, `color_glyph_clamped` and `color_glyph_depth`, which composes the clamped one) return `vec4(texel.rgb * texel.a * color_factor, texel.a) * opacity`, a multiply in linear light after the atlas's sRGB decode. Three SPIR-V pins are re-pinned (`color_glyph`, `color_glyph_position`, `color_glyph_clamped`, the opt-out sets of stages 0b and 1 included); the quad, shadow, line, glyph and opaque pins are unchanged.
  - **The clear colour:** `push_quad` drops a clear-coloured quad only at darken 0 ([D-RENDER-12](#d-render-12)).
  - **Stage 2 and the cost model** read the darkened instance and its untouched alpha, so a darkened opaque quad stays opaque: it is cut into a flat interior (drawn with the darkened fill) and strips as before. Stage 3 hashes instance bytes, so a changed darken is damage.
  - At darken 0 every instance's bytes are as before, except that a colour glyph's bytes 56 to 59 hold 1.0 where they held zero.
- **Why:** Today's navigator dims the page below with a blended black quad over it, and the Test Lab Pixel 8 read the gallery's transition at 1.36 times the Compose twin's GPU energy per presented frame with it and 1.02 without it ([the two runs](../benchmarks/results/android/2026-12-04-pixel8-probe9-transition.md), [no dim](../benchmarks/results/android/2026-12-04-pixel8-probe9-no-dim.md)). Black at alpha `a` over a colour `c` is `c × (1 - a)` in the linear premultiplied space the renderer blends in, so scaling each colour as it is converted draws the same pixels with no blended layer. Converting in one function covers every paint path (boxes, text, icons, lines, an editor, a canvas) with no change to any of them. The byte has default 0, so `Scene::default()`, which `App::frame` uses for a fresh scene, darkens nothing (a stored `f32` factor would default to 0.0 and paint everything black). The 1/255 steps give the same factor as the blend unit gives a black quad of that alpha byte, so flat pixels are equal bit for bit.
- **Rejected:** Leaving the blended dim (an open defect under rule 17); dropping the dim (the maintainer chose twin parity); a "multiply" primitive with its own blend factors (still a full-area blended pass); clipping the dim to the part that shows (depth already rejects the covered part); rounding each colour to an `Rgba` in the paint walk (a change at every call site that makes a colour, a breaking field on `ColorGlyph` and a new argument on `TextPainter::draw_layout_scaled`, and up to 2 levels from the blended form on 29% of the pixels where translucent layers stack in the scratch model); a darken attribute in every instance kind (vertex formats and shaders of every set for a value the CPU folds into colours that are already `f32`); drawing the page into an offscreen image and showing it darkened (10.4 MB at 1,080 by 2,400 and an image primitive that does not exist, [D-RENDER-11](#d-render-11)).
- **Cost:** One byte of field in each stored primitive. One more public name in `framebind-render`, `Scene::set_darken`, since `framebind-core` calls it (rule 39). The colour-glyph vertex layout, its depth variant's input location and three SPIR-V pins change. The result equals a black layer over the element's box only under the conditions of [D-API-21](#d-api-21); at a pixel where a translucent edge or shadow lands the two round at different points and differ by up to one level for each translucent layer on that pixel. The darkened page background is kept where the clear colour dropped it, so it is drawn as a flat opaque box: the cost model prices a kept interior whole, also under a nearer interior (its mean modelled push is 131.48 µs against 130.17 µs before), and prices it 81.84 µs against 110.77 µs when the hidden part of each interior counts as hidden (plan task 6). The `scene-set.txt` lines of S7's four dimmed frames moved (16 `image`, 8 `cost` and 32 `modelled` lines), and no other line.
- **Status:** In force. Built in `3e18ce5b` (the scene, the colour-glyph shaders and layouts, the reference replica), `3c69fae0` (the gate) and `26bb1b18` (the navigator and the goldens), with the model numbers in `6339cd09` and the device proof in `ab2f1046`. On the reference renderer the gate (`dim_gate.rs`) holds S7's four dimmed frames to a largest channel difference of 1 against the blended form in 48 comparisons (2 allowed), with every sampled flat point equal bit for bit. On the Test Lab Pixel 8 the transition reads 0.735 mJ per presented frame against the Compose twin's 0.720 (1.02, level), from 1.36 ([results](../benchmarks/results/android/2026-12-05-pixel8-probe9-dim.md)). Not run: the look of a push and a pop beside the twin on the Poco, and an emoji on a darkened page on a device.
- **Detail:** `crates/framebind-render/src/scene.rs` (`Scene::set_darken`, `darken_byte`, `darken_factor`, `Clipped::darken`, `push_quad`), `instances.rs` (`instance_color`, `ColorGlyphInstance::color_factor`), `shaders/color_glyph*.wgsl`, `vulkan/pipelines.rs` and `pipelines/pass_b.rs` (the layouts), `testing/reference/shaders.rs`; tests `scene/tests/darken.rs`, `testing/reference/tests/darken.rs`, `tests/shader_layout.rs`; `crates/framebind-gallery/src/tests/scene_set/dim_gate.rs`; the design §3, §4.3 and §7; the plan; [`reference/framebind-render.md`](reference/framebind-render.md).

<a id="d-render-23"></a>
### D-RENDER-23: The Metal backend's first slice: the position-coordinate set, drawn off-screen on the Mac

- **Date:** 2026-12-05 (the maintainer chose the slice, approved the five changes of design §7 and the rule 17 exception below); the design was approved on 2026-12-06 and the bound amended the same day; built on 2026-12-06.
- **Decision:** A private module `metal` in `framebind-render` (`src/metal.rs`, `src/metal/`, compiled only for `cfg(target_vendor = "apple")`) draws the five shaders of the position-coordinate set (shadow, quad, line, glyph, colour glyph) off-screen on the Mac's GPU, from the same WGSL as Vulkan. `build.rs` translates the WGSL to MSL with naga's `msl-out` when `CARGO_CFG_TARGET_VENDOR` is `apple`, and Metal compiles the text when a device opens (MSL 2.4, `MTLMathMode::Safe`). No public name is added. Only tests draw with it: there is no `Backend` implementation, layer, window or host in the module. The choices of design §4.2:
  - **Clip space.** The MSL uses its own `to_clip` with the clip y negated, composed in `build.rs` as a text step on a copy of `common.wgsl`; the step asserts that the exact Vulkan `to_clip` text occurs once. `common.wgsl` and every SPIR-V word stay. A viewport with a negative height is accepted by Metal under the debug layer but flips the image, so it is not used.
  - **The scene set.** The gallery's scenes S1 to S9 are drawn on Metal in a later slice, when a narrow public test entry point is named with the maintainer.
  - **The instance layouts.** One table: Metal maps the existing `*_LAYOUT` tables (`vk::Format` to `MTLVertexFormat`). The neutral table comes with the neutral move (design §8 item 9).
  - **No device.** A device test fails with `Unsupported("metal")` in its message when there is no Metal device. Only `FRAMEBIND_METAL_TESTS=skip`, that exact value, makes it print one line and return. `cargo test --workspace` on a Mac therefore needs the device unless a run opts out. A run with no opt-out on 2026-12-06: 63 passed, 0 failed, 3 ignored.
  - **The wait.** One `MTLSharedEvent` signals each frame; the CPU waits at most `WAIT_TIMEOUT_MS` (1 s, the twin of `vulkan::WAIT_TIMEOUT_NS`). A timeout skips the frame with `FenceTimeout` and keeps its uploads.
  - **Samplers.** Two `MTLSamplerState` objects at sampler slots 0 (nearest) and 1 (linear), the twins of Vulkan's two samplers.
  - **No offline compile.** The Metal Toolchain component is not installed, so no `.metallib` is built.
  - **The five changes of design §7.** `objc2` 0.6.5, `objc2-foundation` 0.3.2 and `objc2-metal` 0.3.2, exact pins, default features off, under the Apple target table of `framebind-render`; naga's `msl-out` on the build dependency; the `build.rs` step; the visibility edits in `vulkan/` (`pub(crate)` items and gated re-exports, including `RenderPassUse`); `scripts/check-target-deps.sh`.
  - **Staging.** Branch A of design §9 item 1: `vulkan/staging.rs`'s `Staging` is generic over a `StagingBuffer` trait (Vulkan's tests are unchanged), and `metal/staging.rs` mirrors `ensure_staging`'s two-line size rule in `ensure_shared`, naming its twin. The merge comes with the neutral move.
  - **Errors.** `Unsupported("metal")` for no device; `Device(code)` from an `NSError` code, never its text; three crate-private codes outside every `VkResult`: `METAL_ALLOCATION_FAILED` (`i32::MIN`: a buffer, texture, queue, event, sampler, command buffer, encoder or function Metal does not make, and a surface side of 0 or above `MAX_TEXTURE_SIDE_PX`), `METAL_WAIT_TIMED_OUT` (`i32::MIN + 1`: the readback's wait ended before the frame) and `METAL_COMMAND_FAILED` (`i32::MIN + 2`: a command buffer in the error status with no `NSError`). `read_image` with no unread frame (none committed, the last one read already, or a later frame skipped) is `Unsupported("metal no unread frame")`. After an error from a slot's wait or from encoding, `MetalLoop` returns the same error for every later frame and calls nothing.
  - **The drop.** Only `Drop` releases the renderer, inside an autorelease pool. It waits (bounded) on every slot that keeps a command buffer. If the GPU is idle, it clears the target texture and both atlas textures with render passes in one command buffer (when a frame was committed), then drops the buffers, which wipes them, and the textures. When the idle wait fails, it leaks the buffers and all the textures unwiped. When the GPU is idle but the clear does not end, it drops (wipes) the buffers and leaks the textures. A resized atlas texture becomes current only after its command buffer is committed.
  - **MSL 2.4**, within D-IOS-02's iOS 16, with strict math: `mathMode = Safe` from macOS 15 and iOS 18 (`objc2::available!`), the deprecated `fastMathEnabled = false` below. The older branch is compiled and has not run on this Mac, whose macOS is newer.
  - **The Metal bound** (the maintainer, 2026-12-06, after the measurement of design §5.7 step 1). Metal's image is compared with the CPU reference: no pixel differs by more than `MAX_METAL_CHANNEL_DELTA` = 4 levels in any channel, and any number of pixels may differ by 1 to 4 levels. `MAX_METAL_CHANNEL_DELTA` is a constant of the tests (`src/metal/tests.rs`), not a runtime limit. Two classes of scene are left out, each tied to a row of the table in `testing/reference.rs`: a scene with a NaN or infinite value in any instance (the new row "Non-finite values", not claimed equal), and a scene with a quad, shadow or glyph whose drawn edge lies within 1/256 px of a pixel-centre line (the "Coverage" row; the check does not cover lines: the per-kind line tests keep every edge 1/8 px or more from a centre line, and the fuzzed scenes hold lines at arbitrary coordinates that no edge check guards; they are compared, and pass). The measurement drew 10,000 seeds per darkening. The device bound of D-RENDER-15 (6 differing pixels of the fuzzer's 4,096) failed for 1,458 of 3,719 plain scenes without darkening, nearly all by one level: the GPU's blend and sRGB-encode rounding, and a translucent clear one level low when the pass holds a draw. That bound's pixel count was set from one GPU against itself on 3.5 million pixels, so it does not carry over to a GPU against the CPU on 4,096. Every difference above 4 levels came from the two left-out classes; with them left out the bound held on every remaining scene (5,817 without darkening, 5,799 with `Darkening::Mixed`). `opaque_colours_match_the_reference_exactly` holds that three cases match byte for byte, for all 256 greys and for 4,096 mid-tones: an opaque clear alone, an opaque clear with a draw that covers no pixel, and a whole-pixel opaque quad drawn over one fixed clear, so a uniform bias of one level is caught. The default run draws 2,000 seeds per darkening (without darkening 1,211 compared and 789 left out; with `Mixed` 1,209 and 791); the 10,000-seed measurements are ignored tests run by hand.
  - **The heap test runs in release only** (the maintainer, 2026-12-06). `a_steady_frame_allocates_nothing` counts the Rust heap operations of the calling thread on the fourth draw of an unchanged scene (the first draw carries the uploads) and expects 0. objc2's debug-build message checks allocate on every Metal call with a struct argument (`setClearColor` 4, `setViewport` 5 operations), so a debug build counts 39 and a release build 0. The test is `#[ignore]`d in debug with that reason, and "Verify a change" step 3a of `AGENTS.md` runs it with `--release` on a Mac. Metal's own objects come from the Objective-C runtime and are outside the count.
  - **Rule 17 exception.** The maintainer approved on 2026-12-05 that this slice has no native twin and no benchmark: it has no app, window or screen to compare against SwiftUI. It is proven against the CPU reference only. The SwiftUI twin and its recorded comparison are owed by the iOS host slice (design §8 item 9).
- **Why:** iOS starts now ([D-IOS-01](#d-ios-01)). The shaders, slots, coordinates, uploads and the comparison are the hard part of a Metal backend, and the position set is stable Android code, so this slice proves them first, headless, with nothing to wait for.
- **Rejected:** A flipped viewport (it flips the image, checked under the debug layer) and a shader change in `common.wgsl` or naga's SPIR-V flip (every SPIR-V word moves, which constraint 1 of the design refuses); a text replace in naga's MSL output (it depends on generated names); a Metal copy of the layout table (rule 20); the neutral table now; a silent skip without a device (a broken suite would hide); `addCompletedHandler` with `block2` (one more crate and a block per frame) and `waitUntilCompleted` (no timeout, D-RENDER-07); naga's inline samplers; the device bound for Metal against the reference (it fails half the scenes); a looser pixel count, or leaving out translucent clears (the maintainer chose the 4-level rule with the two classes above); the heap test in debug with a changed profile or objc2's checks off (build configuration, rule 4).
- **Cost:** `framebind-render` gains three Apple-only crates and a build step (no Android build changes: the NDK build writes the same files and holds the same code). Metal reads `vk::Format` and the `vulkan/` neutral pieces through `pub(crate)` items until the neutral move, so `ash` cannot leave an iOS build until the neutral move. `mathMode` needs macOS 15 and iOS 18; the fallback for iOS 16 and 17 (`fastMathEnabled`, deprecated in the SDK) is built and has not run on a device. Metal's own completion thread autoreleases objects outside any autorelease pool, which this code cannot wrap: the metal tests print 3,721 "autoreleased with no pool" lines under `OBJC_DEBUG_MISSING_POOLS=YES` (6,631 before the pools were added). The error paths no test reaches without a failing command buffer are `METAL_WAIT_TIMED_OUT` and `METAL_COMMAND_FAILED`; the drop's branch for an idle GPU whose texture clear failed is tested only through a seam. A new texture's clear has no failing test, because Metal returned zeros.
- **Status:** In force. Built in `9e8302ab`, `d2a84f72`, `3c91be9c` and `804c4314`, with the final review's fix wave in `a86c8aa7` and the docs of the plan's task 8. On the Apple M4 every test of design §5.7 passes (77 passed, 3 ignored in the debug run; the whole "Verify a change" passed on the final code on 2026-12-06), and the debug layer (`MTL_DEBUG_LAYER=1`) prints its banner "Metal API Validation Enabled" and no validation message. Not built: a `Backend` implementation, a `CAMetalLayer`, a host, the clamped set, the opaque path, partial redraw, a `.metallib` (design §8).
- **Detail:** the design; the plan ("Execution notes"); `crates/framebind-render/src/metal.rs` and `src/metal/`, `shaders/msl.rs`, `shaders/slots.rs`, `build.rs`; `scripts/check-target-deps.sh`; [`reference/framebind-render.md`](reference/framebind-render.md) ("Metal backend"); [`guides/testing.md`](guides/testing.md) (section 16).
- **Changed 2026-12-07 ([D-RENDER-24](#d-render-24)):** "No public name is added" holds for this slice. The scene-set slice adds the public test handle `testing::metal::Renderer`, and the skip rule (`SKIP_VARIABLE`, `skips_metal`, `skip_missing_device`) moved from `src/metal/tests.rs` to `src/metal.rs`.
- **Changed 2026-12-07 ([D-RENDER-24](#d-render-24)):** "The scene set" above is D-RENDER-24's: the gallery's scenes S1 to S9 and its calibration scenes are drawn on Metal and held to the bound with no exclusion. The two classes of scene left out in the bound above belong to the first slice's own scenes (its per-kind and fuzzed tests).
- **Changed 2026-12-07 (task 4 of the Metal window plan):** the neutral move is done and the cost line above is met: Metal reaches no `vulkan/` item. The layout tables hold `VertexFormat` (`F32x4`, `F32`, `U16x4`, `U32`, in `src/vertex_format.rs`); `vk_format` (`vulkan/pipelines.rs`) maps it to `vk::Format` and `metal::layout::vertex_format` to `MTLVertexFormat`, with no `Option` (`Unsupported("metal vertex format")` is gone). The two copies of the staging size rule are one function, `staging::staging_size`, which `ensure_staging` and `ensure_shared` call. `Staging` has no default buffer type. One test, `the_metal_timeout_equals_the_vulkan_timeout`, still reads `vulkan::WAIT_TIMEOUT_NS` and is `cfg(not(target_os = "ios"))`, so it runs on macOS and not on Mac Catalyst. On `target_os = "ios"` the shared code whose only caller is the Vulkan backend (the draw plan's lab and packing parts, the purge, the shader words, the warning log's `flush`, and some constants) carries `expect(dead_code)` on each root item, with the reason "on iOS the Vulkan backend, its only caller, is not built"; a new dead item on iOS warns.
- **Changed 2026-12-07 (task 7 of the Metal window plan, [D-RENDER-25](#d-render-25)):** "A private module" and "No public name is added" no longer hold: `pub mod metal` holds `MetalBackend`, which implements `Backend` and `RenderBackend` and presents to a `CAMetalLayer`; the off-screen `Renderer` stays private and generic over its `Output` (`Renderer<O>`), so the drop in "The drop" above is written once for both outputs. `Pipelines::new` takes the target's pixel format. `RenderError::Device` prints `device error <code>`, not `vulkan error <code>`. Of task 4's `expect(dead_code)` marks, the two on `WARN_STAGE_NEEDS` and `WarningLog::flush` are gone because `MetalBackend` calls them; the compiler named no other unmet one.

<a id="d-render-24"></a>
### D-RENDER-24: The scene set on Metal, and the public test handle `testing::metal`

- **Date:** 2026-12-07 (design `2026-12-06-metal-scene-set-design.md`, approved by the maintainer on 2026-12-06; the handle, the harness, the measurement and the bound tests built on 2026-12-07; the maintainer chose the rule on 2026-12-07 from the measurement).
- **Decision:** `framebind_render::testing::metal` is public on Apple targets (`#[cfg(target_vendor = "apple")]`, no Cargo feature) and holds three names: `Renderer`, `Renderer::new(surface) -> Result<Option<Renderer>, RenderError>` and `Renderer::draw(&mut self, &Scene, Vec<TextureUpload>, Rgba) -> Result<Image, RenderError>`. It wraps the private `crate::metal::Renderer` (one private field), has no `Debug`, and adds no `unsafe`. Visibility widens in two places: under `cfg(test)` the `metal::tests` module, `with_short_waits`, the `slots` module, `stall_slot` and `unstall_slot` become `pub(crate)`; and `SKIP_VARIABLE` and `skip_missing_device` are `pub(crate)` in `metal.rs` (`skips_metal` stays private there). The public-API list gains exactly four lines. The gallery's tests, in another crate, draw the scene set with it. The choices of the design:
  - **No feature (choice 1, the maintainer, 2026-12-06).** A test-only Cargo feature is rejected for the reasons of [D-API-18](#d-api-18), [D-TEST-11](#d-test-11), [D-TEST-12](#d-test-12) and [D-TEST-13](#d-test-13), and for two findings of the design: the public-API test reads source text and lists a feature-gated `pub` item anyway, and the workspace checks unify the feature on while `-p framebind-render`, `cargo doc` and step 4a build without it, so every crate on render builds twice and no step lints or documents the gated code. Public in `testing`, as `testing::reference` is, gives one build that every check on a Mac covers.
  - **The skip rule inside `new` (choice 2).** `new` returns `Ok(None)` when there is no Metal device and `FRAMEBIND_METAL_TESTS` is exactly `skip`, after the one line slice 1 prints; with no device and any other value it is `Err(Unsupported("metal"))`; every other error is an error. The rule moved from `src/metal/tests.rs` to `src/metal.rs` (open point 1 of the design) as `SKIP_VARIABLE`, `skips_metal` and `skip_missing_device` (`SKIP_VARIABLE` and `skip_missing_device` are `pub(crate)`, `skips_metal` is private to `metal` and its test module), so it and its printed line exist once (rule 20); slice 1's `device_or_skip` is `skip_missing_device` with a panic on the error. This is a change, not a pure move: `skip_missing_device` is new. The counting, the 1/256 px test and the shadow's drawn quad (bounds grown by 3 × blur) stay in the gallery's tests, with a doc comment naming the twin `shadow_vs_main`; the gallery calls the public `scene::shadow_spread`, no copy (2026-12-07).
  - **A skipped frame and a warning are errors (choice 3).** `draw` runs the private draw, then the read, then always takes the warnings, so a warning belongs to its own frame while the caller drops the renderer after an `Err`. A skipped frame gives the read's `Unsupported("metal no unread frame")`; a frame that noted a warning gives `Unsupported(kind)` for the first one. A warning kind is reported the first time and then at most once per 600 frames on one renderer, so a caller drops the renderer after an `Err`: a tally that came due from earlier suppressed occurrences can be reported about 600 frames later, a second ring overflow inside that window is suppressed, and after a read timeout a later skipped frame can hand back the frame before it.
  - **A pass of its own, one renderer at a time (choices 4 and 5).** The measuring step is a pass of its own in the gallery's `scene_set/metal.rs`, run serially over the 64 jobs; `each_scene_job` and `WAIT_TIMEOUT_MS` do not change. A job's handle lives for its frames and is dropped before the next opens.
  - **Dead-code attribute.** `metal.rs` keeps its `expect(dead_code)`: items such as `committed_frames` stay unused outside tests, so the compiler finds the expectation fulfilled; its reason now names the test handle.
  - **The measurement (task 3, Apple M4, debug build).** The ignored test `metal_spread_by_scene` draws all 172 frames of the 64 jobs (all 16 scenes, S1 to S9 and the seven calibration scenes, at both phone sizes in both themes: 64 jobs) on Metal and the CPU reference: every frame drew with no error, and no frame has a pixel more than 4 levels from the reference, on or off a tied edge. The largest difference is 2 levels on 10 frames, all in the dark theme (S3 dialog, S7 slide frames 3 and 9, S8 settled on the Poco, S9 part way and settled); the light theme is at most 1. Eight frames hold a tied edge (S2 "scrolled" and "scrolled 1 px down" on the Poco in both themes, S8 "settled" on both sizes in both themes), and in each the largest difference outside the mask equals the largest overall. There was no frame to investigate as a defect. The run took 64 s (the reference 23.9 s, Metal 1.8 s, the gallery's counting at opt-level 0 35.1 s, renderer opens 0.2 s); `compare_rgba` over the 172 frames takes 0.93 s. Under `MTL_DEBUG_LAYER=1` the same lines came out and the only validation line was the banner.
  - **The rule (the maintainer, 2026-12-07; option A of design section 5.4).** The measurement found no pixel above 4 levels on any frame, so the rule has no tie mask. The scene set holds the bound of D-RENDER-23: no pixel more than 4 levels from the reference in any channel, any number of pixels at 1 to 4, on every frame, with no exclusion (a tied edge needs no special treatment), and no draw error. Options B to E of design section 5.4 are not chosen as written (B a cap on tie pixels, C slice 1's per-scene rule, D a subset in the default run with the full set by hand, E recorded counts per GPU). The default run takes the split of D, with one phone size in both themes (the Poco, picked for its worst cases) as its subset instead of D's Pixel 6 light frames, and the rule has no tie mask in it. The default run (every `cargo test --workspace` on a Mac) holds one phone size in both themes (the Poco X8 Pro, picked for its worst cases); the full 172 frames are an ignored test run by hand and as step 3b of "Verify a change" when Metal code changes. Choice 4 is settled the same way: the tests keep a pass of their own, and `golden.rs` is unchanged.
  - **The bound constant.** `MAX_METAL_CHANNEL_DELTA` = 4 in the gallery's `scene_set/metal.rs`; it is the twin of the constant in `framebind-render`'s `src/metal/tests.rs`, which is crate-private test code, and the two change together (rule 90). `the_bound_allows_four_levels_not_five` holds the value against a change of one constant.
  - **The tests built.** `poco_frames_stay_within_the_metal_bound` (default run): 32 jobs and 86 frames, 17.3 s in a debug build. `every_frame_stays_within_the_metal_bound` (ignored): 64 jobs and 172 frames, 31.5 s. Both draw each job on a fresh handle, fail with the `RenderError` of a draw that failed, check a frame with `compare_rgba` first (the tie mask and the counts are computed only for a failing frame) and print names and counts per level on a failure, never a pixel. A frame whose scene holds a NaN or infinite value fails as well, as the reference's table does not claim equality there. `a_run_that_draws_too_few_frames_fails` keeps a run that draws nothing from passing. The breaks recorded in the plan's Execution notes (the constant set to 1, `<` for `<=`, a frame count of one per job, the non-finite check removed) each fail the tests named there.
  - **Rule 17.** Slice 1's exception covers this slice: it compares the framework with itself, off-screen, with no host, and its handle is test support. The SwiftUI twin stays owed by the iOS host slice.
- **Why:** slice 1 proved Metal on hand-built scenes and the fuzzer's small scenes; the gallery's real screens bring nearest glyphs, thousands of instances on 3.5 million pixels, atlas growth inside a scene, a full-surface scrim and fractional edges. The gallery's tests are another crate, so they need a public way to draw with Metal.
- **Rejected:** a test-only Cargo feature (above); more public names such as `skip_requested`, `compare` and `Comparison` (rule 39); Metal drawn inside the golden pass (the golden tests would need a device, and `golden/measured.rs` would change); `take_warnings` as a public method (a warning is an `Err` instead).
- **Cost:** the private Metal module is now reachable from a public item, so an Apple app that calls the handle links the renderer; an app that never calls it links none of it, as D-TEST-12 measured for the reference on Android (no Apple app exists to measure it on). The handle's no-device path has no test, because `Gpu::new` has no `cfg(test)` hook; it is a recorded manual break (device test run with the break in place: with `FRAMEBIND_METAL_TESTS=skip` `new` returns `Ok(None)`, without it the device tests fail naming `Unsupported("metal")`).
- **Status:** In force. The handle is built and tested (`draw_returns_the_frame_it_drew`, `a_skipped_frame_is_an_error`, `a_ring_overflow_is_an_error`, `an_unusable_surface_is_refused`), the scene set is measured, and the bound tests above pass on the Apple M4. "Verify a change" step 3b runs the full set when Metal code changes. Not built: the SwiftUI twin (the iOS host slice), a bound for a GPU other than the Apple M4.
- **Detail:** the design; the plan; `crates/framebind-render/src/testing/metal.rs`; [`reference/framebind-render.md`](reference/framebind-render.md) ("Metal backend"); [`guides/testing.md`](guides/testing.md) (section 16).

<a id="d-render-25"></a>
### D-RENDER-25: `MetalBackend`, the Metal renderer for a `CAMetalLayer`

- **Date:** 2026-12-07 (task 7 of the Metal window plan; design section 5.3 and choices 2, 3 and 5, approved by the maintainer on 2026-12-06, with approvals 2, 4 and 7).
- **Decision:** `framebind_render::metal::MetalBackend` (Apple targets only; `pub mod metal` holds it alone) draws into the next drawable of a `CAMetalLayer` and presents it. It implements `Backend` and `RenderBackend` and has two public methods: `pub unsafe fn new(layer: NonNull<c_void>, size, &RendererConfig)` and `pub fn gpu_family(&self) -> u32`.
  - **Who sets the layer's properties (choice 2).** `new` retains the layer (after `isKindOfClass` against `CAMetalLayer`; a null pointer or another object is `SurfaceLost` with nothing retained, and a test holds a weak reference to show it) and sets and reads back `device`, `pixelFormat` = `BGRA8Unorm_sRGB`, `framebufferOnly` = true, `maximumDrawableCount` = `MAX_DRAWABLES` (2), `allowsNextDrawableTimeout` = true and `presentsWithTransaction` = false. A read-back that differs is `Unsupported("metal layer")`. The view sets what it depends on (`contentsScale`, `drawableSize`, `colorspace`, `isOpaque`), on the main thread, and `drawableSize` before `resize`. `objc2-core-foundation` and `objc2-core-graphics` stay out: Rust never reads `drawableSize`, since it compares the drawable's texture size with the wanted size.
  - **The presented count (choice 3).** A frame counts as presented when its command buffer, with `presentDrawable:` encoded, is committed: the twin of Vulkan's count. No `block2`.
  - **The colour format (choice 5).** `Pipelines::new(device, format)` takes the target's format: `RGBA8Unorm_sRGB` off-screen, `BGRA8Unorm_sRGB` for the layer. A scene drawn in BGRA equals the RGBA image with bytes 0 and 2 swapped, byte for byte (`bgra_frame_swaps_red_and_blue`).
  - **One frame.** In one autorelease pool: `MetalLoop` queues the uploads and returns at once for a size with no area (no warning, `stale()` false); it waits for the slot (late: `FenceTimeout`, skipped); `MetalOps::begin` takes the drawable (`nextDrawable` nil after the layer's 1 s timeout: `AcquireTimeout`, skipped, uploads kept, nothing staged); a drawable of another size than the wanted one still draws and presents, and marks the frame stale; the staging, atlas steps, ring and render pass follow as in slice 1, with the viewport and push block at the drawable's own size (as Vulkan uses the swapchain's extent); `presentDrawable:`, the event signal, `commit`. The drawable is let go (`Output::end_frame`) before the pool ends, on every way a frame ends. A skipped frame while the size has an area leaves `stale()` true, as `vulkan/flow.rs`. `redraw` draws the kept scene again, with no uploads, only when `stale()` is true and a scene is kept.
  - **The purge.** `MetalBackend` implements `PurgeOps` and runs the moved `run_purge` (the image count and the committed check are `MetalLoop` helpers, so the fake tests call the same ones): `MAX_DRAWABLES` (0 while the size has no area) is the image count, so a purge presents `min(presents, 1, MAX_PURGE_PRESENTS)` times, or once when 0 are asked, uploads wait and the size has an area; a late drawable ends the presents; the wait is on every slot; the ring and each staging slot's last upload are wiped only after it succeeded; the scenes are wiped whatever the wait did. Metal keeps no damage state, so it has nothing to forget.
  - **Errors.** `MTLCommandBufferError::NotPermitted` (code 7) is `SurfaceLost` and poisons the loop (`slot_ready`; a test pins 7 to the binding's value); any other command buffer error is `Device(code)` or `Device(METAL_COMMAND_FAILED)`. `resize` with a side above `MAX_TEXTURE_SIDE_PX` is `Device(METAL_ALLOCATION_FAILED)` and records nothing. No device is `Unsupported("metal")`.
  - **A stage choice Metal lacks.** The position-coordinates shaders turned off, or the clamped clip, the opaque path or partial redraw turned on, is ignored and counted once per backend as `WARN_STAGE_NEEDS` (`RendererStageNeeds`, the name Vulkan uses for an ignored stage), through `take_warnings`; a stage left at its default asks for nothing. No new warning name.
  - **Threads.** `unsafe impl Send for MetalBackend` with a `// SAFETY:` comment: used from one thread at a time, and off the thread that built it only `nextDrawable`, encoding and the present. It sits on the backend, not on a wrapper of the layer, because the bindings mark no buffer, texture, command buffer or drawable `Send` and the core holds them. Checked on macOS 27.0 with a probe (deleted): a `CAMetalLayer` in no window hands out drawables (7.5 ms for the first), also to another thread; the drawable's texture has the layer's pixel format and the size set by `drawableSize`; a `drawableSize` change made on one thread shows in the next drawable another thread takes. The backend's release of the layer is never the last one: the view owns the layer, and the shell destroys the host before it releases the view. The SDK's `CAMetalLayer.h` has no thread note on `nextDrawable`; a layer in a window is checked by the Catalyst `--check` run. `cargo test` threads are not the main thread (`pthread_main_np()` is 0 on the test thread, also with `--test-threads=1`), and `new` does not check the thread: its `# Safety` states the duty and the export of task 9 asserts it. Its `# Safety` also states that the caller keeps its own strong reference to the layer until the backend is dropped, the duty the `Send` argument rests on.
  - **The drop.** `Renderer<O>` holds the core and the output, and the drop of slice 1 ("The drop" of D-RENDER-23: bounded waits, the texture clear, the wipes, the leaks) runs once for both outputs through the `Output` methods `encode_release`, `leak_textures` and `drops_while_busy`. The layer output has no texture or buffer of its own to clear or leak, and its retained `CAMetalLayer` is dropped in every branch, also when the idle wait fails (`drops_while_busy`: a command buffer that presents a drawable retains it, and the drawable the layer): the off-screen output keeps leaking everything then, as before. `a_busy_drop_does_not_leak_the_layer` counts the drop, because Core Animation keeps a configured layer alive after its last release, so a weak reference cannot show it.
  - **Wipes (rule 8).** The drawables are the layer's memory, and `framebufferOnly` leaves no CPU read or wipe of them. The purge's present overwrites one of them with the kept, masked scene, which the drawable on screen shows. A drawable beyond that, and the pool the system frees with the layer, are not wiped, as Vulkan's swapchain images are not. What macOS keeps of the window's picture outside the app is not checked.
  - **`RenderError::Device`'s text (approval 7).** `Display` prints `device error <code>`, and the doc says "the backend's own error code". Android logs `Debug`, so no log line changes.
  - **The dependency (approval 2).** `objc2-quartz-core` 0.3.2, default features off, features `CALayer`, `CAMetalLayer` and `objc2-metal`, Apple targets only, and `objc2-metal`'s `MTLDrawable`. The lock gained only `objc2-quartz-core`.
- **Why:** the host of the Mac window needs a backend for its layer, and the render thread owns `Box<dyn RenderBackend>`.
- **Rejected:** `block2` and a presented handler (choice 3); `objc2-core-foundation` and `objc2-core-graphics` (choice 2); `unsafe impl Send` on a wrapper of the layer alone (the core needs it too); a second copy of the drop for the layer renderer (rule 20); a `DrawableTimeout` warning name (Vulkan's `AcquireTimeout` serves).
- **Cost:** a late drawable cannot be made in a windowless layer (it hands out a third at once), so `AcquireTimeout` is tested with the fake only. A purge whose wait ends in an error (a command buffer that failed, which is what an iPhone in the background gives) does not wipe the ring and staging itself; the backend's drop does, since a failed buffer counts as ended. `NotPermitted` on an iPhone is not checked.
- **Status:** In force. Built in task 7. The layer in a window is not run: task 10's `--check` run is the first.
- **Detail:** the design section 5.3; the plan ("Execution notes", task 7); `crates/framebind-render/src/metal/backend.rs`, `layer.rs`, `flow.rs`; [`reference/framebind-render.md`](reference/framebind-render.md) ("Metal backend", `MetalBackend`); [`guides/testing.md`](guides/testing.md) (section 16).


<a id="d-render-26"></a>
### D-RENDER-26: `PlatformSurface`, the port through which a host gives the Vulkan backend its window

- **Date:** 2026-12-11 (R-OSS-3 part 1 of the release plan; the desktop hosts' design, reviewed and approved the same day).
- **Decision:** `VulkanBackend::new(surface: &dyn PlatformSurface, size, config)`, a `pub unsafe fn` on every Vulkan target, replaces `VulkanBackend::new_android` and `with_config`. `framebind_render::vulkan::PlatformSurface` is a `pub unsafe trait` a host implements once per window kind:
  - `instance_extensions()`: the platform's surface extensions, answered at run time; the backend adds `VK_KHR_surface` and enables each name once.
  - `region_origin()`: the corner a present region's `y` is read from, `RegionOrigin::TopLeft` unless the surface says otherwise. `RegionOrigin` is public and `#[non_exhaustive]`.
  - `unsafe fn create(entry, instance)`: makes the surface.
  - The backend borrows the surface only while it starts and keeps only its region origin, a parameter of its private constructor, so no backend starts without it.
  - `framebind_render::vulkan` re-exports `ash`, the version whose types the port uses, so a host declares no `ash` of its own.
  - Android's implementation is `AndroidSurface` (`crates/framebind-android/src/vulkan_surface/`). It holds the window as a `NonNull`, so a null window cannot reach the renderer, and answers `VK_KHR_android_surface` and `BottomLeft`. The compile-time `PLATFORM_ORIGIN` and its Poco evidence moved there. Its `unsafe fn new` carries the duty that the window stays alive until every backend made with it is dropped.
- **Why:** R-OSS-3 (no Android code path in `framebind-render`) and the desktop hosts ([D-DESKTOP-04](#d-desktop-04)): Win32, Xlib, XCB and Wayland surfaces implement the same port. One Linux host picks Wayland or X11 at run time, so the extensions are a run-time answer. The seam already existed inside the backend (`Gpu::new` took an extension name and a closure).
- **Rejected:** an enum of every platform's window in `framebind-render` (keeps Android, and every desktop, inside the renderer); `raw-window-handle` with `ash-window` (two new dependencies, with the platform code still under the renderer); raw Vulkan handles in the port instead of `ash` types (every host would rebuild `ash`'s loaders by hand); `ash` declared in `framebind-android`'s manifest (it changes three lock files).
- **Cost:** `ash` is part of `framebind-render`'s public API, so an `ash` upgrade is a breaking change of the crate (`CHANGELOG.md`). The constructor cannot run on a machine without a Vulkan loader, so its pieces are tested (the extension list, the origin a region is read in) and the device run is the whole check. The public-API checker learned to record a `pub unsafe trait` and its `unsafe fn`.
- **Status:** In force. Built 2026-12-11 (commit `8a15312d`). On 2026-12-12 the debug gallery started on the Poco X8 Pro through it (`vulkan=1.3`, Mali-G720), built a new backend after a full stop and return, and drew after it.

<a id="d-render-27"></a>
### D-RENDER-27: Direct3D 11 on Windows, first in order, with hand-written HLSL

- **Date:** 2026-12-12 (the maintainer, answering the host spec's questions 6 to 10; [D-DESKTOP-05](#d-desktop-05) set Vulkan and Direct3D on Windows).
- **Decision:**
  - **The backend.** A Direct3D 11 backend beside Vulkan and Metal, chosen at start in the order Direct3D 11, then Vulkan, then WARP (the software device), until slice W5's measure decides the default. An app preference and the lab key `backend=` choose another.
  - **Shaders.** Hand-written HLSL per primitive (`naga`'s HLSL output needs Shader Model 5.1, which Direct3D 11 lacks), kept equal to the other backends by the scene-set bound test. The FXC bytecode is committed with a hash manifest and a test that fails when a shader changes without new bytecode. FXC runs only on the Windows machine.
  - **Device choice.** The Vulkan device is ranked by type (integrated, discrete, virtual, other, CPU), then by version, so a laptop stays on its power-saving GPU. `lavapipe` is the last resort and is logged as `cpu=1`.
  - **Dependency.** `windows` `=0.62.2` enters `framebind-render` for Windows targets only (rule 3 yes).
- **Why:** Direct3D 11 reaches almost every Windows machine and has WARP everywhere. Zed moved its Windows renderer from Vulkan to Direct3D 11 for reach and memory. Committed bytecode lets the Mac and the CI build Windows code without FXC.
- **Rejected:** Direct3D 12 with `naga`'s HLSL (less reach on old GPUs). Compiling with FXC in `build.rs` (Windows-only builds). Compiling at start with `D3DCompile`. Vulkan first. Discrete first. Refusing a CPU device.
- **Cost:** About fourteen hand-written shader files once E5 and E10 land, and one more per later primitive. A third backend to keep in step. `windows` adds entries to the workspace's and `fuzz/`'s locks.
- **Status:** Decided. Slice W1a builds it on the Windows PC; R1 ranks the Vulkan device.
- **Detail:** the spec section 6; the plan.
- **Detail:** `crates/framebind-render/src/vulkan/surface.rs`, `vulkan/mod.rs`; `crates/framebind-android/src/vulkan_surface/mod.rs`; [`reference/framebind-render.md`](reference/framebind-render.md); [`host-contract.md`](host-contract.md).

---

<a id="d-render-28"></a>
### D-RENDER-28: Glass redraws what lies under it before the main pass, and blurs it with dual Kawase

- **Date:** 2026-12-14 (the maintainer: G6 a, G7 a, G11 a, GP5 a, GP8 a, GP13 b and GP14 a of the glass plan).
- **Decision:** What lies under each glass surface is drawn again off screen before the main pass, on Metal and on Vulkan, and blurred by dual Kawase passes. `Kind::Glass` is in every build, right after `Kind::Shadow`; the `glass` feature turns on the pass. The push block is 48 bytes for every pipeline. The Metal bound of 4 levels ([D-RENDER-24](#d-render-24)) holds for glass too.
- **Why:** The main pass stays one pass with one clear and one store, which a tile-based GPU needs, and no backend reads its own drawable.
- **Rejected:** Splitting the main pass and reading the drawable back; copying a full-size off-screen frame each frame; a separable Gaussian, with about two sigmas of taps a pass.
- **Cost:** The instances under glass are drawn twice in a frame whose backdrop changed. A public kind and a larger push block in every build, breaking before 1.0.
- **Status:** In force. Metal committed in `9f68c5b65`, Vulkan in `c9fc1d47f`. The full-size page, the kept backdrop and its key, and the command buffer of its own were settled while building and in review, not by the maintainer.
- **Detail:** the design section 17 and its note "As built"; [`architecture.md`](architecture.md) section 14.

<a id="d-render-29"></a>
### D-RENDER-29: Glass ends for the session on a GPU that cannot carry it

- **Date:** 2026-12-14 (the maintainer: G8 a, GP6 a and GP11 a of the glass plan).
- **Decision:** On Metal the floor is the GPU family `Apple6` or `Mac2`. When the glass of a frame takes more than 2 ms of GPU time on 30 frames in a row, every surface is its solid fallback until the app ends, and one warning is noted.
- **Why:** Apple draws its own glass on an iPhone with an A13. Ending it for the session keeps the look from changing back and forth.
- **Rejected:** Glass always; a floor of `Apple7`; no floor; a second try after a while.
- **Cost:** An iPad with an A12 draws solid surfaces. A short run of slow frames ends the glass until the app starts again.
- **Status:** In force, committed in `610ca53ef` (Metal) and `c9fc1d47f` (Vulkan). Not the maintainer's, but settled while building and in review: the 30 frames span at least 500 ms with no pause over 100 ms; and on Vulkan there is no floor by name, but a device without the formats, sizes, mip levels or timestamps draws no glass. The 2 ms are provisional.
- **Detail:** `crates/framebind-render/src/glass/session/mod.rs`, `vulkan/glass/support.rs`; [`architecture.md`](architecture.md) section 14.

<a id="d-render-30"></a>
### D-RENDER-30: Linux and Windows decode pictures in Rust, in the app; HEIC is not in 0.1.0

- **Date:** 2026-12-26 (the maintainer).
- **Decision:** An app on Linux and Windows carries one picture decoder in Rust, over `png`, `zune-jpeg` (its safe build), `image-webp` and `gif`: PNG, JPEG, WebP and the first frame of a GIF. A switch leaves it out of an app without pictures. HEIC, HEIF and AVIF answer `Unsupported` there in 0.1.0; HEIC can be added later (roadmap R-CORE-34).
- **Why:** Linux has no decoder that every system has. On Windows the system's own (WIC) can load another company's decoder into the app, and reads WebP only with an extra from the Store. One decoder is tested everywhere.
- **Rejected:** WIC with a list of allowed decoders (per-user registry entries and metadata readers stay open); gdk-pixbuf and glycin (not on every machine); the bundle `image` (larger for the same formats).
- **Cost:** About 0.75 MB in an app, 15 lock entries, and a flaw in a decoder is mended by a release of the app, not by the system. An iPhone's photos do not show on Linux and Windows.
- **Status:** The decoder is built and both hosts install it (2026-12-27); no build puts an app's assets beside its program. The switch is `framebind-desktop`'s feature `pictures`, on by default. It closes the experiment of [D-RENDER-11](#d-render-11) for these two systems.
- **Detail:** design, plan.

## Text and fonts

<a id="d-text-01"></a>
### D-TEXT-01: System fonts, no bundled fonts

- **Date:** 2026-11-09.
- **Decision:** Fonts come from the system (`/system/fonts`, fallback chain from `/system/etc/fonts.xml`); the APK carries no font files.
- **Why:** App size (spec §4.3).
- **Rejected:** Bundled fonts.
- **Cost:** The app depends on each phone's fonts; a phone whose emoji font is COLRv1-only needed our own COLRv1 renderer (D-TEXT-03).
- **Status:** In force for the first-party app and as the default. Superseded in part by D-TEXT-08 (2026-11-16): other apps may ship their own font as an opt-in.
- **Detail:** Spec §4.3 "Fonts".

<a id="d-text-02"></a>
### D-TEXT-02: Font fallback from `fonts.xml` with script hints

- **Date:** 2026-11-11.
- **Decision:** Fallback is read from `fonts.xml` with script hints (CJK, emoji, `und-<Script>`), so a first CJK character or emoji reads one file. Locale tags prefer zh-Hant for TW, HK and MO. Coverage uses a bounded bitset.
- **Why:** Reason not recorded beyond "a first CJK character or emoji reads one file".
- **Rejected:** Nothing recorded.
- **Cost:** No bidi: Arabic is laid out left to right.
- **Status:** In force.
- **Detail:** M2b plan, "Execution notes".

<a id="d-text-03"></a>
### D-TEXT-03: COLRv1 colour emoji rendered by our own code

- **Date:** 2026-11-11.
- **Decision:** COLRv1 emoji are drawn by our own painter on ttf-parser 0.25.1's COLRv1 `Painter` and zeno 0.3.3, once per glyph size, into the colour atlas.
- **Why:** The test phone has only COLRv1 emoji, so every emoji but flags drew as nothing. Both crates were already in the APK.
- **Rejected:** `skrifa`'s COLRv1 painter (a new dependency, needing approval and a size check). That reason did not hold: skrifa was in the APK already, through swash. The font move leaves skrifa out for another reason, that nothing it calls needs it ([D-TEXT-11](#d-text-11)).
- **Cost:** +178 KB on the arm64 library; all 28 W3C blend modes are ours to keep correct.
- **Status:** In force. Since the font move the painter (`colrpaint`, `framebind-text/src/colr/`) draws from read-fonts' paint walk, and paints version 0 layers as well as version 1 graphs.
- **Detail:** `2026-11-11-colrv1-emoji`.

<a id="d-text-04"></a>
### D-TEXT-04: Keep `unicode-linebreak`; no `icu_segmenter` for now

- **Date:** 2026-11-12.
- **Decision:** Keep `unicode-linebreak` 0.1.5 (Unicode 15.0 data) for line breaking.
- **Why:** Small, pure tables, `no_std`, no dependencies, one call site; UAX #14 is stable.
- **Rejected:** `icu_segmenter` 2.x (about 20 new crates, more binary size).
- **Cost:** Characters added after Unicode 15.0 never break between themselves; no LB28a; no dictionary breaking for Thai, Lao, Khmer, Myanmar. Revisit when localisation adds such a script, a bug traces to the old data, or an advisory lands.
- **Status:** In force.
- **Detail:** Backlog, "Licence review of the locked packages", decision on `unicode-linebreak`.

<a id="d-text-05"></a>
### D-TEXT-05: Move from rustybuzz and ttf-parser to harfrust and skrifa, later

- **Date:** 2026-11-12.
- **Decision:** Shaping moves to `harfrust` and font reading to `skrifa` before the framework is open-sourced. Until then `deny.toml` ignores the two "unmaintained" advisories (RUSTSEC-2026-0206, RUSTSEC-2026-0192).
- **Why:** Both crates are flagged unmaintained; neither advisory reports a vulnerability.
- **Rejected:** Migrating now.
- **Cost:** Several items wait for the migration: script itemisation, wiping the rasteriser's scratch, real Bold files, CFF2 variable fonts, a cached shaping face. No other advisory may be ignored.
- **Status:** Built on 2026-12-21, as [D-TEXT-10](#d-text-10) and [D-TEXT-11](#d-text-11) amend it: harfrust and read-fonts, no skrifa. `rustybuzz`, `ttf-parser` and `swash` are out of the tree, and so are the two `deny.toml` ignores. Of the items that waited, real Bold files are not built. On 2026-11-19 the maintainer approved the move to `harfrust` and `skrifa`; as work of its own, with a design first (roadmap R-OSS-4).
- **Detail:** Backlog, "Unmaintained font crates"; `deny.toml`.

<a id="d-text-06"></a>
### D-TEXT-06: CFF2 variable faces refused for now

- **Date:** 2026-11-12.
- **Decision:** A face with both `CFF2` and `fvar` is not loaded; its text falls to the next font.
- **Why:** ttf-parser evaluates a CFF2 variation store for every such face, and the load-time hostile-font pre-pass cannot check it. Android's system fonts are glyf or CFF1.
- **Rejected:** Loading them unchecked.
- **Cost:** None on Android today. Allowed again with the font move (D-TEXT-05).
- **Status:** Lifted on 2026-12-21: these faces load. read-fonts reads the store with checked reads, inside the font model's panic boundary, and the pre-pass refuses a store that names more than 64 regions in one data subtable (`MAX_REGION_INDEXES`, the maintainer's choice of 2026-12-21). What a glyph of such a face may cost is bounded by [D-TEXT-12](#d-text-12).
- **Detail:** `2026-11-12-m2d3-framework-hardening`, "Design changes found during execution".

<a id="d-text-07"></a>
### D-TEXT-07: Line-breaking and measuring rules

- **Date:** 2026-11-10.
- **Decision:** A line never breaks inside a shaping cluster (ligature); an ellipsis that does not fit is kept alone and may overflow. Text measuring uses the same 0.01 px slack as painting.
- **Why:** The slack fixes a label ellipsised by dp rounding (the "+1" button on the test phone). Reason for the cluster rule not recorded.
- **Rejected:** Nothing recorded.
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** `2026-11-10-m2a-framework-core`, "Execution notes".

<a id="d-text-08"></a>
### D-TEXT-08: Apps may ship their own font, as an opt-in

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** An app may ship its own font and choose it for its text, as an opt-in. System fonts mapped read-only (D-MEM-02) stay the default, and the first-party app keeps using system fonts.
- **Why:** Reason not recorded. D-TEXT-01's reason (app size) is the first-party app's.
- **Rejected:** System fonts only for every app (D-TEXT-01 as it stood); roadmap §8 question 8.
- **Cost:** An app-chosen font family in `framebind-text` (R-CORE-16); a shipped font is read through the hostile-font checks (D-SEC-05).
- **Status:** Planned. Supersedes D-TEXT-01 in part.
- **Detail:** [`roadmap.md`](roadmap.md) R-CORE-16; parity row "Bundled fonts".

<a id="d-text-09"></a>
### D-TEXT-09: A generic font chain: faces by PostScript name, merged tags, the user's language first

- **Date:** 2026-12-08 (the maintainer approved the design's sections 5.1 to 5.3 and the public names that day).
- **Decision:** `FontCollection::from_chain(primary, fallbacks, prefer_lang, load)` builds a fallback chain from `ChainFont` entries (a file, a `FaceName` and language tags). A face is an index or a PostScript name; a name is looked for each time the file is read, in the faces' `name` tables, then in their `fvar` named instances, within `MAX_COLLECTION_FACES` (256) faces. Entries with the same file and an equal `FaceName` merge their tags (one face under a name and under an index stays two entries); `prefer_lang` orders the entries by the rule `from_fonts_xml` applies to its families. `from_fonts_xml` keeps its signature, order and duplicate rule and builds its slots through the same private step.
- **Why:** CoreText gives font names, not face indexes, and a platform's list repeats a file (a probe and a cascade entry reach the same emoji file). A host that decides tags and order itself would copy the slot building and the locale rule (rule 20). The tags and the order are decided in Rust, where a test sees them; the platform shell only finds files.
- **Rejected:** An index from CoreText's descriptor order (it is not documented as the file's face order); scanning at create on the main thread (32 `name` and `fvar` tables of `PingFangUI.ttc` before the first frame); an Apple-only constructor beside `from_fonts_xml`.
- **Cost:** Each read of a slot with a PostScript name scans the file's faces (a font read once for its coverage and again for its bytes is scanned twice; on the worker once `read_in_background` runs). Only the first preferred language steers the order, as only the system locale does on Android. A match on a named instance gives its face, not its axis values.
- **Status:** In force; no host calls `from_chain`; the font chain on Apple task adds the Apple caller.
- **Detail:** `crates/framebind-text/src/fallback/chain/mod.rs`, `src/font/face.rs`; tests in `fallback/chain/tests.rs`, among them readings of this Mac's Hiragino, PingFang, SF Devanagari, Apple SD Gothic Neo, Thonburi and Apple Color Emoji files.

---

## Layout


<a id="d-text-10"></a>
### D-TEXT-10: The font move drops swash: harfrust, skrifa and read-fonts, with the framework's own rasteriser

- **Date:** 2026-12-11 (the maintainer, answering section 9 of `2026-12-11-font-crates-move`).
- **Decision:** The move of [D-TEXT-05](#d-text-05) lands before 0.1.0 ([D-OSS-17](#d-oss-17)) with option (c): harfrust 0.16.2, skrifa 0.50.0 and read-fonts 0.47.0, pinned exactly; swash and rustybuzz and ttf-parser leave the tree. The framework rasterises glyph outlines itself (read-fonts' outlines into zeno, as `colr/path` already does), paints COLR v0 through its own colour painter, and decodes the `CBDT` and `sbix` PNG strikes with the `png` crate (approved with this answer, rule 3). Approved under rule 3: the transitive crates `yoke`, `zerofrom`, `stable_deref_trait`, `yoke-derive`, `zerofrom-derive` and `synstructure` (question 9.9). Every other recommendation of the spec's section 9 is accepted (no rustybuzz fallback; keep `colr::budget`; real Bold files as their own task after the move; keep the pre-pass checks until tested; keep the `FontData` address check; no new mixed-script twin pages; D-TEXT-03 updated; Android measures for this move), except 9.4: COLR v0 goes through the framework's painter in this move.
- **Why:** The whole font path parses untrusted font files; harfrust, skrifa and read-fonts forbid `unsafe` code, swash 0.2.10 has 54 `unsafe` blocks and does not forbid it (pillar 1, security). Keeping swash ships two copies of skrifa and read-fonts (a proxy of +289,536 bytes) until swash publishes its raised version bound (pillar 2, size).
- **Rejected:** (a) harfrust 0.12.0 with skrifa 0.44.0 (an older shaper and a second port later); (b) the current crates with swash kept until 0.2.
- **Cost:** About one more task on the release's critical path: the rasteriser on zeno, COLR v0, the PNG strikes, and re-derived pixel pins and scene-set hashes where glyph pixels change. A PNG decoder in the framework's dependency tree.
- **Status:** Built on 2026-12-21 (tasks 0 to 11 of the plan), with the crate list of [D-TEXT-11](#d-text-11). The device measures (task 13) have not run.

<a id="d-text-11"></a>
### D-TEXT-11: The font move's open questions: no skrifa, the framework's own PNG decoder

- **Date:** 2026-12-11 (the maintainer).
- **Decision:** (1) The colour bitmap strikes (`CBDT`, `sbix`) are decoded by the framework's own PNG decoder in `framebind-text`, safe Rust with no new dependency, in place of the `png` crate D-TEXT-10 named: DEFLATE (stored, fixed and dynamic Huffman blocks), the zlib wrapper and its Adler-32, PNG chunks with their CRC-32, the five row filters, 8-bit RGBA, RGB, grey, grey with alpha and palette images (with `tRNS`), and the image size, decompressed size and work bounds as named constants with rows in `architecture.md` §14; any error retires the glyph, never panics; a fuzz target and reference-image tests cover it. (2) skrifa is left out (nothing the move calls needs it). (3) swash's synthetic-bold code is ported with its notice and licence. (4) swash's `sbix` placement is kept. (5) After the move, each colour glyph is drawn from COLR v1 where it has it, else v0.
- **Why:** Pillar 1: the whole font path, PNG included, forbids `unsafe`; three of `png`'s dependencies use it. The other answers follow the plan's recommendations.
- **Rejected:** the `png` crate and its six dependencies.
- **Cost:** About 900 more lines of parser code to own, test and fuzz; task 8 grows by about a medium task. Interlaced (Adam7) and 16-bit PNGs are refused unless a target font needs them.
- **Status:** Built on 2026-12-21. Amends D-TEXT-10's crate list (no skrifa, no png). Answer (5) holds for every font with a `COLR` table: a font with colour bitmaps tries a glyph's `COLR` records, of either version, after its bitmap.
- **2026-12-18, task 8:** the decoder also reads palettes of 1, 2 and 4 bits: Noto Color Emoji stores some flags as palettes of 4 bits (95 PNGs of its `CBDT` builds), and refusing them would draw those glyphs as outlines. 16-bit, interlaced and low-bit grey images stay refused: no target font has one. The CRC-32 and Adler-32 checks stay.
<a id="d-text-12"></a>
### D-TEXT-12: Every glyph has a budget of work, counted and not timed

- **Date:** 2026-12-22 (the maintainer: a guard against slow fonts, in 0.1.0).
- **Decision:** A glyph is drawn within a budget, spent before the work it pays for is done (`framebind-text/src/raster/work/`). One unit is about a nanosecond on an Apple M4, and each kind of work has a measured cost, taken with the data that makes it slowest: a charstring's bytes, counted as read-fonts' evaluator asks its context for them, with `blend`, `vsindex`, `roll`, `sqrt` and the flexes charged apart, and the glyph names looked through for an accented character; the parts, points, contours, axes and variation data of a `glyf` tree, read from their counts before read-fonts walks it, where a tuple costs what read-fonts does for it: by the points it names, the points it leaves to be worked out, or the places passed on the way to the last one; each point moved for synthetic bold; and for the fill each line, curve, step into a pixel and tile of the grid, counted as it goes, before each line is walked. For a `COLR` glyph, its outlines and clip boxes, filled at the same charges, are in one budget, and its paints, gradient stops, variation deltas and passes over pixels in another, each pass charged for the box it is held to. A grey glyph's box is held to 256 square ems. A glyph past its budget is blank (a colour glyph falls back to its outline), kept as such for all 4 sub-pixel positions, and the font is kept. `VARC` is not drawn. The pre-pass refuses a font whose `CFF2` store, the one read-fonts draws with, names more than 64 regions in a data subtable or gives them more than 64 axes, whose DICTs are costly, whose `fvar` and `avar` take more than about a millisecond to place it at a weight, or whose `COLR` store names more than 64 regions in a data subtable. The tests hold each count to numbers worked out by hand and to what read-fonts says it read; the fuzz target `outline` holds the time. The values and the largest real need beside each are in [`architecture.md`](architecture.md) §14.
- **Why:** Glyphs are drawn on the UI thread the first time they are seen, and one crafted glyph took from 175 ms to minutes. A count gives the same answer on every device and under any load, is tested exactly, and refuses a glyph before the time is spent.
- **Rejected:** A stopwatch: it acts after the UI has stalled, and drops good glyphs on a busy phone. Retiring the font: one ornate glyph would take its other letters. A limit for each path in place of a sum: a glyph at all of them at once costs all of them. Drawing glyphs on another thread: text would appear a frame late, and the thread could still be held. Eight times the need of the costliest emoji for colour glyphs: that emoji alone takes about 0.6 ms at 32 px, so the limit would allow about 6 ms; at every size it is at least three times for the outlines and four for the passes. Four times for the outlines too: it holds the thread about a third longer for each crafted glyph, and nothing limits how many different glyphs a text shows. One limit of a millisecond at every size: the costliest glyphs of macOS take more than 1,000,000 units at 1,000 px and above, so it would blank real text.
- **Cost:** A grey glyph at its budget takes up to 0.8 ms at 32 px and at most 1 ms up to 558 px. The costliest real glyph needs less than a quarter of the budget for reading at any size, and of the whole budget up to 150 px; the margin is 3.3 at 200 px and 1.7 to 2.2 from 300 px on (3.3 at 32 px, 1.6 at 400 px and 1.17 at 1,000 px with synthetic bold), because real glyphs of that size take a good part of a millisecond themselves. Past 558 px the budget grows with the size, so that they are drawn: a crafted glyph takes up to 2 ms at 1,000 px and 4 ms at 2,000 px, where Apple Symbols' costliest takes 1.3 ms. A colour glyph at its budgets takes about 2.6 ms at 32 px, 4.3 ms at 100 px, 35 ms at 400 px and 0.15 s at 850 px: real emoji take at most a third of the outline work there and a quarter of the passes, and the costliest takes about 0.6 ms at 32 px and 1.1 ms at 100 px. One whose box is far larger than its em (more than about 11 ems a side at 32 px) is drawn from its outline. The costs are measured on one machine, and copy a few constants of read-fonts 0.47 (what it keeps between glyphs), to be checked when it is updated.
- **Status:** Built on 2026-12-22; the costs were set again on 2026-12-23, after a review found fonts that took 66 to 370 ms a glyph within the first count. On 2026-12-22 the painter's passes were held to the boxes they can change and the coverage of a glyph's outlines kept while it is drawn, which made the costliest emoji 4 times as fast at 32 px and 15 times at 100 px with the same pixels, and the budgets went from 2.0 times the need of real emoji to at least 3 times for the outlines, and from 1.7 to at least 4 times for the passes. On 2026-12-23 its fills were counted line by line as a grey glyph's are, in place of an estimate from the outline's length and points, and the outline budget was measured again in that count. The same day the painter's loops and lists were made faster, with the same pixels and no change to what a glyph is charged. The pixels are the same for every glyph of Noto Color Emoji; they can differ for a shape with points about 10^18 px off the canvas, which takes nested scales no real font has: the clipping to the canvas loses such a point's place, and ink it puts outside the shape's own box is now cut. Known limit: a large crafted `COLR` glyph still holds the UI thread for many frames (35 ms at 400 px, 0.15 s at 850 px), and the shaper's own bound lets a crafted `GSUB` take about 0.5 ms a character.
<a id="d-text-13"></a>
### D-TEXT-13: A frame draws new glyphs up to a budget, and whole lines wait for the next

- **Date:** 2026-12-23 (the maintainer: in 0.1.0).
- **Decision:** On a host a frame starts new glyphs until the work counted for them ([D-TEXT-12](#d-text-12)) reaches a budget: 1,500,000 units, or 8,000,000 in a frame in which all of the window's text is new (the first one, a new scale, font scale, weight or font, a wipe). A line that needs another new glyph is left out of the frame whole, and the app asks for frames until none is owed. When the frames stop, every glyph on screen is drawn but those that have no room in the atlas. That holds because the painter knows, and does not guess, when a glyph without room may have some: when its atlas was packed again since. A frame does that before it draws, if the one before lacked room, and the atlas holds glyphs that two frames have not used or can be packed more tightly. Then the glyph is tried again, and at no other time; a frame that lacks room while the atlas holds glyphs it did not use, or may be packed more tightly, asks for another; and each glyph that found none is remembered for as long as it is on screen, however many there are. The line of a glyph that finds no room waits while some may come, and is drawn without it when none does. Lines come in the order they are painted, but for two kinds of text, which go on when the budget is spent, with 500,000 units that they share: a text of at most 64 glyphs that was on screen in the frame before, so a label whose letters or weight change does not vanish because other text is new, and of the texts that waited in the frame before the one painted last, so the texts of a dialog come one a frame. A field that is edited is drawn with the letters it has, and counts as on screen from its first frame. A letter cached at another sub-pixel position is drawn from there until its own comes, and leaves the budget to lines that wait; it stays in the atlas as long as it is on screen, so packing the atlas again takes no letter away. A letter whose pen is more than 4 em outside the clip is not looked at. Icons count and never wait. The bound is off in an `App` until `App::set_first_draws_bounded` turns it on, which `HostCore::new` does, so tests and the scene set draw complete text.
- **Why:** One glyph was bounded and a page of them was not: 80 emoji at 51 px held the test phone's UI thread for 11.7 ms and 800 kanji for 18 ms, both past a 120 Hz frame, and 1,000 crafted glyphs would hold an Apple M4 for most of a second. A line with holes can change a meaning or a number, so a line waits whole. A count gives the same frames on every device.
- **Rejected:** A thread for the glyphs: ids and pixels of an app's text would sit in a queue that a wipe has to reach, secret text could not use it, and it needs the same budget on the UI thread. Single letters as they come: Japanese would show its kana first and the kanji after. A clock: not repeatable. Holding the old picture until the text is complete: the app stands still; and holding the old letters of one label: they would say what is no longer true. A limit on the frames of a spell, whatever they draw or only those that keep nothing: text that has room would be missing when it ends the asking. A time after which a glyph without room is tried again: it takes the budget when there is no room, and leaves a letter out at rest when there is. A share for every text that waits: one of crafted letters would take it before a dialog's.
- **Cost:** The last lines of a page full of new letters come a few frames late: 300 kanji at 51 px in 2 frames, 80 emoji in 4 (Apple's fonts), 1,000 crafted glyphs at 32 px in 334. The texts of a dialog over such a page that need new letters are there one frame after another from its second frame on, the last painted first: all of n texts in frame n + 1, if each needs at most 500,000 units (about 78 kanji of 51 px). A label that needs more than that at once, or that finds the atlas full, is away until it has it. After a page change with a full atlas the new page starts two frames late, as the old one's glyphs are kept that long. A frame that packs a full atlas again does it first and draws no other new glyph but those of the texts that go first, as that step alone counts about 2,100,000 units (0.4 ms on an Apple M4; on the test phone about 3 ms when it came last in a frame that had drawn, on 2026-12-24). Whether there is room is for the atlas as it is packed: in another order it can hold a few letters more or less, about a row of them (29 before 2026-12-24, found in 2 of 4,000 random runs: since then a full atlas is packed again, with a place kept for each letter that found none, when that helps). It is looked for with a bounded number of tries, so on a screen of very different sizes a letter that would fit can stay missing (364 of 4,425 random screens made to be hard, none of 400 whose letters all fit). When a page that fills more than about fifteen sixteenths of the largest atlas moves sideways by a part of a pixel, some letters stay up to three quarters of a pixel off, and on a page that does not fit, the texts that went first have it. A page of more crafted glyphs than fit asks for frames until each was tried, a glyph or more a frame. A text animated by its font size needs new glyphs in each frame, and a text painted between two such texts waits for them.
- **Status:** Built on 2026-12-23. The budgets are start values: the measure on the phone, with the gallery page and its twins, fixes them.

<a id="d-layout-01"></a>
### D-LAYOUT-01: Our own flexbox subset, in dp

- **Date:** 2026-11-09.
- **Decision:** `framebind-layout` is our own flexbox subset plus stacks, in dp. Per-side `inset` pins stretch as in CSS; sizes are capped at `MAX_DP` (2^23 dp, the last value where f32 resolves whole dp); an overflowing `Justify` falls back to Start, like CSS `safe` (2026-11-10).
- **Why:** Part of "build what decides look, feel and speed" (D-REUSE-01). The cap's reason is f32 precision.
- **Rejected:** Nothing recorded.
- **Cost:** No right-to-left layout; automatic minimum size is 0, not min-content.
- **Status:** In force.
- **Detail:** Spec §3; M2a plan, "Execution notes"; [`reference/framebind-layout.md`](reference/framebind-layout.md).

<a id="d-layout-02"></a>
### D-LAYOUT-02: Layout depth cap of 256

- **Date:** 2026-11-12.
- **Decision:** Nodes deeper than 256 get zero size, and the app raises a `LayoutTooDeep` warning.
- **Why:** Recursion depth was unbounded (backlog O-M30).
- **Rejected:** Nothing recorded.
- **Cost:** A tree deeper than 256 draws wrongly instead of crashing.
- **Status:** In force.
- **Detail:** M2d-3 plan, "Design changes found during execution".

<a id="d-layout-03"></a>
### D-LAYOUT-03: Wrapping rows, with one deliberate difference from CSS

- **Date:** 2026-11-14.
- **Decision:** A row may wrap (`FlexWrap::Wrap`, `row(...).wrap()`); columns do not wrap. A wrapping row with no width of its own whose children fit at the width offered to it, but not at its content width, stays on one line and fills the offered width, where CSS would wrap it.
- **Why:** The gallery's transform trick hid buttons, and P3's chips need wrap. The CSS difference keeps the measuring pass and the layout pass in agreement (they broke lines at different widths with percentage children).
- **Rejected:** The gallery's transform trick; exact CSS behaviour.
- **Cost:** Give such rows a width. A percentage child of a content-sized row is sized from its content (backlog).
- **Status:** In force. Column wrap is planned.
- **Detail:** P2 plan, "Execution notes", "Task 2b"; [`component-contract.md`](component-contract.md), "Layout: wrapping rows".

<a id="d-layout-04"></a>
### D-LAYOUT-04: Full right-to-left support in tier 2, with the start and end API before 0.1.0

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** Right-to-left is fully supported in tier 2: logical start and end edges in the layout API, mirrored layout, and bidirectional text in the text engine. The start and end API change is placed in tier 1, because `Edges` and `Insets` had public `left` and `right` fields and the first public release comes before that tier is built (D-OSS-17): renaming them after 0.1.0 would break every outside author. Since 2026-11-24 the sides are named start and end, and `Insets` is `Offsets` (D-LAYOUT-05); mirroring stays with R-CORE-18.
- **Why:** Reason not recorded.
- **Rejected:** Only the API change, with right-to-left itself in tier 3 (roadmap §8 question 9's recommendation).
- **Cost:** The bidirectional algorithm, caret rules and mirrored widgets in tier 2; the API rename in tier 1.
- **Status:** Planned. Ends D-LAYOUT-01's cost "No right-to-left layout" once built.
- **Detail:** [`roadmap.md`](roadmap.md) R-CORE-18.

<a id="d-layout-05"></a>
### D-LAYOUT-05: The layout's sides are start and end

- **Date:** 2026-11-22 (the maintainer, decision Q-10 of the grade A plan).
- **Decision:** The layout API names its sides by logical start and end, not left and right, before 0.1.0, as D-LAYOUT-04 placed in tier 1. Task P4 of the plan makes the change with roadmap item R-CORE-18.
- **Why:** Compose's padding uses start and end, and the rename is a search and replace before 0.1.0.
- **Rejected:** Keeping physical sides beside logical ones (`Edges` against `SwipeEdge::Start`).
- **Cost:** About 60 files touched (every `Edges` literal).
- **Status:** Renamed 2026-11-24 (`Edges::start`, `Edges::end`; `Offsets::start`, `Offsets::end`); mirroring stays with R-CORE-18.
- **Detail:** D-LAYOUT-04; the grade A plan, task P4; [`roadmap.md`](roadmap.md) R-CORE-18.

---

## The reactive model and the view layer

<a id="d-view-01"></a>
### D-VIEW-01: Fine-grained signals; build once, bind

- **Date:** 2026-11-09.
- **Decision:** The model SolidJS and Floem use: a view's build runs once and creates its elements; state lives in signals; a change reruns only the bindings that read it. Signals are `Copy` handles into a generational arena owned through scopes, freed when the scope ends.
- **Why:** No virtual DOM, no diffing, no per-frame rebuild; a theme or font-size change repaints without rebuilding.
- **Rejected:** A virtual DOM; rebuilding a widget tree on change.
- **Cost:** The runtime's arena and the element tree sit behind `RefCell`s in `Rc`s; no borrow may be held while user code runs.
- **Status:** In force.
- **Detail:** Spec §5; [`architecture.md`](architecture.md); `crates/framebind-core/src/reactive/`.

<a id="d-view-02"></a>
### D-VIEW-02: Style through chained methods and theme tokens

- **Date:** 2026-11-09.
- **Decision:** Style is chained methods and theme tokens (colour, type, spacing, radius, motion) for light and dark. Widgets take theme roles (`ColorRole`, `TypeRole`, `Space`, `Radius`), never raw values.
- **Why:** No CSS parser, no string lookups.
- **Rejected:** CSS.
- **Cost:** The theme is fixed light and dark; custom themes need constructors that do not exist.
- **Status:** In force.
- **Detail:** Spec §5; [`component-contract.md`](component-contract.md).

<a id="d-view-03"></a>
### D-VIEW-03: Runtime rules for memos, effects and panics

- **Date:** 2026-11-10.
- **Decision:** Memos must be pure functions of what they read. A panicking effect neither strands nor starves its siblings: each panic is caught and the first is re-raised at the end of the flush. Writes walk every memo below them; a recompute marks only its direct subscribers.
- **Why:** Reason not recorded beyond the behaviour itself.
- **Rejected:** Nothing recorded.
- **Cost:** An impure memo recovers only at the next write.
- **Status:** In force.
- **Detail:** M2a plan, "Execution notes".

<a id="d-view-04"></a>
### D-VIEW-04: Hit testing takes the topmost element and bubbles

- **Date:** 2026-11-10.
- **Decision:** Hit testing takes the topmost element and bubbles up to the nearest handler, so an overlay without handlers blocks the input under it.
- **Why:** Reason not recorded.
- **Rejected:** Nothing recorded.
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** M2a plan, "Execution notes".

<a id="d-view-05"></a>
### D-VIEW-05: What a handler or timer creates lives only until its next call

- **Date:** 2026-11-12.
- **Decision:** Each handler call, and each `after(..)` timer callback, runs in a child scope of its registration scope; that child scope is disposed before the next call (or when the next timer of the same scope fires).
- **Why:** A tap handler that created signals or effects piled them up for as long as the screen lived (backlog O-I9, final review M5).
- **Rejected:** Running handlers in their registration scope.
- **Cost:** Something a handler creates and wants to keep must be created in a longer-lived scope.
- **Status:** In force.
- **Detail:** M2d-3 plan, "Design changes found during execution".

<a id="d-view-06"></a>
### D-VIEW-06: A later semantics binding replaces the earlier one

- **Date:** 2026-11-12.
- **Decision:** `BuildCx::bind_semantics` and `BuildCx::bind_scroll_position` run each binding in its own scope kept on the element; a later call disposes the earlier one. (The two methods were `semantics` and `scroll_position` until D-API-17 renamed them on 2026-11-24.)
- **Why:** Both effects stayed alive, so a widget's own Heading binding overwrote the gallery's `hidden` and a screen reader got a second stop.
- **Rejected:** Keeping both bindings.
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** `2026-11-11-m2d1-accessibility`, "Execution notes".

<a id="d-view-07"></a>
### D-VIEW-07: Components are plain Rust crates under a contract

- **Date:** 2026-11-13.
- **Decision:** Components are shared as plain Rust crates that depend on `framebind-core` and `framebind-widgets`; there is no separate component system. Every widget meets the component contract: theme roles only, an accessibility role and label, keyboard use, 48 dp touch targets, dark mode, font scale and bold text without a rebuild, nothing allocated at rest, the one-secret rule, unit tests and a gallery page.
- **Why:** The work is closing the public-API gaps, not a new system. An example crate (`framebind-widget-pack-example`) proves an outsider can build widgets from the public API.
- **Rejected:** A separate component system.
- **Cost:** Any non-public need found by the example crate is a framework bug to fix.
- **Status:** In force.
- **Detail:** Components design §4, §5.4; [`component-contract.md`](component-contract.md).

<a id="d-view-08"></a>
### D-VIEW-08: Focus leaves detached elements; modal semantics

- **Date:** 2026-11-14.
- **Decision:** The app clears the focus when the focused element is no longer attached to the root. `Semantics::modal` hides everything outside a modal element from the accessibility tree and the focus order while it is shown.
- **Why:** Typing must not reach a detached field; dialogs must trap focus.
- **Rejected:** Nothing recorded.
- **Cost:** Chained dialogs restore focus by build order; a dialog's scrim covered only its own box until 2026-12-25, when it took the window (`BuildCx::set_covers_window`). A window-level overlay layer is the planned fix (backlog, milestone 2.5).
- **Status:** In force.
- **Detail:** P2 plan, "Execution notes".

<a id="d-view-09"></a>
### D-VIEW-09: A panic in a frame's timers, tickers or gesture timers is re-raised after the flush; that frame draws nothing

- **Date:** 2026-11-19 (the maintainer's work order for the open-items sweep, row O-1, which named the choices: the flush runs, the first panic wins, the draw is skipped).
- **Decision:** `App::frame` runs its steps before the layout in `App::tick_and_flush`. A due `after` timer that panics stops no other timer: every due timer fires. Animations then step, and every ticker runs (one that panics stops, as before). The gesture timers that fired run even after a panic in the tick, in a `catch_unwind` of their own. Then the flush runs, and the first panic in that order (timer, ticker, gesture handler, effect) is re-raised; later payloads are dropped with `drop_panic_payload`. The frame that panicked draws nothing: no layout, no paint, no reveal. The next frame runs as usual. A plugin callback's panic is re-raised by `App::deliver_plugin` after its own flush, before the tick, as before.
- **Why:** `AGENTS.md` guideline 56 and D-VIEW-03: a caught user panic is re-raised after the work it would strand. Before this, a ticker's panic left the effects the other tickers woke for the next frame, and a timer's panic stopped every later timer, the animations and the tickers. The gesture timers run because their fired list asks for no frame (`App::wants_frame` does not read it), so skipping them could leave a long press unhandled at rest. The draw is skipped because a frame that re-raises returns no `FrameOutput` to draw.
- **Rejected:** Drawing the frame and then re-raising (a host gets the panic and no frame either way, and the layout and paint would run more user code after a panic). Leaving the later timers for the next frame (they would wait on whatever asks for it). Skipping the gesture timers (see Why).
- **Cost:** A frame with a panic still runs every other timer and ticker, so more user code runs after the first panic. The panicking frame shows nothing new; what it changed shows at the next frame. Each fired gesture timer runs in its own `catch_unwind` too (2026-11-20), so a handler's panic leaves the gesture timers after it in the same frame to run (`gesture_timer_panic_leaves_other_fired_timers_running`).
- **Status:** In force.
- **Detail:** `crates/framebind-core/src/app.rs` (`App::frame`, `tick_and_flush`, `tick`); tests `a_ticker_panic_is_re_raised_after_the_flush_and_stops_only_that_ticker` and `a_timer_panic_is_re_raised_after_the_tickers_ran_and_the_flush` in `src/tests/panics.rs`; [`architecture.md`](architecture.md) §1.

<a id="d-view-10"></a>
### D-VIEW-10: A swipe row paints its own backing, only over the strip its content uncovers

- **Date:** 2026-11-22 (fix 3 of the GPU energy investigation).
- **Decision:** `SwipeRow::background(edge, role)` gives an edge a theme colour. With one, the row comes in a box holding a canvas under the row, outside the row's translation, hidden from accessibility services. The canvas reads the content's x and paints the edge's colour only while x is not 0, over the strip between the row's edge and the moved content (towards the end: from the left edge to x; towards the start: from the right edge less |x|), held to the row, and run one physical pixel under the content's edge so its antialiased fringe at a fractional x shows no seam. The edge is the one the content moved towards, whether it has a handler (the commit slide fills the row) or only resists. A row with no backing builds as before. The gallery's List page uses it on both edges in Danger and drops its own always-painted backing element. (The method was `backing` until D-API-17 renamed it on 2026-11-24.)
- **Why:** The gallery painted a full red backing under every row in every frame, fully covered by the row at rest: 17.8% of a List scroll frame's draw area. The widget is the only place that knows the content's x (a paint translation with no offset exposed), so the backing belongs there.
- **Rejected:** Exposing the swipe offset to the app (a new public signal for one use, and every app redoing the strip); binding the row's own background (paints the whole row while it moves); a backing element sized by layout (a swipe would lay out each frame, where it now only repaints); dropping covered quads by geometry in the scene (D-RENDER-12 keeps that rule to the clear colour, where antialiasing cannot change the result).
- **Cost:** A row with a backing has two more elements (the box and the canvas) than a row without, and its canvas runs each paint (nothing pushed at rest; no heap per steady frame, pinned by `swipe_background_allocates_nothing_and_rests_idle`). The strip assumes the content fills the row's box, as a list row does. At rest the pixels are not identical to the old always-painted backing: where a row's top or bottom edge falls between pixels (a fractional scroll offset), its antialiased fringe used to blend over the red backing and now blends over the clear colour, so the faint red tint at that edge is gone. Intended; not seen on a phone.
- **Status:** In force. The energy effect is not measured on a phone.
- **Detail:** `crates/framebind-widgets/src/swipe.rs` (`SwipeRow::background`, `backed`, `uncovered_strip`); tests `swipe/tests/background.rs`, the Android host's `host/tests/swipe_background.rs`, the gallery's `a_list_row_shows_red_only_where_a_swipe_uncovers_it`; `2026-11-21-gpu-energy-investigation`, "Part two: fixes 1 and 3".

<a id="d-view-11"></a>
### D-VIEW-11: Per-app state for widgets lives in `app_local`, keyed by a private type

- **Date:** 2026-11-23 (the maintainer approved the design, `2026-11-22-per-app-context`, with every recommendation).
- **Decision:** `framebind_core::app_local::<T>()` returns the current app's value of type `T`: the runtime's existing extension list, made public as one function. The value is made with `T::default()` on first use, untracked and with no owner (so the effect that asks first is not subscribed to what `Default` reads, and a signal it makes lives as long as the app), and dropped with the app's runtime after its graph, while that runtime is current. The current app is the innermost runtime entered on this thread now. The key is the type: a widget keys its state with a private type, which no other crate can name. `framebind-widgets` keeps the snackbar hosts (`SnackbarHosts`) and the overlay checks' dialogs and scroll-build count (`OverlayChecks`) there, so it keeps no production thread-local. No `try_app_local`; core's crate-private `extension` keeps its callers and its behaviour. A call to `app_local` from the `Drop` of an app-local value during the runtime's drop panics in every build (amended in the fix round of 2026-11-23: it was a debug assertion, and in a release build such a call made a value that dropped after the runtime was left).
- **Why:** The widgets kept per-app registries in thread-locals. With two `App`s on one thread (two activities of one process on Android, which another app can open by intent; several windows on desktop or iPadOS), `show_snackbar` walked the other app's host and panicked with "framebind-core handle used outside the Runtime that made it", and one app's open dialog raised warnings in the other (audit finding I-2, `AGENTS.md` rule 92).
- **Rejected:** A context passed by argument (handlers take no argument, and the handle itself needs a per-app place); signals in a root scope (a signal is found only through its handle); a slot map on `Env` (`Env` is host state); a thread-local keyed by runtime id (rule 92, a drop hook from core, and inline bytes freed unwiped on Android, D-SEC-09); a context scoped to a subtree (more than the bug needs; recorded under open item O-62, not built then; built on 2026-12-16 as [D-VIEW-14](#d-view-14)); `Signal::is_alive_here` as a quick fix (a public item with no caller once the hosts are per app; plan task A2, skipped).
- **Cost:** One public function. A linear scan of the list per read (about a dozen entries, no heap after the first read of a type). The list is bounded by the number of distinct key types in the program, fixed at compile time, so it has no limit constant and no row in `architecture.md` §14. The first snackbar host, dialog or scroll view of an app makes its widget's value once.
- **Status:** In force.
- **Detail:** `crates/framebind-core/src/reactive/runtime.rs` (`app_local`); tests `reactive/runtime/tests/app_local.rs`, `framebind-android/src/host/tests/app_local.rs` (heap counts), `framebind-widgets/src/tests/builtins/two_apps.rs`, `examples/widget-pack/src/tests.rs` (the badge's per-app model); `2026-11-22-per-app-context`.

<a id="d-view-12"></a>
### D-VIEW-12: `BuildCx` is the element layer, open to app authors; app screens are built from widgets

- **Date:** 2026-11-23 (the maintainer accepted the recommendation of the grade A plan's question Q-15, and of Q-16).
- **Decision:** `BuildCx` is the framework's element-level API: what every widget is built with, the stock ones and an outside author's ([D-VIEW-07](#d-view-07)). It is supported and kept stable for app authors too, for the custom pieces a screen needs (a drawing, a gesture, a motion). App screens are written by composing widgets. Where app code drops to `BuildCx` only because no widget does a common job, the framework adds a small widget for that job when the first-party app's screens need it, each with its own decision. The jobs found on 2026-11-23: accessibility on a composed view, a box with a layout `Flex` lacks, content shown while a signal holds, and a tappable row that is not a button. There is no second, declarative layer above `BuildCx` before 0.1.0, and no `view(|cx| ..)` helper: a closure view writes `|cx: &mut BuildCx|`, and the guide says why.
- **Why:** App code (the gallery and `examples/widget-pack`) used 17 of `BuildCx`'s 39 public methods when the grade A plan's task E4 counted them (2026-11-23), and four of its six kinds of use are gaps in the widget set, not a need for an element API. The widget-pack shows the layer is enough for outside widget authors. One type keeps the guide short; a second layer would be a second API to keep stable before 0.1.0.
- **Rejected:** (a) `BuildCx` as the main way to write app screens, documented as such: every app author would work with element ids and bindings for a padding or a live region. (b) A declarative layer (modifiers, as Compose's `Modifier`) above `BuildCx` now: large, and no app needs it. (c) A `view(|cx| ..)` helper that infers the closure's argument type: a second way to write the same view; it is added only if the first-party app's authors keep meeting the error.
- **Cost:** Until each gap widget exists, app authors write those views with `BuildCx`; the guide shows each pattern. A closure view needs the argument's type, which a newcomer meets as `error[E0282]: type annotations needed`.
- **Status:** In force.
- **Detail:** [`guides/building-an-app.md`](guides/building-an-app.md) §4 "Your own boxes" (the role, a box with a bound layout), §14 (a drawing), §15 (a live label on a composed view, a tappable row), §16 (`submit_row`, content shown while a signal holds), §18 (what the compiler says); the evidence is the grade A plan's tasks E4 and E6 (`2026-11-22-code-quality-to-grade-a`).

<a id="d-view-13"></a>
### D-VIEW-13: The island dialog's shape is drawn by a canvas behind content that is never moved or scaled

- **Date:** 2026-12-04 (the maintainer approved the design on 2026-12-03, `2026-12-03-island-dialog` §16; built in tasks 3 to 5 of its plan).
- **Decision:** While a dialog with `DialogMotion::Island` moves, one canvas in its overlay draws the scrim and the morphing shape (the surface colour, the card's raised shadow, a rounded rect whose four edges and radius each follow one spring progress). The card's own elements draw no background and no shadow while it moves; at rest the canvas draws nothing and the scrim and the card draw their own look, so a settled island dialog is the platform dialog's rest frame. The card's content is laid out and hit where it rests and is never moved, scaled or clipped: it fades in once the shape covers it (a gap rule with the corner's radius), and until then a shield takes pointer touches and the action buttons are disabled. The card's accessibility node keeps its laid-out box for the whole motion. The progress is written once a frame with `Signal::update`; the content level, the latch and the hand-over flag are written only when they change.
- **Why:** A pill is not a uniformly scaled card, so the shape needs its own width, height, centre and radius each frame. A canvas repaint is the one per-frame path that changes no layout, transform or clip, so it causes no accessibility rebuild and costs 8 heap operations a frame against the platform motion's 12.
- **Rejected:** A clip that grows (`Visual::clip` is a hard-edged rectangle, with no rounded corners); animated layout size (a layout pass, a text measure and a tree rebuild a frame); a non-uniform scale in core (radii stop being circular, text distorts, the tree rebuilds a frame); scaling the content with the shape (text is sampled softer, the buttons are under 48 dp during the motion, the tree rebuilds a frame); a clip to the shape (no rounded clip).
- **Cost:** The enter takes about 1 s at 120 Hz (1.5 s at 60 Hz) on the default spring against the platform motion's 220 ms, so it draws more frames. A body that draws into the card's padding can show outside the shape for a few frames, and a control in the body is guarded from touches only, not from the keyboard or accessibility services, until the content shows. The tree is rebuilt on six frames of an open and close (the first, the latch, the hand-over, and the same three of the exit), and on one more frame, the one on which the open's own announcement expires 1 s in (on the default spring the frame after the enter's last). Against the Compose island twin of the same motion it reads ahead: CPU per frame 4.03 against 6.60 ms on the Poco X8 Pro with stiffness 100 (`benchmarks/results/android/2026-12-04-poco-island-dialog.md`), and GPU 10.6 against 13.8 mW and CPU 192.9 against 230.0 mW on a Test Lab Pixel 8 with the first spring, stiffness 600 (`2026-12-04-pixel8-probe5-island.md`); the GPU on stiffness 100 is not measured, and the iOS half of rule 17 waits for an iOS host.
- **Status:** In force. Committed in `fab48389` (the state and the geometry), `656b0291` (the canvas, the hand-over, the heap pins), `4d9e1f5f` (the public names, scene S9) and `84a13133` (the spring tuned, the Widgets page's island button); the closing fix round (a dialog whose box stays empty comes to rest, the spring on the shared `spring_toward`) in `88d3be68`. The spring is tuned: the maintainer tried 600, 160 and 100 on the phone on 2026-12-04, and chose stiffness 100 with the damping ratio kept at 0.7. The enter then first reaches the card after 0.33 s and ends after about 1.1 s, and an exit takes 0.42 s. The content times (150 ms, 90 ms) are the design's proposals and stay.
- **Changed 2026-12-05:** after a session on the Poco, where the island felt rushed into and out (the shape faded in over the first 10% of its travel, about 45 ms), the maintainer decided: the default spring is stiffness 60 with the damping ratio 0.7, the content fades are 200 ms in and 150 ms out, and the shape fades over the first 35% of the travel (`SHAPE_FADE_PROGRESS` 0.35), for every spring. On the default spring the enter first reaches the card after 425 ms at 120 Hz and ends after 992 ms (1,467 ms at 60 Hz), the content's latch sets after 383 ms and an exit takes 567 ms (583 ms at 60 Hz). The Compose twin matches (rule 17). The GPU and CPU numbers above were measured on the earlier springs and are not measured on this one.
- **Detail:** `crates/framebind-widgets/src/dialog/island.rs` (state and geometry), `dialog/island_view.rs` (the canvas and the signals); tests `tests/dialog_island.rs`, `dialog/island/tests.rs`, `tests/island_heap.rs`; `2026-12-03-island-dialog`; `2026-12-03-island-dialog`.

<a id="d-view-14"></a>
### D-VIEW-14: A subtree inherits values through `provide(value, || view)` and `inherited`

- **Date:** 2026-12-12 (the maintainer: a bare `provide(value)` on the current owner scope, and `inherited`). Changed 2026-12-16, before any release (the maintainer, on the review's recommendation): the public `provide` is the closure form, and the bare call is private to the crate. Built 2026-12-16.
- **Decision:** `framebind_core::provide(value, make)` returns a view. Its build makes one scope, keeps the value on it, and runs both `make()` and the build of what it returns inside that scope. `inherited::<T>()` returns the nearest value of type `T` up the owner chain as an `Option<Rc<T>>`. The value is not reactive: an app provides a `Signal`, or a struct of signals, to make it change. It drops when its view goes. Building it with no current scope panics with a named message and makes no scope; in a scope already disposed the value drops at once, as a signal made there does. There is no second public name.
- **Why:** A value that many views of one part of an app read (a setting, a form's state, a service) had to be passed through every view in between; `app_local` is one value for the whole app. The owner chain already links every view, binding, effect, handler and timer to the scope it was made in, and already frees what a scope holds.
- **The trap the closure form removes:** a view has no scope of its own; it builds in the scope of the view that builds it. With the bare call, `row((panel_a(), panel_b()))`, where each panel's function provides a value of one type, gave both panels and every later sibling the second value, with no warning. The way round it, `create_scope(None).run(|| { provide(x); view })`, failed as quietly in a function that returns `impl View`: the view is built after `run` has returned, outside the scope, so its lookups found nothing. Both were run as tests and failed before the change. Compose, SwiftUI and Flutter give the value to one subtree only, as this form does.
- **Rejected:** The bare call as public API, alone or beside the closure form (the shorter name would be the unsafe one, and removing it later breaks apps); a helper that only runs a closure in a scope (it keeps the second half of the trap); taking a ready view in place of a closure (a lookup in the body of a function that returns a view would run before the value is there); values keyed by the element tree (a second tree walk, and a lookup while building would run before the element has a parent); reactive lookups (a memo per read; a signal inside the value does the same only where the value changes); a `Vec` for the list on the scope node (it makes every node 8 bytes larger, signals included; a boxed slice keeps `Kind` at 48 bytes, which a test pins).
- **Cost:** Two public functions. One more scope node for each provider, and no element. An app cannot provide from the middle of a build: it wraps the subtree, and nests calls or provides one struct for several values. A lookup walks the scopes up to the value (no heap). A `provide` makes 2 heap operations.
- **Status:** In force (2026-12-16).
- **Detail:** `crates/framebind-core/src/view/provide.rs` (`provide`), `src/reactive/runtime/inherited.rs` (`inherited`, the storage); tests `src/tests/inherited.rs` (through views), `src/reactive/runtime/tests/inherited.rs` (the storage), `framebind-widgets/src/tests/inherited.rs` (two panels in a row, the navigator, the dialog, the snackbar, heap counts); `2026-12-11-essentials-controls`, task C5.


<a id="d-view-15"></a>
### D-VIEW-15: Menus, lists and popovers open in one window-wide layer, keep screen readers inside, close on an outside press, and are built by `overlay`, rule 33's third way; Tab closes a menu or list and stays inside a popover

- **Date:** 2026-12-19 (the maintainer). Changed 2026-12-20, before anything was built: Tab closes a menu and stays inside a popover.
- **Decision:**
  - **One layer (question 3).** Menus, lists, popovers, toasts and hints open in one overlay layer over the whole window, above every screen. An entry closes when the element that opened it goes away or scrolls out of view.
  - **An outside press or scroll only closes (question 1).** A click, tap or scroll outside an open menu, list or popover closes it and does nothing else.
  - **The keys and screen readers stay inside (question 2), with Tab as the exception for menus and lists (2026-12-20).** While a menu, a list or a popover is open, its entry is modal to accessibility services and to the arrow keys, by the dialog's modal rule: the arrows move inside it, and a screen reader reads only it. Tab and Shift+Tab close a menu or a list and move the focus to the next or previous control after the element that opened it; in a popover, which holds controls of its own, they go round inside it. A tap outside still closes any of them (question 1). The text field's own Cut, Copy and Paste menu keeps its rule of closing on Tab.
  - **`overlay` is the third call that builds after the build (question 11).** An entry is built each time it opens, as `bind_children` builds, and its scope is disposed when it closes. Its elements go into the overlay layer instead of under the element that asked. The owner rule is the same: the entry goes with the screen that built it.
- **Why:** A menu is never cut by the list it was opened from and never floats over the wrong screen. A stray click does not press a button the user did not mean to press. The dialog's modal rule is reused, so no new focus rule is written. Every element keeps a clear owner.
- **Rejected:** An outside click that closes the menu and also acts on what is under it (question 1's second choice). Tab going round inside a menu or a list, as in a dialog (decided on 2026-12-19, changed on 2026-12-20). Tab closing a popover too, which would leave a popover's own controls out of reach by Tab. Menus drawn inside the widget's own subtree, where a parent's clip cuts them.
- **Cost:** A menu cannot reach past the window's edge, since the hosts open no extra windows. One extra click when the user wanted the button under the menu. A screen reader user closes the menu (Back or Escape) before reading the page again. One more call that builds after the build, to teach and to review. One more step in the key routing (task OV7 of the overlay plan), and two Tab rules to teach: menus and lists close, popovers keep it. What each platform does with Tab in an open menu is not checked; the choice follows the web's menu pattern and the arrow-driven menus of the desktops, from memory.
- **Status:** Decided; nothing is built. Rule 33's text in `AGENTS.md` changes when task OV5 of the overlay plan lands `overlay`.
- **Detail:** `2026-12-19-overlay-layer-design` sections 2.2 to 2.7 and 7; `2026-12-19-overlay-layer`.
---

<a id="d-view-16"></a>
### D-VIEW-16: Glass under labels is dimmed to a range they read on, never turned from light to dark

- **Date:** 2026-12-25.
- **Decision:** A floating tab bar's glass is drawn toward dark or toward light, whichever the labels of the tabs not chosen read better on (with the look's own colours its tone over a plain page of the theme), by the least share that gives those labels 3.1:1 over 27 backdrops (each channel at 0, a half and 1), at rest and under the pointer. It is worked out when the theme, the material or the level changes (`framebind-widgets/src/legible.rs`). The chosen tab's pill is opaque.
- **Why:** On real iPhones the chosen tab's blue label could not be seen over a blue page. Apple turns a small glass bar from light to dark by what lies under it (WWDC25, session 219), and asks for a dark dimming layer under clear glass over bright content (Human Interface Guidelines, Materials). Nothing here reads pixels back from the GPU at run time, so the turn is not possible and the dimming is.
- **Rejected:** another label colour over some pages (the page's colour is not known); a tone under each label (four pills in one bar); a flat dimming layer (it darkens a plain page too).
- **Cost:** Over a bright or strongly coloured page the bar is dimmer in dark, and lighter in light, than Apple's glass at the same step. An app's own label colour turns the bar to the side it reads on, which may not be the theme's; a middle grey that reads on neither gets a flat bar of the better side (2.8:1 or more for an opaque grey). An app's own `Hover` that hides the label is not put right, and its own accent is not checked against the pill.
- **Status:** Approved by the maintainer on 2026-12-26, in place of G12 a (content colour that adapts to the backdrop, 2026-12-14). They first chose a bar that turns light or dark by what lies under it, as Apple showed it in 2025. Measured the same day on macOS 27.3: Apple's glass does not turn any more, for the system tab bar, toolbar buttons and glass capsules, and its white label over a white page in dark reads at about 1.97:1 (the plan, "Execution notes"). Measured on 2026-12-28 in the Simulator: on iOS 27.0 and 27.2 Apple's tab bar does not turn either, on 26.5 it still does ([result](../benchmarks/results/apple/2026-12-28-tab-bar-ios27.md)). Its labels fall to 1.96:1 over white and 1.57:1 over green in dark; ours stay at 3.1:1. So this rule is what the newest Apple does, with a stricter floor, and the turning bar is closed. Built for the tab bar only, and there only where the label is in the pill (`TabBarStyle::label_in_pill`): the Glass look's floating bar, not the default look's.

<a id="d-view-17"></a>
### D-VIEW-17: The lists of 0.1.0 are in `framebind-widgets`: measured rows, pull to refresh in Material 3's form, grids and sticky headers

- **Date:** 2026-12-12 (the maintainer, on the eight questions of the lists plan, section 9); 2026-12-25 (the maintainer: all of the lists are in 0.1.0, none waits for a later release); the last three points of the decision were settled while building, 2026-12-25 and 2026-12-26.
- **Decision:**
  1. **Place.** `virtual_grid`, `grid` and `VirtualList::sticky_rows` are in `framebind-widgets`, not in the package R-OFF-11 as [D-SCOPE-17](#d-scope-17) had it: they need the crate's private scroller, and 0.1.0 comes before that scroller is public (R-CORE-25). The size of the release APK, read with the phone measure, decides whether a split is owed.
  2. **Row heights.** The app gives the estimate for rows not built (`row_height`); it is not worked out from the rows measured. The rows on screen stay where they are when a row above them changes height.
  3. **Refresh.** Material 3's form on every platform: the content stays still and an indicator comes down over it, with Material 3's distances. Accessibility services get an action "Refresh"; no key starts one, a named exception in the [component contract](component-contract.md), so a screen that expects a keyboard has a button.
  4. **Accessibility.** A grid is a list with item positions until a grid role exists.
  5. **Memory.** The wipe on moving to the background keeps the row heights of a measured list ([security](security.md)); `Debug` prints counts only.
  6. **Gallery and twins.** The screens are on a Lists page of their own. The Compose twin has the four screens that scroll; the Flutter and SwiftUI twins have the page's row only.
  7. **A pinned header is told once.** The copy at the top is hidden from accessibility services while part of the header's own row shows, and speaks for the header when none does. The plan had it hidden always; then nothing told the header of the section on screen.
  8. **A jump lands below the header.** `jump_to_row` and `animate_to_row` bring a row to rest right below the header pinned over its section. Compose's `scrollToItem` brings it to the top of the viewport, under the sticky header.
  9. **The indicator is a copy of Material 3's** in place, size, arrow and return, where the plan had another place, an icon that grows and a shrink of 150 ms.
- **Why:** An app needs these lists in its first version. One place for them keeps one scroller, one fling and one set of tests. Material 3's form is what the Android comparison draws, and an estimate given by the app makes a list behave the same on every run.
- **Rejected:** the grid and the headers as a package on a public scroller core (the core is a task of its own); the mean of the measured rows as the estimate (each new row would move every row below it); iOS's form of refresh, where the content's own bounce shows the indicator (it can follow with the Glass look); Ctrl+R for refresh; a wipe of the heights (the layout keeps the same sizes); a copy that is always silent; a jump that leaves the row under its header.
- **Cost:** Every app with a `virtual_list` links the sticky code; its size is not measured. A header's row is built twice while it is pinned, so its state has to live outside the row. On an iPhone and a Mac the refresh looks like Android's. `framebind-core` gained public items for the grid's arrows and the copy's reading order (`BuildCx::on_arrow_key`, `move_focus`, `move_focus_or_else`, `BuildCx::set_pinned`), where the plan expected no change in core.
- **Status:** Points 1 to 6 decided by the maintainer; points 7 to 9 were settled while building and may still change. Measured on the phone on 2026-12-26 and ahead of the Compose twin ([result](../benchmarks/results/android/2026-12-26-poco-lists.md)). Pull to refresh has no speed verdict, as its spinner moves in steps and Material's draws every frame; the maintainer accepted it as done the same day, an exception to [D-TEST-09](#d-test-09).

<a id="d-view-18"></a>
### D-VIEW-18: Three glass materials, Apple's regular by default, drawn by a model fitted to Apple's captures

- **Date:** 2026-12-14 (the maintainer: GP2 a of the glass plan), 2026-12-17 (the materials: Apple's as the default, and no frosted one) and 2026-12-23 (M1 to M10).
- **Decision:** The materials are `Regular` (the default), `Clear` and `Blur`. An app may set the level from Clear to Tinted (`Env::glass_level_override`); without it the level is Apple's default. `GlassModel` replaces the single knobs of `GlassStyle`, with its numbers fitted to captures of macOS 27.3. The slider shows no step (M6).
- **Why:** The first glass did not look like Apple's. No public API reads the system's slider.
- **Rejected:** A frosted material; a look option instead of a value in `Env`; growing the glass instance and keeping the old knobs beside the model.
- **Cost:** Breaking before 1.0. An app's glass and the system's bars differ when the user moves the system's slider.
- **Status:** In force, committed in `d2ecc1fca`. The plan says that the model replaces GP4 a (the level moves the tint only). GP9 a (the tint mixed in linear light) has no such record: in the code the glass instance has no tint to mix, the tone works on sRGB-encoded values, and the finished surface is blended over the frame in linear light.
- **Detail:** the glass plan, Task 14; `crates/framebind-look-glass/src/model/mod.rs`; [`reference/framebind-core.md`](reference/framebind-core.md) section 6.

<a id="d-view-19"></a>
### D-VIEW-19: Which system settings change the glass

- **Date:** 2026-12-14 (the maintainer: G3 b, G4 a and G5 a of the glass plan); 2026-12-26 (GP7).
- **Decision:** Reduce Transparency gives a frosted glass. Increase Contrast gives solid surfaces with a border. Power saving gives solid surfaces. The glass does not follow Android's `WindowManager.isCrossWindowBlurEnabled`.
- **Why:** WWDC25 describes the system's glass as frostier under Reduce Transparency. A solid surface takes away the whole cost of the glass under power saving. Phone makers switch Android's setting off on phones that can draw our glass, which does not use the system's blur.
- **Rejected:** Solid surfaces for Reduce Transparency; glass kept with a border for Increase Contrast; half the blur at 30 updates a second under power saving.
- **Cost:** The pass runs for users of Reduce Transparency. Under Low Power Mode an app's surfaces can differ from the system's bars.
- **Status:** In force. The point on Android's setting replaces GP7 a of 2026-12-14; it was taken with the maintainer's go-ahead and can be reversed. The values for Reduce Transparency are provisional. No Android host sends Reduce Transparency or Increase Contrast.
- **Detail:** the design section 17.6; `crates/framebind-look-glass/src/tokens.rs`; [`host-contract.md`](host-contract.md).

## Animation and frame scheduling

<a id="d-anim-01"></a>
### D-ANIM-01: No change, no frame; springs by default

- **Date:** 2026-11-09.
- **Decision:** When nothing animates and no input arrives, no frame is drawn. Animation uses springs by default (interruptible, keeping velocity when retargeted) and timed tweens where a fixed duration is needed; an animated value requests frames only while moving. The host schedules frames at timer deadlines (since 2026-11-11).
- **Why:** CPU and battery at rest.
- **Rejected:** A continuous frame loop.
- **Cost:** Every animation source must say when it wants a frame.
- **Status:** In force.
- **Detail:** Spec §4.2, §5; M2b plan, "Execution notes".

<a id="d-anim-02"></a>
### D-ANIM-02: Animated values are runtime-owned handles, not memos

- **Date:** 2026-11-11.
- **Decision:** Animation values are runtime-owned `Animated` handles stepped by `App::frame`. Timers set outside a frame count from the next frame. Clock jumps of more than 10 s back or 1 day ahead start a new base.
- **Why:** Memos must stay pure (D-VIEW-03).
- **Rejected:** Memos.
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** M2b plan, "Execution notes".

<a id="d-anim-03"></a>
### D-ANIM-03: Fling follows Android's spline

- **Date:** 2026-11-11.
- **Decision:** The fling follows Android's `OverScroller` spline (deceleration rate ln 0.78 / ln 0.9, inflexion 0.35, physical coefficient from ppi); an edge crossing hands its velocity to the overscroll spring.
- **Why:** The plan's "exponential decay, friction 0.015 per ms" was a plan defect: 0.015 is Android's scroll friction inside that spline.
- **Rejected:** Exponential decay.
- **Cost:** The fling tests compare against Android's physics, an Android piece left in `framebind-widgets` (`crates/framebind-widgets/src/scroll/spline.rs`) until the open-source split. Since D-ANIM-06 it is the fallback: on Android it runs only for a fling whose host start the core refuses (a ninth at once while all `MAX_HOST_FLINGS` slots are busy, or one asked for in the background); its tests and the pinned trajectory `the_spline_fallback_matches_its_record` keep it as it was.
- **Status:** In force as the fallback (where no host runs flings, and in tests); on Android the host runs the platform's scroller (D-ANIM-06).
- **Detail:** M2b plan, "Execution notes".

<a id="d-anim-04"></a>
### D-ANIM-04: Stepped animations sleep between steps

- **Date:** 2026-11-15.
- **Decision:** `Ticker::sleep(delay_ms)` lets a running ticker skip frames until a later one, asking for none meanwhile. The spinner steps 8 times a second; the indeterminate progress bar 32 times a second, or 16 while `Env::power_saving` is true (battery saver on, or a low-RAM device on Android).
- **Why:** On the 120 Hz test phone a showing spinner cost 516 CPU ticks in 10 s (about 52% of one core); with `Ticker::sleep` it costs 66 (about 7%). 32 lines up with the spinner's steps. With battery saver the bar costs 87 ticks in 10 s.
- **Rejected:** One step per display frame.
- **Cost:** A frame costs more CPU time when frames are spaced out (about 8 ms at 30 a second against 4.3 ms at 120; not traced). `sleep` rounds to f32 ms, hence a 1 ms slack; an absolute `sleep_until` is a backlog item.
- **Status:** In force (P2, committed in `1f3cd219`).
- **Detail:** P2 plan, "Execution notes", "`Ticker::sleep` and `Env::power_saving`" and "Task 8".

<a id="d-anim-05"></a>
### D-ANIM-05: A frame-rate hint for the display (planned; moved later on 2026-11-16)

- **Date:** 2026-11-15.
- **Decision:** The host will tell Android the rate the picture really changes at (a stepped animation's rate; the full rate while touched or flinging; nothing at rest). It is roadmap item 11, right after P2 and before milestone 2.5.
- **Why:** The test phone's panel has four fixed modes (30, 60, 90, 120 Hz) and stays at 120 Hz while a spinner or the bar shows (it drops to 60 Hz by itself only at rest; measured 2026-11-16, correcting the earlier "120 Hz at rest"); the panel is a large part of the power used while a loading indicator shows.
- **Rejected:** Relying on Android's guess from the present rate.
- **Cost:** Hysteresis and mixed rates are to be designed in its spec.
- **Update (2026-11-16):** The maintainer moved it later. It is no longer first after P2; it is built with the rest of Android v1 (roadmap phase 3). The phone probes of that day are the reason it is not urgent: lowering the panel from 120 to 60 Hz changed the app's CPU by nothing (spinner 63–66 ticks in 10 s either way), only a `FIXED_SOURCE` vote moves this panel, and never below 60 Hz, so the gain is the panel's own power while a loading indicator shows. The design stays as a draft (frame-rate hint spec); its ten decisions are not taken.
- **Status:** Planned, for roadmap phase 3.
- **Detail:** Roadmap item 11 (R-CORE-1).

<a id="d-anim-06"></a>
### D-ANIM-06: On Android the fling comes from the platform's own scroller

- **Date:** 2026-11-16.
- **Decision:** On Android a scroll view's fling takes its motion from the platform's own scroller (`android.widget.OverScroller`, driven by the host), so a list glides as that phone's own lists do, whatever its maker tuned. The in-tree copy of stock Android's spline (D-ANIM-03) stays as the fallback and for tests. Each later host supplies its platform's glide the same way (iOS: the system's deceleration, D-IOS-10).
- **Why:** The maintainer chose it after the native comparison. Measured on the test phone: our fling is stock Android's exactly (2,353 dp in 1.65 s for a 4,240 dp/s release; the spline predicts 2,387 dp in 1.61 s), but the phone's platform list runs about 3 s with a distance linear in the speed (1,944 dp for the same release). A probe of the public `OverScroller` on that phone gave the same tuned curve (1,965 dp, finished at 2.74 s, velocity decaying by 2.15 per second; `finalY / v` 0.457–0.464 s from 923 to 8,000 dp/s), while `ViewConfiguration.getScrollFriction()` still reads the stock 0.015. So a maker's tuning cannot be read from a constant; only running the platform's scroller reproduces it.
- **Rejected:** Copying this maker's curve (wrong on other makers' phones); keeping the stock spline everywhere (our lists stop sooner than every other app's on such a phone).
- **Cost:** One JNI call per frame from Kotlin to Rust while a fling runs (`nativeFlingSamples`, before `nativeFrame`), whatever the number of flings, and none at rest; the core never calls into the host. Starts and stops go out as two `PlatformRequest` variants on the existing request queue. `OverScroller` keeps time in whole milliseconds, as every platform list does; when the pinned millisecond is within 1 ms below the frame time (the remainder in `[0, 1 ms)`), Kotlin adds the speed times that remainder, at most to the fling's final position (the sub-ms correction, spec §4.2), which removes the uneven 1 ms steps the platform's own lists show; otherwise it reports the scroller's position as it is. Tested with a fake scroller; not measured on the phone. The scroll view keeps its own edges: it places the crossing between two reports and hands that speed to the overscroll spring (spec §6). A late frame shows where the platform's scroller is by then, as a platform list does, not a step capped at 64 ms.
- **Status:** Built, and proven on the phone with debug builds (2026-11-17); the release-against-release comparison is open (R-DX-7), so by AGENTS.md rule 17 it is not done. The Rust side is in `6c242467`; the Kotlin host is in `0348632e`. Where no host runs flings (tests, other hosts) the spline of D-ANIM-03 runs. The proof against the native twin's `ListView`, medians of three runs ([results](../benchmarks/results/android/2026-11-17-platform-fling.md)):
  - One fling after a 100 ms swipe: 212 dp, gallery 959.6 dp and its last frame 2,310 ms after the release, twin 969.6 dp and 2,318 ms; 424 dp, 1,931.0 dp and 2,635 ms against 1,917.3 dp and 2,645 ms; 636 dp, 2,900.0 dp and 2,806 ms against 2,939.7 dp and 2,830 ms. Within 1.4% in distance and 24 ms in the last frame at every speed, each release placed within 30 to 40 ms (the pass rule: 5% and 100 ms). Before this work the gallery flung 2,353 dp in 1.65 s for the 424 dp swipe.
  - The budget: `frames=120`, `ui_avg_us` 501 to 946; settled 102.5 MB PSS and 82.4 MiB GPU memory.
  - The List page against the twin (ten flings in 30 s): 3,198 frames against 3,227, none dropped on either side; CPU per presented frame 6.18 ms against 8.64 ms. The gallery's frames per fling do not read behind the twin's (the window counts above; after one release, 277, 316 and 337 against 279, 319 and 341, a gap inside the release's placement), so plan task 9 did not run.
  - Not checked on the phone: the look by eye (scripted checks only: a fling into the top end returns to the start position, a touch during a fling stops it without a tap, no crash; the maintainer's look is to do), a fling into the bottom end, a horizontal strip (the X-axis path has run only in unit tests), an accessibility page during a fling, a real finger's release.
- **Update (2026-11-20):** the platform's fling counts from the finger `Up`'s event time, not from the moment Kotlin handles the `Up` (spec §4.3, amended). The old rule reported 0 for a frame not after the scroller's start, so an `Up` handled between a vsync's time and its frame callback left that frame with nothing to draw: one slow frame of three refreshes at a fling's start (release baselines, sets b and c). The platform's own `ListView` starts from the handling time too and shows the same frame less often. Rust sends the `Up`'s time with the start request, checked against the last frame's time; Kotlin uses it when it is 0 to 50 ms before the start and adds the travel at the current speed over that lead. The distance and the scroller's own curve do not change.
- **Update (2026-12-01):** the maintainer kept the platform's scroller as the default and added an app choice of the in-tree spline. The default does not change: an app with no call, or one that chose `FlingCurve::Host`, runs flings with the phone's own `OverScroller`. `framebind_android::AppConfig::with_fling_curve(FlingCurve::Spline)` makes the host set the app's fling config to `Spline` on every phone, keeping the platform's minimum and maximum fling speeds from `ViewConfiguration`; the core then sends no `PlatformRequest::FlingStart` and Kotlin's `PlatformFlings` stays idle. A curve the host does not know (`FlingCurve` is `#[non_exhaustive]`) counts as the default. The lab key `fling=spline` in `debug.framebind.renderer` (read only with the lab override) makes the app use the spline for a run, so the gallery can be measured on a phone with either curve; any other `fling=` value is ignored and counted. Why the option exists: on the Poco X8 Pro the maker's tuned scroller glides about three times as long as Compose's spline on slow swipes (a 300 ms feed swipe: about 2.0 s in motion against 0.7 s), and the card feed used about twice the CPU of the Compose twin over the window, because it drew 3.4 times as many frames, each frame cheaper ([results](../benchmarks/results/android/2026-12-01-poco-feed-vs-compose.md)). That is the phone's own list behaviour, not a defect, so the default stays; an app that prefers the same glide on every phone, or a lower frame count on such a phone, chooses the spline. Not measured: the gallery on the spline against the twin on that phone.
- **Detail:** design, plan ("Execution notes"), [results](../benchmarks/results/android/2026-11-17-platform-fling.md); [first readings](../benchmarks/results/android/2026-11-16-first-readings.md), "One fling, distance and duration".

---

## Performance targets and budgets

<a id="d-perf-01"></a>
### D-PERF-01: Starting budgets

- **Date:** 2026-11-09.
- **Decision:** CPU work per frame under 4 ms (120 Hz headroom); the idle app under 100 MB PSS; at most 5 MB per phone for the v1 app, and any milestone that grows it by more than 1 MB is flagged; each new crate's size cost is measured when added.
- **Why:** The maintainer's goal: smaller than a Flutter app and close to a native Kotlin app.
- **Rejected:** Nothing recorded.
- **Cost:** Size headroom is small: about 4.84 MB was used with P2 (2026-11-15).
- **Status:** In force.
- **Detail:** Spec §4.3.

<a id="d-perf-02"></a>
### D-PERF-02: The target is "the same as native, or better"

- **Date:** 2026-11-14.
- **Decision:** An app on this framework should use no more memory, CPU and battery than the same screen written as a native Android app (Kotlin with platform views), and less where it can. Flutter and React Native are context, not the bar.
- **Changed 2026-11-20:** the native Android app that is measured is the Jetpack Compose twin (D-TEST-09). The platform-views twin, frozen at three pages, stays as the leanest reference. The bar does not change: no more memory, CPU and battery than the native screen, and a measure that reads behind is an open defect.
- **Why:** The project's goal: the same as native, or better.
- **Rejected:** "Better than Flutter or React Native" as the target.
- **Cost:** Each comparison needs a native reference app on the same phone; app size (about 4.84 MB against 21 KB) stays behind native as a fixed cost.
- **Status:** In force.
- **Detail:** [`framework.md`](framework.md), "The target"; `2026-11-14-memory-optimisation`.

<a id="d-perf-03"></a>
### D-PERF-03: Frame-time and memory budgets for each change

- **Date:** 2026-11-13 (P1), 2026-11-14 (P2).
- **Decision:** On the test phone the List page fling stays at `frames=120` with `ui_avg_us` under 1,000 (P1 also required `ui_p99_us` under 2,500), and settled memory stays within 3 MB of 102 MB PSS and 82 MB GPU memory.
- **Why:** Baselines measured before each phase: about 800 / 1,900 µs (2026-11-13) and 102 MB / 82 MB (2026-11-14).
- **Rejected:** Nothing recorded.
- **Cost:** A device run per phase.
- **Status:** In force.
- **Detail:** Components design §6; P2 plan, "Global Constraints"; `AGENTS.md`, verification step 11.

<a id="d-perf-04"></a>
### D-PERF-04: Zero UI-thread heap operations per steady frame; no frame at rest

- **Date:** Date not recorded (made true by 2d-3's scene recycling, 2026-11-12).
- **Decision:** A steady frame does no UI-thread heap operation, and nothing requests a frame at rest. Tests count allocations.
- **Why:** No allocator work or fragmentation in repaints and stepped animations; about 0% CPU at rest. It holds for a steady frame: a frame drawn while nothing is created or removed (an animation step, a repaint). A fling or a spring still writes a signal each frame and allocates; an allocation-free `Signal::set` is a backlog item.
- **Rejected:** Nothing recorded.
- **Cost:** Scenes are recycled through the render thread; a ticker that sets a signal each frame still allocates (about 12 operations a frame), so the spinner keeps its phase in a `Cell` until an allocation-free `Signal::set` exists (backlog).
- **Status:** In force.
- **Detail:** `AGENTS.md` rule 11; M2d-3 plan, "Scenes are recycled through the render thread"; [`framework.md`](framework.md).

<a id="d-perf-05"></a>
### D-PERF-05: Debug APKs on an optimised `android-dev` profile; budgets from release

- **Date:** 2026-11-13.
- **Decision:** Debug APKs build Rust with `android-dev` (`opt-level = 2`, debug assertions and overflow checks on). Profile on it; take budget numbers from a release build.
- **Why:** Unoptimised, a frame took several times as long as in release, which hid the real costs when profiling.
- **Rejected:** Unoptimised debug APKs.
- **Cost:** Debug builds are slower to compile.
- **Status:** In force. No release baseline is recorded: today's budget baselines (102 MB PSS, 82 MB GPU memory, `ui_avg_us` under 1,000) were measured on the debug APK, so a budget check compares a debug build until release baselines exist (`status.md`, open items).
- **Detail:** `Cargo.toml` `[profile.android-dev]`; commit `94379c76`.

<a id="d-perf-06"></a>
### D-PERF-06: An in-tree hasher for hot internal maps

- **Date:** 2026-11-13.
- **Decision:** Internal hot maps (glyph atlas, per-frame element maps) use an in-tree FxHash-style hasher; maps keyed by an app's text keep SipHash.
- **Why:** Profiling showed about 20% of the UI thread's frame in hashing glyph keys. Reason for keeping SipHash on text keys not recorded.
- **Rejected:** SipHash everywhere; a hashing crate (no new dependency).
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** Commit `94379c76`.

<a id="d-perf-07"></a>
### D-PERF-07: An APK carries only what its phone and its app use

- **Date:** 2026-11-16.
- **Decision:** Nothing an app or a phone cannot use is packaged. First step, done: an APK carries one processor type, `arm64-v8a` by default; `scripts/build-android.sh --abi x86_64` builds for the emulator, `--abi all` packages both, `--abi device` asks the attached device (Gradle property `framebind.abis`). Next: a size audit of the app's library (what an app that does not use a widget, an icon or a text feature still pays for), then whatever the audit shows can be dropped by the linker or put behind an opt-in package (D-SCOPE-13, D-SCOPE-17).
- **Why:** The maintainer saw 16.50 MB for the debug gallery in the phone's settings against 2.68 MB for the native twin, and decided that the framework must not bundle unused code into the APK. That debug APK carried the library twice (6.46 MB for `arm64-v8a`, 7.22 MB for the emulator's `x86_64`), and the release APK was 10.24 MB for the same reason. With one processor type the same day: debug APK 9.12 MB, release APK 4.87 MB (library 4.78 MB).
- **The rule for packages and plugins (the maintainer, 2026-11-16):** a library, package or plugin an app does not use adds nothing to its APK. An app's `Cargo.toml` and Gradle modules name what it uses; nothing else is built in, the linker drops unused code inside what is named, and R8 does the same for the Kotlin halves. The audit checks that this holds (for example that the bundled icons, the widgets and each plugin cost nothing when unused).
- **Rejected:** Packaging both processor types in every build (what the script did until today).
- **Cost:** An emulator build needs `--abi x86_64`. A store release for more than one processor type needs per-type packages (an app bundle or split APKs), which is not set up.
- **Status:** In force for the processor type (`efbf6bf8`); the size audit of the app's library is planned work under this decision, not an open defect (closed as an open item in the sweep of 2026-11-19).
- **Detail:** `scripts/build-android.sh`; `android/gallery/build.gradle.kts`; [first readings](../benchmarks/results/android/2026-11-16-first-readings.md).

<a id="d-perf-08"></a>
### D-PERF-08: The cost model is `Scene::cost` and `Scene::cost_for`, area per shader class

- **Date:** 2026-11-24 (renderer stage 0, tasks 1 and 4; the maintainer approved the names on 2026-11-24).
- **Decision:** `framebind_render::scene::Scene::cost(surface: Size) -> FrameCost` is public and reads what a scene costs the GPU as area per shader class: `opaque_flat` (0 unless `cost_for` prices stage 2, below), `blended_plain`, `rounded`, `shadow`, `glyph`, `color_glyph` and `line`, each a `ClassCost { instances, area_px }`, plus `outside_clip`, `surface_px`, `instances`, `instance_bytes`, `batches`, `draws` and `clip_runs`, and `FrameCost::overdraw()` (the shaded area over the surface's). Both structs are `#[non_exhaustive]`, `Copy`, `Default`, with public fields and a `const fn new`, and `framebind-core` re-exports them. It allocates nothing. The gallery's List-frame meter reads it and has no clipping arithmetic of its own; every number it asserted is unchanged.
- **Why:** The meter's arithmetic (a quad's area inside its clip and the surface) answered the question that found the GPU energy fixes, and every later stage needs it for all kinds and in more places: the scene set's exact costs and each stage's gate. One implementation in the crate that owns the scene serves every caller. Today those are the gallery's meter and tests. `framebind-core` re-exports `FrameCost` and `ClassCost` but not `Size`, so a crate with no edge to `framebind-render` can read a cost but cannot call `Scene::cost`; the public API is not widened for that.
- **Area, not fragments:** the model counts the continuous area of each rectangle, clipped. Helper lanes, edge rasterisation and the GPU's own culling are not modelled, and each is below the percent that a stage's gate is read at. A fragment count would need the rasteriser's rules for every driver.
- **Weights:** per-class weights are not in the API. They are calibrated on the phone (one full-screen scene per class, in replay mode) and stay in the lab; until they exist a gain is stated as area moved between classes, not as energy. A weight in a public type would be a claim about every GPU.
- **`Scene::cost` stays a `Scene` method** where `Scene::instances` moved to `framebind_render::testing` (D-API-18): it reads a scene's own state and is not a view of test-only internals, so rule 93 does not move it. Its callers today are the gallery's meter and tests.
- **Per-config form (2026-11-25, renderer stage 1 task 6):** `Scene::cost_for(surface: Size, config: &RendererConfig) -> FrameCost` is public and gives the cost of the scene as the renderer draws it under `config`; `Scene::cost` stays and is the scene with every stage off. With `RendererStage::ClampedClip` on and `RendererStage::PositionCoordinates` on too (the backend ignores stage 1 without it; `RendererConfig::clamps_clip` is the one rule, and a test compares it with the backend's `clamped_plan` for every pair of stage choices), a quad, shadow, glyph or colour glyph counts its area inside the clip snapped to whole pixels and none of it is `outside_clip`; a line inside its snapped clip counts its whole quad and has no `outside_clip` area; a line that crosses its clip keeps its areas and its test; `draws` rises by one for each change of route within a batch of lines (`lines::extra_line_draws`). The snapped clip holds up to half a pixel more than the clip's own area per edge, so a class's area can rise while the total rasterised (classes plus `outside_clip`) never does. Instances, bytes, batches and clip runs do not depend on the config. `cost_for` sees no ring, so it counts every line, as `cost` ignores what the ring drops. `FrameReport::cost` is priced through the crate-private `Scene::cost_routed` with the routing the backend draws with (the clamped set only while it exists and draws, and the lines the ring keeps; `report_routing` is that choice, pure and tested), so the config alone is not what the report reads. The report can differ from what the config asks for for two reasons: stage 0b's pipelines could not be made (`clamped_plan` then refuses to draw the clamped set, because it draws only while 0b's pipelines are in use), or the clamped set itself could not be made; `cost_for` prices what the config asks for, and a device that cannot make these sets draws as `Scene::cost` prices. No new class: the saving shows as `outside_clip` area removed. Modelled on the scene set (rasterised area summed over each scene's frames, Poco configuration): S1 List 7.2% less, S2 Card feed 5.1%, S6 Small change 3.2%, S7 Transition 2.5%, S3 Stacked sheets 2.2%, S4 Text page 1.0%, S5 Form 0; draws do not change in any scene, since none has a line batch that routes both ways. The modelled-cost test with the Poco's weights (`clamping_lowers_every_modelled_cost`) waits for stage 0 task 22.
- **Rejected:** a free function (`cost(&scene)`: the scene is the thing measured, as with `instance_counts`); a heap-allocated list of per-instance costs (the meter and the report need sums); public weights. For the per-config form: a field on `FrameCost` that says which routing priced it (the report line is numbers only, and the caller knows the config); a `Scene::cost` that takes the config (a breaking change of a public signature the List meter and the gallery tests use).
- **Cost:** About 400 lines in `cost.rs` and one more public module of the render crate (22 names in its public-API list). A stage that adds a class adds a field and keeps the others.
- **Under stage 2 (2026-11-26, renderer stage 2 task 11):** `Scene::cost_for` under `RendererStage::OpaquePath` (with stage 1 and stage 0b) prices the frame the packer cuts. `opaque_flat` is each interior's whole pixels, as one `OpaqueInstance`; each strip is a quad instance in its quad's own class over the quad's raster within the strip. `instances`, `instance_bytes` and `draws` are the cut frame's, and `draws` is the draw plan's count: the quads are drawn by run, found by the packer's own run rule (`RunBuilder`, with a sink that counts and allocates nothing), so a run that reaches into the next quad batch is one draw; each run with pieces is one draw, in runs each run with interiors is one more, with depth pass A is one. S1's draws: 2 before stage 2, 3 with depth, 5 in runs. The area under a later interior goes to `FrameCost::hidden` (D-PERF-09). `Scene::cost` and the backend's `FrameReport::cost` do not price stage 2, so with the opaque path on the report's `opaque_flat` and `hidden` read 0 and its instance counts are the uncut frame's. Cost: the hidden-area search takes time for each pair of a primitive and a later quad whose bounds meet, so `cost_for` under stage 2 is for tests and tools; it allocates nothing and holds at most `MAX_OPEN_BOXES` (64) boxes.
- **The Poco's weights (2026-11-28, renderer stage 0 task 22):** fitted on the Poco X8 Pro from the calibration scenes under replay ([results](../benchmarks/results/android/2026-11-28-poco-weights.md)), each weight the median over five runs of (scene − empty) in the same app start: draw 375.5 ns; per px² `blended_plain` 0.06842, `rounded` 0.07153, `shadow` 0.28753, `glyph` 0.03423, `line` 0.17897, `opaque_flat` 0.01638 (corrected the same night: the first fit, in `96467290`, mixed the Lab list's scroll windows into the shadow scene). Three classes have no calibration scene and take a bound chosen so that gate C (the measured fall at least half the modelled saving) is stricter with it: `color_glyph` the glyph weight (design §9.1 counts both glyph kinds as one class), `outside_clip` the plain weight (every shader with a clip test discards first, so an outside fragment runs no more than a plain one), `hidden` 0 (a rejected fragment is not shaded). The table is a test table in the gallery (`tests/scene_set/weights.rs`), not public, as above; the golden file pins each scene frame's modelled cost under stage 0b, stage 1, and stage 2 with depth and in runs (`modelled` lines). Stage 2's predicted amount in gate B is a frame's flat area times (the plain weight less the flat one) plus its hidden area times the plain weight. One weight per class serves every config, so a change in a class's cost per pixel between configs is not priced: on the Poco stage 1's clamped shaders make a plain pixel about a fifth cheaper (no clip test, no `discard`), and stage 1's modelled saving is below its measured one. Stage 1's "predicted amount" in gate B is a scene's outside-clip area times the `outside_clip` weight.
- **Status:** In force. Built 2026-11-23 (the arithmetic, crate-private), 2026-11-24 (public, with the meter on it), 2026-11-25 (the per-config form), 2026-11-26 (stage 2) and 2026-11-28 (the Poco's weights, a gallery test table).
- **Detail:** stage 0 plan, tasks 1 and 4; stage 1 plan, task 6; stage 2 plan, task 11; design section 9.1; [`reference/framebind-render.md`](reference/framebind-render.md), "Cost model", "Cost under stage 1" and "Cost under stage 2"; `crates/framebind-render/src/cost/opaque.rs`.

<a id="d-perf-09"></a>
### D-PERF-09: The hidden class: area the depth test removes under stage 2

- **Date:** 2026-11-26 (renderer stage 2 task 11 of `2026-11-24-renderer-stage-2`; the name `FrameCost::hidden` approved by the maintainer on 2026-11-24).
- **Decision:** `FrameCost::hidden` is the area of fragments that the depth test rejects before they are shaded because the interior of a primitive of the same or a later number covers their pixels (stage 2 with depth). The area is taken out of the class the fragments would be shaded in, so `overdraw` does not count it, and `hidden.instances` counts the instances with any such area. An interior under a nearer interior stays in `opaque_flat`, as the reference counts pass B only. It is 0 in runs and with the stage off. Depth is assumed unless the config forces runs with the lab override or the frame needs more than `MAX_DEPTH_SEQUENCE` numbers. The model's area equals the reference's `OpaqueRendered::hidden_under_interiors` within 1 px² on whole-pixel scenes and within 0.2% on the scene set (0.075% at the first measure, when the model priced an edge between pixels by area; since 2026-12-09 it counts a rectangle's pixel centres, as the reference draws it, and the largest measured is 0.000%).
- **Why:** gate B's inputs need the area stage 2 stops shading, per scene; stage 0's `hidden_writes` is an upper bound that counts every covering write.
- **Measured (host, the reference renderer):** hidden area as a share of the shaded area: S1 0.0%, S2 39.3%, S3 37.2%, S7 41.5%; S1 is 89.6% to 91.2% drawn flat; a card's shadow is 63.8% (Poco configuration) and 64.6% (Pixel 6 configuration) hidden over its whole extent, the model within 0.01 points of the reference (the design predicted about 63%).
- **Rejected:** a per-frame hidden count taken from a depth buffer (the model has none); counting hidden area in runs (nothing is hidden there).
- **Cost:** a second search over later quads per instance in `cost_for` under stage 2; a cut frame that the ring would pack unsplit is still priced as cut.
- **The device's count (2026-11-26, stage 2 task 12):** `FrameReport::hidden_pixels` is the device's number for `FrameCost::hidden`: one occlusion query around pass B of a depth frame the app drew, sampled once a second while the report is on (a pool of `MAX_OCCLUSION_QUERIES`, 4; `OCCLUSION_SAMPLE_INTERVAL_NS`, 1 s). `hidden = drawn - passed`, where `drawn` is the area pass B rasterises before the depth test as the cost model prices it (every class but the interiors, one linear walk in runs order, no allocation, on the sampled frame only) and `passed` is the samples the query counts. It is an estimate: the area is continuous and the query counts samples, so each primitive's edges move it by up to half a pixel for each pixel of edge in either direction, and the clamp at 0 keeps only the upward errors (the host's bound on the Poco: S1 at most 50.7 k px, S3's dialog frame 50.1 k px; observed on the host between -8.5 k and +2.9 k px on S1 and -194 px on S3); instances the ring dropped are counted. It is exact in `passed` with `occlusionQueryPrecise`; without it the field is the whole area when no sample passed and `None` otherwise. The number is that of the last sampled depth frame whose result was read, never more than two intervals old, and `None` after a sampling second with no depth frame of the app. Lab draws, replay, the partial check's redraws and the retention check carry no query; an armed `identity=partial` frame is sampled as any frame. Rejected: pricing `drawn` from the backend's report (it prices stage 1, so it counts pass A's interiors as drawn); a raw `passed` count in the report (a new public field, not asked for).
- **Status:** In force (2026-11-26), and the count ran on the Poco X8 Pro in sitting 2 (`benchmarks/results/android/2026-11-27-poco-round-sitting2.md`, depth mode, `occlusion_precise=1`): S3's dialog frame read `hidden_pixels=4879853` against about 4.82 million from the host's cost model (within about 1%), and S1 read `hidden_pixels=3188` on each of three List flings, inside the bound above. Stage 2 has been the default since 2026-11-30 (D-RENDER-18).
- **Detail:** `crates/framebind-render/src/cost.rs`, `cost/opaque.rs`, `cost/tests/opaque.rs`; `crates/framebind-gallery/src/tests/scene_set/opaque.rs`, `scene_set/opaque/card_shadow.rs`, `scene_set/opaque/edge_error.rs`; `crates/framebind-render/src/vulkan/occlusion.rs`, `report.rs`; `docs/architecture.md` §14 (`MAX_OPEN_BOXES`, `MAX_OCCLUSION_QUERIES`, `OCCLUSION_SAMPLE_INTERVAL_NS`, `MAX_HIDDEN_AGE_NS`).

<a id="d-perf-10"></a>
### D-PERF-10: The transition's verdict against the Compose twin is read per push-and-pop cycle

- **Date:** 2026-12-06 (the maintainer).
- **Decision:** The rule 17 verdict of the transition against the Compose twin is read per push-and-pop cycle: the GPU energy of a measured window above the floor, divided by the number of cycles the window holds, the gallery's mean against the twin's, as a ratio with an approximate 95% interval. Level when the interval includes 1, behind when it lies above 1, ahead when it lies below 1. The per-presented-frame number stays in the results beside it; it is no longer the verdict. The reader prints the per-cycle section after the per-frame one (`scripts/lab-energy-cycle-report.ts`), and probe 11 is the run built for it.
- **Why:** The gallery's motion stops at half a pixel from rest (`settle::spring_toward`) and presents 2 to 3 frames fewer than the twin for the same motion: 44 frames a cycle against 47 in the last cycle of every probe 9 arm (GPU-gap plan, 12.1). Fewer frames are less work, and the per-frame measure counts them against the gallery by a factor of 1.064. A cycle is the same user work in both apps.
- **Rejected:** Per presented frame, as agreed in section 11 of the dim-without-blending design; it stays in the results as the second number.
- **Cost:** A per-cycle measure needs the same tap schedule in both apps and a count of cycles per arm. The probe gives both: each transition arm taps "Open" and Back on the same 4 s slots and writes its cycles as `flings=` in its meta file.
- **Status:** In force (2026-12-06). No run of probe 11 exists.
- **Detail:** `android/lab-energy/.../ArmPlan.kt` (`ELEVEN`), `scripts/lab-energy.sh` (`--probe 11`), `scripts/lab-energy-cycle-report.ts`, [`benchmarks/README.md`](../benchmarks/README.md), "Probe 11".

<a id="d-perf-11"></a>
### D-PERF-11: Each present on Android 13 and later asks for its vsync's present time, from a Rust vsync callback

- **Date:** 2026-12-08 (the maintainer chose fix F7 and the Rust route).
- **Decision:**
  - On Android 13 (API 33) and later, the vsync callback that drives frames is the NDK's `AChoreographer_postVsyncCallback`, posted from Rust (`framebind-android`, `jni_exports/choreographer`). The six NDK functions are found with `dlopen` and `dlsym`, because minSdk is 30 and the link stubs lack them. The callback calls the activity's `doFrame`, so fling sampling, the bar icons and the scheduling stay in Kotlin.
  - Each frame asks for its vsync's present time minus half a vsync period, through `VK_GOOGLE_display_timing` (`Backend::draw_at`, `RenderThread::submit_at`, `HostCore::frame_at`).
  - Android 11 and 12 (API 30 to 32) and the delayed (deadline) frames keep Java's `Choreographer` and send no time.
  - `RendererStage::PresentTiming` (on by default; `timing=0` in `debug.framebind.renderer`) turns the time off for an A/B.
- **Why:**
  - A Perfetto trace on the Poco (2026-12-08) showed 16 of 80 gallery push frames shown one refresh early, each run of them ending in a 16.6 ms interval. The Compose twin had none.
  - SurfaceFlinger holds a buffer with a vsync id (HWUI's) until its time, and shows the gallery's Vulkan buffers, which carry neither, at the first composition after they are ready.
  - Half a period, because SurfaceFlinger holds a transaction while its wanted time is at or after the composition's expected time (`transactionReadyTimelineCheck`, AOSP), and holds HWUI's frames by the same half-period test (`frameIsEarly`). The exact time would make every frame a refresh late.
- **Rejected:**
  - The Kotlin route (`Choreographer.postVsyncCallback`, API 33), smaller and with no `unsafe`; the maintainer chose the Rust route (D-PLUGIN-15).
  - A new field on `FramePacket`, a breaking change that would edit the Metal backend's files. The time travels beside the packet instead.
  - A frame-rate vote at `Down` (F2): the touch boost already starts the 120 Hz switch within 0.1 to 7.3 ms of the input.
- **Cost:**
  - `unsafe` and `dlsym` in `framebind-android`, and a JNI call per frame into the activity, with refs and the method ID cached once and no heap operation per frame (rule 11).
  - libvulkan turns on the window's frame timestamps at the first timed present: a per-frame cost not yet measured.
- **Status:** Built, reviewed and fixed on 2026-12-08 (one review, one fix round). The review found that Android's `Surface` keeps the last wanted time for every later buffer (`Surface.cpp`), so after a timed present the next untimed one sends `1 << 63`, which libvulkan's cast turns into `NATIVE_WINDOW_TIMESTAMP_AUTO` (`window.h`). Measured on the Poco on 2026-12-10 ([results](../benchmarks/results/android/2026-12-10-poco-f7.md)): SurfaceFlinger held 1,041 gallery frames once each, about 4.15 ms before their composition, and the gallery's late push and pop starts were level with the Compose twin's (6 and 3 of 30 against 7 and 3; with the time off, 10 and 16), with CPU per frame not above the time-off arm.
- **Update (2026-12-27): while a finger is down the frame is Java's.** The route above had a cost nobody had seen. Android delivers a finger's moves in Java's `Choreographer`, at the start of its vsync, and the NDK's callback is another choreographer's of the same thread: which of the two runs first differs from vsync to vsync. In two traces of ten flings each (the Poco, release, List page, Glass and Soft) the vsyncs of the drags delivered 150 moves and 11 of them were drawn in their own vsync, the others one later. A move drawn in time, then a vsync whose move Android held back (it was under 5 ms old), then a move drawn a vsync late are three refreshes without a frame: that is three of the four late frames of the two traces (`slow_at_burst_start`); the fourth is a move drawn a vsync late while the panel was still at 60 Hz. With the finger down, on API 33 and later, the frame is now posted with `Choreographer.postVsyncCallback` (`TimedVsync`), which runs after the input of the same vsync and has the present times (`nativeVsyncTimes`); a vsync has one frame (`FrameScheduling.onFrame`). From the finger's lift on, a glide's frames are the NDK callback's as before. Kotlin, as D-PLUGIN-15 allows where Android has no native way: an activity's window gets its input in Java's `Choreographer` only. Rejected: the NDK's `AInputReceiver_createBatchedInputReceiver`, which batches input on an `AChoreographer` (API 35 and later, so Android 13 and 14 would keep this route too; it takes a surface control of the app's own and a token from Java, so the app would draw and take its touches beside the window's surface); `requestUnbufferedDispatch` (each touch sample as it comes, without Android's resampling, and more work for each frame); a callback posted in every vsync of a drag (the order still differs, so the gap stays). Measured on the Poco the same day ([results](../benchmarks/results/android/2026-12-27-fling-start.md)): in a trace of ten flings of the Glass List all 64 vsyncs that delivered a move drew it, and no interval was over 20 ms. In an A/B of 20 flings a page and arm, few for a fault this rare, `slow_at_burst_start` is 0 on both pages with the fix, and 3 on the Glass List and 0 on the Soft one without it; the processor time for each frame is level. The drag draws as many frames as before (`input_paced` is no lower): a refresh with no move has nothing to draw in either build.
- **Detail:** first-frame plan, sections "M3, read" and "F7, the build"; [results](../benchmarks/results/android/2026-12-08-poco-session.md).

---

## Memory

<a id="d-mem-01"></a>
### D-MEM-01: Window surface, minimum swapchain images, no hardware acceleration

- **Date:** 2026-11-14.
- **Decision:** The host draws into the activity window's own surface (`Window.takeSurface`) instead of a `SurfaceView`; the swapchain asks for the driver's minimum image count (at least 2); the host's activity sets `android:hardwareAccelerated="false"`. A debuggable build fails at start when the activity is hardware accelerated or lacks the needed `configChanges`.
- **Why:** Measured on the test phone, settled PSS went from 127–136 MB to 108.5 MB and GPU memory from 116.5 MB to 82.4 MB, with no change in frame times. The minimum already counts the compositor's buffers and the frame loop holds one image, so one more image only cost 14 MB. With hardware acceleration Android preloads its own renderer with a GPU context of about 10 MB.
- **Rejected:** `SurfaceView`; minimum + 1 images.
- **Cost:** The content view never draws; the bar backgrounds and the graphics-failure message needed new paths; extra device checks (split screen, 3-button navigation, API 30 and 34 emulators) were never run.
- **Status:** In force. Committed in `210965ef`.
- **Detail:** Memory plan, "Task A"; `crates/framebind-render/src/vulkan/select.rs` `choose_image_count`; `android/host/src/main/java/dev/framebind/host/HostActivity.kt`.

<a id="d-mem-02"></a>
### D-MEM-02: System fonts mapped read-only by in-tree code

- **Date:** 2026-11-14.
- **Decision:** Font files are mapped read-only (`mmap`) by our own small code in `framebind-android` (`mapped_file.rs`), only from `/system`, `/system_ext`, `/product` or `/vendor`; `framebind-text` takes shared bytes (`FontData`) and stays free of `unsafe`.
- **Why:** Fonts were read whole into the heap (Roboto 2.4 MB always; 32 MB CJK and 2.8 MB emoji once used). The maintainer decided: no new dependency.
- **Rejected:** `std::fs::read`; a crate such as `libc` or a mapping crate.
- **Cost:** A file truncated while mapped would raise `SIGBUS`; the gate is a path check, not a mount check.
- **Status:** In force. Committed in `210965ef`.
- **Detail:** Memory plan, "Task B"; `crates/framebind-android/src/mapped_file.rs`.

<a id="d-mem-03"></a>
### D-MEM-03: The own-buffers experiment was tried and dropped

- **Date:** 2026-11-14.
- **Decision:** Presenting three of our own `AHardwareBuffer`s through `ASurfaceControl` instead of the driver's five swapchain images was built as a spike and dropped; its code was deleted on the maintainer's decision.
- **Why:** GPU memory fell from 81–82 MB to 53–55 MB, but settled PSS only from about 101.5 to 96.5 MB (touch needed a 7 MB full-size placeholder buffer). `ui_avg_us` rose from 839 to 1144–1248, `ui_p99_us` from 2290 to 2739–3427, CPU while flinging from 58% to 65%, and leaving and returning recreated the activity and lost its state.
- **Rejected:** A second presentation path.
- **Cost:** The app holds five screen images on this phone (70 MB of its GPU memory).
- **Status:** In force. It is reopened only with an answer to those three problems.
- **Detail:** Memory plan, "The own-buffers experiment".

<a id="d-mem-04"></a>
### D-MEM-04: Trimming: drop caches under pressure, keep them when merely hidden

- **Date:** 2026-11-14.
- **Decision:** The host drops its text caches on `onTrimMemory` under pressure (`RUNNING_LOW`, `RUNNING_CRITICAL`, `BACKGROUND` and beyond) and keeps them on `UI_HIDDEN`.
- **Why:** Returning to the app does not lay every text out again. In the background the gallery is at 69 MB against the native app's 68 MB.
- **Rejected:** Dropping more on `UI_HIDDEN` (a few MB for a slower return).
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** Memory plan, "The open items, investigated", item 3.

<a id="d-mem-05"></a>
### D-MEM-05: Launch memory is an accounting effect; nothing to fix

- **Date:** 2026-11-14.
- **Decision:** The higher PSS just after launch (131 MB against 102 MB settled) is not treated as a problem.
- **Why:** Android charges each swapchain image to the app until it has been presented once; GPU memory is constant from the first second, and a native app shows the same effect.
- **Rejected:** Work to lower it.
- **Cost:** Measure memory "settled" (open the List page, fling, return home).
- **Status:** In force.
- **Detail:** Memory plan, "The open items, investigated", item 1.

<a id="d-mem-06"></a>
### D-MEM-06: Atlas budgets

- **Date:** 2026-11-09 (grey atlas), 2026-11-10 (colour atlas).
- **Decision:** The grey glyph atlas starts at 1024² (1 MiB) and grows to at most 4 MiB with least-recently-used eviction; the RGBA colour atlas is created on the first colour glyph at 512² and grows to at most 1024². The instance ring buffer is 4 MiB (2 MiB per frame in flight).
- **Why:** Reason not recorded beyond the budget table.
- **Rejected:** Nothing recorded.
- **Cost:** CPU copies and staging buffers add to each atlas (counted up to about 16 MiB at worst in M0).
- **Status:** In force.
- **Detail:** Spec §4.3.

<a id="d-mem-07"></a>
### D-MEM-07: Large blocks ask for huge pages on Linux; glibc's mmap threshold stays its own

- **Date:** 2026-12-26.
- **Decision:** On Linux `ZeroOnFree` asks the kernel for huge pages (`madvise` with `MADV_HUGEPAGE`) in the whole huge pages inside each block of 8 MiB or more. An error is ignored, and every wipe is as it was. Android does not ask: it is not measured there, and a phone's memory counts for more. The Linux host does not set glibc's mmap threshold.
- **Why:** Most of what a large block costs is page faults, one for each 4 KiB of fresh memory. With 2 MiB pages a body of 32 MiB over the HTTPS plugin takes an app 30 to 41 % less CPU time. The size is above the text atlas's largest (4 MiB), a block that starts as zeros and fills slowly: with huge pages it would hold up to 2 MiB for each place written.
- **Rejected:** A fixed mmap threshold (`mallopt(M_MMAP_THRESHOLD)`), built and measured: it gives back the 8 MiB a process keeps after a body of that size and lowers the peak of one with no named length from 30.5 to 22.8 MiB, but memory that goes back is faulted in again. At 1 MiB, 8 MiB answers took 1 to 4 ms more CPU time, 1 MiB answers 0.4 to 0.7 ms more, and the gallery held 0.5 MiB more after a tour of its pages. At 2 and 4 MiB its rest memory grew by 0.7 and 0.5 MiB, and by 1.5 after the tour at 2 MiB. 256 and 512 KiB rested lower; their cost in smaller answers was not timed. `MADV_DONTNEED` or `MADV_FREE` in place of a wipe: the bytes would be the kernel's to clear, not ours. Huge pages from 4 MiB: the atlas.
- **Cost:** A body of 32 MiB with no named length peaks 2.2 MiB higher. A block of 8 MiB or more that is written in part holds up to one huge page more for each place written. The first write to a huge page takes 0.06 ms, 2 ms at worst in the measurement, and longer where the kernel has to make room. When glibc takes such a block from a heap, the request stays with that part of the heap after the block is freed. The kernel may join pages that are already written: it copies them and takes the old ones back unwiped, as it does when it moves or swaps a page. The desktop gallery's binary grew by 18.7 KB.
- **Status:** In force. A body of 8 MiB with no named length can still peak at twice its size (30.5 MiB against 22.8 for a direct libcurl call), once the process has freed a large block. The maintainer accepted that on 2026-12-26 as an exception to rule 17: such a body is rare, and the fixed threshold that mends it costs CPU time in smaller answers, which are common.
- **Detail:** `crates/framebind-host/src/zero_on_free/huge_pages.rs`; [the measurement](../benchmarks/results/desktop/2026-12-26-large-blocks.md).

---

## Input and text entry

<a id="d-input-01"></a>
### D-INPUT-01: We draw text editing; the keyboard comes through `InputConnection`

- **Date:** 2026-11-09.
- **Decision:** Text fields get IME composition through the host's `InputConnection`; the framework draws the caret, selection handles and the copy and paste menu.
- **Why:** Part of building what decides look and feel (D-REUSE-01). IME correctness was named the hardest framework piece (spec §10) and got its own milestone (2c).
- **Rejected:** Platform text views.
- **Cost:** The handle is a circle until the renderer can rotate shapes; menu and Show/Hide labels are English until localisation exists.
- **Status:** In force.
- **Detail:** Spec §5; `2026-11-11-m2c-text-editing-ime`.

<a id="d-input-02"></a>
### D-INPUT-02: Android's gesture constants

- **Date:** 2026-11-11.
- **Decision:** Long press fires at 500 ms; presses inside a scrollable are delayed 100 ms; a double tap is a second tap within 300 ms and 100 dp (Android's `DOUBLE_TAP_TIMEOUT` and `DOUBLE_TAP_SLOP`, strict `<` since 2d-3). The innermost predominant-axis pan wins the gesture arena; release velocity uses Move samples with a 40 ms "stopped" rule.
- **Why:** To behave like Android.
- **Rejected:** Nothing recorded.
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** M2b and M2c plans, "Execution notes".

<a id="d-input-03"></a>
### D-INPUT-03: Strict UTF-16 from Java, and a size cap

- **Date:** 2026-11-11.
- **Decision:** Strings from Java are read with `GetStringRegion` and decoded strictly (a lone surrogate is rejected); one JNI string is capped at 512 Ki UTF-16 units.
- **Why:** Text must never be changed silently: nobody would notice a changed character in a hidden field.
- **Rejected:** Lossy conversion.
- **Cost:** A paste over the cap is refused (with a buzz since 2d-3).
- **Status:** In force.
- **Detail:** M2c plan; `crates/framebind-android/src/ime.rs`.

<a id="d-input-04"></a>
### D-INPUT-04: Editing rules taken from Android's `TextView`

- **Date:** 2026-11-11.
- **Decision:** A newline arriving in a one-line field becomes a space (one per `\r` and `\n`); a Cut deletes its text only after Kotlin confirms the clip was set; a composition ends (its text stays) on focus loss and on every new keyboard connection; pushing a screen clears the focus.
- **Why:** Offsets must not move; behave as `TextView` does; typing must never reach a covered field.
- **Rejected:** Nothing recorded.
- **Cost:** CRLF becomes two spaces.
- **Status:** In force.
- **Detail:** M2c plan, "Execution notes".

<a id="d-input-05"></a>
### D-INPUT-05: Dead keys composed in Rust

- **Date:** 2026-11-12.
- **Decision:** The dead-key state machine is in Rust (`ime.rs` `DeadKeys`); Kotlin forwards the raw key.
- **Why:** Kotlin had no unit-test setup, and the rules (held accent, combine, replace, release) needed tests.
- **Rejected:** `KeyCharacterMap.getDeadChar` in Kotlin (as backlog F-M9 proposed).
- **Cost:** `framebind-android` depends on `unicode-normalization` (already in the workspace).
- **Status:** In force. Never checked on a device.
- **Detail:** M2d-3 plan, "Dead keys are composed in Rust, not Kotlin".

<a id="d-input-06"></a>
### D-INPUT-06: An unchanged selection still calls `updateSelection`

- **Date:** 2026-11-12.
- **Decision:** No change: the host passes an unchanged selection to `InputMethodManager.updateSelection`.
- **Why:** That call sends nothing when the values equal the last ones, and `EditText` does the same; the extra request costs one call.
- **Rejected:** A second de-duplication in Rust.
- **Cost:** One `nativeTakeRequest` and one no-op call.
- **Status:** In force.
- **Detail:** M2d-3 plan, "F-M13".

<a id="d-input-07"></a>
### D-INPUT-07: The keyboard and clipboard stay a built-in host contract

- **Date:** 2026-11-13.
- **Decision:** The IME and clipboard requests (`PlatformRequest`, `nativeTakeRequest`) are not moved onto the plugin channel.
- **Why:** The path is synchronous in places, runs on every keystroke, and was the hardest part of milestone 2; moving it would risk regressions for no visible gain.
- **Rejected:** The plugin channel for the keyboard.
- **Cost:** Every host implements this contract itself. Revisited only if a second host (iOS or desktop) shows it does not fit.
- **Status:** In force.
- **Detail:** Roadmap, "Not planned"; components design §3.

---

## Accessibility

<a id="d-a11y-01"></a>
### D-A11Y-01: Accessibility from day one, through AccessKit

- **Date:** 2026-11-09.
- **Decision:** Every widget sets a role and label by default; `framebind-core` builds a platform-neutral `accesskit::TreeUpdate` after each paint and carries out action requests through the same handlers touch uses; each platform maps the tree with an AccessKit adapter.
- **Why:** AccessKit is standards-bound work worth reusing (D-REUSE-01); desktop and iOS reuse the same tree.
- **Rejected:** A tree of our own per platform.
- **Cost:** Platform limits of the adapters (no custom actions on Android).
- **Status:** In force.
- **Detail:** Spec §5; M2d-1 plan.

<a id="d-a11y-02"></a>
### D-A11Y-02: The low-level Android adapter

- **Date:** 2026-11-11.
- **Decision:** `framebind-android` holds the low-level `accesskit_android::Adapter`; Kotlin's view returns an `AccessibilityNodeProvider` and forwards each call 1:1 over JNI.
- **Why:** `InjectingAdapter` needs `Send` handlers, a delegate and a dex file.
- **Rejected:** `InjectingAdapter`.
- **Cost:** The host owns the bridge code.
- **Status:** In force.
- **Detail:** M2d-1 plan, "Architecture".

<a id="d-a11y-03"></a>
### D-A11Y-03: A vendored, patched `accesskit_android` 0.9.1

- **Date:** 2026-11-12 (later patches 2026-11-14 to 2026-11-15).
- **Decision:** A patched copy lives in `vendor/accesskit_android`, wired in by `[patch.crates-io]`, with the same version so the pin still resolves. Patches: list sizes and positions (`CollectionInfo`, `CollectionItemInfo`); counts saturated to `i32`; a text input's label and placeholder as its hint, and no content description on an edit text; "label, value" as the content description of a non-text node (P2); `Adapter::revert_text_selection`; an opt-in data-sensitive flag for nodes and events on API 34+; since 2026-12-12, a range kept beside a value (the value is the state description from API 30), a mixed checkbox partly checked, a tab's role description, and the classes of a list box option and a menu.
- **Why:** 0.9.1 never mapped list sizes, hid labels where TalkBack reads text, never spoke a progress bar's or meter's value, and sent events past `View.sendAccessibilityEvent`, so the view's data-sensitive flag did not reach them.
- **Rejected:** Waiting for upstream.
- **Cost:** A copy to maintain. Its `NodeIdMap` grew by a few entries per announcement until accessibility was turned off; since 2026-11-20 a node that leaves the tree loses its id (O-158, `PATCHES.md`). Drop the copy once upstream releases the changes.
- **Status:** In force. Since 2026-12-23 the copy is the crate `framebind-accesskit-android` 0.1.0 (library name `accesskit_android`), a normal dependency of `framebind-android`; the `[patch.crates-io]` entries are gone, and so is upstream's `embedded-dex` feature, which could not build here ([D-OSS-18](#d-oss-18), item 2). Since 2026-12-26 it builds with the workspace's `jni` 0.22, as upstream's 0.10.0 does, and is based on that version; an app has one `jni`.
- **Detail:** `vendor/accesskit_android/PATCHES.md`; P2 plan, "The vendored AccessKit adapter"; backlog, last section.

<a id="d-a11y-04"></a>
### D-A11Y-04: No TalkBack walk-throughs; automated tests instead

- **Date:** 2026-11-12, extended 2026-11-15.
- **Decision:** No manual TalkBack walk-throughs; accessibility is covered by automated tests. From 2026-11-15: do not spend fix rounds on TalkBack-only speech details; they go to the backlog as low priority.
- **Why:** Automated tests run on every change; a manual walk-through does not.
- **Rejected:** The TalkBack walk-through in milestone 2d's proof.
- **Cost:** Screen-reader speech is never heard on a device; mistakes only tests can see are caught.
- **Status:** In force.
- **Detail:** `AGENTS.md` rule 15; spec §9 ("Milestone 2d as built"); [`guides/testing.md`](guides/testing.md).

<a id="d-a11y-05"></a>
### D-A11Y-05: Throttled accessibility updates during motion

- **Date:** 2026-11-13.
- **Decision:** During motion the tree is sent at most once every 100 ms, with a final update at rest; focus moves, actions, text and selection changes and live regions go out at once. The 100 ms is a constant, not read from the platform.
- **Why:** On a phone whose accessibility service is always bound, rebuilding and sending the tree took about 45% of each frame. Android's views use the same interval; the API that reports it is hidden, refused for apps targeting Android 9 or later, and returns 100 ms on every release.
- **Rejected:** Sending every frame; calling the hidden API.
- **Cost:** Routine text changes under a live region may wait up to 100 ms (hence `announce`, D-A11Y-06).
- **Status:** In force.
- **Detail:** Commits `94379c76`, `6d42e1a4`; [`architecture.md`](architecture.md), accessibility.

<a id="d-a11y-06"></a>
### D-A11Y-06: `announce` through a live-region node

- **Date:** 2026-11-14.
- **Decision:** `framebind_core::announce(text, Urgency)` adds a fresh zero-size live label to the tree for about a second; kept only while a service is active, at most 4, cut at 1,000 characters, wiped when it leaves.
- **Why:** `announceForAccessibility` is deprecated from Android 16; it goes through AccessKit, not the plugin channel.
- **Rejected:** `TYPE_ANNOUNCEMENT`.
- **Cost:** Each announcement leaves two entries in the adapter's id map (D-A11Y-03).
- **Status:** In force.
- **Detail:** Backlog, "An explicit announce API in framebind-core"; components design §5.4.

<a id="d-a11y-07"></a>
### D-A11Y-07: `Semantics::disabled` does not stop touch handlers

- **Date:** 2026-11-14.
- **Decision:** A disabled element leaves the focus order and refuses accessibility actions, but its `on_tap` still runs; each widget removes or ignores its own handlers while disabled.
- **Why:** It keeps the existing behaviour; the doc was corrected to say so.
- **Rejected:** Changing behaviour during P2.
- **Cost:** A widget can forget to drop its handlers. Making the core refuse them is an open backlog item.
- **Update (2026-11-17):** Decision 13 of the milestone 2.5 spec was answered by the maintainer: each widget handles it. The core does not refuse taps on a disabled element by itself, and this decision stays in force. At the maintainer's request the core has an opt-in instead, as Jetpack Compose's `clickable(enabled = …)`: `BuildCx::enabled_while` takes an `EnabledValue` (a `Signal<bool>` or a `Memo<bool>`), and while it reads false the core runs none of the element's tap, press-down, long press and activation handlers (a press's release always comes), by touch, keyboard or accessibility click, so a widget passes one value and cannot forget a path. It is separate from `Semantics::disabled` on purpose, and a widget that can be disabled sets both (`Button::enabled`, `TextField::enabled`). Built, reviewed (2026-11-17): part E plan.
- **Status:** In force.
- **Detail:** P2 plan, "`#[non_exhaustive]` and the field-bag decision"; [`component-contract.md`](component-contract.md).

<a id="d-a11y-08"></a>
### D-A11Y-08: The accessibility change pacing lives in `framebind-host`

- **Date:** 2026-12-09 (the maintainer; the Apple accessibility slice, design 5.7 and section 13 item 5).
- **Decision:** The pacing of D-A11Y-05 is a shared policy in `framebind-host/src/accessibility_pacing/mod.rs`: the constants `DEFAULT_INTERVAL_MS`, `MAX_INTERVAL_MS` and `MAX_PENDING` (moved there unchanged and made public), `Pacing` (the interval and its bound, whether a change goes at a given time, the deadline of a held change, the count of trees built) and `PendingEvents<E>` (the bounded queue of event batches, generic over the adapter's event type). Android's `A11y` uses them; the Apple wrapper (plan task 4) is not built.
- **Why:** One policy for both hosts, so a routine change waits the same interval and the queue drops its oldest batch at the same bound everywhere.
- **Rejected:** A copy in `framebind-apple` with a follow-up to merge the two (two copies of one rule, rule 20).
- **Cost:** The move touched `framebind-android`. Its tests check it: the same tests with the same names and counts, one test constructs `Activation` with `Pacing` instead of `Built`.
- **Status:** Built. Only Android's `A11y` uses it; the Apple host has no accessibility wrapper.
- **Detail:** `2026-12-08-apple-accessibility-design` 5.7; `2026-12-08-apple-accessibility`, task 2; the `Pacing` and `PendingEvents` tests in `accessibility_pacing/tests.rs`.

---

## Plugins

<a id="d-plugin-01"></a>
### D-PLUGIN-01: A named message channel

- **Date:** 2026-11-13.
- **Decision:** A plugin is a named channel (`framebind.<name>`): Rust sends `(method, payload)` and gets one reply; the native side may send events while Rust listens; Rust may cancel. A plugin author writes safe Rust and plain Kotlin.
- **Why:** The only approach that met "no JNI or `unsafe` in plugins" and "a plugin can be tested with no device" at once. The maintainer left the choice to the designer.
- **Rejected:** Per-plugin JNI (every plugin has `unsafe` code and is written twice per platform); a code generator (a tool to build and maintain; possible later on top, roadmap item 3).
- **Cost:** Messages are encoded by hand behind typed Rust APIs.
- **Status:** In force (P1).
- **Detail:** Components design §4, §5.2.

<a id="d-plugin-02"></a>
### D-PLUGIN-02: Plugins are listed explicitly; permissions are allowlisted

- **Date:** 2026-11-13.
- **Decision:** An app lists its plugins once in its activity; two with one name fail the start. Each app keeps an allowlist of the permissions it expects, and a build check fails when the merged manifest asks for another.
- **Why:** An app that pulls in native code or a permission without listing it is a failure for a security app.
- **Rejected:** Automatic plugin discovery.
- **Cost:** One more step per plugin.
- **Status:** In force.
- **Detail:** Components design §3, §5.2. The allowlist was the gallery module's `permissions.allowlist` file; since part A (2026-11-18) it is the `permission.*` keys of `android/gallery/framebind-app.properties`, checked by `checkPermissions<Variant>` and `checkFinalManifest<Variant>` ([D-PLUGIN-09](#d-plugin-09)).

<a id="d-plugin-03"></a>
### D-PLUGIN-03: An in-tree binary codec, written twice

- **Date:** 2026-11-13.
- **Decision:** A small binary codec (fixed-width integers, `f64`, `bool`, byte and UTF-8 strings, lists, options, all length-prefixed), in Rust and Kotlin, kept identical by shared vectors (`plugins/codec-vectors.txt`). Decoding never panics and never trusts a length. Each channel has a message limit, 1 MiB by default.
- **Why:** No new dependency; hostile input on both sides.
- **Rejected:** A serialisation crate.
- **Cost:** Two implementations to keep in step.
- **Status:** In force.
- **Detail:** Components design §5.2.

<a id="d-plugin-04"></a>
### D-PLUGIN-04: A thread-safe channel with a blocking front end; no JVM attach from Rust

- **Date:** 2026-11-13.
- **Decision:** The channel's core is thread-safe, with a UI front end (callbacks and signals) and a blocking front end (`Send + Sync`, never on the UI thread). Rust never attaches a thread to the Java VM; one Kotlin pump thread waits in a JNI call for the next message.
- **Why:** An app's own code calls plugins from its own blocking threads: a network client, or key sealing. Designer's call after review.
- **Rejected:** A UI-thread-only channel.
- **Cost:** A pump thread and a gate in Kotlin; careful lock rules.
- **Status:** In force.
- **Detail:** Components design §5.2 ("Calls from other threads"); [`architecture.md`](architecture.md).

<a id="d-plugin-05"></a>
### D-PLUGIN-05: Calls go straight out; only start-up calls are held

- **Date:** 2026-11-13.
- **Decision:** A UI call goes straight to `NativeSide::send` on the calling thread. Calls made before the host's first `set_native` are held, up to 256 (`MAX_HELD_CALLS`), and sent in order after the replayed listens. The Android native queue holds at most 1,024 messages; a call past that is answered "host gone".
- **Why:** The root view is built inside `App::new`, before a host can set its native side, and "an app is a root view plus plugins" needs start-up calls to work. The queue bound keeps memory bounded; cancels and listens are always queued so the native side stays in step.
- **Rejected:** The spec's outbox drained by the host; answering start-up calls `Missing`.
- **Cost:** `set_native` must run on the UI thread (debug-asserted).
- **Status:** In force.
- **Detail:** `2026-11-13-p1-generic-host-plugin-channel`, "Execution notes"; components design §5.2 ("Changed 2026-11-13").

<a id="d-plugin-06"></a>
### D-PLUGIN-06: Both halves must agree on limit and sensitivity

- **Date:** 2026-11-14.
- **Decision:** Kotlin `Plugin.maxMessage` and `sensitive` must equal the Rust `Channel`'s `max_message` and `sensitive`. Both sides refuse a message over the limit (reply status 6, `TooLarge`); a sensitive channel wipes every buffer that held a payload, on both sides, and never writes one to disk.
- **Why:** P1's final review found the Kotlin side did not enforce either.
- **Rejected:** Rust-only enforcement.
- **Cost:** Two declarations to keep in step by hand.
- **Status:** In force. How the author states the flag, and what a mismatch does, is [D-PLUGIN-21](#d-plugin-21).
- **Detail:** P1 plan, "Final-review fix wave".

<a id="d-plugin-07"></a>
### D-PLUGIN-07: One shared background thread, for P1 only

- **Date:** 2026-11-13.
- **Decision:** Every plugin with `runsOnMain = false` runs on the bridge's one background thread, in order. Accepted for P1 only.
- **Why:** Enough for the demo plugin.
- **Rejected:** Nothing at the time; replaced as below.
- **Cost:** A slow call holds back every other background plugin, and a plugin blocked in `onCall` cannot be cancelled until it returns.
- **Status:** Replaced by [D-PLUGIN-11](#d-plugin-11) (2026-11-17).
- **Detail:** P1 plan, "Execution notes"; roadmap item 10.

<a id="d-plugin-08"></a>
### D-PLUGIN-08: Where plugins live

- **Date:** 2026-11-13.
- **Decision:** Framework plugins live under `plugins/<name>/` with a `rust/` crate and an `android/` Gradle module; a plugin that serves one app only lives with that app.
- **Why:** Plugins are native code with the app's full rights; the transport carries tokens.
- **Rejected:** Nothing recorded.
- **Cost:** None recorded.
- **Status:** In force for framework plugins. Its first plan, the HTTPS transport as one app's own plugin, is replaced by [D-PLUGIN-18](#d-plugin-18); the plugin as built is [D-PLUGIN-20](#d-plugin-20).
- **Detail:** Components design §5.2, §5.3, §5.5.

<a id="d-plugin-09"></a>
### D-PLUGIN-09: One manifest file per app wires its library, plugins and permissions

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** Each app has one manifest file, read by the build, that lists its Rust library, its plugins and its permissions; the build checks it against the app's Rust dependencies (a plugin crate in the Cargo tree without a manifest entry, or the reverse, fails the build). Option 3 of R-PKG-2: Gradle convention plugins read it on Android, and the iOS build reads it later (R-IOS-9).
- **Why:** Reason not recorded. The roadmap's reasoning: one explicit list per app for every platform, with no discovery (D-PLUGIN-02).
- **Rejected:** A manifest read by a shell script; Gradle convention plugins only; Cargo metadata as the manifest (roadmap §8 question 10).
- **Cost:** A manifest format and its reader; each build-file change still needs the maintainer's approval (AGENTS.md rule 4).
- **Status:** Built in milestone 2.5 part A; the settled points and the maintainer's answers of 2026-11-17 are in [D-PLUGIN-17](#d-plugin-17). The file is `framebind-app.properties`, Java properties (2.5 spec §18 decision 3, answered 2026-11-17); the gallery's is `android/gallery/framebind-app.properties`. It is read by the Gradle plugin `dev.framebind.app`, a Java plugin in the included build `android/build-logic` (the maintainer chose a real plugin in an included build over a script, 2026-11-17), which checks the permissions, the merged manifest and the plugin list against `cargo metadata`.
- **Detail:** [`roadmap.md`](roadmap.md) R-PKG-2; part A plan.

<a id="d-plugin-10"></a>
### D-PLUGIN-10: Autofill: the framework lets an app be an autofill provider

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** The framework provides the building block for an app built on it to be an autofill provider that fills other apps: an Android autofill service package (R-OFF-23, a package built by the team; later the iOS credential provider extension), placed early in tier 2, after Android v1 and independent of iOS. The framework's own text fields receiving autofill from another provider is a separate, low-priority item (R-APP-5, tier 3); `HostView` keeps its empty autofill structure until then, and a vault app would normally keep it that way.
- **Updated 2026-12-25:** the framework's own fields can be filled on Android when the app hints them ([D-SEC-24](#d-sec-24)); without a hint the structure stays empty.
- **Why:** An app that keeps logins fills other apps with them, and one built on the framework needs a way to do it.
- **Rejected:** Autofill left to each app, with no framework capability; reading "Android Autofill" as the app's fields receiving autofill (roadmap R-APP-5 as written on 2026-11-15).
- **Cost:** A Kotlin service, a window-less path into Rust (R-CORE-7, R-CORE-2), an unlock screen, a threat model; suggestion rows are drawn by the system, not by the framework's renderer.
- **Status:** Planned. Clarifies the Autofill wording of D-SCOPE-08 and spec §2.
- **Detail:** [`roadmap.md`](roadmap.md) R-OFF-23, R-APP-5.

<a id="d-plugin-11"></a>
### D-PLUGIN-11: An executor per background plugin, one control thread, and a cancel token per session

- **Date:** 2026-11-17 (the milestone 2.5 spec's decisions for part B, and the part B plan's).
- **Decision:**
  - Each plugin with `runsOnMain = false` gets a pool of its own (`plugin-bg` threads), sized by `Plugin.concurrency` (default 1; below 1 fails start-up). As decided on 2026-11-17 the queue was unbounded, a call past the size waiting in arrival order, never refused; since 2026-11-18 the queue is bounded by count and bytes, and a call past a bound is refused ([D-PLUGIN-12](#d-plugin-12)). A pool of 1 keeps its one thread, parked, until the bridge closes; a larger pool's idle threads end after 30 s (`IDLE_THREAD_KEEP_ALIVE_MS`).
  - One single-thread scheduled executor per bridge, `plugin-control`, runs every background plugin's `onCancel`, `onListen` and `onUnlisten`, in arrival order and possibly while that plugin's `onCall` runs, and every block of `PluginHost.schedule(delayMs, block): Future<*>`. The control executor exists whenever the bridge has a plugin, and makes no thread until first used. Main-thread plugins keep every hook on the main thread.
  - Shutdown shuts down every pool and the control executor (dropping scheduled blocks that are not due) and waits for them within the one 2 s budget.
  - `CancelToken`, one per session, with `BlockingChannel::call_with(.., &CancelToken)`: a cancelled token ends each waiting call and refuses every later one with `PluginError::Cancelled`, before anything is sent. A call holds the token's lock from its check through its registration and the hand-off of its `Call` to the native side; `cancel` takes the same lock, then the bridge's. Each woken caller sends its own `Cancel`, after its `Call`. A token serves one bridge until that bridge is closed or gone; a call on another live bridge fails `Cancelled` in release builds and panics in debug builds.
  - In Kotlin a cancel abandons the call before `onCancel` runs (`PluginCall.isCancelled` is then true), one atomic claim decides between "`onCall` starts" and "cancelled" (a call cancelled first never reaches `onCall`), and a cancel during `onCall` defers the payload's wipe until `onCall` returns.
- **Why:** One shared background thread let a slow HTTPS request hold back every other background plugin, and a plugin blocked in `onCall` could not be cancelled (D-PLUGIN-07, backlog P1-I3). A pool per plugin isolates plugins and lets a plugin declare its own concurrency; one control thread lets a cancel or a deadline reach a blocked plugin for one thread in all. A token checked under a lock closes the race between a worker's "check, then call" and the UI thread's cancel (the spec's security review, H1). The token's lock is held across the send so that no call registered just before a cancel reaches the native queue after `cancel` returned. The woken caller sends the `Cancel` so that the canceller's thread (often the UI thread) allocates nothing (it frees the bridge only if it held the last reference) and makes no native call, and so that each id's `Call` and `Cancel` leave one thread in order. One bridge per token keeps `cancel`'s walk to one bridge and fails closed. Abandoning before `onCancel` with `isCancelled` lets a plugin that registers its work inside `onCall` see a cancel that came before the registration. Deferring the wipe keeps a payload from changing under a running `onCall`. `schedule` returns the JDK's `Future`, so a plugin cancels a deadline (the transport's connect watchdog) with no new type. A pool of 1 keeps its thread because a thread retiring when idle let a later call overtake a queued one (found in review and reproduced).
- **Rejected:** For the pools (spec §5.2): one thread per background plugin (no concurrent calls of one plugin), one shared pool with a queue per plugin (a plugin that fills the pool starves the others). For the hooks: on the pump thread (a slow `onCancel` holds back every message of every plugin), a control thread per plugin (one more thread per plugin). For cancelling (spec §5.4): `cancel_all` on the channel (ends other sessions' calls, refuses nothing later, leaves the race open). For order at `concurrency` 1: a FIFO dispatcher in front of each pool (more code for the same guarantee).
- **Cost:** One parked thread per background plugin that has taken a call, until the bridge closes. All background plugins share `plugin-control`, so one slow hook or block delays every other plugin's cancels and listens (documented, not enforced). A background plugin's hooks are not ordered with its calls. `cancel` may wait for one native `send` in progress, so a native side must not use the token inside `send` (debug builds panic). In release builds a refused call on another bridge returns the same `Cancelled` as a cancel. `PluginHost.schedule` is a new abstract member: an outside class implementing `PluginHost` stops compiling (none exists in this repository).
- **Status:** In force. Built and reviewed, committed on 2026-11-17; the native comparison is open (R-DX-7, AGENTS.md rule 17), so part B is built, not done.
- **Detail:** part B plan, "Where this plan departs from the spec's text" and "Execution notes"; milestone 2.5 spec §5; replaces [D-PLUGIN-07](#d-plugin-07).

<a id="d-plugin-12"></a>
### D-PLUGIN-12: Bounds on the Kotlin plugin queues

- **Date:** 2026-11-18 (the maintainer approved bounding the queues, and the listen and unlisten merge, that day).
- **Decision:** A background plugin's pool queue holds at most `MAX_QUEUED_CALLS` (1,024) waiting calls and `MAX_QUEUED_BYTES` (16 MiB) of waiting payload, per plugin. A call is admitted when its payload is empty, when no payload bytes wait (so a lone call up to `maxMessage` always gets in), or when it fits. A call past either bound is answered `REPLY_HOST_GONE` (Rust `HostGone`) on the pump thread and never reaches `onCall`; its payload is zero-filled when the call or its plugin is sensitive, and a non-sensitive payload is dropped, not zero-filled. The budget counts calls waiting in the queue only, from admission until the call's task starts or is refused; a call cancelled while queued stays counted until its task leaves the queue. A hand-off that fails any other way before its task ran ends the call the same way, then rethrows. A plugin has at most `MAX_SCHEDULED_BLOCKS` (1,024) `PluginHost.schedule` blocks waiting; past that `schedule` throws `RejectedExecutionException` and the blocks already waiting are kept (the test fixture throws the same way). Cancels are never refused: there is at most one per call Rust sent, and Rust sets no limit on pending calls. A background plugin's Listen still queued on `plugin-control`, not started, when its Unlisten arrives is dropped together with it, decided by a once-only claim; an Unlisten then a Listen is never merged. The pump drops a Listen after a Listen, and an Unlisten with no Listen before it, for every plugin. So `onListen` and `onUnlisten` stay balanced pairs in order until the activity is destroyed (at shutdown a Listen that ran may get no Unlisten; a plugin releases in `onDetach` what `onListen` took), a main-thread plugin gets every other Listen and Unlisten unmerged, and at most `MAX_QUEUED_LISTEN_HOOKS` (2) of a background plugin's listen and unlisten tasks wait, whatever the sender does.
- **Why:** `AGENTS.md` guidelines 36 and 72, and D-REUSE-03. A slow `onCall` with an unbounded queue grew without limit, and 1,024 calls at the 1 MiB default hold 1 GiB on the Java heap. `HostGone` is the status Rust's own queue already uses when full, so the wire format is unchanged.
- **Rejected:** A smaller count alone (it refuses ordinary bursts of small calls). One byte budget across all plugins (one plugin's backlog would refuse another's calls). Refusing hooks (a dropped cancel leaves its call running). Merging listen and unlisten in both directions (it would hide a re-subscribe). Keeping every listen and unlisten transition with no bound (it breaks guideline 36). A preallocated, stackless rejection exception (a shared mutable object that saves little).
- **Cost:** Up to 16 MiB of queued payload per background plugin (more for one lone call), with no figure across plugins. A call a plugin has taken but answers later is not counted and is bounded by nothing. An app sees `HostGone` for a full queue as well as for a destroyed activity, until the busy status the maintainer approved on 2026-11-18 is built (a wire change, not built). A plugin author handles `schedule` throwing. A quick subscribe then unsubscribe may reach a plugin as nothing. Rust's `MAX_QUEUED` has no byte budget, so the twins differ until it gains one. A main-thread plugin's queue (the Android main looper) is not bounded. The bound of 2 on listen hooks holds on the Kotlin side alone: the pump drops a repeated Listen or an Unlisten with no Listen before it, so a sender that breaks the alternation loses those duplicates, and the plugin never sees them.
- **Status:** Accepted. Changed on 2026-11-19 by [D-PLUGIN-14](#d-plugin-14): a call past a bound is answered `REPLY_BUSY` (Rust `Busy`), not `REPLY_HOST_GONE`; a main-thread plugin's posted calls have the same two bounds; Rust's queue has the same byte budget; and Rust bounds its pending calls. The cost lines on those four points are history.
- **Detail:** `android/host/src/main/java/dev/framebind/host/plugin/` (`PluginExecutors.kt`, `ScheduledBlocks.kt`, `ListenClaim.kt`, `PluginBridge.kt`); `docs/architecture.md` §12 and §14.

<a id="d-plugin-13"></a>
### D-PLUGIN-13: A value from any thread reaches the UI thread through `ui_channel` and `spawn`, woken through the plugin queue

- **Date:** 2026-11-17 (the milestone 2.5 spec's decisions for part C, §6.2 and §6.3, and the part C plan's "Decided in this plan"); built 2026-11-17 and 2026-11-18, committed in `965552d3`.
- **Decision:**
  - `ui_channel(on_value)` returns a `UiSender<T>` (`Send + Sync + Clone` for every `T: Send + 'static`). Any thread sends; each value waits in the app's inbox and runs in `on_value` on the UI thread at the next `App::deliver_plugin` or `App::frame`, after the plugin replies and events and before the one flush. At most `UI_CHANNEL_CAPACITY` (256) values wait for one receiver and 4,096 (`MAX_INBOX_VALUES`, public since 2026-11-19) for all receivers of the app; a send past either bound gets `UiSendError::Full` with its value back, and a send after the receiver's scope ended or the app dropped gets `UiSendError::Closed`. The receiver belongs to a new scope below `lasting_owner()`, and each run of `on_value` gets a fresh call scope (plan decision 5).
  - `spawn(work, done)` runs `work` on the app's pool and `done` with its result on the UI thread. One pool per `App`, made at the first job; its threads are named `framebind-spawn`, at most `SPAWN_THREADS` (2), made on demand, and end after 30 s idle (`SPAWN_KEEP_ALIVE`, crate-private) or with the app. At most `SPAWN_QUEUE_CAPACITY` (64) jobs wait. Jobs start in the order they were queued; no order is promised between results. `spawn` returns false, with nothing queued, when the queue is full, when no pool thread lives and the OS refuses to start one, when called in a disposed scope, and once the app is being dropped (plan decisions 7 and 12).
  - The wake is a host hook, `App::set_wake(Arc<dyn Fn() + Send + Sync>)`. The first send since the last delivery calls it on the sender's thread, after the inbox's lock is let go. The Android host's hook sets a private wake flag in `AndroidNative`'s queue (option (a) of spec §6.2); `nativePluginWait` returns the one-byte message `[4]` (`KIND_WAKE`, private to `plugin_native.rs`) after the queued messages, and only returning it clears the flag (plan decision 2). Kotlin treats kind 4 as a kind it does not know, and the pump's `finally` posts the `nativePluginDeliver` that runs the values; no Kotlin code changed, one comment line and the KDoc name the kind (plan decision 4).
  - A panic in `work` is caught on the pool thread and re-raised on the UI thread by the delivery that would have run `done` (plan decision 12). **The exception to decision 12, as built:** the panic is dropped with its result, not re-raised, when the scope that owns `done` ended before its value ran, when the app is being dropped, or when the app's inbox is full (4,096 values) at the moment `work` ends; of several panics in one delivery only the first is re-raised (`ui_channel.rs`, the doc of `spawn`). Found in the review of part C's task 4b (I-2) and documented, not changed.
  - The results of `spawn` count toward the inbox's 4,096 bound, with no exemption (plan decision 6 stands): a result that finds the inbox full is dropped on the pool thread and `done` never runs. The `spawn` doc states the loss.
- **Why:** The wake reuses the path every plugin reply already takes, so the host contract and its tests (deliveries with no surface, the gate, shutdown) cover it; it needs no `JavaVM` attach ([D-PLUGIN-04](#d-plugin-04)), no new `unsafe` and no dependency. Wakes are coalesced, so a sender at rest costs nothing and a burst costs one delivery. The bounds follow D-REUSE-03 and `AGENTS.md` guideline 36. Re-raising a panic in `work` keeps it from being swallowed, as a joined thread would not swallow it; in the exception cases no delivery runs the result, or no scope would own it. Whether `spawn` results are exempt from the inbox bound was asked on 2026-11-18 and not answered, so the default, no, stands.
- **Rejected:** For the wake (spec §6.2): (b) a file descriptor on the main looper (a lifetime rule under `ndk`'s `# Safety` on `add_fd_with_callback`); (c) attaching the worker thread to the `JavaVM` and posting to a `Handler` (against D-PLUGIN-04). A Kotlin `KIND_WAKE` constant and branch (`PluginBridge.kt` was at its size baseline; the pump already posts a delivery for a kind it does not know). A thread per `spawn` call (unbounded). Swallowing a panic in `work`. Exempting `spawn` results from the inbox bound.
- **Cost:** Two thread hops (sender, pump, main) where (b) and (c) take one. A wake is lost when Java cannot make the one-byte array (out of memory); its values wait for the next frame or delivery. A `spawn` result is lost when the inbox is full as `work` ends. A value moved out of its box leaves its inline bytes in the freed box: secrets go in a heap-owning wiping type such as `Zeroizing<Vec<u8>>`. Background work that panics now takes the app down on the UI thread where a dropped thread would not. `UiSendError` is `#[non_exhaustive]`.
- **Status:** In force. Built and reviewed, committed in `965552d3`; the native comparison is open (R-DX-7, `AGENTS.md` rule 17; part C plan task 8), so part C is built, not done.
- **Detail:** part C plan, "Decided in this plan" and "Execution notes"; milestone 2.5 spec §6; `crates/framebind-core/src/ui_channel.rs`; [`architecture.md`](architecture.md) §2, §12, §14.

<a id="d-plugin-14"></a>
### D-PLUGIN-14: A full plugin queue answers "busy"; every plugin queue and the pending calls are bounded; the `framebind.` channel prefix is enforced

- **Date:** 2026-11-19 (the busy status approved by the maintainer on 2026-11-18; the bounds and the prefix check approved in the open-items sweep's work order of 2026-11-19, rows O-2, O-3, O-33, O-34, O-63 and O-88).
- **Decision:**
  - A new reply status `REPLY_BUSY` (7) on both sides, and a new `PluginError::Busy`: a queue on the way to the plugin was full, so the call was refused and never reached it; the host is still there. It answers a call past Kotlin's `MAX_QUEUED_CALLS` or `MAX_QUEUED_BYTES`, past Rust's `MAX_QUEUED` or Rust's new `MAX_QUEUED_BYTES`, and past the bridge's new `MAX_PENDING_CALLS`. `HostGone` keeps its meaning: the host closed, or its native side was replaced, or failed while sending; Kotlin answers `REPLY_HOST_GONE` for a call whose executor is shut down, and for a hand-off that threw for another reason. Rust's out-of-memory path in `nativePluginWait` stays `HostGone`.
  - Rust's queue (`plugin_native.rs`) has a byte budget, `MAX_QUEUED_BYTES` (16 MiB), with Kotlin's admission rule (admitted while no bytes wait, or when it fits; a zero-length payload counts 0). The bytes leave as the pump takes each call, and all at close. `MAX_QUEUED` and `MAX_QUEUED_BYTES` name their Kotlin twins in their docs and the twins name them; `the_bounds_equal_their_kotlin_twins` (Rust) reads `PluginExecutors.kt`, and `PluginQueueTwinTest` (Kotlin) reads `plugin_native.rs`, so a change on one side fails a test on the other. (Since 2026-11-23 these twins are checked by `the_plugin_queue_bounds_equal_their_kotlin_twins` in `crates/framebind-android/src/ime/tests/kotlin_twins.rs` and `thePluginQueueBoundsEqualTheirRustTwins` in `JniTwinsTest.kt`, which replace the two tests named here.)
  - A main-thread plugin's calls posted to the main thread and not started have the same two bounds as a background plugin's queue: `MAX_QUEUED_CALLS` (counted by `QueuedCalls`) and `MAX_QUEUED_BYTES`, each per plugin. A call leaves both as its task starts on the main thread. Only calls count: deliveries, hooks and permission posts on the main thread do not.
  - The bridge (`framebind-core`) holds at most `MAX_PENDING_CALLS` (4,096, public) calls sent and not answered, cancelled or timed out, UI and blocking calls together. A call past it is refused `Busy` and never sent: a UI call's callback gets it at the next delivery, a blocking call at once; a sensitive payload is wiped. 4,096 is above the Android queue's 1,024, so that queue's own refusal comes first while the pump is stalled; this bound covers the calls a native side took and answers later, and so the cancels that can wait on `plugin-control`.
  - The `framebind.` channel prefix (`AGENTS.md` rule 10): the Gradle plugin's plugin-list check refuses it at build time for a crate whose name does not start with `framebind-`. Kotlin's `PluginBridge.start` checked the plugin's class name for one day (2026-11-19) and no longer does: R8 renames plugin classes in a release build, so the release gallery failed at start on the phone. It still refuses a second plugin on one channel with `IllegalStateException` before the native side opens. Rust does not check it: `Channel::new` is a `const fn` with no way to know the crate that calls it, and a `#[track_caller]` file path is no crate name. The Gradle plugin's part is its own row (O-88 in the sweep), with the rule written there.
- **Why:** An app can tell "try again later" from "the host is gone" (queue-bounds review M2). `AGENTS.md` guideline 36: every queue has a named bound and a stated behaviour at it; the main looper and the pending table had none. Guideline 41: the twins of one limit name each other, and a test keeps them equal. Rule 10 reserves the prefix.
- **Rejected:** Reusing `HostGone` for a full queue (the earlier choice of D-PLUGIN-12: an app cannot tell the cases apart). A shared limits file read by both test suites (it needs a Gradle copy task, a build change under rule 4; the two source checks need none). Bounding the whole main executor (deliveries and hooks would be refused). A pending bound at or below 1,024 (the Android queue's refusal could no longer be reached). Enforcing the prefix in `Channel::new` (see above).
- **Cost:** A wire change and a breaking one: a Kotlin plugin or a test that matched `REPLY_HOST_GONE` for a full queue now sees `REPLY_BUSY`, and Rust code that matched every `PluginError` variant needs a `Busy` arm (the enum is `#[non_exhaustive]`, so a wildcard arm already covers it). The Kotlin source check reads a `.rs` file that its Gradle task does not declare as an input, so a change to that file alone leaves `testDebugUnitTest` up to date until rerun (the same gap as O-96). The prefix check runs at build time only (the Gradle plugin's plugin-list check reads the channel from the crate's `Cargo.toml` metadata and refuses `framebind.` for a crate whose name does not start with `framebind-`); a crate name is the author's choice, so it stops a mistake, not a plugin set on taking a framework channel (corrected 2026-11-23: the runtime class-name check was removed on 2026-11-20).
- **Status:** In force.
- **Detail:** `crates/framebind-core/src/plugin/bridge.rs`, `crates/framebind-android/src/plugin_native.rs`, `android/host/src/main/java/dev/framebind/host/plugin/` (`PluginBridge.kt`, `PluginExecutors.kt`); [`architecture.md`](architecture.md) §12, §14; `CHANGELOG.md`.

---

## The Android host

<a id="d-android-01"></a>
### D-PLUGIN-15: Rust first for platform access; Kotlin only where Android offers no native API

- **Date:** 2026-11-20 (the maintainer).
- **Decision:** A capability an app or the framework needs from the platform is reached straight from Rust when Android has a native (NDK, C) API for it or a Rust library does it: cryptography, databases, files in the app's own folders, Vulkan, audio, sensors, camera frames, image and video decoding. It goes through a plugin's Kotlin half only when Android offers it in Java alone: the Keystore, biometrics, the file picker and sharing, notifications, the keyboard and the clipboard, permission dialogs, starting other apps, background jobs and alarms. An existing Java or Kotlin library is used from a plugin's Kotlin half.
- **Why:** Kotlin cannot wipe a `String`, so each capability kept in Rust leaves fewer copies of a secret (rule 8, guideline 73). Code in Rust runs on every platform; a Kotlin half is written again for each. A direct call packs no message. A small Kotlin side is quick to audit.
- **Rejected:** Kotlin first, as most Android frameworks do (more copies that cannot be wiped, more code per platform). Rust only, with no Kotlin half at all (Android offers the Keystore, biometrics and the keyboard in Java alone).
- **Cost:** Some NDK APIs are harder to use than their Java twins, and a few Rust libraries add size. Size is a fair reason for an exception, recorded as one: Android's HTTPS goes through the platform's Java stack (D-REUSE-04), whose buffers and strings cannot be wiped.
- **Status:** Decided. A new capability states which side it uses and why in its plan.

<a id="d-plugin-16"></a>
### D-PLUGIN-16: The Live Updates plugin: Rust holds the logic, Kotlin builds a platform notification, nothing sets a colour

- **Date:** 2026-12-03 (the maintainer approved the design with changes: spec §14); 2026-12-04 (the `Access` struct approved as built, with the new enum `PromotionAccess`; no colour to force promotion); 2026-12-05 (two test controls on the gallery card).
- **Decision:** The plugin `plugins/live-update` (crate `framebind-plugin-live-update`, module `:plugin-live-update`, channel `framebind.live_update`, sensitive, 1,024 bytes) lets an app start, update and end a live status that Android draws in the shade, the status chip and a phone maker's island. The Rust half holds the content, its checks, the `LiveUpdate` handle, the wire and the pacing (one show in flight for each live update, the newest content waiting, no Rust timer). The Kotlin half builds the notification with the platform `Notification.Builder`: no AndroidX, no change to `compileSdk` (every module compiles at 36). On API 36 and later it posts a `ProgressStyle` notification and asks for promotion through the extras key `android.requestPromotedOngoing`, kept as a named constant (Android 36.1 added `Notification.EXTRA_REQUEST_PROMOTED_ONGOING` with the same value); below API 36 it posts a plain ongoing progress notification. No notification sets a colour, so a phone on stock Android 36.0 rules shows the plain notification with no chip (the maintainer, 2026-12-04). The scope of v1 is updates while the app is open, plus countdowns, which the system draws; there is no foreground service. The limits are 4 live updates, 1 s between shows, and 120 s before an unanswered notification times out. The phone makers' own APIs are out of scope. `Access`, the reply of `access` and `request_notifications`, is the struct as built (`notifications`, `promotion`, `platform_level`), and its `promotion` is the new enum `PromotionAccess` (`Allowed`, `NotAllowed`, `Unsupported`), not the live update's `Promotion` (2026-12-04). The gallery's Plugins page has a card with two test controls beyond Start, Advance and End: a lock-screen picker (three modes) and "Advance every second" (2026-12-05).
- **Why:** Android offers notifications in Java only, so D-PLUGIN-15 puts the notification in a Kotlin half, and the logic stays in Rust (D-ANDROID-01). AndroidX `NotificationCompat` would be the framework's first AndroidX dependency (rule 3) and adds its libraries to every app; its newer versions also need `compileSdk` 36.1. One extras line does what `setRequestPromotedOngoing` does. A colour would force promotion on stock 36.0, which the design forbids. `PromotionAccess` has its own type because the two answers differ: what the phone allows has three values, and what a live update got has `Promoted` and `Requested` as well. The two controls let the device check (design §11.3) try all three lock-screen modes and the one-minute background check from the card.
- **Rejected:** AndroidX; raising `compileSdk` to 36.1 for `setRequestPromotedOngoing` (a build change for every module, rule 4); one general notifications plugin now (R-OFF-3 is planned after Android v1; this plugin's channel and permission code is written so R-OFF-3 can absorb it); notifications from Rust over JNI (breaks D-PLUGIN-15, `#![forbid(unsafe_code)]` and guideline 22); `setColorized(true)` to promote on 36.0; an `Access` with `notifications` only (the design's first form); a foreground service and the phone makers' APIs for v1.
- **Cost:** Promotion is checked on one phone, the Poco X8 Pro (HyperOS 3.0 global, SDK 36.0), which promotes and shows the Super Island; a phone on stock 36.0 rules shows no chip. Progress stops when Android freezes or ends the process after the user leaves the app (on the Poco an update every second kept going for 97 s after Home, and longer times are not measured); the notification then keeps its last state until its timeout. The Kotlin half holds each text as a `String` it cannot wipe, for the length of one call. The extras key is a plain string, so a later Android that changes its meaning breaks promotion without a compile error. Both plugin modules, `:plugin-live-update` and `:plugin-https`, apply `android/gradle/wire-vectors.gradle.kts`, which gives their JVM tests the path of their `wire-vectors.txt` and declares the file as an input of their test tasks; `:host`'s `CodecVectors` task, which needs AGP's types, stays its own. The two controls are gallery code only.
- **Status:** Built and in force: the Rust crate and the shared vectors (`058a092f`), the handle, the wire, the pacing and the Kotlin half (`337ea6ec`), and the gallery card (`7d32701e`). Open: the Compose twin's page, the measure, the check on the phone and the review of the whole change (plan tasks 7 to 10). Not checked on a device except the probe of 2026-12-03.
- **Detail:** `2026-12-03-live-updates-plugin` §3, §5, §14; `2026-12-03-live-updates-plugin`, "Execution notes"; `plugins/live-update/`; [`architecture.md`](architecture.md) §12 and §14.

<a id="d-plugin-17"></a>
### D-PLUGIN-17: The app manifest's format, the Gradle plugin in an included build, and the first-party app's own Gradle root

- **Date:** 2026-11-17 (the maintainer: decisions 3, 4, 5 and 23 of the milestone 2.5 spec, and row R7 at the end of the day); 2026-11-18 (rows R1, R3, R4 and R8); built 2026-11-18 to 2026-12-06.
- **Decision:** (1) The manifest is a Java properties file, `framebind-app.properties`; the build checks the plugin list against `cargo metadata` and generates no plugin list; a plugin crate carries four metadata keys in its `Cargo.toml` (`kind`, `channel`, `sensitive`, `max-message`). (2) The build logic is a real Gradle plugin, `dev.framebind.app` (Java package `dev.framebind.gradle`), in the included build `android/build-logic`, not a script applied by path. AGP 9.5.1 is named once, in that build, and every root loads the plugin with `apply false`. The plugin compiles into a build folder for each consuming root. (3) The first-party app has its own Gradle root; it includes `:host` from `android/host` and moves `:host`'s build folder inside its own root. (4) The app's crates may carry the app's name; no framework name may (rule 10). (5) The shell requests no permission; `INTERNET` and the network security config come with the transport. (6) Plugin test support uses `testFixtures` (part B). (7) The plugin generates three files into a variant's unit tests, the plugin crates' constants, a check, and a test that each plugin class exists, implements `Plugin` and declares the channel, limit and flag as the companion constants `CHANNEL`, `MAX_MESSAGE_BYTES` and `SENSITIVE`, which the check reads off the class without building the plugin (the maintainer, 2026-12-06; before it the test built a plugin with a public constructor without a parameter and skipped the others); a module with no plugin entry gets no file, and an app module with an entry declares JUnit 4.13.2. (8) The Cargo workspace of an app is built with `--locked --offline`; `scripts/build-android.sh` runs `cargo fetch --locked` first and runs one build at a time (a lock folder). (9) `ndkVersion` is set by the plugin to 30.0.16248370, and a module that sets another one fails.
- **Why:** Properties need no dependency on any side (Gradle now, the iOS build and a command-line tool later) and allow the review comments the old allowlist file held. A plugin list that the build only checks leaves the activity's `plugins` in the app's own words (the transport takes its allowed host as an argument). Only a plugin written in Java built here with nothing new. A second Gradle root keeps every framework file free of the app's name. A build folder for each root stopped a race of two roots that compile a changed `build-logic` at once, seen once. `--locked --offline` stops a build from rewriting a lock or downloading. A generated test of the Rust constants keeps the two halves from drifting without a person reading both. Gradle 9 fails a test task that has a test source file and finds no test, so an app with no plugin entry gets no generated file.
- **Rejected:** TOML (a reader on the Gradle side is a new dependency) and JSON (no comments); a shared script plugin applied with `apply(from = ...)` (it cannot see AGP's types); a precompiled script plugin with `kotlin-dsl` and a Kotlin plugin class (neither builds with the cached Kotlin tools, and a new Kotlin tool version needs the maintainer's word); `includeBuild` of the framework's whole Android build with `:host` by coordinates (needs a `group` on `:host`, a framework build edit); a generated plugin list; one build folder for every consuming root.
- **Cost:** A Java plugin of about 6,800 lines with its own tests; the Gradle plugin is the framework's first Java code; an app's Gradle root is not covered by `android/gradle/verification-metadata.xml`; an app workspace's `Cargo.lock` goes stale when a framework crate gains a dependency, and is then updated by hand; a plugin whose constructor takes arguments is skipped by the generated comparison and compares its constants in its own test; the generated test reads the declared test dependencies, not the resolved ones.
- **Status:** Built in milestone 2.5 part A; the generator and the first-party app's Gradle root (tasks 4 and 6) are built and not reviewed. The plan's task 9 (both apps on the phone) is not run.
- **Detail:** `2026-11-17-m25-a-app-manifest`, "Where this plan departs from the spec's text" and "Execution notes"; `2026-11-17-milestone-2-5-first-real-slice` §4; [D-PLUGIN-09](#d-plugin-09).

### D-ANDROID-01: A thin Kotlin shell, treated as untrusted

- **Date:** 2026-11-09.
- **Decision:** The Kotlin side holds no app logic, never logs, and never keeps keys (one short-lived exception, spec §7.1). Every value crossing JNI is validated in Rust (type, length, state).
- **Why:** Minimal Kotlin and a memory-safe core are protections in the threat model.
- **Rejected:** App logic in Kotlin.
- **Cost:** More JNI entry points.
- **Status:** In force.
- **Detail:** Spec §3, §7.2.


<a id="d-plugin-18"></a>
### D-PLUGIN-18: The HTTPS transport is a framework plugin, `framebind-plugin-https`, in 0.1.0

- **Date:** 2026-12-11 (the maintainer).
- **Decision:** Framebind ships a hardened HTTPS client as a framework plugin, `framebind-plugin-https` (Rust crate under `plugins/https/rust`, Kotlin half under `plugins/https/android`, channel `framebind.https`), in the first release 0.1.0: on Android over the platform stack (`HttpsURLConnection`, as [D-REUSE-04](#d-reuse-04) chose for size), HTTPS only, no redirects and no caches by default, a connect bound, a body cap, cancellation, a sensitive channel, nothing logged. An app keeps only what is its own: its allowed hosts and its network security config. Part D of milestone 2.5 is planned again on this shape. The plugin's crate is published on crates.io and its Kotlin half on Maven Central with 0.1.0, beside the host.
- **Why:** Every app needs networking, and a framework that puts security first ships a hardened default (pillars 1 and 4); Flutter's team ships `http`, `cronet_http` and `cupertino_http` for the same reason. The transport's tokens cross a sensitive channel and stay in no plugin past the call, so the app-only placement of [D-PLUGIN-08](#d-plugin-08) is not needed for them.
- **Rejected:** The HTTPS transport as one app's own code (D-PLUGIN-08's clause); shipping it after 0.1.0.
- **Cost:** More work on the 0.1.0 critical path: a public API, docs, rule 17's comparison against a direct Kotlin call, publishing setup for a second Kotlin artifact, and later an iOS half (URLSession) and the desktop route ([D-DESKTOP-03](#d-desktop-03)).
- **Status:** Decided. Replaces D-PLUGIN-08's plan for the HTTPS transport as one app's own plugin and D-OSS-18's "the plugins unpublished at 0.1.0" for this plugin.

<a id="d-plugin-19"></a>
### D-PLUGIN-19: Every framework plugin serves every platform; a new platform adds a half and changes nothing published

- **Date:** 2026-12-11 (the maintainer).
- **Decision:** A framework plugin is designed for every platform the framework supports, not for the first one it ships on. Its Rust crate's public API, its channel, its wire, its error codes and its shared vectors are platform-neutral, and are the contract every platform half implements: the Kotlin half on Android, and a Rust platform half (`PlatformHalf`) in a crate of its own beside the plugin's Rust half on Apple platforms (`plugins/<name>/apple`) and on Windows and Linux (`plugins/<name>/desktop`), with Swift functions only where Apple offers an API in Swift alone (ActivityKit). A platform half is added when its host carries plugins; adding it changes nothing a published version holds. A plugin's plan states, for each platform, its half or why the platform has none and what the Rust API answers there. The crate builds for every target the framework has, and answers that no half is there where none is registered.
- **Why:** So a published plugin is not recreated or changed when a platform comes (the maintainer); one API per plugin for every platform is pillar 4, and a breaking change after 0.1.0 costs every app a migration (D-API-12).
- **Rejected:** A plugin per platform, each with its own API; a plugin designed for Android first and reworked for the next platform.
- **Cost:** Each plugin's design reads every platform's API before its first half is built; a plugin whose capability a platform lacks states it and tests the Rust answer there. The HTTPS plugin's desktop stack is WinHTTP on Windows and the system's libcurl on Linux (the maintainer, 2026-12-23).
- **Status:** Decided. Applied first to `framebind-plugin-https` (plan section 9). 2026-12-23 (the maintainer): the HTTPS, connectivity, file picker, Live Updates and demo plugins have their Apple, Windows and Linux halves in 0.1.0; built and committed on 2026-12-26 (`488140379`). A plugin added later (notifications, the secure store) brings its Apple and desktop halves in its own plan, for 0.1.0 too (2026-12-24).

<a id="d-plugin-20"></a>
### D-PLUGIN-20: The HTTPS plugin as built: allowed hosts and ports, full URLs, kept headers, its own error type, and the platform stack's recorded deviations

- **Date:** 2026-12-11 to 2026-12-12 (the maintainer's answers of 2026-12-11; the readings of the platform's sources of 2026-12-11).
- **Decision:** `framebind-plugin-https` has this hardening: `HttpsURLConnection` with no redirects and no caches; a connect watchdog on `PluginHost.schedule`; the platform's own trust, with no socket factory, hostname verifier or trust manager of the plugin's; a refusal (code 7) while a process-wide cookie handler or response cache is set; a body cap of 32 MiB counted after the platform undoes gzip, never trusting `Content-Length`; a sensitive channel of 33,619,968 bytes (`MAX_MESSAGE_BYTES`); one call at a time (`concurrency = 1`; since 2026-12-14 two by default and 1 to 8 by the constructor, below); error codes 1 to 7 with fixed messages; shared wire vectors; nothing logged, on either side. It departs from that design in these points:
  - **Names.** Channel `framebind.https`, crate `framebind-plugin-https`, Kotlin class `dev.framebind.plugin.https.HttpsPlugin`, Maven artifact `dev.framebind:plugin-https` (rule 10).
  - **Hosts.** A set of at most `MAX_ALLOWED_HOSTS` entries, each `host` (port 443) or `host:port`; a request to any other host or port is refused. Both halves hold the set: Rust in `HttpsConfig`, Kotlin through `HttpsPlugin(allowedHosts)` or, with no argument, from the `<meta-data android:name="dev.framebind.plugin.https.ALLOWED_HOSTS">` of the app manifest's `<application>`, read in `onAttach` (with none, or a value the grammar refuses, every call answers code 6).
  - **The wire.** A request carries a full `https://` URL, which Rust parses strictly and sends as host, port and path. A reply carries the values of the response headers the request named (at most `MAX_KEPT_HEADERS`, each at most `MAX_KEPT_VALUE_BYTES` of printable ASCII and tab, checked on both sides), not values parsed for one app. The plugin adds no header of its own; an app adds its `User-Agent`. The connect bound, the deadline and the body cap travel in each request, set by the app within the framework's caps, and each half checks them against its own caps. The shared vectors use `api.example.com` (RFC 2606): no framework test or vector names an app's host.
  - **Errors.** The crate's own `HttpsError`, `RequestError` (`RequestFault` until 2026-12-27) and `ConfigError`; an app maps them to its own errors.
  - **Copies.** Kotlin reads the body into the reply array, which is never smaller than 16 KiB (`MIN_BUFFER_BYTES`), and Rust moves the body out of the reply in place.
  - **From the platform's sources.** A body on a `GET` is refused, because the platform turns such a `GET` into a `POST`. A request with a body, an empty one included, must carry `Content-Type`, because the platform adds a form type to one that names none. Every method but `GET` is sent with fixed-length streaming (0 bytes with no body), so the platform never sends a body twice. The whole-request deadline is Rust's `call_with` timeout, whose Cancel reaches `onCancel`, which disconnects; `readTimeout`, set to the deadline, bounds each read; the watchdog bounds `connect()` (DNS, TCP, TLS and the request headers). The cookie-handler and response-cache check runs before `openConnection()` and again before `connect()`. `onDetach` disconnects every open connection. Keep-alive stays (no `Connection: close`).
  - **Rule 17.** The plugin is measured as a framework feature: the gallery's HTTPS card and its Lab screen (`open=https` in the lab property) against a Compose twin page that makes the same request with a direct `HttpsURLConnection` call, release builds, a results file. The server is a Bun TLS server on the Mac, reached through `adb reverse`, with a throwaway certificate that only builds made with `scripts/build-android.sh --lab-https-ca <pem>` trust. Its host, `localhost:8443`, is the gallery crate's `MEASURE_HOST`, not a constant of a framework crate, and a normal gallery build's `HttpsPlugin()` allows no host. Measured on 2026-12-12 ([results](../benchmarks/results/android/2026-12-12-https-plugin.md)): latency level at 1 MiB and 32 MiB, peak memory level at 32 MiB and behind at 1 MiB, the gallery's memory right after launch (the same with no request), which the maintainer accepted as a recorded exception on 2026-12-14; measured again after the change below on 2026-12-14, every judged measure reads level ([results](../benchmarks/results/android/2026-12-14-https-plugin.md)); the exception for the extra copies and its chunked-reply item stay (the maintainer, 2026-12-14). After the probes' DNS stall (4.2 s with the resolver cut off, which `disconnect()` does not end), the maintainer chose on 2026-12-14 more than one call at a time before 0.1.0, in place of `concurrency = 1` (the plan's task N17): two calls at once by default and 1 to 8 by the constructor, after the worst case of 4 (four 32 MiB replies against a 256 MB app heap) was shown, with no shared budget; the docs state one call's worst case, about 4 times the body cap.
  - **Adapters.** An app's adapter over the plugin is a plain crate, with no plugin metadata of its own.
  - **The maintainer's answers of 2026-12-11.** Both Kotlin forms of the allowed hosts; `host` or `host:port`; the Gradle plugin checks the network security config of every app that requests `INTERNET`, in 0.1.0, with the named line `security.off.user-ca-in-debug` for `debug-overrides` in debuggable variants; `plugin.<crate>.module` accepts a Maven `group:name`; a request to the SDK's plan for `framebind add --plugin https`; `INTERNET` and the plugin in the gallery, a recorded exception for the extra live copies of a reply in peak memory, with a chunked reply as its roadmap item ([`roadmap.md`](roadmap.md) R-OFF-5), latency that must read level, and `PluginCall.reply(bytes, length)` only if the measure shows that the trim copy matters; the measure's server; the build edits for `:plugin-https` and one shared vectors script for every plugin module. One call at a time was not asked then; on 2026-12-14, after the probes' DNS stall, the maintainer chose two calls at once by default (the Rule 17 bullet).
- **Why:** A framework plugin serves several hosts and ports and knows no app's headers or errors (rule 10). The platform's sources show where `HttpsURLConnection` adds headers, sends a body twice or has no bound, and each departure under "From the platform's sources" closes one of those. Rule 17 binds the plugin in full once it is the framework's ([D-PLUGIN-18](#d-plugin-18)). Keep-alive stays because latency must read level with the twin, and fixed-length streaming already stops the platform from sending a body twice.
- **Rejected:** One allowed host on port 443; a base URL and a path on the wire; headers parsed for one app in the plugin; `Connection: close`; four calls at once by default (four 32 MiB replies can need 128 to 256 MB of Java heap, against a 256 MB app heap); the measure's host in a framework crate or in the lab property's text.
- **Cost:** Recorded deviations, from the platform's sources (AOSP `external/okhttp`, Conscrypt, BoringSSL, ART and libcore, read on 2026-12-11; not checked on a phone, and a device can run a newer or older build of these Mainline modules). What the plugin cannot reach or wipe: the URL, host, path and header values sent and the kept values read, which become Java `String`s; okio's process-wide segment pool (64 KiB of 8 KiB segments, reused without zeroing); the zlib window (whether it is zeroed was not read); Conscrypt's plaintext buffers of about 16 KiB, never cleared and kept with a pooled connection (the pool keeps up to 5 idle connections for 5 minutes); BoringSSL's read buffer, decrypted in place and freed without zeroing. ART's collector moves an array under its large-object threshold (12 KiB on AOSP main; three pages on `android14-release`, 48 KiB with 16 KiB pages), and the old copy lasts until the end of that collection: the reply buffer's 16 KiB floor keeps it out of reach where the threshold is 12 KiB, but a trimmed reply or a request array under the threshold can move before it is zero-filled. Which collector the test phone runs is not known. The platform's own headers: a `POST`, `PUT`, `PATCH` or `DELETE` with no body gets the form `Content-Type` and `Content-Length: 0`, and a request that names no `User-Agent` or `Accept-Encoding` gets the platform's (the device's model and build; `gzip`). DNS has no bound that `disconnect()` can cut short: a call past the watchdog is answered code 2, while its thread can stay in the lookup (4.2 s with the phone's resolver cut off), so as many stalled lookups as the concurrency hold later calls. Peak memory during a 32 MiB reply, as counted in the design: up to two full copies live with a known length and three without, one or two more than the direct call holds; measured on 2026-12-12, the sampled peak at 32 MiB read 30 MB below the direct call's ([results](../benchmarks/results/android/2026-12-12-https-plugin.md)). The platform copies its process-wide TLS defaults (`HttpsURLConnection.setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`) and an installed `java.net.Authenticator` into each connection, so code anywhere in the app's process decides the plugin's trust; the app keeps them unset and the plugin does not detect them (the final review, 2026-12-14). The line `security.off.user-ca-in-debug` is read per project and unlocks only debuggable variants; a line that no variant uses is not refused (the maintainer kept this on 2026-12-12). Those are the deviations of the Android half; the Windows and Linux half (`framebind-plugin-https-desktop`) is over WinHTTP and the system's libcurl, and its README holds its own (spec §4; [`roadmap.md`](roadmap.md) R-DESK-6). On Apple, where the half is Rust over `NSURLSession` (`framebind-plugin-https-apple`), a challenged 401 or 407 (Basic, Digest, NTLM, Negotiate) answers its status and kept headers with an empty body, where Android delivers the body too: the half cancels the challenge, since any other answer makes the platform send the request again with its body (observed, macOS 27.3; the maintainer chose sending once, 2026-12-18). A `Bearer` 401 raises no challenge and comes with its body on both.
- **Status:** Built and measured: the crate, the Kotlin half, the gallery card and Lab screen, the Compose twin page, the Gradle plugin's module and network security config checks and the Maven publication exist and their tests pass; the rule 17 measure (2026-12-12) and the probes on the phone (2026-12-14) ran. [D-PLUGIN-18](#d-plugin-18) replaced the transport's placement of [D-PLUGIN-08](#d-plugin-08) and [D-REUSE-04](#d-reuse-04); this entry records the plugin as built.
- **Detail:** `2026-12-11-https-plugin` section 1 (departures DP1 to DP20), section 8 (questions Q1 to Q11) and "Execution notes" (probes T2, T7, T8, T11; N11; M1; N12; N13; N17); the crate docs of `framebind-plugin-https` and the KDoc of `HttpsPlugin`.

<a id="d-plugin-21"></a>
### D-PLUGIN-21: A channel's author chooses plain or secret on both sides, and a mismatch is refused

- **Date:** 2026-12-25 (the maintainer: yes to making the author of a channel choose).
- **Decision:** A Rust channel is made with `Channel::plain(name)` or `Channel::secret(name)`; there is no other constructor and no default. Kotlin's `Plugin.sensitive` has no default either. Every call carries the Rust half's flag, and a host refuses one that differs from its platform half's, for a Kotlin half and for a Rust one alike: `PluginError::BadMessage`, checked before the size limit, the payload zero-filled whatever the two say, the half never called. The Kotlin bridge zero-fills every array given to `PluginHost.emit`, on every channel. The wire format is as before.
  - **`cfg(framebind_lab)`.** On the same ground, a switch that weakens security is never a Cargo feature: features add up across a build, so any crate in an app's tree can turn one on. `HttpsHalf::with_lab_anchor` of `framebind-plugin-https-apple`, which trusts one extra certificate for our measure builds and loopback tests ([D-PLUGIN-20](#d-plugin-20)), exists only in a build made with `RUSTFLAGS="--cfg framebind_lab"`, which only the person who builds the app sets.
- **Why:** With "not sensitive" as the default, a forgotten word left a password or a token unwiped and showed no error. With two flags that nothing compared at run time, one half could wipe while the other did not. A choice that must be written, and a mismatch that fails the first call, turn both into errors the author sees (pillars 1 and 4). After 0.1.0 either change is a break.
- **Rejected:** Keeping the default and recording it (the API audit's first advice); "secret" as the default, which hides the choice as well; describing the mismatch in the guide only; a flag in the Listen message, which changes the wire format.
- **Cost:** Every plugin states one more thing. A Listen carries no flag, so a mismatch on a channel Rust only listens on is not seen at run time; for that reason both sides wipe every event, on a plain channel too. The generated metadata test compares the Kotlin flag with `Cargo.toml` and does not read the Rust `Channel`. A plugin that emits one array twice passes a copy.
- **Status:** In force, with 0.1.0.

<a id="d-android-02"></a>
### D-ANDROID-02: Store builds as an App Bundle; `x86_64` for the emulator only

- **Date:** 2026-11-09.
- **Decision:** Store builds ship as an Android App Bundle, so each phone downloads only its ABI; budgets are per phone (arm64).
- **Why:** App size.
- **Rejected:** Nothing recorded.
- **Cost:** The sideload APK with both ABIs is larger than what a phone gets.
- **Status:** Planned for milestone 4 (store release).
- **Detail:** Spec §4.3.

<a id="d-android-03"></a>
### D-ANDROID-03: A generic host library; one small `cdylib` per app

- **Date:** 2026-11-13.
- **Decision:** `framebind-android` is an `rlib` with no knowledge of any app; each app is a `cdylib` crate with one `framebind_android::app!` line naming its root view, and a `build.rs` linking with `-Wl,--no-undefined`. The Kotlin host is a Gradle library module `:host` (package `dev.framebind.host`); an app's activity extends `HostActivity` and lists its plugins. JNI symbols are `Java_dev_framebind_host_RustBridge_*` (the object was renamed by D-API-17 on 2026-11-24).
- **Why:** An app is "a root view plus a list of plugins"; keeping one host per app would mean every app copies 8,000 lines.
- **Rejected:** One host per app (the 2026-11-09 layout with `framebind-android` depending on the app's crate).
- **Cost:** `unsafe` in the `app!` expansion of every app crate; `build-android.sh` checks the exported symbol.
- **Status:** In force (P1, commit `4502636d`).
- **Detail:** Components design §5.1; P1 plan; [`reference/framebind-android.md`](reference/framebind-android.md).

<a id="d-android-04"></a>
### D-ANDROID-04: Configuration changes do not recreate the activity

- **Date:** 2026-11-11 to 2026-11-14.
- **Decision:** The manifest's `configChanges` cover keyboards, display size, bold text, and at least `orientation|screenSize|smallestScreenSize|screenLayout`; the host follows them without recreating the activity.
- **Why:** A hardware keyboard or a display-size change recreated the activity and lost state.
- **Rejected:** Recreating the activity.
- **Cost:** Changes the manifest does not list still recreate it and lose state, until a process-scoped host exists (open, backlog O-I4).
- **Status:** In force.
- **Detail:** M2c and M2d-1 plans; memory plan, Task A.

<a id="d-android-05"></a>
### D-ANDROID-05: Screenshots off unless the app opts in

- **Date:** 2026-11-13.
- **Decision:** `HostActivity.allowScreenshots` is false by default, so `FLAG_SECURE` is on; the gallery passes its `BuildConfig.ALLOW_SCREENSHOTS`, set only by the `--allow-screenshots` local test build.
- **Why:** `:host` cannot see the app's `BuildConfig`.
- **Rejected:** Nothing recorded.
- **Cost:** Screenshots need a special build.
- **Status:** In force.
- **Detail:** P1 plan, Task 2; [`reference/framebind-android.md`](reference/framebind-android.md).

<a id="d-android-06"></a>
### D-ANDROID-06: The power-saving state

- **Date:** 2026-11-15.
- **Decision:** The host sets `Env::power_saving` from `PowerManager.isPowerSaveMode()` or `ActivityManager.isLowRamDevice()`, before the first frame, on each `onStart`, and on each battery-saver change (a receiver registered at run time, not exported; no permission or manifest change).
- **Why:** So stepped animations run slower while the system asks to save power (D-ANIM-04).
- **Rejected:** Nothing recorded.
- **Cost:** Thermal status and the display's refresh rate are not fed in (backlog).
- **Status:** In force (P2, committed in `1f3cd219`).
- **Detail:** P2 plan, "`Ticker::sleep` and `Env::power_saving`".

<a id="d-android-07"></a>
### D-ANDROID-07: The window is shown after its first frame

- **Date:** 2026-11-14.
- **Decision:** The window is revealed only once its first frame is presented, or after 500 ms at most; a surface replaced while valid is followed to its new native window.
- **Why:** So the window is not shown over a surface without its frame.
- **Rejected:** Nothing recorded.
- **Cost:** Up to 500 ms delay when the first frame is slow.
- **Status:** In force.
- **Detail:** Memory plan, Task A ("Redraw before show").

---

## iOS

<a id="d-ios-01"></a>
### D-IOS-01: iOS is the next platform after Android v1

- **Date:** 2026-11-15.
- **Decision:** iOS comes right after Android v1, before desktop. See D-SCOPE-08.
- **Why:** A framework meant as an alternative to Flutter needs both phone platforms early, and the Metal backend written for iOS is reused for macOS (maintainer, 2026-11-15).
- **Rejected:** iOS last.
- **Cost:** Desktop waits.
- **Status:** Replaced in two steps: iOS work started beside Android on 2026-12-05, and iOS ships in 0.1.0 with the other platforms ([D-OSS-20](#d-oss-20), [D-OSS-21](#d-oss-21)).
- **Changed 2026-12-05 (the maintainer):** iOS work starts now, in parallel with the Android track. The order "right after Android v1" and the cost "Desktop waits" above no longer describe the plan. The first piece is the first slice of the Metal backend ([D-RENDER-23](#d-render-23)).
- **Detail:** `2026-11-15-ios-host-design`.

<a id="d-ios-02"></a>
### D-IOS-02: Minimum iOS 16

- **Date:** 2026-11-15.
- **Decision:** The iOS host supports iOS 16 and later.
- **Why:** It covers nearly all iPhones in use (iPhone 8 and later) and has every Metal and keyboard API the design needs (maintainer, 2026-11-15).
- **Rejected:** Nothing recorded.
- **Cost:** Older iPhones are not supported.
- **Status:** In force (planned platform).
- **Detail:** iOS spec.

<a id="d-ios-03"></a>
### D-IOS-03: Verification on the iOS Simulator only, for now

- **Date:** 2026-11-15.
- **Decision:** iOS work is verified on the iOS Simulator only.
- **Why:** There was no iPhone to test on.
- **Rejected:** Nothing recorded.
- **Cost:** No device numbers for iOS until a device exists.
- **Status:** Superseded by D-IOS-14 (2026-11-15): no Simulator runtime is installed; iOS code is checked through Mac Catalyst and real-target builds.
- **Detail:** iOS spec, §14; `2026-11-15-apple-bindings-experiment`, "Running iOS code on this Mac".

<a id="d-ios-04"></a>
### D-IOS-04: Basic VoiceOver support, automated tests only

- **Date:** 2026-11-15.
- **Decision:** VoiceOver gets basic support through a small adapter, covered by automated tests only. The adapter is our own, on `objc2` 0.6 (D-IOS-21; it replaced `accesskit_ios` with our glue, D-IOS-15, on 2026-12-08).
- **Why:** The same policy as for TalkBack (D-A11Y-04).
- **Rejected:** VoiceOver walk-throughs.
- **Cost:** As D-A11Y-04.
- **Status:** Planned.
- **Detail:** iOS spec.

<a id="d-ios-05"></a>
### D-IOS-05: Metal only on Apple platforms

- **Date:** 2026-11-11.
- **Decision:** Apple platforms use the Metal backend only; no OpenGL fallback.
- **Why:** Apple deprecated OpenGL there.
- **Rejected:** OpenGL on Apple platforms.
- **Cost:** No fallback renderer on Apple platforms.
- **Status:** In force (planned backend).
- **Detail:** Spec §1.

<a id="d-ios-06"></a>
### D-IOS-06: The Swift side of plugins comes with the iOS host

- **Date:** 2026-11-15 (timing); 2026-11-13 (shape).
- **Decision:** The iOS bridge for the plugin channel and the Swift half of each framework plugin are built with the iOS host.
- **Why:** `framebind_core::plugin` is platform-neutral, the codec has shared vectors, and the native end is a trait any host implements.
- **Rejected:** Nothing recorded.
- **Cost:** Each framework plugin gets a third half.
- **Status:** Planned (roadmap item 8).
- **Detail:** Roadmap item 8.

<a id="d-ios-07"></a>
### D-IOS-07: A shared host crate before the iOS host

- **Date:** 2026-11-15.
- **Decision:** The parts of `framebind-android` that are not Android-specific (the render thread, frame statistics, the plugin queue, the surface slot, `AppConfig` and most of the host object) move into a shared crate (working name `framebind-host`) that both hosts use. It is the first iOS milestone: a pure move with no change to Android behaviour, proved by the existing host tests and a phone check.
- **Why:** One copy of the host logic for every platform.
- **Rejected:** Copying the logic into the iOS host: copies drift, and desktop would make three.
- **Cost:** A move before any iOS code, and one phone check.
- **Status:** Decided (the iOS spec's open decision 1) and built 2026-12-07 as `crates/framebind-host` (task 2 of the Metal window plan): a pure move, then the renames `AndroidNative` to `QueueNative` and `MAX_JNI_UNITS` to `MAX_TEXT_UNITS`. The Android and host tests pass with the same test names; the phone check has not run, because the phone was not free.
- **Detail:** `2026-11-15-ios-host-design`, §15.1; [`host-contract.md`](host-contract.md), section 20.

<a id="d-ios-08"></a>
### D-IOS-08: Rust calls Apple's APIs through the `objc2` crates

- **Date:** 2026-11-15 (experiment run and results written the same day).
- **Decision:** Decided 2026-11-15 (maintainer, after the experiment): the `objc2` crates (A), not hand-written `objc_msgSend` bindings (B). They are pinned exactly, with default features off, declared for Apple targets only, and a check fails if an `objc2` crate appears in the Android dependency tree (D-SCOPE-11). The side-by-side experiment on the Mac (Apple M4) gave:
  - Memory and run time: the same (peak resident memory 15,073,280–15,187,968 bytes against 15,089,664–15,220,736; release encode time 6.8–7.0 µs per frame in both; 0 leaks in both).
  - Binary size: B is smaller by 7,089 bytes as a Rust binary and 9,662 bytes in an iOS app, in binaries of about 300 KB.
  - `unsafe` we own: A 8 blocks; B 48 blocks, plus 616 lines of bindings whose hand-copied C prototypes the compiler never checks.
  - Three deliberate mistakes in B's bindings compiled without a warning: two crashed (SIGSEGV), one leaked and was found only by `leaks`.
  - `objc2` broke its API in 0.4.0 (2023-06-20), 0.5.0 (2023-12-03) and 0.6.0 (2025-01-22), and the framework crates list breaking items even in patch releases, so exact `=` pins are needed.
  The experiment recommends A, pinned exactly, default features off, declared for Apple targets only, with a check that no `objc2` crate appears in the Android dependency tree.
- **Why:** The two options trade a large third-party dependency against a large `unsafe` surface of our own; measured numbers inform the choice.
- **Rejected:** Doing every Apple call in Swift, with the renderer written twice: explained and not chosen for the experiment.
- **Cost:** Four third-party crates to track, with exact pins and upgrades by choice. With our own adapter chosen (D-IOS-21, 2026-12-08; it replaced `accesskit_ios`, D-IOS-15), the iOS build carries one `objc2` family, 0.6, for the renderer and the adapter; D-IOS-15 had counted a second family, 0.5, at about 3 to 5 KB.
- **Status:** In force for the iOS work (planned; no iOS code exists).
- **Detail:** `2026-11-15-apple-bindings-experiment`; `2026-11-15-ios-host-design`, §3.1.

<a id="d-ios-09"></a>
### D-IOS-09: The Xcode project is generated with XcodeGen

- **Date:** 2026-11-15.
- **Decision:** The Xcode project is generated with XcodeGen from a `project.yml` kept in git; no `.xcodeproj` is checked in. XcodeGen is a pinned development tool and never ships in the app.
- **Why:** A hand-maintained `project.pbxproj` is hard to review and hard to edit safely by hand (iOS spec, open decision 4).
- **Rejected:** A checked-in, hand-maintained Xcode project.
- **Cost:** One more pinned development tool.
- **Status:** In force for the iOS work; may be reopened when its milestone is planned.
- **Detail:** `2026-11-15-ios-host-design`, §2.3 and open decision 4.

<a id="d-ios-10"></a>
### D-IOS-10: Scroll physics per platform

- **Date:** 2026-11-15.
- **Decision:** The host tells the framework which fling curve to use. iOS uses UIKit's deceleration; Android keeps its current curve unchanged.
- **Why:** `framebind-widgets/src/scroll.rs` copies Android's `OverScroller`; iOS users expect `UIScrollView` deceleration (iOS spec, open decision 5).
- **Rejected:** One fling curve on every platform.
- **Cost:** A host-set value and a second curve to test.
- **Update (2026-11-16):** Android no longer keeps its in-tree curve as its fling: the host runs the platform's own scroller (D-ANIM-06), and the in-tree spline runs on Android only for a fling whose host start the core refuses (a ninth at once while all `MAX_HOST_FLINGS` slots are busy, or one asked for in the background). The host-set value exists: `Env::fling` (`FlingConfig`, set with `App::set_fling_config`), with `FlingCurve::Spline` (the default) and `FlingCurve::Host`; a variant for an iOS deceleration curve is proposed, not built.
- **Status:** In force for the iOS work; may be reopened when its milestone is planned.
- **Detail:** `2026-11-15-ios-host-design`, §5.6 and open decision 5.
- **Status (2026-12-07):** The variant is built: `FlingCurve::Decay` in `framebind-core` (UIKit's normal deceleration, the speed times 0.998 per millisecond; about 0.4995 times the release speed in distance). The scroll view's decay and the Catalyst host's `set_fling_config` call are not built.
- **Status (2026-12-08):** The scroll view runs the decay (`framebind-widgets`' `scroll/decay.rs`), for touch and trackpad releases and for a bounce's throw-back, until the speed is under 0.5 dp/s. The Apple host sets the curve at create: `FlingCurve::Decay` where the app's curve is `Host` (the default), the app's own choice where it set `Spline` or `Decay`, with the framework's default limits.
- **Update (2026-12-08):** a trackpad scroll's `AxisScroll::Begin` carries the first move (`Begin { delta_dp }`). The scroll passes to the page: a view at the edge that move points at refuses the begin, so the view around it takes the scroll. And: a begin no handler took with its delta is offered once more, with a `delta_dp` of 0 (no direction), to the handlers along the axis, outermost first and moving inwards until one takes it (the second decision of that day; the first offered it to the outermost only). A view takes it when it has content to scroll, so a list with nothing around it still stretches, a list and its page both at the top make the page stretch, and a list inside a page whose content fits stretches the list.

<a id="d-ios-11"></a>
### D-IOS-11: The iOS "Allow Paste" prompt is accepted for now

- **Date:** 2026-11-15.
- **Decision:** The framework's own Paste menu reads the pasteboard from code, so iOS 16 and later shows its "Allow Paste" prompt; that is accepted for now. Using the system edit menu (`UIEditMenuInteraction`), which does not prompt, is a later spec.
- **Why:** It keeps the framework's one text menu on both platforms for the first iOS host (iOS spec, open decision 6).
- **Rejected:** The system edit menu in the first iOS host.
- **Cost:** A system prompt on each paste from the framework's menu.
- **Status:** In force for the iOS work; may be reopened when its milestone is planned.
- **Detail:** `2026-11-15-ios-host-design`, §6.7 and open decision 6.

<a id="d-ios-12"></a>
### D-IOS-12: Small additive `framebind-core` APIs for both hosts

- **Date:** 2026-11-15.
- **Decision:** Add, for both hosts: a text-range query; caret, rectangle and point-to-offset queries for the focused field (needed by iOS's `UITextInput` and the CJK candidate bar); `Env::reduce_motion`; and a content-rate hint (roadmap item 11). Nothing existing changes.
- **Why:** iOS needs them; Android can use them too (its cursor-anchor info, the animator scale of 0, the frame-rate hint) (iOS spec, open decision 7).
- **Rejected:** Nothing recorded.
- **Cost:** New public API, tested on both hosts.
- **Status:** In force for the iOS work; may be reopened when its milestone is planned.
- **Detail:** `2026-11-15-ios-host-design`, §15.2 and open decision 7.

<a id="d-ios-13"></a>
### D-IOS-13: Android reference frames from one phone session

- **Date:** 2026-11-15.
- **Decision:** One phone session captures Android reference frames of a fixed test scene, so the Metal output can be compared with Vulkan's.
- **Why:** Pixel parity between the backends needs a reference (iOS spec, open decision 8).
- **Rejected:** Nothing recorded.
- **Cost:** One `adb` session, with the maintainer's go-ahead.
- **Status:** In force for the iOS work; may be reopened when its milestone is planned.
- **Detail:** `2026-11-15-ios-host-design`, §14.3 and open decision 8.

<a id="d-ios-14"></a>
### D-IOS-14: iOS code is checked through Mac Catalyst and real-target builds; no Simulator

- **Date:** 2026-11-15.
- **Decision:** No iOS Simulator runtime is installed. iOS code is checked on a Mac through Mac Catalyst (`aarch64-apple-ios-macabi`, which works with the Command Line Tools alone) and by building and linking for the real iOS target (`aarch64-apple-ios`) through the installed Xcode with `DEVELOPER_DIR`. What Catalyst cannot prove is not verified until an iPhone is available; it is not sent to a Simulator.
- **Why:** No further emulator install on the Mac (maintainer, 2026-11-15). The bindings experiment showed that Catalyst runs the Metal and `CAMetalLayer` code here with no download.
- **Rejected:** Verification on the iOS Simulator (D-IOS-03).
- **Cost:** Until a device exists these stay unverified: the software keyboard and `UITextInput` as on a phone, iOS system fonts and emoji, real touch and gestures, safe areas and the notch, Dynamic Type as on a phone, the iPhone GPU, iOS memory accounting and jetsam, display rates, app suspension, the iOS sandbox, VoiceOver itself, and device memory and performance.
- **Status:** In force. Supersedes D-IOS-03.
- **Detail:** `2026-11-15-ios-host-design`, §14; `2026-11-15-apple-bindings-experiment`, "Running iOS code on this Mac".

<a id="d-ios-15"></a>
### D-IOS-15: The VoiceOver adapter is `accesskit_ios`, with a fix in our glue

- **Date:** 2026-11-15.
- **Decision:** The VoiceOver adapter is the `accesskit_ios` crate, pinned exactly (`=0.2.2`), declared for Apple targets only, wrapped in a small glue layer that also carries one fix (below). Chosen from a side-by-side experiment against an own adapter (Rust on `objc2` 0.6, the tree kept in `accesskit_consumer`), both behind one Rust interface and run under Mac Catalyst with no VoiceOver:
  - Code we own: 53 lines of glue and 1 `unsafe` block, against 733 lines and 7 `unsafe` blocks (plus 6 unsafe declarations) for the own adapter.
  - The secret field: exposed by neither. A masked secret is bullets only, even when the tree carries the raw secret, because `accesskit_consumer` masks a password input's value itself.
  - Size: each adds about 177 to 180 KB of sections to an iPhone app (+179,852 B against +176,952 B); the adapters differ by about 3 KB.
  - Memory: peak resident +2.98 MB against +4.44 MB over the no-adapter run; 0 leaks in both.
  - The own adapter matched all 8 expected steps, partly by construction: it was written to the same mapping as the expected result.
  - The one real failure in the crate as shipped: the rows of a list inside a scroll view disappear, because a node with a `Focus` action becomes a leaf (`framebind-core` gives a scroll view `Focus` when nothing focusable is inside it). An 11-line change in the glue drops `Focus` from scroll views that have children before each update.
  - Remaining gaps change what is announced, not what can be reached: the dialog's title and modal flag (its name sits on a plain container), zero-size announcement elements listed as elements, and the notifications (`layoutChanged` instead of `screenChanged`, no `PageScrolled`, a value-only update posts `layoutChanged`).
- **Why:** Equal size, lower memory, far less code and `unsafe` to own, the same secret handling, and the one failure on `framebind-core`'s trees is fixed in 11 lines of glue.
- **Rejected:** An own adapter.
- **Cost:** A second `objc2` family (0.5, with `objc-sys`, `objc2-foundation` 0.2 and `objc2-ui-kit` 0.2) beside the chosen 0.6, at about 3 to 5 KB. Upkeep risks: the crate is at version 0.2 and about a month old; an outside pull request to move it to `objc2` 0.6 has waited 14 months; our `accesskit` pin is tied to its releases.
- **Revisit if:** a device check shows that VoiceOver lands on the zero-size announcement elements or misses the dialog's title and upstream does not take the fixes; custom actions or text editing through VoiceOver are needed; or the crate falls behind `accesskit`.
- **Follow-ups (planned):** open upstream issues for the gaps and for the move to `objc2` 0.6; vendor and patch the crate, as `accesskit_android` is, only if a device check shows it is needed.
- **Status:** Superseded by [D-IOS-21](#d-ios-21) (2026-12-08).
- **Detail:** `2026-11-15-voiceover-adapter-experiment`; `2026-11-15-ios-host-design`, §9.

---

<a id="d-ios-16"></a>
### D-IOS-16: Real iPhones through cloud device farms

- **Date:** 2026-11-16 (the maintainer).
- **Decision:** iOS builds are tested on real iPhones through cloud device farms: LambdaTest (now branded TestMu AI) and AWS Device Farm. Mac Catalyst and real-target builds (D-IOS-14) stay the day-to-day check on the Mac; the device farms give the real-device proof that no local iPhone could, and the device side of the native comparison (D-TEST-09).
- **Why:** there is no local iPhone, and Mac Catalyst cannot show the software keyboard, iOS fonts, real touch, safe areas or device performance.
- **What it changes:** the items the iOS spec lists under "waits for a device" can be checked on a farm device; the iOS native-twin comparison is recorded from real iPhones, with the Mac Catalyst numbers kept as a development check only.
- **To verify before relying on it (not checked):** how each service accepts an app built without a paid developer account (AWS documents that it re-signs iOS apps on its public devices; whether an ad-hoc or unsigned build is accepted needs a trial upload); which measures each service reports (frame rate, CPU, memory, battery) and whether they can be read for a custom-rendered surface; whether the comparison script's method (system frame records, process CPU time) has an iOS equivalent there; how tests are driven (Appium or XCUITest find elements through accessibility, so the VoiceOver adapter, D-IOS-21 (it replaced D-IOS-15 on 2026-12-08), is what makes the app drivable).
- **Constraints:** only the gallery and the native twin are uploaded to a device farm; never a build with real user data, accounts or secrets. Farm devices are shared hardware: nothing sensitive is typed on them.
- **Status:** Decided; applies when the iOS host exists (after Android v1). Supersedes D-TEST-09's "Mac Catalyst numbers until an iPhone exists" for the recorded results.
- **Detail:** `2026-11-15-ios-host-design` §14; [`roadmap.md`](roadmap.md) R-DX-7.

## Desktop

<a id="d-ios-17"></a>
### D-IOS-17: The iOS look in three steps: native chrome, an Apple-style theme, then an own glass effect

- **Date:** 2026-11-20 (the maintainer: iPhone users expect Apple's look).
- **Decision:** On iOS the look is reached in three steps, in this order. (1) Native chrome with own content: the host shows the system's own navigation bar, tab bar and sheets, which carry the system's glass look and follow its changes, and Framebind draws the content under and between them; the system glass samples the Metal layer behind it. (2) An Apple-style theme for the widgets Framebind draws itself (buttons, switches, lists, text fields). (3) A blur and refraction pass in the renderer, so Framebind's own widgets can show a glass effect, only if steps 1 and 2 are not enough. Behaviour comes before all three: the scroll feel (D-IOS-10), the swipe-back gesture, text selection and the keyboard.
- **Why:** The glass look sits almost entirely in the bars and sheets that float over content. Using the system's own gives the real effect where users see it most and costs no copying of an effect Apple changes with each release. It follows D-PLUGIN-15: use the platform directly where it is best.
- **Rejected:** Copying the glass effect first (large renderer work, never exact, changes each release). The framework's one look on every platform, with no Apple style (what iPhone users object to). System widgets for all content (the framework draws its own UI by design).
- **Cost:** The bars and sheets are not Framebind's, so they do not look the same on Android and iOS; an app that wants one look everywhere draws its own bars as today. The host gains an API for native chrome (titles, bar items, tabs, sheets) that each platform implements in its own way, and the core gains the insets that chrome takes. No part of this is built: iOS has no host.
- **Status:** Decided as the direction. Designed and built with the iOS host (roadmap R-IOS-10 to R-IOS-12).

<a id="d-ios-18"></a>
### D-IOS-18: The Apple host's Rust half is `framebind-apple`, with the handle as a number and the shell built by `swiftc`

- **Date:** 2026-12-07 (the Metal window slice, its design, step 4).
- **Decision:** The Rust half of the Apple host is the crate `framebind-apple` (`rlib`, for the iPhone and Mac Catalyst), and the gallery's static library is `framebind-gallery-apple` (one `framebind_apple::app!` line). The C functions are `framebind_host_*`, declared by hand in `apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h`; a Rust test compares the declared names with the exports and the header's version and codes with the crate's. A host is named by a number from `framebind_host::handles` (`int64_t`, 0 for no host), never by an address, as Android's `Long` is, so a stale or foreign number from the shell finds no host. Every export runs inside `guarded`, and every value from the shell is checked in Rust before it reaches the app. Font entries are all decoded strictly; the primary's path must lie below the allowed folder, and a fallback entry whose path does not is skipped and counted (`fonts_skipped=<n>`, iOS design §8.1). The log callback given to create stays callable for the rest of the process, and the latest callback that was not null also serves the lines no host can claim (the panic hook's, the guard's and destroy's refusals). The shell is built by `swiftc` from file lists a script passes, with no Xcode project and no package manifest (design choice 4); its folders keep the Swift package's layout, in a Common part and an iOS part, with the macOS part reserved. The first build covers create, destroy, the layer, resize, frames and config; the other functions of the iOS design's §2.5 come with their steps.
- **Why:** A number is checkable where an address is not, and the table already exists (`framebind-host`, moved from Android). `swiftc` needs no new tool for a handful of Swift files. A hand-written header with a comparing test keeps both sides in step without generated bindings.
- **Rejected:** An address as the handle (the iOS design's first sketch: a stale pointer from Swift would be read as a host). XcodeGen and an Xcode project now (a tool use, asked with the device-farm slice). cbindgen (a generator and a dependency for a dozen declarations).
- **Cost:** The header and the exports are kept in step by hand and by the test. The page lock's kernel calls are one module in `framebind-host` (`page_lock/posix.rs`), with Android's and Apple's three constants as arguments. A font file comes only from the system font folder (`ALLOWED_FONT_DIRS`, Mac Catalyst's list); the iPhone's list waits for a device.
- **Status:** Built (create, the layer, frames and config; the Swift shell and the Catalyst build are the next task of the slice).
- **Detail:** `2026-12-06-metal-window-design` §5.4; [`host-contract.md`](host-contract.md) §1, §2, §4, §10, §14, §15; [`architecture.md`](architecture.md) §14.

<a id="d-ios-20"></a>
### D-IOS-20: The key route while a field has the focus lives in Rust

- **Date:** 2026-12-08 (the maintainer; the Apple text input slice, design 5.15, decision 5).
- **Decision:** `framebind_host_key` decides what a hardware key does, in `keys::key_action` and `AppleHost::key` (`crates/framebind-apple`); the Swift shell maps a `UIPress` to a code, a character and modifier bits and acts on the answer, and decides nothing. While the focused field holds marked text, every hardware key is answered "not handled", so the input method keeps Escape, the arrows, Return, Space and Backspace; a soft key (`deleteBackward`) is still the app's. While a field has the focus and holds no marked text, a character with no Command or Control is answered "not handled" (the text system types it through `insertText`), and every other key goes to `App::key_event` first: a key the app takes stops there, so `deleteBackward` and `insertText("\n")` never follow it. With no field focused, every key goes to the app. With no field focused, an Escape the app does not take is an invoked Back when the app can go back; Command-[ is one in a field too, being a deliberate chord; a repeat of either is passed on, so a held Escape goes back once. While a field has the focus Escape is passed on and the field keeps the focus (changed by the maintainer, 2026-12-08). `soft` is accepted for Backspace with no modifier only.
- **Why:** Left to UIKit, Backspace arrives through both `pressesBegan` and `deleteBackward`, Return through both `Enter` and `insertText("\n")`, and Tab is typed into the field; a key command with priority over the system takes the arrows from the candidate list of an input method. One rule in Rust is tested without a device, for both views that take presses (`HostView` now, the text input view with the connection task).
- **Rejected:** The rule in Swift (no test runs there, and two views would each carry a copy). Handling every key in the app while a field composes (the input method loses its keys).
- **Cost:** A press the app takes while a field has the focus (Tab, Return, the arrows) never reaches the text system, so an input method sees no Return that the field's action took. Escape does nothing in a focused field, so a person leaves a page by Command-[, the page's Back button or the edge pan, or by Escape after the field gives up the focus; marked text keeps Escape for the input method.
- **Status:** Built for `HostView` (the host view takes presses, the text input view of the connection task calls the same helper and rule). No person has looked at it.
- **Updated 2026-12-09 (the text input connection):** `framebind_host_text_view(host, held)` tells Rust whether the text input view is first responder; the maintainer approved it as a new export (2026-12-09). With a field focused and the view not holding the keyboard (the user hid it, or the system took it and the host view holds it), a plain character is answered "handled" and typed by the app (`FieldState::FocusedBare`), so the press is not lost; Escape still stays with the field. The host view and the text input view share one `HeldKeys`. A resign of either view calls `releaseAll()`, so only the key whose press moved the first responder keeps its record (`record` runs after `onKey` returns); the ends of the other keys held at that moment go to UIKit without a begin. The text input view makes the host view first responder again, one turn later, when the system takes the keyboard from it and the drain did not ask for that. **Key repeat (design 5.9) is open:** it is not built and task 6 commits without it; the maintainer runs the probe of the task 5 note on the next Mac build, and the repeat work follows from its reading.
- **Detail:** [`host-contract.md`](host-contract.md) §6; `2026-12-08-apple-text-input-design` 5.9, 5.10, 5.15.

<a id="d-ios-21"></a>
### D-IOS-21: The Apple accessibility adapter is our own, in `framebind-apple`, on `objc2` 0.6

- **Date:** 2026-12-08 (the maintainer chose option c); porting from the reference crate with notices decided 2026-12-09.
- **Decision:** The adapter that gives UIKit's accessibility the app's tree is our own Rust code in `crates/framebind-apple/src/accessibility/`, on `objc2` 0.6.5, `objc2-ui-kit` `=0.3.2`, `objc2-core-foundation` `=0.3.2` and `accesskit_consumer` `=0.39.2`. The mapping and the glue (`accesskit` and `accesskit_consumer`) are declared for `cfg(target_vendor = "apple")` and tested on the Mac host; the UIKit crates and the element classes are `target_os = "ios"` only (Mac Catalyst included). Parts are ported from `accesskit_ios` 0.3.0 (MIT OR Apache-2.0): each ported file starts with a comment naming its origin and AccessKit's copyright, and carries Flutter's where its source file says "Derived from the Flutter engine". `crates/framebind-apple/THIRD-PARTY.md` holds the full MIT and BSD texts and lists the ported files. There is no vendored copy and no `accesskit_ios` dependency.
- **Why:** One `objc2` family (no `objc2` 0.5 beside 0.6) and no second consumer pin. The reference crate as shipped leaves four gaps that the adapter closes from the start: a scroll view that holds only text becomes one unlabelled leaf (its paragraphs are unreachable), a row's extra actions are not custom actions (a swipe row's Delete is unreachable), a zero-size announcement element is listed as an element, and a modal dialog is not a modal group.
- **Rejected:** `accesskit_ios` as is (the four gaps stay; a second `objc2` family); a vendored, patched copy of it (about 200 patched lines to rebase at each release, and the second family); Swift elements over a node snapshot (a snapshot across the C boundary and the elements in Swift, against D-PLUGIN-15).
- **Cost:** About 2,450 lines of Rust and 610 of Swift to own, and `unsafe` in `framebind-apple` for the element classes. Every app that ships the Apple host carries the BSD notice of the Flutter-derived parts. One new lock entry, `objc2-ui-kit` 0.3.2.
- **Status:** In force. The dependencies and `THIRD-PARTY.md` are in place (2026-12-09); the adapter is built and connected to the UIKit shell (2026-12-17), and to the native Mac's with a second element port over AppKit (2026-12-17, in place of `accesskit_macos`). The AppKit port adds no crate: `objc2-app-kit` is not a dependency, and the two AppKit classes, the view and the four functions it uses are declared in `src/accessibility/appkit/system.rs`. Supersedes [D-IOS-15](#d-ios-15).
- **Detail:** `2026-12-08-apple-accessibility-design` 5.1, 5.2 and section 13; `2026-12-08-apple-accessibility`.

<a id="d-ios-22"></a>
### D-IOS-22: The two-finger trackpad Back: always on in Mac Catalyst, following "Swipe between pages" on the native Mac

- **Date:** 2026-12-08 for Mac Catalyst (the maintainer, decision 2 of the text input design's section 8, the trackpad Back of the slice labelled D-IOS-19, which has no entry of its own); 2026-12-15 for the native Mac (the maintainer, in the Apple release plan's AR4).
- **Decision:** `framebind_host_trackpad_back(host, on)` says whether a two-finger horizontal trackpad swipe may go back; the host starts with it off. The Mac Catalyst shell turns it on once at connect and never off, and reads no setting. The native Mac shell (AppKit) follows the user's "Swipe between pages" setting, as Safari does: it reads `NSEvent.isSwipeTrackingFromScrollEventsEnabled` before each trackpad scroll's begin, since the setting has no change notification, and sends `framebind_host_trackpad_back` only when the value changed. The iPhone build never calls it.
- **Why:** On Catalyst the documented reader is AppKit's, which a Catalyst app reaches only through an AppKit bundle (a build change for one setting), and the global default's key is unverified and a required-reason read of data the system writes for every app. The native Mac shell links AppKit, so the documented reader costs nothing, and a user who turned the setting off gets what other Mac apps give.
- **Rejected:** On Catalyst: reading the global default `AppleEnableSwipeNavigateWithScrolls`; an AppKit bundle for `isSwipeTrackingFromScrollEventsEnabled`; off until the app has a setting. On the native Mac: always on, as Catalyst.
- **Cost:** On Catalyst, a user who turned "Swipe between pages" off still goes back with a two-finger swipe. On the native Mac, the setting is read once per trackpad scroll. A three-finger "Swipe between pages" (AppKit's `swipe(with:)`) is handled by neither shell.
- **Status:** Built: Catalyst in the text input slice (2026-12-09), the native Mac in AR4 (2026-12-15). No person has looked at either.
- **Detail:** `2026-12-08-apple-text-input-design` 5.13 and 5.14; [`host-contract.md`](host-contract.md) §5 and §6; `2026-12-14-apple-release`, AR4.

<a id="d-ios-23"></a>
### D-IOS-23: An app's Apple settings are their own file, `framebind-apple.properties`, read by the Rust tool only

- **Date:** 2026-12-18 (the maintainer, choosing among three ways to keep them apart).
- **Decision:** `framebind-app.properties` stays the Android manifest and holds no Apple key; the Gradle plugin (`android/build-logic`) has no Apple rule and no platforms rule. The Apple settings are in `framebind-apple.properties` at the app's root, which `framebind create` writes for an app with `ios` or `mac` and only the Rust tool reads: `apple.platforms` (`ios`, `mac` or `ios,mac`), `apple.id` (the bundle identifier: the application id with each `_` as `-`), `apple.name`, `apple.team` (may be empty or left out) and `apple.crate`. Each value is checked in Rust where it is read, with a fix line that names the file and the key, never the value; a key the tool does not know is refused. Which platforms an app has follows from its files: android when `framebind-app.properties` is there, ios and mac from `apple.platforms`; `--platforms` decides which files `create` writes, and an Apple-only app has no `framebind-app.properties` and no Android folder. The tool finds an app by either file; `framebind add`, `build` and `run` (the Android commands) refuse an app with no Android file. `doctor` reads the Android rows as not applicable without the Android file and the Apple rows as not applicable without the Apple file.
- **Why:** The Android build never needs Apple settings, and the plugin refused every key it did not know, so SA1's first design put an Apple bundle id rule, a team id rule and a name rule into Java, beside the Rust tool's copy of the same rules (guideline 20). A file per platform keeps each platform's tool the only reader of its settings, as a native app keeps its name and id in each platform's own project; an Apple app has no hidden Android step.
- **Rejected:** One shared file with the Apple checks in the Gradle plugin (two copies of each rule, in two languages, and an Android build that knows Apple's rules). One shared file with the plugin skipping Apple keys (the plugin would still know the key names, and a mistyped key could not be refused).
- **Cost:** The app's name and id live in two files for an app with both halves, each the platform's own value, as native apps keep them; `create` writes both from one value, and nothing but the developer's edits can make them differ. `apple.id` and the plists' `CFBundleIdentifier` are two places: the Apple build (SA2) checks that they agree. Amended 2026-12-19 (SA2): the Apple build writes `apple.id` and `apple.name` into the bundle's `Info.plist` (`CFBundleIdentifier`, `CFBundleDisplayName` and `CFBundleName`) instead of checking that they agree, so `framebind-apple.properties` is the one source of what ships, and the `Info.plist` files under `apple/App` are the template of the other keys.
- **Status:** Built in SA1 fix round 2 (2026-12-18). Replaces the SA1 design of 2026-12-18 that held `app.platforms` and `app.apple.*` in `framebind-app.properties` and in the Gradle plugin.
- **Amended 2026-12-21 (the maintainer, asked what an inert `apple.team` should become: it is used to check profiles):** `apple.team` checks a `--profile`'s team. When it is set, the build reads the decoded profile's `TeamIdentifier` entries and stops before `codesign` with exit 2 and a fixed sentence (no team id in it) if the key's value is not among them; empty, no check. A team id is `[A-Z0-9]{10}` everywhere, the team part of a profile's application identifier included. Tested with stand-in tools only.
- **Detail:** `2026-12-14-apple-release` 4.1 and 4.3; `2026-12-14-apple-release`, "SA1, fix round 2".

<a id="d-ios-24"></a>
### D-IOS-24: An iPhone app is covered whenever it is not active, and lets go of the GPU in the background

- **Date:** 2026-12-26 (built as task AR11 of the Apple release plan; it changes the order of the iOS design, section 11.1, and builds its section 12.1, point 1, the privacy cover).
- **Decision, the background:** `sceneDidEnterBackground` on an iPhone puts the cover up, then makes one call, `framebind_host_enter_background`: the masked frame, the wipe and the purge, a wait of at most 1 s (`MAX_BACKGROUND_PURGE_WAIT_MS`), and the layer let go. Until `framebind_host_foreground(true)` Rust refuses a layer, so a layout or a trait change that iOS makes in the background draws nothing. A Mac Catalyst window keeps its layer (`framebind_host_foreground(false)`): it may draw while hidden.
- **Decision, the return:** `sceneWillEnterForeground` first puts a fresh Metal layer in the place of the old one and flushes the transaction (`HostView.replaceMetalView`), then tells Rust that the app is shown, attaches the fresh layer to a new renderer and draws. The layer belongs to `MetalView`, a plain subview of `HostView` that takes no input, so the keyboard, the focus, the gestures, the insets and the accessibility container stay with `HostView` and do not notice. Until its first frame the fresh layer shows the page's colour.
- **Decision, a refused first frame:** Apple does not say whether GPU work is allowed in `sceneWillEnterForeground`, and a renderer looks at a frame's result only when it needs that frame's slot again. So the first frames of every surface after a return are full repaints, one after the other, until the renderer has committed `FAILED_FRAME_FOUND_BY` (`FRAMES_IN_FLIGHT + 1`, 3) of them or has stopped (`HostCore::check_next_frames`); then the page rests. With no drawable the check ends after 5 s of frame time (`RETURN_CHECK_MAX_NS`), with the log line `return_check=late`. A renderer that stopped, or did not start, is replaced while the scene is active, by one attach for each activation; only an attach that was made counts.
- **Decision, the cover:** `PrivacyCover` is an opaque window of its own in the same scene, above alerts and the host's share sheet, never the key window, in the page's colour for the light or the dark setting, with nothing on it. It is up at `sceneWillResignActive`, so also for the app switcher's live card, Control Centre, a system alert and a Face ID prompt, and again at `sceneDidEnterBackground` before anything else, each time with `CATransaction.flush`. It goes when the scene is active again. It waits for no frame and no signal: after a trip to the background the old layer, the one place an old picture could be, has left the window in an earlier transaction. Rust decides (`framebind-apple/src/cover/`). The host's share sheet is dismissed on the move to the background. An iPhone app that runs on a Mac (`isiOSAppOnMac`) and Mac Catalyst have no cover: a window there is not active whenever another one is.
- **The opt-out** (its second half changed 2026-12-27, after the iPhones): a scene delegate that overrides `coversWhenInactive` with false. While the scene is only inactive nothing is hidden: the app switcher's live card, Control Centre and a system alert leave the page in sight, a revealed secret included. The picture the system keeps shows the page, texts and pictures too, and not the masked frame, or an empty page when iOS takes it while the renderer lets go: it depends on the moment. The 16 Pro kept the page with its texts in one run and an empty page in the next, and the Simulator the page without its texts, as a present of the purge, drawn after the glyphs were cleared, had reached the screen first. Only when the page holds a secret is the cover up all the same, from `sceneDidEnterBackground`, before anything else there, until the return has replaced the layer. What counts is what the last frame handed over painted (`App::shows_secret`; a frame that a panic in the app's code took leaves it, as it leaves the screen): a text input that holds a secret, masked or revealed, sensitive text, and what the app marked with `BuildCx::mark_secret`. The paint walk notes these for the glass in any case, on a page without glass too, so the answer costs nothing and a page at rest does no work for it. Four moments are asked, and one yes is enough: just before the scene became inactive, for a secret that left the page less than 1 s before (`cover::LINGERS`) or by a frame the renderer has not committed, as the glass may show it still; any time since, for the same reason; the move to the background; and the masked frame, for a secret that came in that very turn. The first needs one stored time and no work at rest, and covers too often rather than too seldom. Not caught: a frame that waited 1 s or more for a drawable and was committed in the moment before the scene moved. A masked field counts, since its dots tell the length and a widget may draw more than dots. The cover is up as well when the masked frame was not completed.
- **Why the masked frame is not relied on:** on an iPhone the picture is taken before that frame is on the screen, though the GPU has completed it: with the cover off, the picture held the revealed password in 9 of 9 trips on an iPhone 16 Pro. The time a drawable was on the screen (`presentedTime`) reads 0 for a frame drawn under the cover, and for others on the way out and back, so no signal of display can say when it is safe, and none is used.
- **Two words.** *Committed*: the frame is handed to the GPU with its present; `framebind_host_presented_frames` counts these, as D-RENDER-25 has it. *Completed*: the GPU has run it without an error; a true answer of `framebind_host_enter_background` says this of the masked frame, more than the "scheduled" [Apple asks for](https://developer.apple.com/documentation/metal/preparing-your-metal-app-to-run-in-the-background). Neither says that the frame was on the screen, and nothing here needs to know.
- **Why:** the picture is taken [shortly after `sceneDidEnterBackground` returns](https://developer.apple.com/documentation/uikit/uiscenedelegate/scenedidenterbackground(_:)) and [must hold nothing sensitive](https://developer.apple.com/documentation/uikit/preparing-your-ui-to-run-in-the-background); the masked frame still holds a note's text. The frame and the purge stay, for the memory. One export holds the order and one the cover's rules, so Rust tests both and the Swift stays calls. Detaching also ends the renderer whose clear was refused: the return starts a new one, which clears what the old one could not. Core Animation shows the changes of one transaction [together](https://developer.apple.com/documentation/quartzcore/catransaction), so the old layer is gone no later than the cover, whatever transaction UIKit has open.
- **When the time runs out:** Apple gives the method [about 5 s](https://developer.apple.com/documentation/uikit/uiapplicationdelegate/applicationdidenterbackground(_:)) and ends an app that takes longer; the cover is up before. After 1 s the call stops waiting for the purge and stops the renderer: a step that runs ends, a purge that has not started is skipped, and the drop clears in its place. Every wait of the renderer ends 3 s (`MAX_LEAVE_MS`) after the call began: a wait for the GPU is cut to the time left, a drawable, whose wait of 1 s cannot be cut, is asked for only while a whole second is left, and past the limit no clear is committed. What was not cleared stays with the process for the next renderer (`owed.rs`). So, counted from the code, the waits take at most 3 s; the app's own code that runs on `Env::foreground` and the CPU time of the masked frame and of the wipes come on top and have no limit. Not measured.
- **Rejected:** detach first, then hide (the design's order: the masked frame would never be drawn). A detach that does not wait for the render thread (it could submit work after the method returned). A cover only when the masked frame failed (the picture then shows every text that is no secret field). A cover inside the host's view (a share sheet is over it). A cover that waits until a frame was displayed (`addPresentedHandler`): the Simulator does not declare it, its time read 0 for every frame on Catalyst, which would leave the cover up for ever, and it goes against D-RENDER-25's choice 3. A new `HostView` for each return (the keyboard and the focus would go with the old one).
- **Cost:** The cover shows for each system alert and prompt over the app. Every return makes a view, a layer and a new renderer (its pipelines, buffers and glyph textures again) and draws three full frames in place of one; the time is not measured on an iPhone. When the first frame is slow, the user sees the page's colour until it comes.
- **What the iPhones showed** (2026-12-27, an iPhone SE on iOS 26.3 and an iPhone 16 Pro on 18.3, [results](../benchmarks/results/apple/2026-12-27-testlab-privacy-cover.md)): the cover is on the live card and in the kept picture, on every page tried, also in the other light or dark setting, after a rotation and after a return cut short; no old picture in 230 pictures of 30 returns; no renderer was refused in `sceneWillEnterForeground` or at a cold start; `sceneDidEnterBackground` took 16 to 44 ms.
- **Limits, which only a device settles:** how the cover looks for a system alert, a Face ID prompt, AutoFill and paste prompts; VoiceOver over a trip; the file picker's sheet; a value that arrives in the background; an iPhone app on a Mac; a return after the phone was really turned; a swipe to the switcher faster than the test's; and, in an app that opted out, the moment itself of a secret that left the page just before the app did, or whose last frame a panic took, which no test provoked. **Known limits:** while the scene is only inactive the keyboard lies over the cover, with what was typed among its suggestions; the kept picture has neither. Ending the editing would take it away, but AutoFill makes the scene inactive too and fills the field that has the focus, so the editing stays. After Control Centre the page stays empty for 0.55 to 1.3 s, as the system calls the scene active that late. A sheet a plugin shows, the file picker's for one, is covered and not dismissed. When the masked frame was not completed, a drawable with an earlier frame stays with the old layer, under the cover, until the return. A renderer that does not start twice leaves an empty page in the page's colour until the scene is active again. When the light or dark setting changed in the background, the fresh layer has the colour the page had before until its first frame. What is hidden while the screen is recorded or mirrored is [D-IOS-25](#d-ios-25).
- **Status:** Built. The order, the cover's rules, the repaints, the deadline and the wipe are tested on Linux, the exports, the Metal renderer and the Swift on a Mac, and two iPhones ran it. The opt-out's cover over a secret was built after them and ran on the 16 Pro the same day: the kept picture was the plain page colour in 21 of 21 trips with a password in clear, and with no secret on the page it showed the page with its texts. The cover as committed, with the two fixes of the fourth review (a frame lost to a panic, a secret that left the page less than 1 s before), ran on both iPhones that evening: with the cover on every card, live and kept, was the plain page colour, but for the keyboard on the live card; with it off and a password in clear 21 of 21 kept pictures were plain on each phone; with it off and no secret on the page the 16 Pro kept an empty page this time.
- **Detail:** `2026-11-15-ios-host-design` 11.1 and 12.1; [`host-contract.md`](host-contract.md) sections 2 and 13; `framebind-host/src/surface/mod.rs`: `SurfaceSlot::leave_screen`; `framebind-host/src/host/return_check.rs`; `framebind-apple/src/cover/mod.rs`; `HostView.replaceMetalView`.

<a id="d-ios-25"></a>
### D-IOS-25: While an iPhone's screen is captured, only secrets are hidden

- **Date:** 2026-12-27 (draft; built as task AR11b of the Apple release plan; it changes the iOS design, section 12.1, point 2, which covers the whole app).
- **Decision (the maintainer, 2026-12-27):** while the screen is recorded, mirrored or shared, only secrets are hidden by default; the rest of the app stays visible and usable. The app's developer can choose the whole app, or nothing.
- **One setting:** `AppConfig::hide_in_capture(CaptureHiding::Secrets | App | Nothing)`, `Secrets` without the call. The iPhone's host reads it, as iOS tells of a capture and blocks none. Android (`FLAG_SECURE`) and Windows (`SetWindowDisplayAffinity`) keep the whole window out of a capture and do not read it, so no choice here loosens them; their only switch is the one for test builds. The native Mac and Linux have no way to block a capture or to hear of one, and hide nothing.
- **A secret field** is masked in the first frame made after the host heard of the capture. It cannot be revealed while the capture runs, and stays masked after it until the user reveals it. The eye is dimmed. The framework has no words of its own for the reason, as it has them in no language: `TextField::reveal_blocked_text` takes the app's, which a press on the eye shows under the field and announces. Without it the eye is disabled, which VoiceOver says. The bullets still tell the length.
- **What the app marked** (`BuildCx::mark_secret`), sensitive text, and an input of a secret whose widget does not say that it masks itself (`BuildCx::mark_self_masking`) are a solid shape in the element's box: opaque, one colour, a fifth of the way from the page's colour to black or white, faded only as the page around it is. No drawing of the element or of what lies in it is given to the renderer, on top of the tree and past the box included, so no glass and no kept backdrop holds it. A canvas nothing marks is known to draw sensitive text only once its callback ran: all it pushed is then taken out of the scene (`Scene::mark`, `Scene::rewind`) before the shape is pushed, with no heap operation. Painting the shape over it let it through in a page that fades. A picture on such a canvas may still be decoded and lie in the GPU's memory, as before the capture; no frame draws it. The layout does not change: a box as wide as its content still tells how long that is. Touches do not change either: a menu or a sheet built inside a marked card is unseen and still takes them, so mark the value and not the card.
- **When the capture ends** a `secret_field` stays masked, and what is marked and sensitive text show again: the framework knows of no gesture that revealed them. An app that shows a marked thing on demand closes it when `Env::secrets_hidden` turns true.
- **What is not marked shows:** a note's plain text, a title, a picture, and a snackbar, an error text or a dialog that repeats a marked value. The app says what is a secret.
- **A wrong "captured"** takes the reveal of a `secret_field` away, and its copy menu with it, which needs the secret shown. An app gives each secret a copy button that needs no reveal, so the user still gets at it.
- **The value:** `CaptureWatch` (Swift) reads `UITraitCollection.sceneCaptureState` from iOS 17 on and `UIScreen.isCaptured` on iOS 16, at connect before the first frame, on each change, on a return and when the scene is active, and sends it with `framebind_host_set_captured`. An app reads `Env::screen_captured` (the system's word) and `Env::secrets_hidden` (what is done about it), for a line of its own on the screen.
- **How many frames still show a secret:** none that is made after the host heard. Up to three were handed over before: the one on the screen, one committed after it, and one that waits for the render thread, which the new frame replaces when the thread has not taken it. So the masked frame is the fourth at the latest, and is drawn at once and not at the next tick. How long the system takes to tell of a capture that has begun, Apple does not say.
- **A capture that starts while the cover is up,** from Control Centre for one, of which the system may tell only when the scene is active again: the cover stays until the masked page is on the display. No presented handler is used ([D-RENDER-25](#d-render-25) stands). The layer has two drawables and gives one back only once another is on the display in its place, so when a second masked frame was committed, the first one shows, and no frame with a secret does. The host draws those frames by itself, also for a page at rest. A renderer that is late ends the wait after one second, also when the app's code panics in each of those frames, so nobody is locked out. A capture that starts in front of the user puts no cover up: it would flash, and the system's own delay is probably longer.
- **The app's code panics on hearing of the capture:** the secrets are left out before it hears, the shell is told of the change all the same, and so asks for the cover and draws the frame at once.
- **The masked frame is lost to a panic** (2026-12-27): a lost frame leaves the one before it on the screen, with the secret, and an app that panics in every frame would leave it there for the whole capture. The host hands over an empty page in the page's colour in its place, in the same call (`HostCore::try_frame`), and the app's page follows as soon as it can be drawn. The same goes for the first frame after a lock's wipe, on every platform. An app that hides nothing keeps its page.
- **The renderer stops before it drew a masked frame** (2026-12-27): nothing can be drawn over the old page, so the cover goes up in front of the user, for an app that opted out of the cover of an inactive scene too. It goes when a new renderer committed two masked frames, or with the capture. No time ends it: the app under it is a still picture with a secret on it. A page that showed no secret is not covered, nor one whose masked frame was committed before the renderer stopped. *Committed* is all the host knows here ([D-IOS-24](#d-ios-24)): a masked frame that the GPU refuses after its commit counts as drawn. This cover says nothing and leaves the editing alone: typing and a hardware key still reach the page under it, and VoiceOver reads it. While the renderer is gone no frame is asked for, so the phone rests.
- **With the cover's other reasons** ([D-IOS-24](#d-ios-24)): each holds by itself, and the cover goes with the last. An opt-out (`coversWhenInactive`) concerns the inactive scene alone. A shape in place of a secret is no secret for the opt-out's rule in the background (`App::shows_secret`); the frame before it was one, and counts for 1 s more. A capture that starts in the background waits for nothing, since the return's layer is a fresh one and holds masked frames alone; one that ends there leaves the reasons of the trip.
- **The whole app** (`CaptureHiding::App`): the privacy cover of [D-IOS-24](#d-ios-24) is up for as long as the capture runs, whatever the scene does and whatever `coversWhenInactive` says, and off after it unless the scene is not active or a frame was not masked. The app can give it a text (`HostSceneDelegate.captureCoverText`), so that the user knows why, and VoiceOver speaks it; without one it is empty. Editing ends when this cover goes up, and no key reaches the app under it; the cover of a scene that is not active leaves the keyboard alone, as AutoFill fills a field under it. The secrets are hidden under it too, which is all that is done in Mac Catalyst and for an iPhone app on a Mac, where there is no cover.
- **Why:** a user who mirrors the screen on purpose or asks for help in a call can use the app, and gives no password away. A cover over the whole app looks like an app that stopped.
- **The lab:** a test lab's own video can count as a capture (Firebase Test Lab makes none on iOS 18 and later). `--lab capture=show` hides nothing, in a build with the Cargo feature `lab` only ([D-API-24](#d-api-24)); an app that ships has no such switch.
- **Rejected:** the cover by default (the design's). A blur (it tells length and shape). A mask in each widget alone (one that forgets shows the secret). An opaque shape over what a hidden canvas drew (it would pop in a page that fades). The cover for an instant at each capture (it flashes). The trick that puts content in a secure text field's layer (private behaviour). Reading both of Apple's values from iOS 17 on (`isCaptured` is [reported to stay true](https://developer.apple.com/forums/thread/693036) on some phones, which would lock every secret).
- **Cost:** one branch for each painted element. Up to a few extra frames for a capture that starts under the cover. Two values in `Env`, one enum, and three methods an app or a widget calls (`hide_in_capture`, `reveal_blocked_text`, `mark_self_masking`).
- **Limits:** Apple documents [a scene "currently being mirrored or recorded"](https://developer.apple.com/documentation/uikit/uitraitcollection/scenecapturestate) and, for the older property, [recording, mirroring and AirPlay](https://developer.apple.com/documentation/uikit/uiscreen/iscaptured), and names neither QuickTime nor a call. Developers report misses: [a recording that runs at launch](https://developer.apple.com/forums/thread/760859) (an iOS 18 beta), [an expanded Live Activity](https://developer.apple.com/forums/thread/817446), and [iPhone Mirroring, which no public API tells of](https://developer.apple.com/forums/thread/764466). A screenshot cannot be prevented; [its notification comes after it](https://developer.apple.com/documentation/uikit/uiapplication/userdidtakescreenshotnotification). VoiceOver's voice (it still reads the page under the cover of `CaptureHiding::App`), what the system's keyboard shows, and a sheet a plugin shows are not the framework's to hide. The accessibility tree keeps a marked secret, as before. In the Simulator the last frame of a quick burst can be lost until the next one (Apple's side); on an iPhone not seen, being checked.
- **Status:** Built, not run on an iPhone. In the Simulator (iPhone 17, iOS 26.5), with the trait set by the public override (`traitOverrides`), on a test page made for it: a revealed password was masked and its eye dimmed, a marked text, and a canvas with a sensitive code, a grid and a picture, at opacity 1 and at 0.5, were one plain shape each, and the line that nothing marks stayed; a press on the eye showed the app's reason; after the capture the marked things were back and the password stayed masked. With `CaptureHiding::App` only the cover and its text showed, and no view was first responder until the capture ended. With the capture told in the turn in which the scene is active again, the cover went after 38 to 60 ms (nine runs; one on a loaded Mac took 345 ms). `simctl io recordVideo` does not count as a capture there, whether it starts before the app or after. VoiceOver was not heard, and no key was typed under the cover. Four earlier pictures that seemed to show a secret during a capture were taken late: on a loaded Mac `simctl io screenshot` ran seconds after it was asked for, when the test had ended the capture (proven for two of them; the other two show the same signs). With the capture held until the file was written, 0 of 14 launches showed one.
- **Detail:** `framebind-core/src/paint.rs`: `hides`, `Painting::paint_solid`, `Painting::paint_canvas`; `framebind-host/src/host/capture.rs`: `HostCore::screen_captured`; `framebind-host/src/host/lost_frame.rs`: `HostCore::blank_for_lost_frame`; `framebind-apple/src/cover/mod.rs`: `PrivacyCover::frame_asked`, `PrivacyCover::cover_stopped_capture`; `iOS/CaptureWatch.swift`; [`security.md`](security.md#screen-capture-on-apple-platforms).

<a id="d-ios-26"></a>
### D-IOS-26: A new Metal layer's newest picture is drawn again after 100 ms and 300 ms

- **Date:** 2026-12-27, after two iPhones showed the fault; the guard ran on both on 2026-12-28.
- **The fault.** When several frames are presented quickly on a `CAMetalLayer` that has just been given to a window, with two drawables, the last one can be lost: an earlier picture stays on the screen until the next frame, for good on a page at rest. The frame is committed and completed like any other, and nothing tells the app. The lost frame can be the one that hides something: a lock screen over the first page, a masked secret. Numbers: [results](../benchmarks/results/apple/2026-12-27-testlab-new-layer.md).
- **Decision:** a host whose compositor does this calls `HostCore::draw_again_on_new_surfaces`; the Apple host does as it gets a layer, on the iPhone, Mac Catalyst and the native Mac. Every surface given to `HostCore::attach` then has its newest picture drawn again 100 ms after its newest frame and once more 200 ms later, which is 300 ms after the last frame of a page at rest. Each comes once for a surface, and a newer frame starts the time again: a page that goes on changing gets neither until it rests, and one that steps every 125 ms gets the first one only, one time. They are full repaints of the app's present state, so a lock or a masked secret in between is what comes again. `HostCore::next_deadline_ns` gives the time, so the shell's one timer wakes the display link, which pauses after the frame. After both nothing is left.
- **Where:** in `HostCore::attach`, because every moment with a new layer or a new renderer goes through it: the launch, a return from the background (a fresh layer each time, [D-IOS-24](#d-ios-24)), a renderer that stopped and is replaced, a scene that connects again.
- **Why two.** 300 ms was proved first (0 lost of 28 on each iPhone). 100 ms alone was enough for the tiny app on both (0 of 26 on each, where 28 of 28 were lost without it), so an old picture goes in a tenth of a second and not in a third. Framebind ran with both only, so the second stays. The second also stands in for a first that came just after a late commit. A frame drawn for another reason at the moment an extra one is due counts as that one, so a page that changes then may get only the second, 200 ms after its last frame.
- **A frame not committed yet** (a cold start builds its pipelines first) is waited for: the time starts again while the newest frame waits, for at most `RETURN_CHECK_MAX_NS` (5 s), since an extra frame right behind a late one would be a burst again.
- **The move to the background** needs no more. In the background nothing is drawn and nothing wakes the app; on an iPhone the layer goes, and the wait with it. The masked frame of an app that leaves at once can be lost too, but the picture iOS keeps never depended on it: the cover hides the page, and an app that opted out is covered while a secret is on it ([D-IOS-24](#d-ios-24)). A Mac window that is shown again draws first, and the frame that is still owed goes with that one.
- **Rejected:** three drawables (they end the fault and cost a full-screen buffer all the time; `MAX_DRAWABLES` stays 2). Asking whether the frame was shown: a presented handler goes against [D-RENDER-25](#d-render-25), and `presentedTime` was 0 for frames that were on the screen. A present right after the last one, or after a wait for the commit: 1 ms was not enough. Slower opening frames: with the second picture held back for 50 ms the Simulator lost none, but every opening change, a lock too, would come that much later at every start and return, an iPhone loses pictures at a frame a tick and the wait it needs is not known, and one that is too short leaves the old picture for good. A redraw of the renderer's kept scene without the app: it needs a second path beside the frame's for the lock, the purge and the frame numbers, to save one paint walk.
- **Cost:** two full frames and two wakes for each new layer, so for each return on an iPhone; five frames in place of three there. A steady frame has a few comparisons more and no heap operation.
- **With what came the same day:** the guard's frames are frames like any other. One due during the repaints of a return is one of them, and the times count from the last; it holds no secret while the screen is captured, and a lock's purge may follow it. A panic of the app's code in one is followed by one more try, as for any lost frame, so an app that always panics loses three frames for each new layer, and then rests. The wait of the cover for two masked frames counts committed ones: when a capture starts within a new layer's first frames, the cover may go up to 300 ms before a lost masked frame is made good.
- **What the old picture can be:** one drawn on this same layer, never one of before a trip on an iPhone, whose layer is gone. An app that locks as `Env::foreground` changes, or by a timer that ran out, has the lock screen in the first frame of the return (`surface/tests.rs`: `a_lock_at_the_return_is_in_its_first_frame`). One that learns later that it must lock, from a plugin's answer for one, draws its page first, and that page is the old picture. The cover is over it only until the scene is active; it waits for no frame.
- **Limits:** until the first extra frame an old picture can be on the screen for a tenth of a second, and for a third when that one is lost too. Seen on two iPhone models and no others. Framebind lost no picture at a return without the guard either (0 of 108 on each), so there it is a precaution: the tiny app loses every one on such a layer. Neither a new drawable size on a layer in use nor a layer with a second of frames lost a picture on an iPhone, so there is no guard for them. Android, Windows and Linux have no such call: the fault was not looked for there, so it is not known whether they have it.
- **Status:** Built, and proven on 2026-12-28 on an iPhone 16 Pro (iOS 18.3) and an iPhone SE 3 (26.3), on each: 0 of 55 launches and 0 of 110 returns lost with the guard, 15 of 27 launches without it, in turn in one run.
- **Detail:** `framebind-host/src/host/new_surface.rs` and its tests; [`host-contract.md`](host-contract.md) section 3.

<a id="d-desktop-01"></a>
### D-DESKTOP-01: macOS first, then Windows and Linux, after iOS

- **Date:** 2026-11-15.
- **Decision:** Desktop comes after iOS: macOS (reusing the Metal backend), then Windows and Linux (Vulkan; the OpenGL 3.3 fallback is not scheduled since 2026-11-19, D-RENDER-05). Each gets its own spec, adding a platform crate (`platform-macos` and so on) beside `framebind-android` with no `framebind-*` change.
- **Why:** See D-SCOPE-08.
- **Rejected:** Desktop before iOS.
- **Cost:** None recorded.
- **Status:** Replaced as an order on 2026-12-19 by [D-OSS-21](#d-oss-21): the Mac, Linux and Windows ship in 0.1.0 with Android and iOS. Before that, its order for Windows and Linux replaced on 2026-12-11 by [D-DESKTOP-04](#d-desktop-04) (they start now, beside 0.1.0), and its Vulkan-only renderer for Windows by [D-DESKTOP-05](#d-desktop-05) (Vulkan and Direct3D). Its "no `framebind-*` change" is replaced by [D-DESKTOP-06](#d-desktop-06) (2026-12-12). What the desktop hosts must match is set by a desktop parity map, not the Flutter one (D-SCOPE-13, 2026-11-15).
- **Detail:** Spec §3, §9.

<a id="d-desktop-02"></a>
### D-DESKTOP-02: Desktop input designed in from day one

- **Date:** 2026-11-09.
- **Decision:** Hover, cursor shapes, wheel and trackpad, keyboard focus and shortcuts, context menus, resizable windows and high-DPI scaling are designed in from the start.
- **Why:** Cheap now, costly later.
- **Rejected:** Nothing recorded.
- **Cost:** None recorded.
- **Status:** Partly built: keyboard focus, shortcuts and context menus exist; hover, mouse buttons and the wheel do not (backlog O-M26). A second `App` inside the first now works (for multi-window, 2d-3).
- **Detail:** Spec §5; backlog O-M26, O-M22.

<a id="d-desktop-03"></a>
### D-DESKTOP-03: A choice of the first-party app

Not in the public record: a choice of the private app. The HTTPS plugin uses the system's libcurl on Linux and WinHTTP on Windows.

---

## Security and privacy


<a id="d-desktop-04"></a>
### D-DESKTOP-04: Windows and Linux desktop hosts start now, beside the 0.1.0 release

- **Date:** 2026-12-11 (the maintainer).
- **Decision:** Work on the Windows and Linux desktop hosts (R-DESK-3) starts now, in parallel with the Android 0.1.0 release ([D-OSS-17](#d-oss-17)), before iOS and before macOS. It is not part of 0.1.0. Its first code task is R-OSS-3 part 1 (the Android surface constructor out of `VulkanBackend` behind a per-platform surface constructor), which the desktop hosts build on. Each host still gets its own spec first, and the desktop parity map ([D-SCOPE-13](#d-scope-13), R-DESK-5) sets what they must match.
- **Why:** The maintainer's choice of order; desktop developers are a target of the framework (pillar 4).
- **Rejected:** The order of [D-DESKTOP-01](#d-desktop-01) (macOS first, all desktop after iOS).
- **Cost:** A second line of platform work beside the release, sharing `framebind-render`, `framebind-host`, the workspace `Cargo.toml` and the docs with it. Windows does not run on the Mac the work is done on: testing needs a virtual machine or the public CI's runners.
- **Status:** Decided. Replaces D-DESKTOP-01's order for Windows and Linux. 2026-12-19: [D-OSS-21](#d-oss-21) puts Windows and Linux in 0.1.0.

<a id="d-desktop-05"></a>
### D-DESKTOP-05: Windows renders with Vulkan and Direct3D; the desktop twins are WinUI 3 and GTK 4

- **Date:** 2026-12-11 (the maintainer; GTK 4 with libadwaita chosen from several options).
- **Decision:**
  1. The Windows host draws with both the existing Vulkan backend, through a Win32 `PlatformSurface` ([D-RENDER-26](#d-render-26)), and a Direct3D backend beside it, as Metal is beside Vulkan. Which one is the default, how the host picks at start, and Direct3D 11 or 12 are questions of the Windows and Linux host spec, settled by measurement. This replaces D-DESKTOP-01's "Vulkan" for Windows; Linux stays on Vulkan ([D-RENDER-05](#d-render-05)).
  2. Rule 17's native twins on desktop are WinUI 3 in C# (Windows App SDK) on Windows and GTK 4 with libadwaita on Linux.
  3. The Windows and Linux work goes on in parallel with the 0.1.0 release. It does not wait for the release and is not paused.
  4. The recheck of the reference cells marked "?" in [`desktop-capabilities.md`](desktop-capabilities.md) waits until before the first desktop release.
- **Why:**
  1. Zed moved its Windows renderer from Vulkan to Direct3D 11. Vulkan did not run on some users' machines or in Windows virtual machines, and the move lowered memory use (Zed's blog, "Windows progress report"; the port commit "windows: Port to DirectX 11 (#34374)"). Direct3D has a software device (WARP) on every Windows, virtual machines included, where this project's Windows testing runs. Keeping Vulkan keeps one renderer shared with Android and Linux.
  2. A twin is what developers write for new apps on that OS, as Compose is on Android. Microsoft names WinUI 3 for new Windows apps. Windows Forms and WPF lead in use (23% and 18% of .NET developers in JetBrains' State of .NET 2025), mostly in existing apps. GTK 4 with libadwaita is GNOME's current toolkit.
  3. The maintainer's order.
- **Rejected:** Vulkan alone on Windows (D-DESKTOP-01); Direct3D alone (it drops the shared renderer); WPF, Windows Forms or plain Win32 as the Windows twin; Qt 6 as the Linux twin; pausing Windows and Linux to work on Android, iOS and Mac only.
- **Cost:** a third GPU backend to keep, with its own shaders; whether `naga`'s HLSL output serves Direct3D 11 is a question of the host spec. Two twin apps in other languages, each built on its own OS only.
- **Status:** Decided. The host spec carries the questions that follow from it; answered 2026-12-12 ([D-DESKTOP-06](#d-desktop-06), [D-RENDER-27](#d-render-27), [D-TEST-14](#d-test-14)). 2026-12-19 ([D-OSS-21](#d-oss-21)): both Windows renderers are built and tested on GitHub's Windows machine with its software drivers (SwiftShader's Vulkan, checked there on 2026-12-15; Direct3D's WARP, not checked there yet), and 0.1.0 ships even if no real graphics card has run them.

<a id="d-desktop-06"></a>
### D-DESKTOP-06: The Windows and Linux hosts' shape

- **Date:** 2026-12-12 (the maintainer, answering the 46 questions of the host spec in rounds; the plan).
- **Decision:**
  - **Crates.** Per-OS host crates (`framebind-windows`, `framebind-linux`), a `framebind-desktop` facade holding the desktop `app!` (an app is a binary, and the macro writes `fn main`), and a desktop gallery binary.
  - **Windowing.** Our own code on Win32, Wayland and X11, with no `winit`. Wayland and X11 are in one binary, chosen at start, Wayland first. Linux runs our own `poll` loop on `rustix`.
  - **Text input.** TSF from the start on Windows; text-input-v3 on Wayland and our own XIM client on X11.
  - **Keys and pointer.** Physical key codes as USB HID usages, beside the page keys, and mouse buttons in the core now.
  - **Background.** On desktop, background means minimised, hidden, suspended or a locked session, not focus loss; `AppConfig::mask_on_focus_loss` is an opt-in.
  - **Windows versions.** Windows 10 1809 and later. A protection a build lacks runs as a logged, documented limit, never a refusal.
  - **Order.** The Linux line first. The Windows line is measured on a physical PC; until then Windows code is type-checked on another system, with no Windows virtual machine.
  - **Changes to earlier rules.** [D-DESKTOP-01](#d-desktop-01)'s "no `framebind-*` change" is replaced: the hosts change core, host, render and widgets as the spec's section 20 lists. [D-REUSE-03](#d-reuse-03) is relaxed for the Linux accessibility adapter's own threads (`zbus` through `accesskit_unix`). `AGENTS.md` guideline 40's list of exhaustive host-facing enums grows by two, `WindowRequest` and the `ResizeEdge` a host matches inside it (the maintainer's yes, 2026-12-12), in the task that adds them; `AutofillHint` may join the same list. A plugin's desktop half implements a trait that lives in core beside `NativeSide`, under a platform-neutral name (`PlatformHalf`), so no plugin crate uses a host crate; the half is a crate of its own, which uses core, its plugin's Rust half, `framebind-text` where it catches a panic and, on Linux, `framebind-portal` (guideline 22); `framebind-host` runs it.
  - **New dependencies (rule 3).** `wayland-client`, `wayland-backend`, `wayland-protocols`, `xkbcommon-dl`, `x11rb`, `rustix`, `accesskit_windows` and `accesskit_unix` with `zbus`, and `windows` (D-RENDER-27). The HTTPS plugin's desktop stack is WinHTTP on Windows and, since 2026-12-23, the system's libcurl loaded at run time on Linux, with no new crate (`ureq` on rustls before that). Secrets (changed on 2026-12-26 and 2026-12-27; it was a TPM with DPAPI as the fallback): on Windows the developer chooses between basic protection (DPAPI) and basic plus a key in the PC's TPM through CNG, both in 0.1.0 with no new crate, and where there is no TPM the second is refused and never falls back by itself; on Linux the Secret Service, with the Secret portal for Flatpak after 0.1.0; the design.
  - **Build changes (rule 4).** The four desktop targets in `rust-toolchain.toml`, the Windows targets in `deny.toml`, `check-target-deps.sh` extended, and `scripts/build-desktop.sh`.
  - **Packaging.** Zip and tarball for development; MSIX, MSI and Flatpak for releases.
- **Why:** The maintainer's answers. Full control of text input, touchpad phases and the security duties, which `winit` 0.30 does not reach; reach across Linux desktops; the widest Windows reach the security model allows with stated limits.
- **Rejected:** `winit`. Wayland only, or X11 only. IMM32 first. A Windows virtual machine. Windows 11 only. Refusing to start on old builds. `calloop`. Our own blocking D-Bus client.
- **Cost:** About 1 MB of platform code to own, judging by GPUI's. A D-Bus stack of about 86 crates on Linux. TSF's COM text store before any Windows text input works. Windows work waits for hardware. More Windows versions to test.
- **Status:** Decided. The plan's tasks build it, the Linux line first. 2026-12-14, the maintainer (from three choices, after H2's review): the desktop hosts time the clear of a sensitive clip themselves, inside the shared `ClipPolicy` (the deadline and its expiry live in the policy; each host runs one OS timer for it), so the clear comes on time while the app is in the background or its window is covered and gets no frames, as Android's host does; core's clear request stays a second trigger, matched by serial. Rejected: a core API that runs the clip timers without a frame (it still needs a host timer for covered Wayland windows); keeping the limit.
- **Detail:** the spec; the plan; [`desktop-parity.md`](desktop-parity.md).

<a id="d-desktop-07"></a>
### D-DESKTOP-07: The Linux host's frame callback is an exception to rule 11

- **Date:** 2026-12-15 (the maintainer, for a test that holds the number and nothing used at rest).
- **Decision:** On Linux under Wayland, each frame callback makes 2 heap allocations on the render thread and 2 frees on the UI thread, inside `wayland-backend`. They are accepted, for the Linux host only. Framebind's own part of a tick makes 0, and at rest no callback is asked for, so nothing is used.
- **Why:** The protocol makes a new object for each callback, and the library keeps a flag and a box for each object. Only `unsafe` calls to `libwayland-client` past the crate would avoid them.
- **Rejected:** Our own calls to `libwayland-client` for the callback: more `unsafe` code to review, for 2 small blocks a frame.
- **Cost:** The UI thread of the Linux host is not off the heap in a steady frame. `libwayland-client` allocates in C as well, which no test counts.
- **Status:** In force. `a_frame_callback_costs_four_heap_operations` (`framebind-linux/src/wayland/frames/callback/tests.rs`) pins 2 and 2 on Linux, and passes there (ubuntu-24.04, 2026-12-15, through [D-TEST-15](#d-test-15)). A higher number is a defect, not part of the exception.
- **Updated 2026-12-27:** the last frame of a run asks for a callback too, one that is no tick ([D-DESKTOP-08](#d-desktop-08)). Each frame still has one, and at rest none is asked for.

---

<a id="d-desktop-08"></a>
### D-DESKTOP-08: On Linux no present waits while the app is in the background

- **Date:** 2026-12-27.
- **Decision:** In the background the render thread presents a frame only when the compositor has shown every one before it, which a frame callback with each present tells, and the renderer's purge presents nothing (`Purge::off_screen`). The first three ticks after the move draw the masked frame again.
- **Why:** Mesa's present in FIFO mode waits with no limit for the frame before it to be shown, and a hidden window's never is. The render thread would stay in that call, and the close waits for that thread. The old rule, a purge with `presents: 0`, was no way out: an atlas clear that waits still went with one present.
- **Rejected:** `VK_PRESENT_MODE_MAILBOX_KHR` for the whole life of the window, which never waits: Mesa gives it one more image (8 MB at 1080p, 33 MB at 4K), and a driver need not have it. Dropping the renderer at each move: the return would make a device and every pipeline again. A wait with a time limit on the render thread: the close would take as long.
- **Cost:** The older frames in a hidden window's other buffers stay in graphics memory until the app draws again, where Android, Apple and Windows put the masked frame into them. A window hidden while a frame is on its way keeps its last frame until the compositor paints it again, for a frame or two. A purge in the foreground still presents up to twice in one call: hidden just then, the window holds the render thread, and the close, until it is shown.
- **Status:** Built, tested with a stand-in for the compositor; not seen on a real desktop.
- **Detail:** [`host-contract.md`](host-contract.md) section 13; `crates/framebind-linux/src/wayland/frames/mod.rs`, `crates/framebind-linux/src/background/mod.rs`.

<a id="d-desktop-09"></a>
### D-DESKTOP-09: On Windows a password field's value and text are its bullets

- **Date:** 2026-12-27 (the maintainer accepts that `accesskit_windows` 0.35.2 answers a password's value and text with the bullets, which tell its length).
- **Decision:** The Windows host uses `accesskit_windows =0.35.2` unchanged. A secret field is a `PasswordInput` of bullets in the tree, revealed or not (the host turns on `App::mask_revealed_secrets`), and UI Automation's `IsPassword` is true for it. A client that reads its Value, or its text through the text pattern, gets the bullets, one per character: the length, never the text.
- **Why:** The maintainer accepts the length. AccessKit's adapter has no password case of its own beyond `IsPassword`: it answers a node's value and text runs as the tree holds them, so the text stays out by keeping it out of the tree.
- **Rejected:** Stripping the value and text runs from a password in the host (the patterns go, and Value is "not supported", not the error Microsoft's page asks for). A fork of the adapter that answers an error, as Android's is vendored (a fork to keep up). Fixing it upstream first (W6 waits on a release).
- **Cost:** A screen reader, and any UI Automation client of the session, learns a password's length, which Microsoft's Edit control type page says a password's Value must not give. A revealed password is read as bullets, not as the text the user sees, unlike Android.
- **Status:** In force. `a_masked_secret_is_bullets_in_the_tree` and `a_revealed_secret_is_bullets_in_the_tree_too` (`framebind-windows/src/accessibility/tests.rs`); on Windows, `a_masked_password_reads_as_bullets` and `a_revealed_password_reads_as_bullets` read it through a UI Automation client (`framebind-windows/src/accessibility/machine_tests.rs`, the feature `Win32_UI_Accessibility` for tests only).
- **Updated 2026-12-27:** Linux follows the same rule (decided for L6): a screen reader may read a secret's bullets, and so its length, never its text, masked or revealed; the Linux host turns on `App::mask_revealed_secrets` too.
- **Detail:** [`host-contract.md` §11](host-contract.md#11-accessibility); desktop spec §10.

<a id="d-sec-01"></a>
### D-SEC-01: Nothing secret is logged

- **Date:** 2026-11-09 (spec); applies to the framework, the plugin channel and both sides of JNI.
- **Decision:** User text, payloads, keys, tokens, OTPs and passwords are never logged; `Debug` of anything holding a payload or text shows lengths only; Kotlin never logs.
- **Why:** Logs are read by people and tools that have no right to the data.
- **Rejected:** Nothing.
- **Cost:** Debugging relies on lengths and ids.
- **Status:** In force.
- **Detail:** Spec §7.2; `AGENTS.md` rule 7; components design §5.2.

<a id="d-sec-02"></a>
### D-SEC-02: One rule decides what is secret; secret text is masked and wiped

- **Date:** 2026-11-11 (wiping), 2026-11-12 (one rule).
- **Decision:** `InputKind::holds_secret` decides: a field is secret if its kind or its buffer says so; the keyboard, the accessibility tree and the editor's text layout all use it. Secret text is masked by default and wiped (`zeroize`) when dropped or replaced, including the framework's own painted copy; glyph and icon pixels are wiped when evicted.
- **Why:** Two rules disagreed (final review I2).
- **Rejected:** Separate checks per subsystem.
- **Cost:** Copies outside our control (AccessKit's tree, Java strings) cannot be wiped (spec §7.3).
- **Status:** In force.
- **Detail:** M2c plan; M2d-3 plan, "One rule for secret"; `AGENTS.md` rule 8.

<a id="d-sec-03"></a>
### D-SEC-03: Passwords and accessibility services

- **Date:** 2026-11-12.
- **Decision:** A masked password is read only as bullets. A shown password re-masks on focus loss, on a press outside, on an accessibility scroll outside, on Done and on background; a re-masked field gets new node ids. The view is data-sensitive on API 34+, provides no Assist or autofill structure, and turns content capture off. Turning accessibility off drops the adapter with its copy of the screen.
- **Updated 2026-12-25:** the autofill structure holds the fields an app hints, with no text ([D-SEC-24](#d-sec-24)). Without a hint it is empty as before. The assistant still gets nothing.
- **Why:** So password text is never sent again as the "before" text of a text-changed event, and services and the assistant see nothing they should not.
- **Rejected:** Keeping node ids (would re-send the text).
- **Cost:** TalkBack can lose its place after a re-mask; on API 30–33 any enabled service can read a shown password (an Android limit).
- **Status:** In force.
- **Detail:** Spec §7.3, "Accessibility services".

<a id="d-sec-04"></a>
### D-SEC-04: `unsafe` is confined

- **Date:** Date not recorded.
- **Decision:** `#![forbid(unsafe_code)]` in `framebind-core`, `framebind-layout`, `framebind-text`, `framebind-widgets`, `framebind-gallery`, `framebind-plugin-demo` and `framebind-widget-pack-example`. `unsafe` exists only in `framebind-render` (Vulkan), `framebind-android` (JNI, `mmap`), the `app!` expansion and the vendored adapter, each block with a `// SAFETY:` comment that states only what is true.
- **Why:** Reason not recorded.
- **Rejected:** Nothing recorded.
- **Cost:** Platform work that needs `unsafe` lives in host crates.
- **Status:** In force.
- **Detail:** `AGENTS.md` rule 9.

<a id="d-sec-05"></a>
### D-SEC-05: Hostile fonts are checked before parsing

- **Date:** 2026-11-12, 2026-11-14.
- **Decision:** A load-time pre-pass checks counts and variation stores before any parser; cmap groups are clamped and the COLR paint walk has a budget; every later call into a font's model runs in a panic boundary, and a call that panics retires the font (2026-12-12); `FontData` asserts its owner's bytes did not change; only files on system partitions are mapped.
- **Why:** A hostile system font could spin the CPU (backlog O-M27), and an owner that changed its bytes could slip past the pre-pass.
- **Rejected:** Trusting system fonts.
- **Cost:** A font that breaks the specification in a table the pre-pass checks is refused, also where the parsers read it without harm. CFF2 variable faces were refused until 2026-12-21 (D-TEXT-06).
- **Status:** In force. The time a glyph takes is bounded since 2026-12-22 by the budget of [D-TEXT-12](#d-text-12).
- **Detail:** M2d-3 plan; memory plan, Task B.

<a id="d-sec-06"></a>
### D-SEC-06: A choice of the first-party app

Not in the public record: a choice of the private app. The framework seals no keys; an app does that with the platform's key store.

<a id="d-sec-07"></a>
### D-SEC-07: App-wide protections on Android

- **Date:** 2026-11-09.
- **Decision:** `FLAG_SECURE` on the whole app; `allowBackup="false"` and data-extraction rules; a network security config forbidding cleartext; release builds strip debug logging; permissions limited to what the app needs; copied secrets marked sensitive and cleared after 60 s.
- **Why:** The threat model in spec §7.3.
- **Rejected:** Nothing recorded.
- **Cost:** A copied secret was not cleared while the app was in the background (backlog O-I6); [D-SEC-13](#d-sec-13) clears it with a blind clear and an alarm, at the price of a clear that may come 60 s to 105 s after the copy and may remove a later clip.
- **Status:** `FLAG_SECURE`, `allowBackup="false"` with data-extraction rules, the clipboard clear (without a return since D-SEC-13) and the empty permission list are built; the rest is each app's own setting.
- **Detail:** Spec §7.2; backlog.

<a id="d-sec-08"></a>
### D-SEC-08: Staging bytes are wiped at the slot's next use and at swapchain teardown

- **Date:** 2026-11-19.
- **Decision:** Each frame in flight counts the staging bytes its last atlas upload wrote. The slot's next use wipes exactly that range with `zeroize`, after the fence wait and before new bytes are written; a swapchain teardown wipes every slot's range after `device_wait_idle`; dropping the backend wipes each staging buffer whole. A frame that follows no upload wipes nothing.
- **Why:** Staging holds glyph pixels, which can show a revealed password; before this they stayed until a later upload wrote over them or the buffer was destroyed.
- **Rejected:** Wiping the whole buffer each frame (it grows to several MiB for a colour atlas reupload: milliseconds on the render thread per frame for bytes mostly zero already); wiping on a timer at rest (a timer at rest breaks "no frame at rest", D-PERF-04, and needs the render thread to wake on its own).
- **Cost:** The slot that took the last upload keeps its pixels while the app is at rest on screen (no frame comes), including after the lock path's `clear_text_caches`, until that slot's next frame, a swapchain teardown, the backend's drop or a purge (D-SEC-11; the host sends purges from part S task 8). With two frame slots the other slot's frame comes first, so the pixels stay one frame longer than that next frame. A frame after an upload spends one `zeroize` pass over that upload's bytes; after a colour-atlas reupload that pass covers several MiB on the render thread in one frame, a one-time pause not measured on a phone. The instance ring is out of this decision's scope: it holds glyph positions, atlas rectangles, colour and clip, is rewritten from its start each frame, and is wiped whole when the backend drops or a purge runs (D-SEC-11).
- **Status:** In force.
- **Detail:** `framebind-render/src/vulkan/staging.rs`; `docs/architecture.md` §7, "The Vulkan frame".

<a id="d-sec-09"></a>
### D-SEC-09: `app!` installs `ZeroOnFree` by default; turning it off is named and acknowledged

- **Date:** 2026-11-22 (part S of the security plan, task 3, gap G3; the id is the spec's label, §16.2, and was free). The maintainer decided the same day that zeroing on free is on by default and that an app can turn it off, explicitly; this replaces the spec's `own_allocator` form (§5.1, §17 question 6). The build-time gate was approved by the maintainer on 2026-11-23.
- **Decision:** `framebind_android::app!` has three forms. `app!(config)` installs `ZeroOnFree::system()` as the app's `#[global_allocator]` (it expands to the second form over `System`). `app!(config, allocator: Type = value)` installs `ZeroOnFree::new(value)` over the app's own allocator, so its frees are zeroed too. `app!(config, zero_on_free = off)` installs no allocator. Any other option is a build error whose message lists the three forms; a bare word such as `own_allocator` is refused. The default form beside an allocator of the app's own fails to build (rustc: a binary cannot define more than one global allocator). The type stays in `framebind-android` until the iOS host starts (§17 question 6).
  - **Readable at run time.** Every form emits a public constant `FRAMEBIND_ZERO_ON_FREE: ZeroOnFreeChoice` (`On` or `Off`) in the module where the line is written, and records the same value in the `AppConfig` it hands the host (`AppConfig::zero_on_free`); a spec built with `AppConfig::new` outside `app!` reads `NotDeclared`. The value reports what the `app!` line wrote, not which allocator the process runs. `ZeroOnFreeChoice` is an exhaustive enum on purpose: the host decides on each case, and a new case must not compile until the host handles it. The reason is this decision's own: guideline 40 and D-API-02 list enums of the five framework crates, and `ZeroOnFreeChoice` is in `framebind-android`.
  - **The host reads it.** `nativeCreate` checks it before it builds the app (`check_zero_on_free`): `On` starts silently; `Off` starts and writes the fixed line `zero_on_free=off` to the log; `NotDeclared` (an app that writes the exported function by hand) is refused with the fixed line `render_error=AppNotDeclared` and a 0 handle, which shows `HostActivity`'s start-up error message. Host tests build specs with `AppConfig::new` and never pass through the check.
  - **The build refuses an unacknowledged opt-out.** The opt-out form also exports an empty marker function, `__framebind_zero_on_free_off`. The Gradle plugin's `CheckNativeLibraryTask` refuses a library that exports it unless `framebind-app.properties` carries `security.off.zero-on-free = <reason>`, and refuses that key in a library without the marker; each failure goes through `FailureMessage.of` and names the file and the key, never the reason. The reason is plain text of at most 512 characters with no control character (`ManifestValidator.MAX_SECURITY_REASON`); an unknown `security.off.*` key fails as any unknown key does.
  - **The pattern for later protections of the same kind** (on by default, the developer can turn it off): the code that turns one off exports a marker function `__framebind_<name>_off`, the manifest acknowledges it with `security.off.<name> = <reason>`, and the protection is one entry of `SecurityOptOut.ALL` in `android/build-logic`, which both the library check and the key's validation read. The key form is the one the seized-phone design proposes for every lowered protection (`2026-11-22-seized-phone-design` §3.2, Q-3); the plugin prints nothing for an acknowledged opt-out (guideline 76), so the record of what is off is the manifest itself.
- **Why:** The framework's first users are security apps, and a protection an app must remember to add is missed; `app!` is the one line every app crate already has. An app with an allocator of its own keeps the protection without writing the `#[global_allocator]` static itself. Turning it off is allowed, because an allocator that wipes on its own or an app with no secret has no use for it, but the switch says what it turns off, the host logs it, and the app's settings file, which a reviewer reads, has to say so with a reason.
- **Rejected:** The spec's `app!(config, own_allocator)`: a bare word that turns the protection off without naming it, and that left an app with its own allocator to wrap it in `ZeroOnFree` by hand or lose the zeroing silently. A deprecated item the opt-out uses, so that rustc warns: the task's reviewer tested it and found it weak; a warning does not stop the build, and `#[allow(deprecated)]` silences it. A check in `scripts/build-android.sh`: a Gradle build run without the script would skip it; `CheckNativeLibraryTask` already reads the library's exported symbols on every build. `#[global_allocator]` in `framebind-android` itself (a library would take the choice from every binary that links it and clash with test allocators; the maintainer excluded it).
- **Cost:** Each free writes zeros over its block, and `realloc` never grows a block in place (`ZeroOnFree`'s doc). Steady frames allocate nothing, so they pay nothing. The host build of an app crate (its unit tests) runs on `ZeroOnFree` too. The per-free cost is not measured on a phone (the List page fling `ui_avg_us`, settled PSS and start-up time, release and debug). Where the release library frees memory (2026-11-23, a scratch release build with symbols and line tables, each `free` call mapped to its chain of inlined callers with the NDK's `llvm-symbolizer`; the method and the table in the plan's task 3 notes): of 4,227 calls to `free`, 3,920 have `ZeroOnFree`'s wipe in their chain and 246 sit in blocks the compiler merged whose branches with a known chain all come from it (223 of them with every branch known); the library imports no `realloc`. Not through `ZeroOnFree`, and so not zeroed: on Android the inline bytes of every `thread_local!` value (std allocates each with `System` directly, std 1.100 `sys/thread_local/os.rs`; 50 call sites; the value's heap buffers go through `ZeroOnFree`; a value on a thread that never exits is never freed); std's thread handles (`System`, 2); libc's `realpath` result in `std::fs::canonicalize` (1); `libunwind` (1); 7 sites are not classified. A secret held in a `thread_local!` value belongs in a heap buffer it owns, or is zeroized in its `Drop`, which runs before the free. Only the macro's crate and the exported symbols' names are Android-specific (`framebind_android::app!`, `__framebind_android_app`, the marker); `ZeroOnFree` and `ZeroOnFreeChoice` have no Android code. The iOS host's macro is not built, and no spec decides its forms.
- **Status:** In force (built 2026-11-23). Measured on the Poco X8 Pro on 2026-11-27 (the renderer round's sitting 3, `benchmarks/results/android/2026-11-27-poco-round-sitting3.md`): the zeroing build costs about 1.1 MB of settled PSS (84,809 against 83,714 KB, two release runs each, alternated) and about 2.6 MB while animating, and no measurable UI or render time.
- **Detail:** `crates/framebind-android/src/app_config.rs` (`app!`, `ZeroOnFreeChoice`, `AppConfig::zero_on_free`, `check_zero_on_free`; the doctests), `app_config/tests.rs`, `src/lib.rs` (`nativeCreate`), `src/zero_on_free.rs`; `android/build-logic/.../SecurityOptOut.java`, `CheckNativeLibraryTask.java`, `ManifestValidator.java`, `AppManifest.java` and their tests (`SecurityOptOutRulesTest`, `SecurityOptOutBuildTest`); [`reference/framebind-android.md`](reference/framebind-android.md); `2026-11-19-security-hardening` §5; `2026-11-19-m25-s-security-hardening`, task 3.

<a id="d-sec-10"></a>
### D-SEC-10: One wipe for lock and background; app code asks for it with `wipe_sensitive()`

- **Date:** 2026-12-04 (part S of the security plan, task 7, gap G1; the id is the spec's label, §16.2, and was free). Its §17 question 2 (one API with part H) was accepted as recommended on 2026-11-19.
- **Decision:** `framebind-core` has one wipe for a lock, a sign-out and the move to the background, `App::wipe_sensitive(&mut self)` (`app/wipe.rs`): everything `App::clear_text_caches` does (the painter's paragraphs and both atlases through `TextPainter::wipe`, every element's cached layouts, the text inputs' values kept for accessibility, the announcements, the paint walk's room, and the recycled scene, overwritten with `Scene::wipe` before it drops), plus each editor's last painted layout (`Tree::forget_painted_layouts`) and the last accessibility tree's text runs, then new tables in place of those keyed by what was shown (`GlyphAtlas`'s glyph and icon tables, `ParaCache`'s table of text hashes, the painter's table of glyphs that did not fit, `App`'s accessibility values and runs: `HashMap::clear` keeps the table and its keys, and only a freed block is wiped by the allocator), and until the next frame paints every scene given back through `App::recycle_scene` is overwritten with `Scene::wipe` (it was drawn before the wipe), then a purge request the host takes with `App::take_purge_request(&mut self) -> bool` after it submits the next frame. App code, which holds no `App`, calls the free function `wipe_sensitive()`: it sets a flag in the runtime (made in `App::new`, so the call allocates nothing), and the app runs the wipe as the last step of the call into it that ran that code, after that call's flush (`update`, `pointer`, `back`, `key_event`, `ime_edit`, `paste`, `confirm_copy`, `accessibility_action`, `deliver_plugin` and the host setters), and in `App::frame` after its deliveries, timers and tickers, before its layout. A request made while a frame lays out or paints, or in a call that panicked, waits: the next such call runs it at its end, or the next frame (`App::wants_frame` reads the flag) runs it before its layout, whichever comes first. `TextPainter::wipe` is `clear_text_caches` then `clear_glyphs`. `clear_text_caches` stays the memory-pressure call and asks for no purge. Part H extends `App::wipe_sensitive` (the re-mask on lock, the `ui_channel` inbox) inside the same method; neither function takes an argument or returns a value, so that is not a breaking change.
- **Why:** On a lock the app's caches kept the shown text's paragraphs, glyphs, layouts and accessibility copies, and the recycled scene kept its glyph instances, until memory pressure or the allocator reused them (audit rows A11, A15, A20; G1). A handler cannot reach the `App` (guideline 34: no tree borrow while user code runs), so a request runs once the call that made it has finished; running it after the flush lets the move to the lock screen happen first, and running it before a frame's layout lays the lock screen out from empty caches and a cleared atlas, so the atlas clear reaches the GPU before the lock screen's glyphs. Clearing the editor's painted layout and the accessibility runs covers the positions the task 6 review listed as left (M7).
- **Rejected:** Running the wipe only at the next frame (a host that draws nothing in the background, part S task 8, would never run a request made by a background delivery); running it after a frame's paint (the scene about to be returned would point at glyphs the clear just removed); taking the flag inside `App::flush` (it borrows the app shared while the wipe needs it mutable, and runs inside the paint step); a parameter for lock or background (part H's re-mask is the same on both).
- **Cost:** At rest nothing: the request is one `Cell` write and asks for one frame; a steady frame reads one flag (`host/tests/frames.rs`: `wipe_request_and_later_steady_frames_allocate_nothing`, the call 0 heap operations, 120 steady frames after it 0). Per wipe: what `clear_text_caches` costs, a pass over the elements to drop painted layouts, and the next frame lays out and rasterises every text it draws again, whose time on a phone is measured with task 8. Until that frame paints, an editor's position queries answer `None` and an accessibility action on a text position is refused. Left: the app's own state (signals, buffers, the `EditGeometry` an editor published, the marks an editor keeps from its buffer); what the renderer keeps until the host sends the purge (D-SEC-11), and a scene drawn before the wipe that reaches `recycle_scene` after the next paint (the render thread's spares, which part S task 8's `drop_spare_scenes` and purge cover); a screen the app keeps in the tree after the wipe: the lock screen must replace the old screen in the same flush, as a `Navigator::push` or any animated change draws the old screen for a while and lays its text out again (part H's `Navigator::reset` without animation is the navigator's way). The tables freed by the wipe grow again on the next layout and draws, an event, not a steady frame.
- **The Android host** (part S task 8, 2026-12-04; §17 question 1 of the spec accepted on 2026-11-19: wipe on every move to the background, with an opt-out). `Host::foreground(false)`: `App::set_foreground(false)`; the masked frame (the frame step without the lock purge); `App::wipe_sensitive`, its purge request taken; `A11y::forget_tree` (a fresh adapter that builds no tree until a service asks for a node; accessibility stays on, the queued events stay for the flush); `RenderThread::drop_spare_scenes`; one `RenderThread::purge` with the uploads waiting in the painter (the atlas clear), `MAX_PURGE_PRESENTS` presents and `keep_last: false`; then the frame block: `Host::frame` returns false at once, draws nothing and touches no heap, and `Host::next_deadline_ns` reports none, until `Host::foreground(true)`, which drops a purge request a wipe made in the background (nothing was drawn since the background's purge). Without the opt-out, a second `false` before a `true` does nothing; with it, each `false` runs the masked frame's step again. The background's purge keeps no scene, so after a quick return a rotation before the first new frame finds nothing to redraw; that is visual only, as the first frame after the return draws everything. Plugin work runs in the background through deliveries: `HostActivity.scheduleFrame` posts one when there is no surface or the activity is stopped (`PluginDelivery.posts`). A lock in app code: `Host::frame` takes the request once the frame after the wipe is handed over, then replaces the adapter, drops the spare scenes and sends a purge with `MAX_PURGE_PRESENTS` presents of the lock screen and `keep_last: true`, so no older frame of the unlocked app stays in another swapchain image (the maintainer's decision, 2026-12-05, in place of spec §7.3's "no presents" on lock: two extra presents once per lock); with no frame handed over it waits (defensive: after a wipe the next frame always repaints); with no drawing render thread no purge is sent. `AppConfig::keep_text_in_background` turns the move's wipe, purge and frame block off; the masked frame and a lock's purge stay. Files: `framebind-android/src/host.rs`, `host/background.rs` (now `host_core/background.rs`), `render_thread.rs`, `accessibility.rs`, `app_config.rs`; `HostActivity.kt`, `PluginDelivery.kt`; tests in `host/tests/purge.rs`, `host/tests/frames.rs` (`steady_frames_after_a_return_allocate_nothing`), `render_thread/tests/purge.rs` and Kotlin `PluginDeliveryTest`.
- **Status:** In force (the core and the text crate committed in `174345bc`; the Android host's part in `70242b7d`). On the Poco (2026-12-05, [results](../benchmarks/results/android/2026-12-05-poco-session.md)): a page comes back whole after Home and after a lock, and the gallery's memory read 76.1 MB on screen and 37.0 MB in the background. The masked frame does not reach the app switcher's preview: Android takes the preview before `onStop`, so a build without `FLAG_SECURE` shows the screen as it was, a revealed secret included; the maintainer chose to state this limit (2026-12-05). Not checked on a phone: the cost of the move and the first frame after the return (part S task 8's phone step), that the surface goes after `onStop`, and that nothing draws between `onStop` and `surfaceDestroyed`.
- **Detail:** `crates/framebind-core/src/app/wipe.rs`, `app.rs` (`clear_text_caches`, the entry points), `element.rs` (`Tree::forget_painted_layouts`), `framebind-text/src/layout.rs` (`TextPainter::wipe`); tests in `framebind-core/src/tests/wipe.rs`, `framebind-text/src/layout/tests.rs` and `framebind-android/src/host/tests/frames.rs`. No public name reads a scene's memory past its length, so a test-only counter in `app/wipe.rs` counts the `Scene::wipe` calls on the recycled scene, and `framebind-render`'s own tests prove what `Scene::wipe` writes. `2026-11-19-security-hardening` §7.1; `2026-11-19-m25-s-security-hardening`, task 7.

<a id="d-sec-11"></a>
### D-SEC-11: The renderer purge

- **Date:** 2026-11-22 (part S of the security plan, task 5, gaps G5 and G1; the id is the spec's label, §16.2, and was free). Its §17 question 3 (the masked frame into the other swapchain images) was accepted as recommended on 2026-11-19.
- **Decision:** `Backend` gains `purge(&mut self, purge: Purge) -> Result<(), RenderError>`, a required method: every backend implements it, and one that keeps nothing after a frame drops `purge` and returns `Ok(())` with a comment that says so (the Android host's three test backends). `Purge` is a field bag (`uploads`, `presents`, `keep_last`) with `Default` and a `Debug` that prints the upload count only. `VulkanBackend::purge` runs, in order: queue the uploads after any not drawn so far; draw the kept last scene again as full frames (`FrameLoop::draw`, not the stale-only redraw) `min(presents, image count - 1, MAX_PURGE_PRESENTS)` times, or once when uploads wait and `presents` is 0, the first frame carrying the uploads; `device_wait_idle`; when that wait succeeded, wipe the instance ring whole and every staging slot's last upload; wipe (`Scene::wipe`) and drop the spare scene, and the last scene unless `keep_last`. An error or a frame that does not reach the screen ends the presents, the wipes still run, and the first error is returned last. The purge never clears a GPU atlas: the atlas clear travels as an upload, in order with the glyph uploads after it. `MAX_PURGE_PRESENTS` is 2. `Scene::wipe` overwrites every list up to its capacity with zeroed entries, passes them through `zeroize::optimization_barrier`, and clears; it allocates nothing. The backend clears both GPU atlases to zero before it frees them: in its drop (after a `device_wait_idle` that succeeded) and when an upload stream's resize replaces an atlas. The drop also wipes the kept scenes, and a spare the render thread did not take is wiped when the next draw replaces it. A failed clear on a resize fails the frame (fail-closed). `TextureUpload` has a hand-written `Debug` that prints a region's place, size and byte count, never its bytes. The order is pure logic over a `PurgeOps` trait (`run_purge`), tested with a fake; its two wipe steps are functions over the real pieces (`wipe_ring_and_staging`, `Kept::wipe_scenes`), tested over plain memory and real scenes.
- **Why:** After the app leaves the screen or locks, the backend kept the last scene, the spare, the instance ring (glyph positions and atlas rectangles) and the last upload's glyph pixels in staging until its drop, and freed atlas images without clearing them (audit rows A15 to A19). A purge as its own call, not a frame, adds nothing to the steady frame path and asks for no frame (rule 11). Presenting the masked frame again is the only way an app reaches the other swapchain images. A required method makes a backend that forgets the purge fail to compile; for a security call, a silent `Ok(())` that purges nothing is the unsafe default (2026-11-22, from the task's review). It is a breaking change for a backend outside the framework (`CHANGELOG.md`).
- **Rejected:** A provided method that does nothing (the first build of this task: it kept every implementer compiling, but a GPU backend that forgot to override it would purge nothing and report success); wiping, when the purge draws no frame, the regions queued after an atlas clear (they are glyphs the CPU atlas counts as uploaded and the next frame samples, so wiping them draws missing glyphs; the regions before a clear are already dropped and wiped when the clear is queued); clearing the GPU atlases inside the purge (on lock the lock screen's packet carries the clear and then its glyphs, so a clear at purge time would erase glyphs the CPU atlas counts as uploaded); wiping the ring and staging after a failed idle wait (the GPU may still read them; the backend is dropped after such an error and its drop wipes them whole); presenting until every image is reached (each frame that does not reach the screen can wait up to `WAIT_TIMEOUT_NS` twice, so the purge stops at the first one).
- **Cost:** Nothing at rest and nothing per steady frame. Per purge: up to `MAX_PURGE_PRESENTS` frames of the kept scene, one `device_wait_idle`, a byte-by-byte `zeroize` of the 4 MiB ring and of staging's used bytes, and one pass over each kept scene's capacity; not measured on a phone. Per atlas freed: one extra submission and `device_wait_idle`. A passing failure of the resize's clear, which serves only security, ends rendering until the host builds a new backend. Left: the swapchain images the presentation engine does not hand back, and buffers in the compositor; a GPU atlas keeps its pixels when the purge draws no frame (no kept scene, no swapchain, or a skipped frame) until the next draw applies the queued clear, or the drop; in that case the CPU queue (`FrameLoop::pending`) also keeps the regions queued after the last clear of their atlas, and every region of an atlas with no clear queued, with their glyph bytes, until the next draw records them or the drop wipes them; the padding bytes inside a scene entry (three padding bytes in each colour glyph); a GPU clear the driver carries out as a compression-metadata fast clear may leave the old bytes in memory (not checked on any device; Mesa's RADV, for AMD on Linux, does so by its source for a clear of a whole image that qualifies: `radv_fast_clear_color` in [`radv_meta_clear.c`](https://android.googlesource.com/platform/external/mesa3d/+/fb689963da6/src/amd/vulkan/radv_meta_clear.c) writes the compression data (DCC, CMASK) alone, read 2026-12-25). This holds for the atlases, the picture textures and the glass pass's images, whose zeroing is such a clear (weighed 2026-12-26, not built: fill the memory instead through a `VkBuffer` bound to it once the image is destroyed. The buffer must be allowed in the image's memory type, which a buffer with `TRANSFER_DST` is not promised for every one; it needs a buffer for each image, destroying the image before the memory, and a submission and a wait of its own after the frame that last used it, so one more trip at every idle release and resize. It writes each byte, for the glass of a full-screen sheet on a phone about 14 MB, which a clear does not); after a device loss the atlases are freed without the clear; the per-frame batch list (`batches`, kinds and index ranges only). The `optimization_barrier` calls are not checked in a release build.
- **Status:** In force. The renderer's part committed in `f26f8385`; the Android host sends purges since part S task 8: one on every move to the background and one after a lock's frame, through `RenderThread::purge` (one pending at most, `MAX_PENDING_PURGES`, in order among the packets; D-SEC-10, "The Android host"). `VulkanBackend::purge` has not run on a phone.
- **Detail:** `crates/framebind-render/src/vulkan/purge.rs` (`run_purge`, `PurgeOps`, `presents_due`, `clear_now`), `backend.rs` (`Purge`, `Backend::purge`), `scene.rs` (`Scene::wipe`), `vulkan/atlas_texture.rs` (`record_wipe`), `vulkan/mod.rs` (`Kept::keep`, `Drop`); tests in `vulkan/purge/tests.rs`, `scene/tests/wipe.rs` and `backend/tests.rs`, and the `compile_fail` example on `Backend::purge`; `2026-11-19-security-hardening` §7.2; `2026-11-19-m25-s-security-hardening`, task 5.

<a id="d-sec-12"></a>
### D-SEC-12: Sensitive layouts wipe themselves; the shaper relies on the allocator

- **Date:** 2026-11-22 (part S of the security plan, task 6, gap G2; the id is the spec's label, §16.2, and was free).
- **Decision:** `TextLayout` and the text engine's private paragraph record (`Para`) carry a private `sensitive` flag, set from `TextStyle::sensitive`. When it is set, each wipes itself in its `Drop`: the layout overwrites every line's byte range, width, baseline, glyphs (ids, positions, font indices) and caret stops, its own width and height, and clears `truncated`; the paragraph overwrites its whole run and its grapheme boundaries, positions, trimmed ends and break opportunities. `Run::wipe` overwrites every field of every glyph (id, position, font, cluster, pen x) and the advance; a sensitive paragraph and each chunk run of a long sensitive paragraph use it, and the paragraph cache's drop wipes a dropped paragraph whole (its run and its lists) on every drop, an ordinary eviction of plain text included: one pass over what is freed. Each list is overwritten up to its capacity by one function (`wipe_vec`), then passed through `zeroize::optimization_barrier`. The working lists a paragraph is measured with (grapheme and cluster offsets, break opportunities, blank flags) are wiped before the layout returns, and the lines are built straight into the flagged layout, so a panic mid-layout drops them with its wipe. A plain layout's or paragraph's drop reads the flag and does nothing else. `Clone` keeps the flag, so a copy wipes itself; layouts shared through `Rc` wipe once, at the last drop.
  - **A sensitive layout evicts the plain entries of its text.** The paragraph cache's hash key holds a text and the variant of its entry, not its size, weight or carry, so every entry of one text and variant shares a bucket. When a sensitive layout shapes a paragraph or a chunk, it drops, and so wipes, the entries a plain layout of the same text cached, at any size or weight (`ParaCache::evict`). One mechanism covers every route: a field's kind turning secret, a secret buffer, a style turning sensitive, a canvas text.
  - **When a text turns secret** after it was laid out plain, the element drops every layout made while it was plain at once, its editor's painted layout included, and lays out again (`TextContent::drop_plain_layouts`); the sensitive layout that follows evicts the text's cached paragraphs. When the flip also replaces the text (a plain buffer swapped for a secret one as the mask comes on), the element keeps the old text until its next layout, which makes a sensitive layout of the old text first, so its entries go too, then wipes that copy (`TextContent::retire_content`). A field built secret, never laid out plain, forgets nothing. The plain layouts do not wipe themselves; what they held is left to the allocator. The other way round, a field's secret mark is never cleared and a secret buffer stays one, while a style that stops being sensitive makes later layouts plain and cacheable again.
  - **The shaper's buffer and the rasteriser's scratch (2026-12-19, font crates move).** harfrust's `Buffer` (0.16.2) is reachable: `clear` empties its two item lists and keeps their blocks, and `set_length` after it writes zeroed items over both lists up to the length asked for, in those blocks. The shaper (`Shaper`) records the most items its buffer held after a run's text was pushed in and after the run was shaped, and its `wipe` clears the buffer, sets that length and passes the items through `zeroize::optimization_barrier`. A sensitive layout shapes in a `Shaper` of its own that wipes before each run (a longer run makes harfrust grow its lists, which frees their old blocks) and in its `Drop`, so an unwind through the layout wipes it too; `TextPainter::clear_text_caches` wipes the kept buffer before it replaces it. The rasteriser's lists are wiped by `wipe_vec`, the one wipe of this crate: the outline's points, verbs and working memory in `OutlineScratch`, and the lists `colrpaint` flattens a clip outline in (the contour, the two polygons the four sides clip into, the commands and the clipped commands). A list that outgrows its room moves to a new block and wipes the old one (`reserve_wiped`), where `Vec`'s growth would free it as it was; the closing verb of an open contour grows the list the same way. A sensitive run's buffer is given room for its text twice over and 8 items before the text is pushed in (`reserve_room`), and the wipe zeroes all of that room, so harfrust's growth while it shapes rarely frees a block that holds the run. The grid outlines are filled in (`raster/fill/`, since 2026-12-22 in place of zeno's fill, whose lists no call could reach) zeroes each cell as it reads it, so it holds nothing of a glyph between fills; a fill that unwound is wiped before the next one or when the grid drops, and `clear_glyphs` wipes and frees the grid with the lists. harfrust and read-fonts keep caches inside a font's model (a code point to glyph cache and a glyph properties cache) in a slot nothing clears, so `TextPainter::wipe` parses each font's model again. `framebind-core` calls `wipe` for every memory trim as well as for lock, sign-out and the move to the background, so a trim parses the models again too; on a Mac in release the renewal costs about 2 us a font and the first layout after it 12 to 390 us more (Apple Color Emoji the most), against about 0.3 ms for the wipe itself, which is the atlas's 1 MiB. The entries of the paragraph cache hold enums whose unused variants and empty `Option`s keep the bytes of what was once there (a stack slot of the text's own characters was found in one): `Cached::drop` writes a defined chunk over the kind and wipes its carry and the run's with `Carry::wipe` (each `Option` is made `Some`, its payload zeroed with `zeroize`'s volatile write, then emptied). A bucket of entries is zeroed past its length after a `retain` removed some (`MaybeUninit::zeroed`, no `unsafe`), and grows into a new block with the old block's room zeroed (`reserve_entries`), since the entries are not `Copy` and a move leaves bitwise copies.
  - **`Debug`:** in the text, layout, editing and text-input types of `framebind-text` and `framebind-core`, no `Debug` prints a secret's text, a glyph id, a byte or UTF-16 offset or range of a text, a position or size measured from a text (a caret, a glyph, a selection, a text's width), a caret stop, or glyph pixels. A length or count prints only where the type knows its value is not a secret: a plain `TextLayout`, a plain copy (`PlatformRequest::Copy` without `sensitive`), a plain field's `StartInput` and `Reported`, and a glyph box's size. A sensitive layout prints only its style, a secret buffer only that it is secret, a sensitive copy and a field of a secret kind no length; a type that cannot know prints none (`EditBuffer`, whose field decides; `ImeSelection`; every `ImeEdit`; `TextLine`, `ShapedGlyph`, `CaretBox`). Hand-written for that: `TextLayout`, `TextLine`, `CaretBox`, `ShapedGlyph`, `RunGlyph`, `EditBuffer`, `GlyphKey`, `AtlasEntry`, `AtlasUpload`, `ColrGlyph` and `Placement` in `framebind-text`; `ImeSelection`, `ImeEdit`, `PlatformRequest`, `EditGeometry`, `EditMarks`, `Reported` and `Goal` in `framebind-core` (rule 7, guideline 37). The rule also reaches the plugin values that know they are sensitive: `Payload`, `Writer` and `Outgoing::Call` print no length when their sensitive flag is set, and a plain one keeps its length. Outside that scope, by rule 7's lengths: `Semantics`, `Announcement` and the plugin `Reader`, which carries no flag, print lengths; the other plugin types (`Channel`, `CallHandle`, `BlockingChannel`, `CancelToken`, `PluginBridge`, `PluginError`, `DecodeError`) hold no payload. `Hit` (an element's painted box) and `RunsKey` (a layout's address, an element's content origin and scale) keep their derived `Debug`: they are element geometry, which the accessibility tree hands to services as node bounds for every element, a secret field's included, not a measure inside the text.
- **Why:** The layouts and paragraphs of a revealed secret held its glyph ids, positions and caret offsets until the allocator reused the memory (audit row A11). Layouts are shared through `Rc` (`TextContent::layouts`, the editor's painted layout), so no owner knows it holds the last one; a `Drop` keyed on a flag is the one place that does. A layout made before its text turned secret carries no flag, so the flip is the one moment to let it go.
- **Rejected:** A `TextLayout::wipe` method each owner calls (a missed owner is silent, and an owner of one `Rc` cannot know it is the last); a newtype for the glyph list (a larger break); wiping the shaper's buffer while rustybuzz 0.20.1 shaped (it keeps it behind a `pub(crate)` field with no public `reserve`, and `GlyphBuffer::clear` only truncates, so no public call overwrites it and no test could see such an overwrite; harfrust's buffer is reachable, see the shaper paragraph above); vendoring the shaper to add a wipe (the move to harfrust was planned then, D-TEXT-05); emptying the whole paragraph cache when a text turns secret (built first: a secret field built after a plain text emptied it at its first layout, leaving 0 cached paragraphs where a text field left 2, so a list of secret rows emptied the app's cache on every row it mounted); a new public call on `TextPainter` to forget a text (the sensitive layout of the old text does the same through the one mechanism); `zeroize`'s own `Vec` wipe for the lists of numbers (it empties the list, so a test cannot read that the room past the old length is zero, and the lists would no longer be counted in one place).
- **Cost:** Sensitive text only, and only when a sensitive layout or paragraph drops (an edit, a re-mask, a width change): one pass over each list's capacity, no heap operation. A plain layout pays a flag check. Each paragraph and chunk of a sensitive layout pays one hash lookup and a pass over that one bucket (the same text at other sizes, weights and carries, and any text whose hash collides), never over the cache. A flip that also replaces the text costs one sensitive layout of the old text, once. Not covered, and left to an app's global allocator zeroing what it frees:
  - what harfrust keeps that no call reaches: its digest and glyph set, the room its lists used past the most items a run showed (a sensitive run is given room for twice its text and 8 items up front, so only a run that grows past that frees a block that holds it), and the caches in a font's old model (code point to glyph, glyph properties), which `TextPainter::wipe` frees as they are when it parses the model again;
  - the paint budget's tables, which hold offsets of the paint graph of each colour glyph drawn, freed as they are;
  - the working copies the shaping code makes of text it shapes (each font's run before a paragraph's runs are joined, the itemiser's run ranges);
  - the lists of byte offsets where the paragraphs and the chunks of a long paragraph end;
  - the old blocks a list leaves when it grows while the layout is built, for example the line list, a paragraph's boundary, grapheme and break lists, and the joined run of a chunked paragraph or of a paragraph shaped in several fonts;
  - on a panic mid-layout, the working lists of the paragraph being measured and the runs shaped for it before its record exists;
  - the layouts made before a text turned secret, dropped at the flip;
  - the contents a field laid out plain before its current one (each step of typing before a flip), which stay cached until the cache's own eviction, which wipes them; and the old text of an element removed before its next layout;
  - the sizes of the freed blocks: a wiped list keeps its capacity, so they still show the text's length in glyphs and caret stops, and the line list's its line count;
  - a field a caller clones or takes out of a layout before it drops, which is the caller's to wipe.
  - The `Drop` is a breaking change for a caller that moves a field out (D-API-16).
- **Status:** In force. Since 2026-12-19 the shaper's buffer is wiped too, so the title's second half holds only for what the Cost lists.
- **Detail:** `crates/framebind-text/src/wrap/mod.rs` (`TextLayout::wipe`, `Para::wipe`), `wrap/wipe.rs` (`wipe_vec`, `reserve_wiped`), `shape/mod.rs` (`Run::wipe`, `Shaper::wipe`); `ParaCache::evict`; `crates/framebind-core/src/element/text_content.rs` (`drop_plain_layouts`, `retire_content`) and `element.rs` (their callers); tests in `wrap/tests.rs` (`a_sensitive_layout_wipes_once_at_its_last_drop` and the ones after it), `framebind-core`'s `text_input/tests/secret_flip.rs` and `text_input/tests/debug.rs`, and `framebind-android`'s `host/tests/secret_field.rs`; `2026-11-19-security-hardening` §6; `2026-11-19-m25-s-security-hardening`, task 6.

<a id="d-sec-13"></a>
### D-SEC-13: The clipboard clear runs without a return: a blind clear and an inexact alarm

- **Date:** 2026-12-05 (part S of the security plan, task 12, gap G4; the id is the spec's label, §16.2, and was free). Accepted by the maintainer on 2026-11-19 (2.5 decisions file, spec §17 question 4).
- **Decision:** A sensitive clip is cleared 60 s after the copy even when the user never returns to the app. (1) When the clipboard's description cannot be read (Android gives it only to an app with input focus), the clear calls `clearPrimaryClip()` without the timestamp check; a clear that can read it still clears only the clip with the copy's timestamp. (2) A sensitive copy sets one inexact alarm, `AlarmManager.set(ELAPSED_REALTIME, copiedAt + 60 s, …)`, with a `FLAG_IMMUTABLE` `PendingIntent` and one request code, to `ClipClearReceiver`, a receiver in `:host`'s manifest with `exported="false"`, no intent filter and no permission; the intent carries the clip's timestamp, so a process started for the alarm still knows the clip. A later copy replaces the alarm; a clear that ran cancels it. (3) Below API 33 a sensitive copy is refused. The decision is `ClipClearPolicy` (pure, JVM-tested through fakes); `Clipboard` and `SystemClearAlarm` act. (4) A plain copy or cut in the app that the clipboard took ends the wait (`ClipClearPolicy.copyTaken`): the secret's clip is gone, so a blind clear would delete the user's text; it also cancels the alarm, a process that died left behind included. A sensitive copy whose timestamp cannot be read back still arms the handler and the alarm, and its clear is blind. An alarm that carries the timestamp the process last ended (cleared, found gone, replaced) is ignored. One departure from the spec's wording: `clearExpired` does not clear blind. On resume the window has no focus yet, so an unreadable clipboard waits; on window focus a null read means no clip is set, and the wait ends. This does not mean a return always gets a timestamp-checked clear: the overdue 60 s handler and Rust's clear request can run blind before the focus, and an app resumed without focus (a dialog, split screen) keeps an expired clip until it gets focus or the alarm runs, which Doze can delay.
- **Why:** The 60 s handler and Rust's timer do not run in a frozen process, and a clear that cannot read the clip did nothing (backlog O-I6): leaving the app is when a copied password is most likely pasted, so a clear on return left it there.
- **Rejected:** Clearing at `onStop` (the moment the user pastes elsewhere); an exact alarm (`SCHEDULE_EXACT_ALARM` is a special permission on API 33+, `USE_EXACT_ALARM` is for alarm and calendar apps); a wake-up or allow-while-idle alarm (a wake per sensitive copy; rate-limited in Doze; the maintainer kept the inexact `ELAPSED_REALTIME` alarm); a short foreground service (a notification, a type permission on API 34+, limits on starting one from the background); WorkManager (a new dependency, also inexact); allowing Copy below API 33 with the sensitive extra set by its string (no part of the system honours it there, and whether a keyboard's history hides a marked clip is unchecked).
- **Cost:** The alarm is due 60 s after the copy and runs within 75% of that delay after it, so 60 s to 105 s while the phone is awake; an `ELAPSED_REALTIME` alarm waits for the next wake while the phone is asleep, Doze defers it, and standby buckets limit alarms per hour (plan task 1, `AlarmManagerService`). A blind clear may remove something the user copied elsewhere after the secret. A force-stopped app loses its alarm, and so does one whose package is updated; on Xiaomi HyperOS, autostart restrictions can keep a killed app's process (swiped away from recents) from starting for the alarm's broadcast. A refused copy (below API 33, or a clip too large) gives the paste refusal's haptic and sound. A revealed secret cannot be copied on API 30 to 32 (the host's minimum is 30). Every app that depends on `:host` has the receiver in its merged manifest. Nothing in a frame. Not verified on a phone: that `clearPrimaryClip()` works without focus on HyperOS (plan task 12's phone step is not run), and the same with the app swiped away from recents.
- **Status:** In force.
- **2026-12-08:** On a phone that limits clipboard writes to the foreground (HyperOS, measured 2026-12-08: `WRITE_CLIPBOARD` uid mode `foreground`), the system refuses a clear due while the app is in the background without an error; the host keeps the clip pending after a blind clear and clears it at the app's next return to the front when it is still the app's clip, and a clip copied before the app's process ended stays until another clip replaces it.
- **Detail:** `android/host/src/main/java/dev/framebind/host/ClipClearPolicy.kt`, `ClipClearReceiver.kt`, `Clipboard.kt`, `android/host/src/main/AndroidManifest.xml`; tests in `ClipClearPolicyTest.kt`; [`host-contract.md`](host-contract.md) §8; spec §8.

<a id="d-sec-14"></a>
### D-SEC-14: A field of a secret kind turns its plain buffer secret

- **Date:** 2026-12-05 (part S of the security plan, task 10, gap G6; the id is the spec's label, §16.2, and was free).
- **Decision:** `framebind_text::EditBuffer::make_secret(&mut self)` moves a plain buffer's text into a new `String`, wipes the old one and sets the secret flag; it keeps the text, selection, composing range and revision, and does nothing on a secret buffer. `framebind-core` calls it through `App::secure_buffer` (`app/secret.rs`) on a text input whose kind holds a secret (`InputKind::holds_secret(false)`, the kind half of the one rule), at four places: the flush's `report` step (a field takes the keyboard, or the app writes a new plain value into a focused field), `keyboard_edit` (every keyboard edit, key command and paste, before the edit changes the text), before a menu action reaches the field's `on_menu` (its copy reads a secret buffer, so it is marked sensitive), and `confirm_copy`. `framebind-widgets` makes the fifth call itself: a one-line `secret_field` collapses a line break in a plain buffer at build, which rewrites the text before any focus, so `notify_changes` calls `make_secret` before `strip_newlines`. A cut is never made from a secret: the flush that follows `clipboard_cut` drops the cut and withdraws its queued plain `Copy` (`Outbox::refuse_cut`) when any field of a secret kind shows the buffer, and `confirm_copy` keeps the text of a field that turned secret since the cut was queued. The reads that decide a secret keep keying on `kind.holds_secret(buffer.is_secret())`; the call only makes the buffer agree with the kind. Buffer writes that do not change text (`a11y_select`'s `select`, the `finish_composing` of `leave` and `Reset`) are not routed: they move no bytes of the text, and the field's `report` step has already run for any field the keyboard edits. The widgets' other buffer writes (`field::edit`: selection moves) are not routed either: they run after the field has taken the focus.
- **Why:** `secret_field(buffer)` took any buffer, and over a plain one the keyboard got bullets but the bytes were not wiped on edit, replace or drop (audit row A6b). The core owns every keyboard and key edit, so it is the one place that sees a plain buffer before its first edit; a widget cannot, since an app may write a new value into the signal at any time.
- **Rejected:** A `debug_assert!` in `secret_field` (a release build stays open, and guideline 46 does not allow it as the only check); a constructor that owns `EditBuffer::new_secret()` (a signature change, and an app that writes a new plain value into the signal later is back to the trap); a panic on a plain buffer (an app's slip ends the app in release).
- **Cost:** One buffer read per keyboard edit, key and paste, and one per flush with a focused field (the buffer's flag first; the field's config closure only for a plain buffer); a plain field over a plain buffer pays the config call. One copy of the text, once, at the turn. Left: copies the buffer made while it was plain (an earlier reallocation while the app filled it), which the allocator's wipe covers (D-SEC-09); text an app wrote into a plain buffer that no field of a secret kind has taken yet.
- **Status:** In force.
- **Detail:** `crates/framebind-text/src/edit.rs` (`make_secret`), `crates/framebind-core/src/app/secret.rs`, `app.rs` (`report`, `keyboard_edit`, the menu dispatch, `confirm_copy`), `app/clipboard.rs` (`sync_cut`), `text_input.rs` (`Outbox::refuse_cut`), `framebind-widgets`' `field/input.rs` (`notify_changes`); tests in `framebind-text`'s `edit/tests.rs` (`make_secret_*`), `framebind-core`'s `text_input/tests/secret_buffer.rs`, the order tests `framebind-test/tests/secret_order.rs` and `framebind-widgets/tests/secret_collapse.rs` (an allocator, `framebind_test::free_spy::FreeSpy` in `framebind-test/src/free_spy.rs`, counts the blocks freed holding the text: the property is that the buffer turns secret before the text changes), and the gallery's `tests/fields_page.rs` (`the_password_buffer_stays_secret_once_typed`); `2026-11-19-security-hardening` §9 and §14.1; `2026-11-19-m25-s-security-hardening`, task 10.

<a id="d-sec-15"></a>
### D-SEC-15: Obscured touches are dropped in Rust by default; overlays are hidden when the app declares the permission

- **Date:** 2026-12-05 (part S of the security plan, task 13, gap G7; the id is the spec's label, §16.2, and was free). The spec's §17 question 5 was accepted on 2026-11-19.
- **Decision:** `nativeTouch` takes a seventh value, the event's `MotionEvent.getFlags()`, passed as it is (Kotlin's `RustBridge.nativeTouch`, `HostActivity.onTouchEvent` for every pointer and historical sample, `cancelTouch` with 0). `Host::touch` takes a `PointerSample` (the six values it had, and `flags`; the struct keeps the argument count under rule 96) and judges the pointer with `ObscuredFilter::judge` (`host/touch_input.rs`, now `host_core/touch_input.rs`) after the id and time checks. Only `FLAG_WINDOW_IS_OBSCURED` (`0x1`, API 9) and `FLAG_WINDOW_IS_PARTIALLY_OBSCURED` (`0x2`, API 29) are read, as named constants (the NDK's `input.h` names only the first); every other bit is ignored. A `Down` that arrives fully obscured starts no gesture: the pointer joins a set of dropped pointers (one bit per id, at most 32) and its events are dropped until its `Up`. It still ends a gesture an earlier `Down` left open, as a clean `Down` does, with a `Cancel` (no position, no tap); it does not drop a held accent, because a dropped touch moves neither the caret nor the focus and the drop would let a touch the app never saw edit a field. A `Move` or an `Up` that arrives fully obscured for a pointer that is not dropped gives the app a `Cancel` in place of the event (an obscured `Up` never taps), and a `Move` also adds the pointer to the dropped set. That `Cancel` is `PointerEvent::cancel`, which ends every pointer's gesture, not only the pointer's own. A partly obscured touch passes. `ACTION_CANCEL` always passes, whatever its flags, and empties the set (`cancelTouch` sends it with flags 0 on pause, focus loss and surface loss); a first-finger `ACTION_DOWN` empties it too. A dropped or cancelled event is not an `Up` the app handled, so `release_ns` is 0 and no fling counts from it. `AppConfig::accept_obscured_touches(self) -> AppConfig` turns the filter off, for an app whose users rely on a screen dimmer or a chat bubble. `HostActivity.onCreate` calls `Window.setHideOverlayWindows(true)` on API 31 and later when `checkSelfPermission(HIDE_OVERLAY_WINDOWS)` is granted, and skips the call otherwise (it throws `SecurityException` without the permission). The gallery declares `android.permission.HIDE_OVERLAY_WINDOWS` in its manifest and lists it in `framebind-app.properties`, so the path runs on the phone; an app that wants hidden overlays does the same.
- **What the platform does (read 2026-12-05):** the input dispatcher works the two flags out when a pointer goes down into a window and keeps them for the gesture; it does not work them out again for a `Move` or an `Up`, and a later pointer's flags are OR-ed into the stored ones (AOSP `android16-release`, `InputDispatcher.cpp`, `TouchState.cpp`; the plan's task 13 note quotes the lines). A single finger therefore stays clean from `Down` to `Up` on a device, and an overlay that appears after the `Down` does not mark that gesture. A finger's events turn obscured mid-gesture only when a second finger goes down under a covering window, which marks every later event of the window. The host's "clean, then obscured" handling costs nothing and covers that case and a platform that works the flags out again.
- **Why:** `View.setFilterTouchesWhenObscured` makes only the view's own dispatch drop an obscured event; the view reports it as not consumed and `Activity.dispatchTouchEvent` hands it to `onTouchEvent` anyway, and the view filter never checks the partly-obscured flag (android-36 `View.java`, `Activity.java`, `MotionEvent.java`). The policy belongs in Rust (rule 38, D-ANDROID-01): Kotlin passes the flags and Rust decides, with a test through the host. Android 12 and later already block touches that pass through another app's untrusted window, except overlays of one app whose combined opacity is at most 0.8; the filter covers what still arrives obscured, and below API 31 it is the only defence. Hiding overlays also removes the attack that needs no tap, an overlay that repaints what the user reads, on API 31 and later.
- **Rejected:** `HostView.filterTouchesWhenObscured` (§10.1 of the spec: it does not reach the activity's touches); the decision in Kotlin; a per-element refusal of partly obscured taps (a new core API, worth building with the confirm dialogs of milestone 3); filtering every touch with no opt-out (a screen dimmer or a chat bubble would make an app ignore touches); the 2.5 spec's option (a) as written, which relied on the view filter at API 30.
- **Cost:** Two bit tests per touch event and one `u32` of state. A user with an app that draws over other apps (a screen dimmer, a chat bubble, some accessibility tools) finds the app ignoring touches under that window, unless the app accepts them; a gallery user sees other apps' floating windows disappear while the gallery is in front on Android 12 and later. A covered `Move` or `Up` (a second finger under an overlay) cancels every finger's gesture, which the user may mean to finish. The limit: an overlay that appears after a clean `Down` does not stop that gesture's `Up`, so a tap that began before the overlay appeared still lands; only the Android 12 blocking of untrusted overlays and, with the permission, hiding overlays cover that. The gallery's manifest carries this permission; each app decides whether it declares it. Not run on a phone with an overlay app (the plan's phone step).
- **Status:** In force.
- **Detail:** `crates/framebind-android/src/host/touch_input.rs` (now `host_core/touch_input.rs`) (`PointerSample`, `FLAG_WINDOW_IS_OBSCURED`, `FLAG_WINDOW_IS_PARTIALLY_OBSCURED`, `Obscuring`, `Verdict`, `ObscuredFilter`), `host.rs` (`Host::touch`, `refuse_obscured`), `app_config.rs` (`AppConfig::accept_obscured_touches`), `lib.rs` (`nativeTouch`); `RustBridge.kt`, `HostActivity.kt` (`onTouchEvent`, `hideOverlayWindows`); `android/gallery/src/main/AndroidManifest.xml` and `framebind-app.properties`; tests in `host/tests/touch.rs`; `2026-11-19-security-hardening` §10; `2026-11-19-m25-s-security-hardening`, task 13.

<a id="d-sec-16"></a>
### D-SEC-16: The host's panic hook prints the file name and line, never the message

- **Date:** 2026-12-04 (part S of the security plan, task 11, gap G9; the id is the spec's label, §16.2, and was free). The spec's §17 recommendations were accepted on 2026-11-19.
- **Decision:** `framebind-android` sets a process panic hook once, first in `nativeCreate` (`panic_hook::install`, a `std::sync::Once`). The hook reads `PanicHookInfo::location` only and writes one logcat error line, `panic_at=<file name>:<line>`: the file's name without its directory, the line whole, in a stack buffer of `MAX_LINE_BYTES` (96) bytes. It never reads the message, the payload or the thread's name. A name that does not fit is cut at a character boundary. The framework's library crates set no hook, and the tests install none. The formatter (`panic_line`) and the hook (`hook`, which takes the sink as a `fn(&PanicLine)`) are separate and private to the crate, so part I1a's fatal hook can call them; that hook is a different mechanism, run by the host after `guarded` catches a UI-thread panic, and keeps working beside this one.
- **Why:** The default hook prints the message, and a message can quote user data (a `str` slicing panic prints the character it landed inside). Its output goes to file descriptor 2, which is `/dev/null` in an app process today, so the message reaches no log on a phone; a host or a `wrap.sh` that sends stderr to a log would show it. The hook also adds the location to logcat, which `panic=<entry>` alone lacks. Only the host owns the process, so only the host sets a global hook.
- **Rejected:** A hook in a library crate (it sets a process global, which an app that links the crate does not expect); printing the message when the payload is a `&'static str` (a downcast tells a literal's `&'static str` from a formatted message's `String` without reading the text, but a static payload does not prove the text holds no user data: `panic_any` can carry a static string, and user data can be made static with `Box::leak`); the full path (a build machine's home folder).
- **Cost:** Nothing at rest and nothing per frame; a panic pays one stack buffer and one logcat write. It allocates nothing: the buffer has a byte for the NUL, and `logcat::error_c` hands it to `__android_log_write` as it is. The hook does not wipe the payload (std formats the message into it before any hook runs); `ZeroOnFree` wipes it when it is freed, and an app that turns `ZeroOnFree` off leaves it in freed memory. An app built with `panic = "abort"` has std copy the message to `android_set_abort_message`, which a tombstone prints, so an app keeps `panic = "unwind"` (neither workspace sets `panic`). `set_hook` replaces the hook that is set and chains to none: an app hook set before `nativeCreate` is replaced by this one, and one set after it replaces this one; the app owns rule 7 for what its own hook prints.
- **Status:** In force.
- **Detail:** `crates/framebind-android/src/panic_hook.rs` (`install`, `hook`, `panic_line`, `MAX_LINE_BYTES`), `lib.rs` (`nativeCreate`); tests in `panic_hook/tests.rs`; `2026-11-19-security-hardening` §11.2; `2026-11-19-m25-s-security-hardening` task 11.
- **2026-12-07 (the maintainer):** A file named `mod.rs` is printed with its folder (`panic_at=app/mod.rs:42`), since module folders (D-PROC-17) give many files that name; any other file is printed by its name alone (`panic_at=layout.rs:42`), and no line holds a full path.

<a id="d-sec-17"></a>
### D-SEC-17: A release build names its `memtagMode`; the gallery uses `sync` in debug and `async` in release

- **Date:** 2026-12-05 (part S of the security plan, task 14, gap G12; the id is the spec's label, §16.2, and was free). The spec's §17 question 7 was accepted on 2026-11-19.
- **Decision:** The gallery's manifest sets `android:memtagMode="${framebindMemtag}"` on `<application>`, and `android/gallery/build.gradle.kts` gives the placeholder `sync` in the debug build type and `async` in release. The Gradle plugin's `MergedManifestRules` (`checkMergedManifest<Variant>` and `checkFinalManifest<Variant>`) fails a variant that is not debuggable when the merged manifest has no `memtagMode` on `<application>`, or when the app module's own manifests (the main one and the variant's overlays, read as the launcher pin reads them) set none, since the manifest merger copies a library's value in when the app sets none (key `application.android:memtagMode`); `off`, `default`, `async` and `sync` all pass, `off` included: an app may turn the protection off, not forget it. A debuggable variant may leave it out. A value that is set is compared with the four names exactly (a resource, an unresolved placeholder, another case or a padded value fails in every variant, the message never repeating it). A `<process>` may set its own `memtagMode`; it must be a valid name and, unless it is `default`, not weaker than the application's in the order `off`, `default`, `async`, `sync` (key `process.android:memtagMode`, no process name in the key, one line however many processes break it); a process with none, or with `default`, runs with the application's mode. The AndroidTest APK is not checked: it is never shipped, and AGP writes its manifest. There is no opt-out key in `framebind-app.properties` (the spec names none): `off` is the explicit choice.
- **Why:** Memory tagging catches the memory-safety bugs of the `unsafe` code (Vulkan, JNI, `mmap`, the allocator) and the C libraries on phones that run with it. `async` costs little at run time, so it is the release value; `sync` stops at the faulting access, which a debug build wants. For the application, `default` ranks below `async` because it leaves the choice to the system, which keeps tagging off unless the user or a policy turns it on. A `<process>` that names a mode runs with it instead of the application's, so a weaker one would lower the tagging behind the app's choice; the platform reads a process's `default` as unset (`ApplicationInfo.MEMTAG_DEFAULT`, android-36), so it runs with the application's and is not compared. The own manifests must set the value because AGP's merger takes a library's `memtagMode` when the app's manifest has none, and the merged manifest cannot show who set it. The rule follows the `FLAG_SECURE` check: a protection may be turned off, never by forgetting it.
- **Rejected:** A default written by the plugin (the convention checks, it does not generate, 2.5 spec §4.4); refusing `off` (an app may have a reason, and a refusal would need an opt-out key); an opt-out key in `framebind-app.properties` (`off` already says it); a rule on the test APK; a variant overlay manifest for the two values (two more files for what one placeholder carries).
- **Cost:** Nothing on a phone without MTE. On a phone with it, `async` adds a small run-time cost in release and `sync` more in debug. The test phone (Poco X8 Pro, MediaTek MT6899) has no MTE (no `mte` in `/proc/cpuinfo`, `ro.arm64.memtag.bootctl_supported` empty), so no tag fault has been seen: the merged manifests and the rule's tests are the checks, and a run through every page on an MTE phone (a Pixel 8 or newer) is open. The package manager's report of the value on the Poco is not recorded either.
- **Status:** In force.
- **Detail:** `android/build-logic/src/main/java/dev/framebind/gradle/MergedManifestRules.java` (`checkMemtagMode`); tests in `MergedManifestRulesTest` (the `memtag` and process cases, fixture `no-memtag-mode.xml`) and `MergedManifestCheckTest` (a release build without it fails, a library's value does not stand in for the app's, the placeholder per build type and a third build type, a process, a library's `<processes>` not merged); `android/gallery/src/main/AndroidManifest.xml`, `build.gradle.kts`; `2026-11-19-security-hardening` §13.1; `2026-11-19-m25-s-security-hardening` task 14.

<a id="d-sec-18"></a>
### D-SEC-18: A secret buffer keeps its pages in RAM through a port the host installs

- **Date:** 2026-12-05 (part S of the security plan, task 15, gap G13; the id is the spec's label, §16.2, and was free). The spec's §17 question 8 was accepted on 2026-11-19.
- **Decision:** `framebind-text` (`secret_memory.rs`) defines the port `PageLock` (`lock(start, len) -> bool`, `unlock(start, len)`), `install_page_lock` (once per process; false when one is installed), `LockedMemory` (`NotAvailable`, `Locked`, `Partial`; `#[non_exhaustive]`) and `locked_memory()`; `framebind-core` re-exports `LockedMemory` and `locked_memory` for apps. A secret `EditBuffer` locks the allocation of its `String` (all its capacity) before the secret is copied into it: when it first grows, on each regrowth (new block locked, then the old one wiped, unlocked and freed), in `make_secret`, in `collapse_line_breaks` and in a clone, which is now written by hand. Drop wipes, unlocks, then frees. A plain buffer never calls the port; an edit inside the capacity makes no call. `framebind-android` (`page_lock.rs`) implements the port with `mlock` and `munlock`, declared with `getrlimit` and `sysconf` in an Android-only `extern "C"` block, and installs it first in `nativeCreate`, after the panic hook. `PageBook` counts the locks on each page (`mlock` does not nest) and bounds them by `MAX_LOCKED_PAGES` (64) and by `RLIMIT_MEMLOCK`'s soft limit, both counted in bytes over the page size read at run time (AOSP's 64 KiB is 16 pages of 4 KiB and 4 pages of 16 KiB). A request that would pass the bound, or that the kernel refuses, is refused whole (a refused `mlock` is undone for the pages that call added); the buffer works unlocked and the status reads `Partial` until that block is released. One line at the first install, `memlock_kib=<n>` or `memlock_kib=unlimited`; nothing per call.
- **Why:** On a phone that swaps to flash, an unlocked page holding a password can be written to storage; `mlock` keeps a page out of swap, zram included (a swap device). The text crate forbids `unsafe` and names no platform (rule 9, guideline 23), and a `String` cannot live in a custom arena on stable Rust, so it asks a port to lock the pages under an address range wherever the allocator put them; addresses cross as numbers. The lock is taken on the block before the secret is written into it, so no secret byte sits in an unlocked page, and a block is unlocked after its wipe and before the allocator takes it back, so a freed address is never unlocked after another allocation reuses it.
- **Rejected:** `madvise(MADV_DONTDUMP)` (Android writes tombstones from `crash_dump` through `ptrace`, not kernel core dumps); `mlockall` (passes the limit at once); a public lock type for an app's own buffers (0.1 keeps the surface small; an app's keys can use the same port later); a sticky `Partial` (the status would stay after the refused buffer is gone); a custom arena for secret text (the allocator API is unstable, so a `String` cannot live in one on stable Rust).
- **Cost:** A syscall only when a secret buffer grows, is copied or drops; nothing per frame and nothing at rest. A small page of RAM stays resident for each locked block: a secret of 8 bytes holds a whole page (the allocator shares pages between blocks, and a locked page keeps its neighbours too). The bound is 16 pages of 4 KiB with AOSP's limit, enough for the secret buffers of a few fields; a request past it works unlocked and reads `Partial`. The phone's `RLIMIT_MEMLOCK` (an OEM can change AOSP's value), its swap type and the status after typing a password are not recorded. The lock covers the buffer's own `String`: copies another type makes (a keyboard's text, a clip, a layout) have their own wipe and are not locked, and a core dump is not the threat (tombstones read memory near registers through `ptrace`, which `mlock` does not stop).
- **Status:** In force.
- **Detail:** `crates/framebind-text/src/secret_memory.rs` (`PageLock`, `install_page_lock`, `LockedMemory`, `locked_memory`, `SecretBlock`), `edit.rs`; `crates/framebind-android/src/page_lock.rs` (`PageBook`, `PageLocks`, `MAX_LOCKED_PAGES`, `install`), `lib.rs` (`nativeCreate`); tests in `secret_memory/tests.rs` (a recording port per test thread through `secret_memory/seam.rs`) and `page_lock/tests.rs` (a fake kernel); `2026-11-19-security-hardening` §13.2; `2026-11-19-m25-s-security-hardening` task 15.

<a id="d-sec-19"></a>
### D-SEC-19: Text given to a live update leaves the app; the lock screen shows nothing by default on Android and Windows

- **Date:** 2026-12-03 (the maintainer chose `Hidden` as the default); 2026-12-05 (the gallery's lock-screen picker).
- **Decision:** On Android every text of a `LiveContent` is copied into the notification service. It is shown outside the app (the shade, the status chip, a phone maker's island, screenshots of the unlocked phone) and read by every app the user gave notification access, and by the notification history when the user turned it on. The docs of every text field say so, and say never to put secret or private data in one. `LockScreen::Hidden` (`VISIBILITY_SECRET`) is the default. On Windows it raises no balloon, and nothing reaches the lock screen. The iPhone, the Mac and Linux cannot promise it: a live update left at the default is posted there with its title, in a Live Activity also its progress, and nothing more (the maintainer, 2026-12-24; spec §7.4). On Android `LockScreen::ShownUnlessUserHidesContent { public_title: Option<&'static str> }` posts `VISIBILITY_PRIVATE` with a public version that holds only the fixed title, and `LockScreen::Shown` posts `VISIBILITY_PUBLIC`. The public title is a `&'static str`, so a text from the user cannot reach it without a deliberate leak. A text may hold no control character, line or paragraph separator, direction mark or invisible character, and a title needs a character that shows something; both halves check this against the same vectors. Every notification is `setLocalOnly(true)`, which keeps it off bridged watches. The channel is sensitive on both sides; the Rust slot keeps a waiting text in a wrapper that wipes it when it drops or is replaced; the Kotlin half zero-fills a show's payload right after decoding it, keeps no text in a field and logs nothing; `Debug` of a content prints lengths and counts, and a handle's prints its id. The gallery card uses fixed strings only and starts on `Hidden`; its picker offers the other two modes for the device check (2026-12-05). The advice for an app that locks or signs out is to call `end_all`.
- **Why:** The notification service is outside the app's wipes and outside `FLAG_SECURE`, and an app may hold secrets that must never reach it. A plugin cannot know what a text means, so the safe form is the default and a less private form is a choice written in code. `VISIBILITY_PRIVATE` shows the full content unless the user turned on hiding sensitive content, so it is not safe as the default. A literal fixed at build time is the only kind of public title that cannot hold user data by accident. Characters that change direction or show nothing could hide or pad a title in a place the user trusts.
- **Rejected:** `VISIBILITY_PRIVATE` as the default; a `String` for the public title; leaving the characters unchecked; a promise that redaction hides text from notification-access apps (no mode does).
- **Cost:** The Kotlin half gives `Notification.Builder` `String`s it cannot wipe; they live for one call. The service keeps what it was given for as long as the notification exists. Whether an island honours `Hidden` while the phone is locked is not checked on a phone (spec risk R3). A title of white space, joiners, tag characters or variation selectors alone is refused.
- **Status:** Built and in force (commits `058a092f`, `337ea6ec`, `7d32701e`). The device check of the three lock-screen modes (plan task 9) has not run.
- **Detail:** `2026-12-03-live-updates-plugin` §4.3, §6; D-PLUGIN-16; the crate docs of `framebind-plugin-live-update`.

<a id="d-sec-20"></a>
### D-SEC-20: A secret field tells the platform its row's top and height and its selection's end, never a position measured from its text

- **Date:** 2026-12-08 (the maintainer approved it with the Apple text input design, section 5.11).
- **Decision:** `App::ime_rect` and `App::ime_offset_at` answer a keyboard's geometry queries for the focused field. For a field that is a secret (`InputKind::holds_secret` on its kind or its buffer, as `App::ime_text` decides, masked or revealed), `ime_rect` answers `[0, y, 0, height]` in window px (the left edge of the window, the top of the text input's border box, no width, that box's height), the same for any text, any range and any layout, and `ime_offset_at` the end of the selection in UTF-16 units, the length `ime_text` already gives as bullets. The height of a one-line field is its padding and one line of text, or its minimum height, so it does not depend on the text. The box is the text input's element, not the editor's text element, which scrolls and is as wide as its text.
- **Why:** `firstRect`, `caretRect` and `closestPosition` measure the text. A revealed password's glyph widths would reach the keyboard process and the system through them. It is the geometry form of D-SEC-12 (no position measured from a text in `Debug`).
- **Rejected:** Answering from the layout always (the widths leave the app); `None` for a secret (a candidate window and a caret query with no answer misplace the system's own UI).
- **Cost:** The system's candidate bar and dictation indicator sit at the field, not at the caret; neither exists for a secure field on iOS. The first form answered the field's whole box and was wrong: a `framebind-widgets` field's box follows its text's width in a row or in a column aligned to the start or centre, and the `x` of a centred or end-aligned field moves with it. The answer since the review of 2026-12-08 is the zero-width one. The candidate window and caret query land at the left edge of the field's row. The tests use secrets of different glyph widths and lengths, in a fixed box, a row and a centred column.
- **Status:** In force. No host reads the queries; the exports that do are task 7 of the Apple text input plan.
- **Detail:** `crates/framebind-core/src/app/ime_geometry.rs`; tests in `text_input/tests/geometry.rs` (`a_secret_rect_ignores_the_text`, `a_secret_rect_has_no_width`, `a_secret_rect_is_text_free_in_a_row`, `a_secret_rect_is_text_free_when_centred`, `a_secret_offset_is_its_selections_end`) and `crates/framebind-test/tests/ime_query_heap.rs`.
- **Updated 2026-12-14:** the Apple host hands these answers to the shell through `framebind_host_ime_rect` and `framebind_host_ime_offset_at` (task 7 of the Apple text input plan). `secret_geometry_ignores_the_text` (`crates/framebind-apple/src/ffi/tests/secrets.rs`) reads them through the exports for revealed passwords of narrow and wide glyphs, of one length and of two: the same `[0, y, 0, height]` for every range and text, and the selection's end for every point.

<a id="d-sec-21"></a>
### D-SEC-21: A sensitive copy is refused on every Apple host but an iPhone running its own build, with its clear

- **Date:** 2026-12-08 (the maintainer approved it with the Apple text input design, section 5.12, decision 7); built 2026-12-15.
- **Decision:** `framebind_host_take_request` drops a sensitive copy (a revealed secret's, `PlatformRequest::Copy` with `sensitive` true) unless the host runs on an iPhone or iPad's own build: the rule is `ime::refuses_sensitive(on_iphone, sensitive)` in `crates/framebind-apple/src/ime/mod.rs`, called with `ime::is_iphone(ON_IPHONE, told)`. Both must hold: the library is built for the device target (`ON_IPHONE` is `cfg!(all(target_os = "ios", target_env = "", target_abi = ""))`), and the shell told the host at create, through `framebind_host_set_device(host, FRAMEBIND_DEVICE_IPHONE)`, that the process is neither a Mac Catalyst app, an iOS app on a Mac nor an iOS app on visionOS, and is no simulator build (`ProcessInfo.isMacCatalystApp`, `isiOSAppOnMac`, `isiOSAppOnVision` from iOS 26.1, `targetEnvironment(simulator)`). A host the shell has not told is not an iPhone, and it is told once. Mac Catalyst (`target_env = "macabi"`), both simulator targets (`"sim"`) and the Mac (`target_os = "macos"`) refuse whatever the shell says; `rustc --print cfg` on Rust 1.100.1 (2026-12-15) gives these values. The refused request drops and its text is wiped (`Request`'s `Drop`); nothing reaches `framebind_host_request_text`, and no confirmation comes. Where copies are refused, every `ClearClipboard` is dropped too: the core queues a clear only 60 s after a sensitive copy (`clipboard_copy`), so each belongs to a refused copy. No sensitive cut exists (`clipboard_cut` never cuts a secret). On the iPhone the shell puts a sensitive copy on the pasteboard with `.localOnly` and a 60 s `.expirationDate`, and clears it only while `changeCount` is still the copy's (`iOS/Clipboard.swift`).
- **Why:** Contract §8: where the platform cannot keep a sensitive clip out of clipboard history, the host refuses the copy. On Catalyst `UIPasteboard.general` is the Mac's pasteboard, which clipboard managers and a clipboard history can record, and the Simulator can sync its pasteboard with the Mac's. An iPhone build is not proof of an iPhone: the same `aarch64-apple-ios` binary runs on an Apple-silicon Mac ("Designed for iPhone" from the Mac App Store, and PlayCover, which the `ipa` route targets), where `UIPasteboard.general` is the Mac's pasteboard too, so the target decides at build time and the shell's word at run time (review of task 9, 2026-12-15). Both fail closed: a new Apple target refuses until it is named in the `cfg`, and a shell that says nothing, or says something the header does not name, gets the refusal.
- **Rejected:** Copying with `.localOnly`, `.expirationDate` and the concealed markers (`org.nspasteboard.ConcealedType`, `org.nspasteboard.TransientType`) on Catalyst, unproven against the history (to-verify 9); remembering each refused copy's serial to drop only its clear (no serial needs remembering, since every clear belongs to a refused copy).
- **Cost:** A revealed password cannot be copied on the Mac, in the simulator or in Mac Catalyst, as below Android 13. The core still runs the 60 s timer of a refused copy, so the app wakes once for a clear that is then dropped. No test runs on an iPhone: the iPhone's path is tested on the Mac through a `#[cfg(test)]` seam on `AppleHost` (`pretend_iphone`), which `take_request` reads in place of the target and the shell's word. A shell that lies (says IPHONE on a Mac) defeats the run-time half; the shell is the app's own code, built with it. An iPhone or iPad build on visionOS before 26.1 cannot tell: `isiOSAppOnVision` exists from iOS 26.1 only (the iPhoneOS 27.0 SDK, `NSProcessInfo.h`), so there the shell says IPHONE and a sensitive copy reaches that device's pasteboard, local only and with its 60 s expiry.
- **Status:** Built (task 9 of the Apple text input plan). Tests: `sensitive_copies_are_refused_off_the_iphone` and `refused_requests_are_sensitive_copies_and_clears` (`ime/tests.rs`), `only_a_told_iphone_device_hands_over` (`ime/tests.rs`); `a_sensitive_copy_is_refused`, `a_refused_copys_clear_never_comes`, `a_told_iphone_refuses_off_the_device_target`, `set_device_refuses_bad_codes_and_repeats`, and through the seam `an_iphone_hands_a_sensitive_copy_over` and `an_iphones_sensitive_copy_is_cleared_once` (`ffi/tests/clipboard.rs`), the first two of which also run on the Catalyst target itself on a Mac (`cargo test --target aarch64-apple-ios-macabi -p framebind-apple clipboard`, to-verify 22, 2026-12-15: 9 passed at task 9's first build, 16 after fix round 1 added seven `clipboard` tests). To-verify 9 (whether this macOS keeps a clipboard history, and whether the markers keep a clip out of it) is not checked; the refusal stays until it is.
- **Updated 2026-12-17:** a host that refuses says so to the app (`App::set_secret_copies(false)`, `AppleHost::tell_secret_copies`), so the menu of a shown secret has no Copy there; before, it had one that did nothing. Android and an iPhone running its own build do not say it. Tests: `a_shown_password_offers_no_copy_in_its_own_menu` (`ffi/tests/menu.rs`), `a_shown_secret_offers_no_copy_the_host_drops` (`framebind-widgets`).
- **Updated 2026-12-18 (the maintainer):** on the native Mac host, a sensitive copy is allowed, with the concealed and transient markers and the 60 s clear, once to-verify 9 passes on the Mac (whether this macOS keeps a clipboard history, and whether the markers keep a clip out of it). Until that check passes, the refusal above stands.
- **Detail:** `2026-12-08-apple-text-input-design` 5.12; [`host-contract.md`](host-contract.md) §8.


<a id="d-sec-22"></a>
### D-SEC-22: A secret field keeps secure entry on when revealed, turns Writing Tools off, and reloads the keyboard on every move between fields

- **Date:** 2026-12-08 (the maintainer; the Apple text input slice, design 5.16, decisions 4 and 7); built 2026-12-09.
- **Decision:** `ime::editor_traits` (`crates/framebind-apple/src/ime/mod.rs`) gives a field of `InputKind::holds_secret`, masked or revealed, `FRAMEBIND_EDITOR_SECURE`, `NO_SUGGESTIONS` and `NO_WRITING_TOOLS` with the ASCII keyboard and no automatic capitals, so a reveal changes no trait and sets no `FRAMEBIND_REQUEST_TRAITS_CHANGED`. The shell maps the flags to `isSecureTextEntry`, no suggestions, correction or smart punctuation, no inline prediction and `writingToolsBehavior = .none` (iOS 18), and `textContentType` is nil. A field with no secret keeps the system's default for Writing Tools. On every `START_INPUT` while the text input view is first responder (a move between fields) the shell calls `textWillChange`, applies the traits, calls `reloadInputViews()`, sends a reset and calls `textDidChange`; a `RESTART_INPUT` does the same and reloads only when the flag is set.
- **Why:** The framework draws the text itself, so `isSecureTextEntry` decides only what the system does with the input; a reveal changes what is drawn, not that. Without the reload on a move, the next field would be typed with the previous field's traits: a password with suggestions and learning on.
- **Rejected:** Dropping `isSecureTextEntry` on a reveal (the iOS design's table: the system would learn and suggest from a revealed password); reloading the keyboard on every reveal.
- **Cost:** A revealed password is typed on the system keyboard with secure entry on, which on a Mac turns Secure Event Input on while the field has the focus (to-verify 8 is not read). Writing Tools stay on for every field that holds no secret.
- **Status:** Built; the traits are tested in Rust (`ime/tests.rs`, `ffi/tests/input.rs`). No person has typed into the gallery's fields; the effect of `isSecureTextEntry` on a custom `UITextInput` is not read on a device.
- **Detail:** [`host-contract.md`](host-contract.md) §7; `2026-12-08-apple-text-input-design` 5.16.
- **Updated 2026-12-14:** the secret audit (task 8 of the Apple text input plan) tests the traits through the exports, masked and revealed, and after a move to the background, which masks a revealed password again and keeps `FRAMEBIND_EDITOR_SECURE` (`crates/framebind-apple/src/ffi/tests/secrets.rs`: `a_secret_answers_only_bullets`, `background_masks_a_revealed_password`). Secure Event Input (to-verify 8) is not read: it needs the password focused in the running gallery, and the steps are in the plan's task 8 note.
- **Updated 2026-12-17:** a field that allows no copy (`InputConfig::copy_allowed` false, `TextField::allow_copy(false)`) has `NO_SUGGESTIONS` and `NO_WRITING_TOOLS` too (decided in the review of the Mac's menu bar): it said that its text stays in the field, and both hand the text to a service of the system. It is no secret, so it has no secure entry, no ASCII keyboard and its own capitals. Test: `a_field_without_copy_keeps_its_text_from_the_system` (`ime/tests.rs`). On the Mac AppKit adds Writing Tools to a menu titled Edit, and the host view offers them by the same flag.

<a id="d-sec-23"></a>
### D-SEC-23: A masked secret is bullets in the Apple accessibility tree; a shown secret is read out

- **Date:** 2026-12-08 (the maintainer; the Apple accessibility slice, design 5.5, section 13 item 9).
- **Decision:** In the tree the Apple host gives UIKit, a masked secret field's value is bullets and its element is secure (`isSecureTextEntry` true); the consumer masks a `PasswordInput` again. A shown secret field's value is its text and its element's `isSecureTextEntry` is false, as Android reads a shown password and as the SwiftUI twin's shown field is a plain text field. The limits of the shown case:
  - the `NSString`s made for UIKit are outside `zeroize` and `ZeroOnFree`;
  - elements VoiceOver keeps outlive `forget_tree`, though they answer nothing new;
  - on the Mac, a process with the Accessibility permission reads what the tree shows and can act: it can press "Show password" and then read the field's value. So it reads the value of any secret field with an eye, shown by the user or by its own press, which without the tree it gets only by watching the keys as they are typed or with the Screen Recording permission. This is a limit, not a guard;
  - on Catalyst the masked tree goes over only when the scene enters the background, so a visible but inactive window keeps a shown field readable;
  - with `keep_text_in_background` the masked tree is handed over but `forget_tree` is not called.
- **Why:** A shown secret is shown: an assistive technology that reads the screen reads what is shown. Most often the user chose to show it; on the Mac a program with the Accessibility permission can also show it itself (the limit above), so the choice is not always the user's.
- **Rejected:** Not recorded: the design lists the chosen answer only.
- **Cost:** The limits above. The editing view (`KeyInputView`) is unchanged: it answers bullets and keeps secure entry for a shown secret (D-SEC-20, D-SEC-22), so VoiceOver reads the field's value in clear and its characters through the text input as bullets.
- **Status:** In force on the iPhone, Mac Catalyst and the native Mac (2026-12-17). On the native Mac the secure mark is the subrole `AXSecureTextField`, the last limit above holds too, and a window that is minimised or wholly covered is the background.
- **Detail:** `2026-12-08-apple-accessibility-design` 5.5, 5.6 and section 6.

<a id="d-sec-24"></a>
### D-SEC-24: Autofill into a field needs a hint, reports no value and saves nothing

- **Date:** 2026-12-25 (the maintainer approved the design with every recommendation of its section 15).
- **Decision:** `TextField::autofill(AutofillHint)`, or `InputConfig::with_autofill` for a field of one's own, lets the autofill service the user chose fill that field. There is no group, no form object and no setting.
  - A field without a hint is told to nobody, and an app without hints starts no session and fetches no service.
  - A hinted field is told by its kind, its keyboard type, its place and its focus. No text, no length and no placeholder goes out, no value change is reported, and a session ends with a cancel, never a commit.
  - One rule says which fields can be filled now. It runs when the list is made and again at the fill (`App::autofill_fields`, `App::autofill`). Nothing is filled in the background or kept for later.
  - The ids are given once in the process, from a random start.
  - `Password` and `NewPassword` work on a field that holds a secret only, so a filled password lands in a buffer that is wiped.
  - `AutofillHint` is exhaustive and joins the host-facing enums of [D-PROC-14](#d-proc-14): a host names every hint in its platform's words.
  - Beyond the design's text: a secret field's box is given as wide as the window, since a box laid out to its text would show the text's length ([D-SEC-20](#d-sec-20) does the same for the keyboard). A field folded away by a box that does not scroll, or wholly outside the window, counts as hidden. A cover counts only when it is marked `Semantics::modal`; what is painted over a field is not looked at. The box is given again when it moved and the screen is at rest, since Android hangs its menu from it.
  - The first key typed closes Android's menu, though Android then drops hardware keys for about 35 ms, as it does for a native `EditText` (measured, 2026-12-26). A menu left open would take Enter or Space as the choice of a suggestion. A field meant for a security key or a scanner gets no hint.
- **Why:** An app that is not a vault loses its users' password managers without this. A vault app must be able to tell the system nothing, so the default is no hint.
- **Rejected:** Saving a new password into the manager (it hands the app's secret to another program); payment cards; reporting the text for filtering, as native fields do; keeping the menu open while keys come; guessing hints from the field's kind.
- **Cost:** Android keeps each filled text in the app's process until the activity ends, and no public call clears it. Taking it out of the saved state rests on a key and a class name that are no public API. A new hint is a breaking change for whoever writes a host.
- **Status:** Built for Android on 2026-12-25; on 2026-12-26 it worked on a phone (Android 17, with a password manager as the autofill service): the fill, and the saved state, which held `android:lastAutoFilledData` without the host's rule and not with it. The same check found the lost hardware keys. A new login typed by hand brought no question to save it, and the session ended with the form. Built for the iPhone on 2026-12-26 through `framebind_host_content_type`, one field at a time: not compiled, and not checked on a device. On Windows and Linux a password manager types, which tests pin. The Mac's `NSTextContent` trial is open.
- **Detail:** [`security.md`](security.md#autofill); [`host-contract.md`](host-contract.md) section 7.

---

<a id="d-sec-25"></a>
### D-SEC-25: Glass over a secret is solid; pictures show through glass unless they are marked

- **Date:** 2026-12-14 (the maintainer: G10 a of the glass plan); 2026-12-26 (pictures).
- **Decision:** A glass surface whose reach meets a secret painted before it draws its opaque fallback. A picture under glass shows, blurred. A picture marked with `BuildCx::mark_secret`, itself, its canvas or a box it lies in, makes the glass solid, and two checks hold that: the paint walk, and the renderer's plan, which reads the mark on the picture itself.
- **Why:** A blurred password still shows its length and shape.
- **Rejected:** A blur over secrets; every picture under glass solid, as it was from `c9fc1d47f` to `3ffad9a7c`.
- **Cost:** A bar turns solid while a password row is under it. A picture that nobody marked shows through the glass, and neither check knows of it. A picture on a canvas that is a secret only through its sensitive text has the paint walk's check alone.
- **Status:** In force. The rule for secrets is the maintainer's. Showing pictures and the renderer's second check were settled while building and in review; committed in `3ffad9a7c`.
- **Detail:** `crates/framebind-core/src/glass_secrets.rs`; `crates/framebind-render/src/draw_plan/glass/mod.rs`, "Secret pictures"; the glass plan, "Pictures behind glass".

---

<a id="d-sec-26"></a>
### D-SEC-26: A sensitive copy is refused on a Linux desktop that keeps clips, unless the app accepts it

- **Date:** 2026-12-27 (settled before the work began: refuse by default as the Mac does, with a named choice for the app).
- **Decision:** Where the compositor keeps a copy of each clip (GNOME's Mutter), the host drops the copy of a revealed secret and tells the app so (`App::set_secret_copies(false)`). `AppConfig::accept_secret_copies_the_desktop_keeps` takes the copy; then the secret cannot be pasted after 60 s while the app runs, and the compositor's copy goes when the app's window next has the keyboard, or at the close when it has it then.
- **How the host knows:** by the compositor's globals: one with `zxdg_decoration_manager_v1` and without `gtk_shell1` keeps no clips, every other one counts as one that does. A name in the environment (`XDG_CURRENT_DESKTOP`) is not asked: it says what session was started, and a sandbox or a nested compositor changes that.
- **Why:** Mutter reads every new clip at once, whatever the password hint says, and offers its copy when the clip's source goes. The 60 s clear did nothing there, and neither did the one at the close.
- **Rejected:** Offering the secret under a type Mutter does not keep (GTK 4 pastes no such type); destroying the source and clearing later: the compositor's copy would be on offer in between, and the host could not tell it from another app's clip.
- **Cost:** No Copy of a revealed password on GNOME, Cinnamon on Wayland and Weston, and for nothing on Wayfire and Phosh, which have both globals.
- **Status:** Built, tested on stand-ins. Read in Mutter 42.0, 46.2, 48.0, 49.0 and its main branch, Muffin, Weston, KWin, wlroots and Smithay; not run on GNOME or KDE.
- **Detail:** [`host-contract.md`](host-contract.md) section 8; `crates/framebind-linux/src/wayland/clipboard/mod.rs`.

---

<a id="d-sec-27"></a>
### D-SEC-27: A Linux release build leaves no core dump, and stays readable for the desktop portal

- **Date:** 2026-12-27. It takes the place of question 25's answer in the desktop spec (`PR_SET_DUMPABLE`, 2026-12-12).
- **Decision:** `RLIMIT_CORE` 0 and `/proc/self/coredump_filter` 0, set before the app is built, in builds without debug assertions. `AppConfig::allow_core_dumps` is the way out for a developer.
- **Why:** `systemd-coredump` follows the limit, and Ubuntu's `apport` does not: it puts the dump it is piped into its report, so the dump itself has to be empty.
- **Rejected:** `prctl(PR_SET_DUMPABLE, 0)`: it would also stop the user's other programs from reading the live process, but the desktop portal opens `/proc/<pid>/root` to learn who calls it and refuses a caller it cannot look at. The file picker, the live updates, the connectivity and the system's settings go through the portal.
- **Cost:** Another program of the same user can read the live process's memory. A crash of a release build tells its developer nothing beyond the log.
- **Status:** In force; `core_dumps/tests.rs` holds what the kernel says after the calls. No crash was made to look at a dump.
- **Detail:** `crates/framebind-linux/src/core_dumps/mod.rs`; [`security.md`](security.md#crashes-on-linux-and-windows).

## Public API and stability

<a id="d-api-01"></a>
### D-API-01: Field-bag structs stay `Default`

- **Date:** 2026-11-14.
- **Decision:** `LayoutStyle`, `Semantics`, `Edges`, `Offsets` and `Modifiers` stay plain structs with `Default`, built with struct-update syntax (`..Default::default()`), never by listing every field.
- **Why:** About 230 call sites; adding a field is then a minor change for callers that follow the rule.
- **Rejected:** `#[non_exhaustive]` with builders for these.
- **Cost:** A caller that lists every field breaks when one is added.
- **Status:** In force.
- **Detail:** P2 plan, "`#[non_exhaustive]` and the field-bag decision"; `AGENTS.md` rule 14; backlog, "From P2".

<a id="d-api-02"></a>
### D-API-02: Host-facing enums stay exhaustive

- **Date:** 2026-11-14.
- **Decision:** `PlatformRequest`, `ImeEdit`, `InputKind`, `EnterAction`, `Capitalize`, `MenuAction` and `AccessibilityChange` stay exhaustive.
- **Why:** A host must handle a new case; a new variant is a breaking change for hosts, on purpose.
- **Rejected:** `#[non_exhaustive]`.
- **Cost:** Every host changes when one grows.
- **Status:** In force.
  - **2026-12-26:** A new variant is not a break an app is told of ([D-API-12](#d-api-12)). It still breaks our own hosts, on purpose.
  - **2026-11-24:** `FlingAxis` is host-facing as well, as it travels in `PlatformRequest::FlingStart`, and stays exhaustive ([D-PROC-14](#d-proc-14)).
- **Detail:** P2 plan; backlog, "From P2".

<a id="d-api-03"></a>
### D-API-03: Structs that may grow are `#[non_exhaustive]` with `const fn new`

- **Date:** 2026-11-14.
- **Decision:** `ShadowStyle`, `EditColors` and `InputConfig` are `#[non_exhaustive]` with a `const fn new`; `IconData` has a `const fn new`, used by the icon generator; `Urgency` and `PluginError` are `#[non_exhaustive]`.
- **Why:** No outside users existed, so it was cheapest then.
- **Rejected:** Public fields.
- **Cost:** `new` takes every field positionally, easy to get wrong; builder setters are a backlog item before publishing.
- **Status:** In force; extended to six more structs by D-API-10.
- **Detail:** P2 plan; backlog, "From P2".

<a id="d-api-04"></a>
### D-API-04: The public surface is recorded and tested

- **Date:** 2026-11-14.
- **Decision:** Each framework crate's `public_api` test compares its public names with `docs/public-api/<crate>.txt` and fails when one is added, removed or renamed without regenerating it. Since 2026-12-26 the lists hold signatures, only what an app can reach, and every published crate with a library has one.
- **Why:** So a change to the public API is a conscious one, without a new tool dependency.
- **Rejected:** A third-party API-diff tool.
- **Cost:** The lists come from a scan of the source text, which does not see what a macro writes or an automatic trait such as `Send`; these are reviewed in the diff.
- **Status:** In force.
- **Detail:** [`component-contract.md`](component-contract.md); [`guides/testing.md`](guides/testing.md#10-the-recorded-public-api); `AGENTS.md` rule 12.

<a id="d-api-05"></a>
### D-API-05: Renames made while the API was new

- **Date:** 2026-11-14.
- **Decision:** `framebind_widgets::shadow` became `raised_shadow`; `text_style(TypeStyle)` became `TypeStyle::text_style()`; `Variant` became `ButtonVariant`; `MIN_TOUCH` (48 dp) became public; seven icon constants follow Lucide 1.73.0's new names (for example `trash-2` is `TRASH`).
- **Why:** They had just become public; Lucide renamed the icons.
- **Rejected:** Keeping the old names.
- **Cost:** None (no outside users).
- **Status:** In force.
- **Detail:** P2 plan, "Renames".

<a id="d-api-06"></a>
### D-API-06: Theme-token structs cannot be built from scratch

- **Date:** 2026-11-14.
- **Decision:** `Colors`, `TypeScale`, `TypeStyle`, `Space`, `Radius` and `Theme` are `#[non_exhaustive]` with no constructor; copy one and assign its fields.
- **Why:** Custom themes are not designed.
- **Rejected:** Nothing recorded.
- **Cost:** No custom themes.
- **Status:** In force until custom themes are designed.
- **Detail:** Backlog, "From P2".

<a id="d-api-07"></a>
### D-API-07: Accidental public items made private before publishing

- **Date:** 2026-11-15.
- **Decision:** Items that were public only by accident were made private while nothing outside the repository uses them: in `framebind-render`, the modules `vulkan::ring`, `vulkan::select` and `shaders` (their items `pub(crate)`) and the `_pad` fields of `QuadInstance`, `ShadowInstance`, `LineInstance` and `ColorGlyphInstance`; in `framebind-text`, the `GlyphAtlas` writers `new`, `new_color`, `insert`, `get`, `reupload_all` and `clear` (`pub(crate)`), and `get_or_insert` (tests only); in `framebind-android`, every module, so its public surface is `app!`, `AppConfig` and `AppConfig::new`. `framebind_text::CaretBox` and `framebind_core::IconProblem` were re-exported at their crate roots, because apps receive them as values.
- **Why:** Every candidate was searched across `crates/`, `examples/` and `plugins/` first: nothing outside its crate used it (the shaders' one outside user, a test, moved into the crate). Removing a public item later is a breaking change.
- **Rejected:** Keeping them public and documenting them as API.
- **Cost:** `framebind-android` allows dead code off Android (its JNI exports compile only on Android); the NDK clippy is the check for dead code there. Kept public on purpose: `framebind_text::hash` (used by `framebind-core`), the `GlyphAtlas` readers, and `framebind_render::backend::Warning` (built by literal outside the crate).
- **Status:** In force (clean-up pass, committed in `60d8c882`).
- **Detail:** [`public-api/`](public-api/); [`reference/framebind-render.md`](reference/framebind-render.md), [`reference/framebind-text.md`](reference/framebind-text.md), [`reference/framebind-android.md`](reference/framebind-android.md); [`architecture.md`](architecture.md#the-vulkan-backends-private-helpers).

<a id="d-api-08"></a>
### D-API-08: `App::key` and `App::set_dark` removed

- **Date:** 2026-11-15.
- **Decision:** `App::key(key, mods)` was removed: callers use `App::key_event(KeyEvent::new(key, mods))`, which it was exactly. `App::set_dark` was removed: hosts set the platform's setting with `App::set_system_dark`, and the app's own choice is the `Env::dark_override` signal. The clean-up pass first also changed `App::update` so that a direct write of `Env::dark` repainted as `set_dark` had; that change was reverted the same day, because a clean-up pass must not change behaviour. `App::update` again runs its closure and flushes, as at `1f3cd219`, and direct writes to `Env::dark` behave as before.
- **Why:** `key` duplicated `key_event`. `set_dark` was a leftover that only tests called, and the theme rule undid its write once `system_dark` or `dark_override` was set.
- **Rejected:** Keeping both as conveniences; changing `App::update`'s behaviour inside a clean-up pass.
- **Cost:** 198 test call sites moved to `key_event`; the tests that wrote `dark` through `set_dark` write it inside `App::update`.
- **Status:** In force (clean-up pass, committed in `60d8c882`).
- **Detail:** [`reference/framebind-core.md`](reference/framebind-core.md), sections 2 and 9.

<a id="d-api-09"></a>
### D-API-09: `Painter::shadow` takes one radius

- **Date:** 2026-11-15.
- **Decision:** `Painter::shadow(rect, radius: f32, style)` takes one corner radius in dp, the same at every corner, instead of `radii: [f32; 4]` of which only the first was used. A radius that is not finite or is negative draws nothing.
- **Why:** The shadow shader integrates the blur with one radius per shape; four radii would need a new shader path, not a cheap change. One radius says what is drawn.
- **Rejected:** Four radii with a new shader path.
- **Cost:** No per-corner shadow radii; an element's `Visual` shadow still uses its top-left radius for every corner.
- **Status:** In force (clean-up pass, committed in `60d8c882`).
- **Detail:** [`reference/framebind-core.md`](reference/framebind-core.md), section 13.

<a id="d-api-10"></a>
### D-API-10: Six more structs are `#[non_exhaustive]`

- **Date:** 2026-11-15.
- **Decision:** `FlushReport`, `PanEvent`, `KeyEvent`, `SpringConfig`, `Tween` and `PaintRect` are `#[non_exhaustive]`. Outside `framebind-core` they are built with `KeyEvent::new` and its builders `with_repeat` and `with_soft`, `SpringConfig::new`, `Tween::new` and `PaintRect::new` (all `const fn`); `FlushReport` and `PanEvent` are only read. `Warning` (framebind-core) and `ImeSelection` stay exhaustive.
- **Why:** Fields may be added before the framework is published. `Warning` and `ImeSelection` are built by literal in tests outside their crate (`framebind-widgets` compares warnings with a literal; `framebind-android` builds an `ImeSelection` to test its request encoder).
- **Rejected:** Making `Warning` and `ImeSelection` `#[non_exhaustive]` too, which would have meant changing those tests to force it.
- **Cost:** An app's test that compares warnings by literal would block the same change for `Warning` later.
- **Status:** In force (clean-up pass, committed in `60d8c882`).
- **Detail:** [`reference/framebind-core.md`](reference/framebind-core.md).

<a id="d-api-11"></a>
### D-API-11: Missing docs are warned on in all five framework crates

- **Date:** 2026-11-15.
- **Decision:** `#![warn(missing_docs)]` is on in `framebind-core`, `framebind-widgets`, `framebind-layout`, `framebind-text` and `framebind-render`. With clippy's and `cargo doc`'s `-D warnings` checks, a public item without a doc comment fails the checks.
- **Why:** `framebind-text` and `framebind-render` had 130 public items without docs (framebind-render 90, framebind-text 40); every public item needs one before publishing.
- **Rejected:** Nothing recorded.
- **Cost:** Every new public item needs a doc comment.
- **Status:** In force (clean-up pass, committed in `60d8c882`).
- **Changed 2026-11-24:** the harness crate `framebind-test` is a sixth framework crate with `#![warn(missing_docs)]` and a recorded public-API list ([D-TEST-13](#d-test-13)).
- **Detail:** `AGENTS.md` rule 12.

<a id="d-api-12"></a>
### D-API-12: One version for all framework crates, from 0.1.0

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** All framework crates (and the host artifact, the Gradle plugin and the command-line tool) share one version number, starting at 0.1.0 at the first public release. Before 1.0, breaking changes are allowed in minor versions and are listed in a changelog. When 1.0 happens was not decided; the earlier recommendation (after iOS works and the plugin generator exists) is noted as a recommendation only.
- **Why:** Reason not recorded.
- **Rejected:** A stricter promise from the first release (roadmap §8 question 3).
- **Cost:** A changelog kept with every breaking change; outside authors may need to follow 0.x breaks.
- **What is promised (2026-12-26):** From 0.1.0 a patch version breaks no app. The statement is in `framebind-core`'s crate doc, "What is promised", and the other crates' docs and the guides link to it. Two things are outside it. (1) What only Framebind's own crates use: `framebind-portal`; `framebind-host`, `-render` and `-text` but for the names their docs list; the codes and limits of `framebind-apple`; the methods a host calls on `App`; the lab's items. Hosts written by others are not supported in 0.1.0. (2) A new variant of the ten exhaustive enums ([D-API-02](#d-api-02), guideline 40): it may come in any 0.1.x release, as an app makes these values and has no need to match on them all. The records in `docs/public-api/` list the names of (1) apart.
- **Status:** Planned. When 1.0 comes is open (roadmap §8 question 17).
- **Detail:** [`roadmap.md`](roadmap.md) R-PKG-6, R-PKG-1.

<a id="d-api-13"></a>
### D-API-13: An error enum is `#[non_exhaustive]`, even one a host matches

- **Date:** 2026-11-18 (the maintainer approved the change; recorded 2026-11-19).
- **Decision:** `RenderError`, `TextError` and `UiSendError` are `#[non_exhaustive]`. For an error enum, the clause of `AGENTS.md` guideline 40 "an error enum is `#[non_exhaustive]`" wins over "host-facing enums stay exhaustive" ([D-API-02](#d-api-02)). `RenderError` is the case where the two meet: the Android host matches it from another crate (`framebind-android/src/render_thread.rs`), and a new variant falls into that match's `Err(e)` arm with no compile error. D-API-02 still covers the enums that are not errors.
- **Why:** The maintainer approved it with the guideline fixes; no further reason was recorded. A host can answer an unknown error as a failure, so a new variant need not break every host.
- **Rejected:** Keeping `RenderError` exhaustive under D-API-02.
- **Cost:** A host learns of a new render failure from the docs, not from the compiler.
- **Status:** In force. Approved by the maintainer on 2026-11-18 (the guideline questions, item 3); the entry states the facts of the code, so its wording needs no further confirmation.
- **Detail:** `AGENTS.md` guideline 40; the guideline-fixes review, finding m9.

<a id="d-api-14"></a>
### D-API-14: Widget text arguments take `impl Into<TextValue>`

- **Date:** 2026-11-18 (the maintainer, question Q1 of milestone 2.5 part K); built 2026-11-19.
- **Decision:** `framebind_widgets::TextValue` is an opaque struct with three conversions: from a `&'static str`, a `String`, and a closure `Fn() -> String`. The nine text arguments of the widgets (`text`, `button`, `dialog`'s title, `Dialog::action`, `Icon::label`, `icon_button`, `Spinner::label`, `ProgressBar::label`, `SwipeRow::action_label`) take `impl Into<TextValue>`, and so do the new components of part K. Core's `BuildCx::text` and `BuildCx::a11y_action` keep `impl Fn() -> String`.
- **Why:** A fixed text was written as a closure, `|| "Save".to_owned()`, at 74 sites (counted on 2026-11-18). A compile probe of every call form in the tree (`crates/framebind-widgets/src/tests/builtins/text_value.rs`) showed every form compiles against the new arguments, `|| "x".into()` included, so the change breaks no caller found.
- **Rejected:** A public `#[non_exhaustive]` enum of the three kinds (an outside crate can do nothing with a variant); keeping the closure-only arguments and adding a `label("x")` helper (the plan's fallback B, needed only if forms had broken).
- **Cost:** A fixed text still makes one `String` when its binding runs at build, as core's text content owns a `String`; a `String` argument is copied once into an `Rc<str>`; a fixed text becomes one reader closure. The blanket conversion from any `Fn() -> String` rules out adding another generic `From<T>` for `TextValue` later. A `TextValue` is for labels, not secrets: it is not wiped on drop, and its text reaches the accessibility tree; a secret goes in a text field with a secret `InputKind` (rule 8).
- **Status:** In force.
- **Detail:** [`CHANGELOG.md`](../CHANGELOG.md); the part K plan, tasks 2 and 3.

<a id="d-api-15"></a>
### D-API-15: The navigator's root receives the `Navigator`

- **Date:** 2026-11-18 (the maintainer, question Q2 of milestone 2.5 part K); built 2026-11-19.
- **Decision:** `navigator<V: View + 'static>(root: impl Fn(Navigator) -> V + 'static) -> (Navigator, impl View)`. When the navigator builds the root screen it hands `root` its own handle, the same one it returns. `Navigator::push` keeps its signature (`impl FnOnce() -> Box<dyn View>`).
- **Why:** The root screen had no handle to push from: an app kept a slot filled after `navigator` returned (the gallery's `Rc<Cell<Option<Gallery>>>`, the guides' `s.get().expect("set")`). An app's first screen pushes from worker results (part G), and part H's `Navigator::reset` is used through the same handle.
- **Rejected:** A generic `push<V>`: the form `nav.push(move || Box::new(details(nav, id)))` compiles only because the expected `Box<dyn View>` coerces the box, so a generic `push` would break it.
- **Cost:** A breaking change to every `navigator` call (a closure argument; the root returns its view, not a box). A root closure that returns `Box::new(x)` has no expected type under `V` and does not compile: write `navigator(|nav| home(nav))`.
- **Status:** In force. Changed 2026-11-24 (question Q-17 of the grade A plan, built by task N20 and [D-API-17](#d-api-17)): `Navigator::push` is generic over `V: View` (`push<V: View + 'static>(screen: impl FnOnce() -> V + 'static)`), which the "Rejected" line above ruled out and Q-17 reversed: a closure that returns `Box::new(concrete)` no longer compiles and drops its `Box::new`; and the `navigator` root is an `impl FnOnce(Navigator) -> V + 'static`, taken when it runs.
- **Detail:** [`CHANGELOG.md`](../CHANGELOG.md); the part K plan, task 4.

<a id="d-api-16"></a>
### D-API-16: `TextLayout` implements `Drop`

- **Date:** 2026-11-22 (part S of the security plan, task 6).
- **Decision:** `framebind_text::TextLayout` keeps its public fields and gains a `Drop` (the wipe of D-SEC-12) and a private field, `sensitive`. No public name is added or removed. The derived `PartialEq` compares the new field, so a sensitive and a plain layout of the same text are not equal. `TextLayout`, `TextLine`, `CaretBox` and `ShapedGlyph` have a hand-written `Debug` in place of the derived one (D-SEC-12).
- **Why:** The wipe has to run wherever the last owner drops a layout (D-SEC-12), and the struct already has a private field (`px`), so outside crates could not build one by a literal before either.
- **Rejected:** Private fields with getters (breaks every reader of `lines`, `width` and the others, a larger change for the same wipe); a wrapper type around the layout (two types for one thing).
- **Cost:** A breaking change before 0.1.0: a field can no longer be moved out of a `TextLayout` (`let lines = layout.lines;`, or a destructuring by value, gives error E0509). No such move exists in the framework (grep and `cargo clippy --workspace --all-targets`, 2026-11-22). A test that compared a sensitive layout with a plain one compares them field by field, or sets the flag on its reference.
- **Status:** In force.
- **Detail:** [`CHANGELOG.md`](../CHANGELOG.md); D-SEC-12.

<a id="d-api-17"></a>
### D-API-17: The rename list of the grade A plan

- **Date:** 2026-11-22 (the maintainer, decision Q-8 of the grade A plan).
- **Decision:** The renames of code-quality audit §3.13 rows 1 to 14, as the plan's tasks N1 to N16 state them, are approved, with three changes: row 4 follows D-PROC-15 (the Kotlin names change, not `NativeSide`); `page_dark` is a private `Host` method; `create_scope` and `create_root_scope` keep their names. One decision entry covers the whole list; each rename gets its own `CHANGELOG.md` line with its migration when it is made.
- **Why:** Public names are cheapest to change before 0.1.0.
- **Rejected:** One `D-API` entry per rename.
- **Cost:** A search and a changelog line per rename for every app.
- **Status:** In force for N1 (`Dimension::Dp`), N2 (`MAX_DP`) and N5 (the Kotlin object `RustBridge` and its JNI symbols `Java_dev_framebind_host_RustBridge_*`), renamed 2026-11-24; N4 (the internal Kotlin names `RustPluginQueue` and `JniRustPluginQueue`, not public, so with no changelog line) is done the same day; N3 (`App::accessibility_urgency` and `App::take_accessibility_change`) and N11 (reduced to the three public `App` methods `App::confirm_copy`, `App::repaint_all` and `App::text_painter_mut`; the crate-internal `Host::copied` and `TextContent::invalidate` keep their names) are done the same day; N7 (the four `BuildCx` binders `BuildCx::bind_semantics`, `BuildCx::bind_scroll_position`, `BuildCx::bind_reveal_below` and `BuildCx::bind_enabled`) is done the same day; N6 (`BuildCx::on_press_change`) and N10 (reduced to the public `BuildCx::accessibility_action`; the private `Host::a11y_action` keeps its name) are done the same day; N8 (`Dialog::button`, `Snackbar::button` and `TextField::on_enter`) and N9 (the free function `snackbar(..)` in place of `Snackbar::new`) are done the same day; N15 (reduced to `SwipeRow::background`; `VirtualList::extent` and `ScrollView::extent` keep their name, as below), N16 (reduced to the public `clipboard_paste`, `EditBuffer::len_utf16` and `raised_shadow_style`; the private `Host::page_dark` keeps its name) and N12 (reduced to `MIN_TOUCH_DP`, `scene::MAX_LINE_WIDTH_PX` and `DEFAULT_MAX_LEN_BYTES`) are done the same day; N14's four changes (`Insets` to `Offsets`, with its fields `start` and `end`; `Live` to `LiveRegion`; `DrawnFrame` to `FrameOutput`; `ButtonVariant::Text` to `ButtonVariant::Plain`) are done the same day; Batch RN11 (2026-11-24) renames the `_utf16` names and three types, done the same day: `EditBuffer::set_selection16` is `EditBuffer::set_selection_utf16` (its parameters `start16` and `end16` are `start_utf16` and `end_utf16`), `EditBuffer::selection16`, `composing16`, `text_before16` and `text_after16` are `selection_utf16`, `composing_utf16`, `text_before_utf16` and `text_after_utf16`, and the field `len16` of `PlatformRequest::StartInput` is `len_utf16`. A bag of parameters is a `Config` everywhere (the maintainer, 2026-11-24, replacing the `Spec` suffix of rule 83 and D-PROC-15 that the plan's task N14 used): `SpringSpec` is `SpringConfig`, `TextInputSpec` is `TextInputConfig` and `AppSpec` is `AppConfig`. `FlingConfig` and `InputConfig` keep their names. Batch H2 (task N20, 2026-11-24), each done the same day: `TextField::placeholder` takes `impl Into<TextValue>` (W-1); `TextField::reveal_label` takes `impl Into<TextValue>` (W-2); `snackbar(message)` and `show_snackbar(message)` take `impl Into<TextValue>`, a closure read once when the snackbar shows (W-3, W-5); `Snackbar::button`'s label takes `impl Into<TextValue>` and its callback stays `FnOnce` (W-4); `SwipeRow::action_label` is `SwipeRow::button_label` (W-8); the warning kind `DialogActionsCut` is `DialogButtonsCut` (W-9); `Navigator::push` is generic over `V: View` (W-10, answered in Q-17); the `navigator` root is an `FnOnce` (W-11, answered in Q-17); `BuildCx::dyn_children` and `BuildCx::keyed_children` are `BuildCx::bind_children` and `BuildCx::bind_keyed_children` (X-2); `BuildCx::scrollable(e)` is `BuildCx::set_scrollable(e, on: bool)` (X-3); the secret field's visible "Show" and "Hide" words are the option `TextField::reveal_text(show, hide)`, with those English defaults (the maintainer's addition). Batch R1y (the re-audit's code fixes, 2026-11-24): `framebind_render::vulkan::PURGE_PRESENTS_MAX` is `MAX_PURGE_PRESENTS` (a limit starts with `MAX_`, rule 86), done the same day. N13 is planned.
- **Changed 2026-11-24 (the maintainer, on the decision list of task N20):** (1) `VirtualList::extent` and `ScrollView::extent` keep their name: both set the widget's own length along the parent's main axis, so row N15's `item_extent` and `content_length` misread the code, and one option keeps one name on both widgets (rule 82). (2) Added to the list: `BuildCx::dyn_children` and `BuildCx::keyed_children` become `bind_children` and `bind_keyed_children` (they re-run a closure, rule 79); `BuildCx::scrollable(e)` becomes `set_scrollable(e, bool)` (as `set_on_top`, `set_pass_through`). (3) Task N20's changes are approved: `TextField::placeholder`, `TextField::reveal_label`, `snackbar`, `show_snackbar` and `Snackbar::button`'s label take `impl Into<TextValue>`; `SwipeRow::action_label` becomes `button_label`; the warning kind `DialogActionsCut` becomes `DialogButtonsCut`; the secret field's "Show" and "Hide" words become an option with those English defaults. Kept, each with an exception sentence in rule 82: `TextField::error` (a `TextValue` cannot say "no message"), the card's shadow flag, a per-edge option that takes the edge first (`SwipeRow::background(edge, role)`).
- **Changed 2026-11-24 (the maintainer, step 0 of task T2):** the field `TextInputConfig::config`, the keyboard's `InputConfig` closure, is `TextInputConfig::input_config`. Read on a struct that is itself a config it was `config.config`; the first N14 note kept the name and this changes it.
- **Detail:** the grade A plan, part N; D-PROC-15.

<a id="d-api-18"></a>
### D-API-18: The counts leave `App` for `testing::AppCounts`

- **Date:** 2026-11-24 (the maintainer approved the spec of [D-TEST-13](#d-test-13), its section 4 and the build order's step H3; built in batch H3, task T3 of the grade A plan).
- **Decision:** `App` has no public method that exists only for tests (rule 93). The six that did, `measure_calls`, `layout_passes`, `live_elements`, `layout_nodes`, `live_reactive_nodes` and `pending_announcements`, are `pub(crate)`, and the public way to read them is `framebind_core::testing::AppCounts::of(&app)`, one `Copy` value with a field for each; `framebind_test::TestApp::counts` wraps it. Every test in the workspace reads them that way, except the unit tests inside `framebind-core`, which read the `pub(crate)` methods because a crate's own tests cannot use the harness crate.
- **Why:** The six methods were public items of `App`, listed in the public-API list and the reference, and every app author met them next to `frame` and `pointer`. A type that holds the counts keeps them out of `App`'s surface, and a snapshot is exact, cheap and compares with `==`.
- **Rejected:** `#[doc(hidden)] pub` methods on `App`, or a hidden trait implemented for `App` (still methods of a public type and still in the public-API list); a `#[doc(hidden)] pub mod` of free functions (the same exposure with no doc); a cargo feature of core that gates the methods (the workspace checks unify the feature on, and E-12 chose no feature); dropping the counts (rule 11's step-pinning rests on them).
- **Cost:** A breaking change before 0.1.0: every test that read a count changes its call form (`CHANGELOG.md` has the migration). `AppCounts` is one more public type in `framebind_core::testing`, which an app that does not name it does not link. The six methods keep their names as `pub(crate)` accessors that only `AppCounts::of` and core's unit tests call.
- **Status:** In force. Built on 2026-11-24: 19 files outside core moved, the public-API list of `framebind-core` lost the six names (769 entries).
- **Changed 2026-11-24 (batch R1y, the re-audit's finding Api-2):** `Scene::instances` and `InstanceData` were the same kind of item: public, "for tests and tools", called from no non-test code. They move to the public module `framebind_render::testing` as `testing::instances(&Scene) -> InstanceData` and `testing::InstanceData`, and `Scene` has no `instances` method. `framebind_core::testing` re-exports both, so `framebind-test` and app crates, which have no edge to `framebind-render` (guideline 22), read a scene without a new dependency; the harness's tests and every test in the workspace call it that way. The pattern is the one above: the item is public, in a module named for tests, and the type it was on no longer carries it.
- **Detail:** the spec section 4; [`reference/framebind-core.md`](reference/framebind-core.md) section 2; `CHANGELOG.md`.

<a id="d-api-20"></a>
### D-API-20: A dialog's motion is `DialogMotion` and `Dialog::motion`, with no app-wide default

- **Date:** 2026-12-03 (the maintainer approved the names; built on 2026-12-04).
- **Decision:** `framebind_widgets::DialogMotion` is a `#[non_exhaustive]` enum with `Platform` (the `#[default]`: the platform's own dialog motion, Android's Material motion on every host there is today) and `Island` (the card grows out of a pill at the top centre of the safe area; an Apple-style option, not Android's). `Dialog::motion(DialogMotion)` chooses it for one dialog, read when the dialog is built. There is no function, `Env` field, theme token or `app_local` state that sets it for every dialog of an app. `Dialog::animated(false)` and `Env::reduce_motion` turn off either motion. No name carries another company's product name.
- **Why:** The default follows the platform (pillar 3) and the opt-in is per dialog (pillar 4). An enum takes a third motion without a second flag that could contradict the first. The platform's motion is named for what it is, not for Android (rule 23).
- **Rejected:** A flag `Dialog::island()` (rule 82 allows it, but a third motion needs a second flag, and two flags can contradict each other); a trait apps implement (the motion reaches into the dialog's private canvas, shield and hand-over, which would become public API); an app-wide default (the maintainer's choice, to keep the surface small, rule 39); tuning of the pill's size or the content times by apps (they are private constants). The spring was in that list until 2026-12-05 (see the change below).
- **Cost:** One public enum, one method, and a row in `docs/architecture.md` §14 "Public enums". An app that wants the island on every dialog passes the option to each. The enum is `#[non_exhaustive]`, so a match outside the crate needs a fallback arm.
- **Status:** In force. Committed in `4d9e1f5f`. Changed 2026-12-05 (the maintainer): `Dialog::island_spring(SpringConfig)` sets the spring of the island motion for one dialog, as a free value (the name was approved); it applies with `DialogMotion::Island` only, and a value `SpringConfig` cannot use moves as the spring it makes of it. Once the content has latched, the shape is drawn at no less than the progress of the latch while the content shows, so a spring with a low damping ratio never swings the shape back under the content; the default spring is not changed by it. The pill's size, the gap rule and the content times stay private constants. One more method on the public surface.
- **Detail:** `crates/framebind-widgets/src/dialog.rs`; `CHANGELOG.md`; `2026-12-03-island-dialog` §3 and §4; D-VIEW-13.

<a id="d-api-21"></a>
### D-API-21: A subtree is darkened by `Visual::darken`, and the scene's twin is `Scene::set_darken`

- **Date:** 2026-12-04 (the maintainer approved the names, design §14); built on 2026-12-05. The id was a label in the design and the plan; `docs/decisions.md` had no D-API-21 heading when it was recorded.
- **Decision:** `framebind_core::Visual` gains the field `darken: f32` and the builder `Visual::darken(f32)`, and `framebind_render::Scene` gains `set_darken(&mut self, f32)` ([D-RENDER-22](#d-render-22)). The value is the alpha of a layer of black laid over the element and its subtree, 0..=1: 0, the default, changes nothing, and 0.3 is 30% darker. Every colour the element and its descendants paint has its red, green and blue multiplied by `1 - darken` in linear light, and its alpha is left as it is, so what lies under them is not darkened. Not a number is 0, and below 0 and negative infinity are 0, above 1 and positive infinity are 1.
  - **It composes** with an ancestor's darken as two black layers do (`outer + inner × (1 - outer)`, exactly `inner` for an outer of 0 and exactly 1 for an outer of 1) and with `opacity` in either order.
  - **It is paint only:** it has no effect on input, hit testing or the accessibility tree (a subtree at darken 1 stays in it, unlike opacity 0), and changing it repaints without a relayout.
  - **On-top elements and the focus ring take no darken from their ancestors**, since today's black layer does not cover them: the paint walk puts an on-top element off with darken 0 (its own darken and its descendants' still apply, except a descendant that is itself on top), pushes the ring at darken 0, and sets the scene to 0 at its start and its end.
  - **It equals a black layer over the element's box** when the element paints an opaque background with square corners over its whole box at full opacity, nothing it or its subtree paints falls outside that box, and the layer would cover that box and nothing else. Flat pixels are then equal bit for bit; at a pixel where a translucent edge or shadow lands the two differ by up to one level for each translucent layer on it (S7's four dimmed frames: 1 level or less). The `Visual::darken` doc states this.
  - **The navigator** sets `darken(DIM × cover)` (0.3 at most) on the page below a pushed screen, which is opaque with square corners (the theme background), in place of the shield's black background; the shield keeps only its pass-through binding, which blocks input.
  - No limit constant: the range 0..=1 is the value's own, as `opacity`'s is.
- **Why:** The names say what the value does and read without their doc (rule 21); the builder is named for what it sets, as `Visual::opacity` is (rule 82 by analogy), and `set_darken` sets a value once on the scene, as `set_clear_color` does (rule 79). One value has one word in both crates and each doc names the other (guideline 41 by analogy). The value is the alpha of black, as the navigator, the Compose twin and Material describe a scrim. A property on `Visual` reaches every paint path, the canvas, the editor and the icons included, with no change to them.
- **Rejected:** Darkening colours in the paint walk and rounding each to an `Rgba`, which needs a new public field on `ColorGlyph` (an exhaustive struct built by literal: a breaking change) and a new argument on `TextPainter::draw_layout_scaled`, and misses any call site that forgets it ([D-RENDER-22](#d-render-22)); an offscreen layer or group opacity, and a colour filter other than darkening towards black (lightening, tinting), which the design leaves out of scope.
- **Cost:** Two public names in two crates, a `CHANGELOG.md` "Added, not breaking" entry each, and entries in `docs/public-api/framebind-core.txt` and `framebind-render.txt`. `Visual` is `#[non_exhaustive]`, so the field is an addition (D-API-03). `Scene::set_darken` is public because `framebind-core`, an outside crate, calls it (rule 39). A translucent, rounded or faded element given a darken darkens what its subtree paints but not what lies under it, which is not what a black layer over it would show.
- **Status:** In force. Committed in `f23c62c3` (the property and the walk) and `26bb1b18` (the navigator), with `3e18ce5b` for the scene's half. Measured on the Test Lab Pixel 8 on 2026-12-05: the navigator's transition is level with the Compose twin on the GPU (0.735 against 0.720 mJ per presented frame, 1.02; 1.36 with the blended dim; [results](../benchmarks/results/android/2026-12-05-pixel8-probe9-dim.md)).
- **Detail:** `crates/framebind-core/src/style.rs` (`Visual::darken`, `darken`, `compose_darken`), `paint.rs` (`Paint`, `PaintedBox`, `Painting::set_darken`, `push_ring_now`), `crates/framebind-widgets/src/navigator.rs` (`build_screen`); tests `framebind-core/src/tests/darken.rs`, `style/tests.rs`, `crates/framebind-test/tests/darken_heap.rs`, `framebind-widgets/src/navigator/tests.rs`; `CHANGELOG.md`; the design §4.1, §4.2, §4.5 and §9; the plan.

<a id="d-api-22"></a>
### D-API-22: A top bar's clickable parts are `TopBar::icon_button(icon, label, f)`, an exception to rule 82's `button`

- **Date:** 2026-12-06 (the maintainer chose the name).
- **Decision:** `framebind_widgets::TopBar` adds an icon button at the end of the bar with `TopBar::icon_button(icon, label, f)`, and its warning kind for a third and later button is `TopBarButtonsCut`. Rule 82 gives a clickable part of a widget the name `button(label, f)`; this option is a recorded fifth exception to it. `Dialog::button`, `Snackbar::button` and `SwipeRow::button_label` keep `(label, f)`.
- **Why:** A top bar's clickable parts are icon buttons: the bar shows an icon and names it by its label, and `icon_button` is the widget it builds, so the option reads as what it adds. `button(icon, label, f)` would give one name two argument lists across widgets, which rule 82 forbids ("the same option has the same name and argument type on every widget").
- **Rejected:** `TopBar::action(icon, label, f)` (the first plan's name, which the rename list of [D-API-17](#d-api-17) had already retired for dialogs and snackbars); `TopBar::button(icon, label, f)` (the same name with a different argument list); two options, `button` for text and `icon_button` for icons (a bar has no text button today).
- **Cost:** One more exception in rule 82, so the rule's list has five. The warning kind is `TopBarButtonsCut`, as `DialogButtonsCut` is.
- **Status:** In force.

<a id="d-api-23"></a>
### D-API-23: The image ports take the job's `plugin::CancelToken` and return `Zeroizing` buffers, re-exported from `framebind_core::image`

- **Date:** 2026-12-14 (from the review of images task E5-9; the maintainer approved the images spec on 2026-12-12).
- **Decision:** `ImageDecoder::header`, `ImageDecoder::decode`, `AssetReader::read` and `FileReader::read` each take `cancel: &plugin::CancelToken`, the job's token, and answer `ImageError::Cancelled` when it is set. The ports return `zeroize::Zeroizing<Vec<u8>>`, re-exported as `framebind_core::image::Zeroizing`, so a host or a test crate needs no `zeroize` dependency of its own. `ImageError` is `Copy`.
- **Why:** The images spec (section 6.2) has the ports check the job's token between steps, and the host tasks that implement them (E5-12b, E5-13, E5-13b) run in parallel with the image cache (E5-10), so a parameter added later would break them. The HTTPS loader passes the same token to `Https::send`, so one token per job serves both (rule 20). The re-export names a type the approved signatures already use.
- **Rejected:** a separate image token (two tokens for one job); no token in the ports, with only the job checking between port calls (it changes the approved section 6.2); a framework wrapper around the pixel buffer in place of `Zeroizing` (a second wipe type).
- **Cost:** `zeroize` is part of core's public API, so a major version of `zeroize` (pinned `=1.9.1`) is a breaking change of `framebind-core`. `ImageError` being `Copy` rules out a later case with a payload that is not `Copy`. The token's docs cover the image ports beside blocking plugin calls.
- **Status:** In force.

---

## Open source, naming and licence

<a id="d-oss-01"></a>
### D-OSS-01: Open-source the framework only, after Android v1

- **Date:** 2026-11-11.
- **Decision:** The framework (the `framebind-*` crates and the generic Android layer) is open-sourced as its own repository after Android v1, dual-licensed `MIT OR Apache-2.0`. The first-party app stays private; the `framebind-*` crates never depend on it. Nothing is published before an explicit go-ahead.
- **Why:** The maintainer wants the framework public; the Rust-standard licence and post-v1 timing were the recommended options and were chosen.
- **Rejected:** Publishing the app's own code; releasing before v1.
- **Cost:** Code stays split-compatible until then (no app names or app code in the framework).
- **Status:** The timing is replaced by [D-OSS-17](#d-oss-17) (accepted in [D-OSS-18](#d-oss-18)): 0.1.0 is released before Android v1. The rest is in force.
- **Detail:** Backlog, "Open-source preparation"; [Working on the framework](guides/working-on-the-framework.md#layout), "Licences".

<a id="d-oss-02"></a>
### D-OSS-02: No release until the first-party app fully works

- **Date:** 2026-11-12.
- **Decision:** There is no open-source release until an app built on the framework proves it.
- **Why:** This work must prove the design in a real app before anyone outside depends on it (components design §1).
- **Rejected:** An earlier release.
- **Cost:** No outside feedback until then.
- **Status:** Replaced by [D-OSS-17](#d-oss-17) (accepted in [D-OSS-18](#d-oss-18)).
- **Detail:** Backlog, "Open-source preparation".

<a id="d-oss-03"></a>
### D-OSS-03: A public name later; the placeholder is `ui`

- **Date:** 2026-11-13.
- **Decision:** The framework gets its own public name later, and it will not be the first-party app's. No framework name (crate, module, type, Kotlin package, channel, asset path, doc or log line) holds an app's name. The placeholder is `ui`: `ui.host`, `ui.plugin.<name>`, channels `ui.<name>`.
- **Why:** So the later rename is mechanical.
- **Rejected:** Naming the framework now.
- **Cost:** A rename at the split (roadmap item 6).
- **Status:** The naming-separation rule and `ui` working identifiers remain in force; D-OSS-10 (2026-11-15) supersedes the deferred public-name choice.
- **Update 2026-11-16:** Superseded by [D-OSS-11](#d-oss-11): the name is Framebind, and every `ui` identifier was renamed ([D-OSS-14](#d-oss-14)). The naming-separation rule stays in force, restated in D-OSS-11.
- **Detail:** Components design §3; `AGENTS.md` rule 10.

<a id="d-oss-04"></a>
### D-OSS-04: The licence covers the generic Android layer

- **Date:** 2026-11-11 (decided), applied 2026-11-13 (P1).
- **Decision:** `framebind-android`, `framebind-gallery-android`, `framebind-plugin-demo` and `framebind-widget-pack-example` carry `MIT OR Apache-2.0` with the `framebind-*` crates.
- **Why:** The open-source framework includes the generic Android layer.
- **Rejected:** The 2026-11-12 state, where `framebind-android` was app code with no licence.
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** P1 plan, "Final-review fix wave"; `Cargo.toml`, `deny.toml`.

<a id="d-oss-05"></a>
### D-OSS-05: Lucide icons

- **Date:** 2026-11-13.
- **Decision:** The framework bundles Lucide (ISC; the Feather-derived icons MIT), release 1.73.0, 40 icons then and 53 on 2026-12-27; the licence file ships with them; only the icons a build uses are compiled in. `crates/framebind-widgets/src/icons.rs` is generated by `scripts/gen-icons.ts`.
- **Why:** Reason not recorded.
- **Rejected:** Nothing recorded.
- **Cost:** `cargo deny` does not see an asset; its licence note is the folder's `LICENSE`.
- **Status:** In force.
- **Detail:** Components design §8; [Working on the framework](guides/working-on-the-framework.md#icons), "Icons".

<a id="d-oss-06"></a>
### D-OSS-06: Android code in the `framebind-*` crates moves at the split, not before

- **Date:** 2026-11-12.
- **Decision:** Three Android pieces stay in the `framebind-*` crates until the open-source split: the `fonts.xml` parser in `framebind-text`, Vulkan's `new_android` in `framebind-render`, and the fling tests that compare with Android's physics in `framebind-widgets`.
- **Why:** Reason not recorded.
- **Rejected:** Moving them now.
- **Cost:** The rule "the framework never mentions Android" has these exceptions.
- **Status:** Done. The `fonts.xml` parser moved to `framebind-android` on 2026-12-25 (`system_fonts/fonts_xml/` and `system_fonts/chain/`), and `FontCollection::from_fonts_xml` is gone. Vulkan's `new_android` moved out on 2026-12-11, before the split ([D-RENDER-26](#d-render-26)). The fling tests keep Android's spline as named reference data (`android_fling_dp`, `android_spline_position` in `framebind-widgets`' scroll tests), as R-OSS-3 says, so they need no move. The split's timing is [D-OSS-17](#d-oss-17)'s.
- **Detail:** Backlog, "Android code still in the `framebind-*` crates".

<a id="d-oss-07"></a>
### D-OSS-07: Licence and advisory checks with cargo-deny

- **Date:** 2026-11-12.
- **Decision:** cargo-deny 0.20.2 checks licences (no copyleft), bans, sources and advisories (`deny.toml`). cargo-about, for a generated notice file, is not approved; a hand-written notice belongs to milestone 4.
- **Why:** Approved by the maintainer as the one tool 2d-3 allowed.
- **Rejected:** cargo-about (not approved).
- **Cost:** No CI runs it; before publishing, workspace path dependencies need a `version`.
- **Status:** In force.
- **Detail:** Backlog, "Licence review"; `deny.toml`.


<a id="d-oss-08"></a>
### D-OSS-08: No app's name in framework code

Not in the public record: a clean-up of names in the framework's code. Its rule stands in [D-OSS-11](#d-oss-11) and `AGENTS.md` rule 10; the names it chose were replaced by [D-OSS-14](#d-oss-14).

<a id="d-oss-09"></a>
### D-OSS-09: The first public release comes right after Android v1, before iOS

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** The first public release is published right after Android v1, Android only; iOS follows in later 0.x versions. Everything the release needs is ordered before or with it: the public name and the rename, the repository split, the Android pieces out of the `framebind-*` crates, the font-crate move, the test font inside the repository, licences, the "API before publishing" list, publishing the crates, the package listing, the stability policy (D-API-12), the patched accessibility adapter reaching outside workspaces, and CI for the public repository (D-TEST-08).
- **Why:** Reason not recorded.
- **Rejected:** Publishing after the iOS gallery (after I8, the roadmap's recommendation); after I11 (roadmap §8 question 2).
- **Cost:** The plugin interface is published before its Swift half proves it; a change it needs is a breaking 0.x version. The font-crate move and the split come before iOS. I0 may have to come before the split (roadmap §8 question 18).
- **Status:** Replaced on 2026-12-11 by [D-OSS-17](#d-oss-17): 0.1.0 is released on its own, before Android v1. Before that: Planned; made D-OSS-01's "after Android v1" precise; read D-OSS-02's "fully working" as the Android v1 app.
- **Detail:** [`roadmap.md`](roadmap.md) §5 "What the first public release contains", phase 4, §5.1 conflict 8.

<a id="d-oss-10"></a>
### D-OSS-10: Framebind is the selected public brand

- **Date:** 2026-11-15 (the maintainer).
- **Decision:** The public brand is **Framebind**, pronounced FRAME-bind, with the slogan **“Build once. Render change.”** The open-frame symbol, mineral color system, outlined wordmark and usage rules are in the brand guide. Current `ui` source identifiers do not change in the brand pass; R-OSS-1 remains the mechanical rename.
- **Why:** Framebind passes the radio test, sounds like developer infrastructure, and describes the retained model: views build once, properties bind to signals, and the rendering path responds to change.
- **Rejected:** Quiessa (unclear pronunciation and consumer tone); Frameplane, Renderbind and Latchframe as the final direction; other candidates.
- **Cost:** The source rename remains a separate medium-sized change.
- **Status:** Brand selected. Supersedes D-OSS-03's deferred public-name choice while preserving its naming-separation rule.
- **Detail:** [`roadmap.md`](roadmap.md) R-OSS-1.
- **Update 2026-11-16:** The name itself is now recorded in [D-OSS-11](#d-oss-11), which supersedes this entry's name choice; the source rename this entry deferred is done ([D-OSS-14](#d-oss-14)). The brand package (mark, colours, slogan, usage rules) stays as this entry describes it.


<a id="d-oss-11"></a>
### D-OSS-11: The name is Framebind

- **Date:** 2026-11-16 (the maintainer).
- **Decision:** The framework is named **Framebind**: the working name and the intended public name. Every framework name derives from it (crates `framebind-*`, Kotlin packages `dev.framebind.*` since 2026-11-16 (D-OSS-15), channels `framebind.<name>`; [D-OSS-14](#d-oss-14)). The naming-separation rule of D-OSS-03 stays: no app's name in any framework name (crate, module, type, Kotlin package, Gradle property or project name, channel, asset path, doc or log line).
- **Why:** Chosen by the maintainer, after the brand pass of 2026-11-15 (D-OSS-10).
- **Rejected:** Quiessa (failed the say-and-spell test); Frameplane; Latchframe; other candidates.
- **Cost:** About 880 pattern hits in code on 2026-11-16, plus the documents.
- **Status:** In force.
- **Update 2026-11-16:** The domain `framebind.dev` is the project's.
- **Detail:** [`roadmap.md`](roadmap.md) R-OSS-1 (done). Supersedes D-OSS-03's placeholder and D-OSS-10's name choice.

<a id="d-oss-12"></a>
### D-OSS-12: The framework is a workspace of its own

Not in the public record: where the framework and the private app lay beside each other in the private repository, before the framework moved to this one.

<a id="d-oss-13"></a>
### D-OSS-13: Kotlin packages are `framebind.*`, without a reverse-domain prefix (superseded)

- **Date:** 2026-11-16 (the maintainer).
- **Decision:** The Kotlin packages and Android namespaces are `framebind.host`, `framebind.host.plugin`, `framebind.plugin.demo` and `framebind.gallery`; the gallery's application id is `framebind.gallery`.
- **Why:** The maintainer's choice; short names while nothing is published.
- **Rejected:** `dev.framebind.*`.
- **Cost:** Maven Central and the Play Store expect a reverse-domain group and application id, so a second, smaller rename of the Kotlin packages and the application id is expected at publish time.
- **Update 2026-11-16:** The project's domain is `framebind.dev`, so `dev.framebind` is the only reverse-domain root the project can back today.
- **Superseded 2026-11-16** by [D-OSS-15](#d-oss-15): the packages are `dev.framebind.*`.
- **Status:** In force until publishing; the rename at publish time is open ([`roadmap.md`](roadmap.md) R-OSS-10, §8).
- **Detail:** [`roadmap.md`](roadmap.md) R-OSS-10, R-PKG-1.

<a id="d-oss-14"></a>
### D-OSS-14: Crate names and runtime names follow the name

- **Date:** 2026-11-16.
- **Decision:** Every crate is `framebind-<part>`: `framebind-core`, `-layout`, `-text`, `-render`, `-widgets`, `-gallery`, `-android` (was `platform-android`), `-gallery-android` (was `gallery-android`), `framebind-plugin-demo` (was `plugin-demo`) and `framebind-widget-pack-example` (was `widget-pack-example`); planned crates follow the same scheme (`framebind-host`, `framebind-ios`, `framebind-gallery-ios`). Names visible at run time changed with them: the log tag `UiHost` is `Framebind`; the render thread and the Vulkan application name `ui-render` are `framebind-render`; the application id `ui.gallery` is `framebind.gallery` and its label "Framebind Gallery"; the saved-state key `ui.host.graphicsFailed` is `framebind.host.graphicsFailed` (a state saved by an older build loses only that flag, once); the symbol the `app!` macro exports, `__platform_android_app`, is `__framebind_android_app`; JNI symbols are `Java_framebind_host_*`; the channel prefix `ui.` is `framebind.`; the Gradle property is `framebind.allowScreenshots`; the Kotlin class `UiView` is `HostView`; the AccessKit toolkit name is `framebind-core`. Unchanged: the Gradle modules `:host`, `:gallery`, `:plugin-demo`, and the `frames=` stats fields (`ui_avg_us` and the others).
- **Why:** The rename R-OSS-1 planned, done in one pass with exact patterns.
- **Rejected:** Keeping the neutral names `platform-android`, `gallery-android`, `plugin-demo` (R-OSS-1's earlier rule 2).
- **Cost:** The gallery installs as a new app (the old `ui.gallery` stays until `adb uninstall ui.gallery`); the release library grew by about 690 bytes of longer names.
- **Status:** Done (committed in `05a2980c`; every check passed on both workspaces, both Android builds made). The Kotlin packages, the application id and the JNI prefix in this entry's table were changed again on 2026-11-16 ([D-OSS-15](#d-oss-15)).

<a id="d-oss-15"></a>
### D-OSS-15: Kotlin packages are `dev.framebind.*`

- **Date:** 2026-11-16 (the maintainer).
- **Decision:** The Kotlin packages and Android namespaces are `dev.framebind.host`, `dev.framebind.host.plugin`, `dev.framebind.plugin.demo` and `dev.framebind.gallery`; the gallery's application id is `dev.framebind.gallery`; the JNI functions are `Java_dev_framebind_host_NativeBridge_*` (38 of them). Made before the move was committed, so the bridge check and the phone test are done once.
- **Not prefixed (unchanged):** the crates (`framebind-*`), the plugin channel names and their reserved prefix (`framebind.demo`, `framebind.`: a channel name is a framework identifier, not a Java package), the Gradle property `framebind.allowScreenshots`, the saved-state key `framebind.host.graphicsFailed`, the log tag `Framebind`.
- **Why:** The maintainer owns `framebind.dev`; Maven Central and the Play Store expect a reverse-domain group and application id, so this removes the publish-time rename D-OSS-13 expected.
- **Rejected:** keeping `framebind.*` until publishing (D-OSS-13); `org.framebind.*`.
- **Cost:** The gallery installs as another new app on the phone (`dev.framebind.gallery`); earlier builds stay until removed.
- **Status:** Done (committed in `05a2980c`): both Android builds made; 38 of 38 Kotlin `external fun`s match the library's exports by name on both ABIs, no `Java_framebind_` or `Java_ui_` export left; R8 keeps `dev.framebind.host.NativeBridge`; the APK's package and launchable activity are `dev.framebind.gallery`; Kotlin unit tests, `framebind-android` and `framebind-plugin-demo` tests, clippy and `measure-test.sh` pass. Run on the phone on 2026-11-16: `dev.framebind.gallery` installs and starts, and the demo plugin answers through the renamed bridge ([`status.md`](status.md), "Phone check of the move").
- **Detail:** [`roadmap.md`](roadmap.md) R-OSS-1, R-OSS-10.
- **Detail:** [`roadmap.md`](roadmap.md) R-OSS-1 (the record of what was renamed).

---

## Testing and verification

<a id="d-test-01"></a>
### D-TEST-01: No CI workflow for now

- **Date:** 2026-11-09.
- **Decision:** No CI workflow; checks run locally until a CI change is approved.
- **Why:** Maintainer decision; reason not recorded.
- **Rejected:** A CI workflow.
- **Cost:** The checks in `AGENTS.md` must be run by hand; a release-mode run of one validator test waits for CI.
- **Status:** Was in force for the private repository. Superseded in part by D-TEST-08 (2026-11-16): the public framework repository gets CI from the first public release.
- **Detail:** Spec §1, §8.

<a id="d-test-02"></a>
### D-TEST-02: Shared known-answer vectors

- **Date:** 2026-11-09.
- **Decision:** Where two languages read the same bytes, one file of known answers is checked by both. The plugin codec does this (`plugins/codec-vectors.txt`, Rust and Kotlin).
- **Why:** So neither side can drift silently.
- **Rejected:** Separate tests per side.
- **Cost:** Fixtures to regenerate deliberately.
- **Status:** In force.
- **Detail:** Spec §6.1; components design §5.2.

<a id="d-test-03"></a>
### D-TEST-03: Tests first; never weaken a test

- **Date:** Date not recorded.
- **Decision:** Write the failing test, see it fail, then fix. A bug fix gets a regression test. Never weaken, ignore or delete a test to make it pass.
- **Why:** A repository rule.
- **Rejected:** Nothing.
- **Cost:** None recorded.
- **Status:** In force.
- **Detail:** `AGENTS.md` rule 6.

<a id="d-test-04"></a>
### D-TEST-04: Plugins and apps are tested with no device

- **Date:** 2026-11-13.
- **Decision:** A test registers a fake native side (`TestNative`) in plain Rust; the Kotlin halves run JVM unit tests in `:host` (JUnit 4).
- **Why:** Goal 3 of the components design: a plugin can be tested on the development machine.
- **Rejected:** Device-only tests.
- **Cost:** `TestNative::install` sends held start-up calls before answers are set; a helper is a backlog item.
- **Status:** In force.
- **Detail:** Components design §5.2, §7; [`guides/testing.md`](guides/testing.md).

<a id="d-test-05"></a>
### D-TEST-05: Golden screenshots on lavapipe

- **Date:** 2026-11-09.
- **Decision:** Golden screenshots of the real Vulkan backend on Mesa's software renderer (`lavapipe`).
- **Why:** Reason not recorded; later also proposed to keep the Vulkan and OpenGL backends pixel-identical.
- **Rejected:** Nothing recorded.
- **Cost:** None recorded.
- **Status:** Planned; part 2d-2 has no plan.
- **Detail:** Spec §8, §9.

<a id="d-test-06"></a>
### D-TEST-06: The phone is used only with the maintainer's go-ahead

- **Date:** Date not recorded (in force from P1, 2026-11-13).
- **Decision:** No `adb` and no device checks without the maintainer's go-ahead; before any `adb` tap or swipe, check the app is the focused window. Device numbers are recorded in the plan's execution notes.
- **Why:** The test phone is not there for tests alone.
- **Rejected:** Nothing.
- **Cost:** Device checks lag code (some never ran: backlog, "Device checks that never ran").
- **Status:** In force.
- **Detail:** `AGENTS.md` rule 16.

<a id="d-test-07"></a>
### D-TEST-07: A choice of the first-party app

Not in the public record: how the private app is tested.

<a id="d-test-08"></a>
### D-TEST-08: CI for the public repository only, from the release

- **Date:** 2026-11-16 (the maintainer, answering [`roadmap.md`](roadmap.md) §8).
- **Decision:** CI runs on the public framework repository from the first public release, with every check that needs no device.
- **Why:** Reason not recorded. The roadmap's reasoning: outside contributions cannot be checked by hand on the maintainer's machine.
- **Rejected:** CI on both repositories; no CI on either.
- **Cost:** A CI provider (a third-party service, the maintainer's choice) and its upkeep.
- **Status:** Planned. Supersedes D-TEST-01 in part.
- **Detail:** [`roadmap.md`](roadmap.md) R-OSS-8.

---

<a id="d-test-09"></a>
### D-TEST-09: Every feature is benchmarked against a native version

- **Date:** 2026-11-16 (the maintainer).
- **Decision:** Every Framebind feature is compared and benchmarked against a native version of the same feature, on Android and on iOS, in the gallery or the first-party app. A feature is not done until its comparison is recorded. Features that exist today are caught up in one tier 1 item (R-DX-7).
- **How (decided the same day):** a native twin of the gallery (`benchmarks/android-views/` in Kotlin with platform views, later `benchmarks/ios/` in Swift), page for page, plus native versions of the first-party app's key screens once they exist. The measures: release against release, same phone, same scripted input: frame time (average and 99th percentile), CPU active and at rest, memory (PSS, graphics, GPU), battery over a fixed script, start-up time, and the size the feature adds. On iOS, until an iPhone exists, both run through Mac Catalyst and the numbers are recorded as Mac numbers.
- **Behind means keep optimising (the maintainer, 2026-11-16):** A measure whose verdict is "behind" is an open defect: the feature is not done until that measure reads level or ahead, or the maintainer accepts a recorded exception for it. A row marked "design differs" is not a pass: it names what makes the two sides unequal, and either that is removed (as the fling is, D-ANIM-06) or the maintainer accepts it. One exception is accepted (the maintainer, 2026-11-16): app size, where a native app uses the widgets, text engine and renderer already on the phone (0.06 MB) and the framework ships its own (4.84 MB). It is accepted for what cannot be removed; everything that can be is still owed: the size audit, nothing unused in an APK (D-PERF-07) and the 5 MB budget (D-PERF-01).
- **Why:** the target is "the same as native, or better" (D-PERF-02); only a measured comparison with a native implementation of the same feature shows it. Until now one screen (the list) was compared.
- **Rejected:** comparing only new work; stopping feature work until existing features are covered; native versions only inside the first-party app (it did not exist then, and it would cover only the features it uses); a smaller set of measures.
- **Cost:** a native implementation per feature on each platform, and a measuring run per feature; the twin apps are a large one-time item (R-DX-7). The first comparison mixed build types and is repeated.
- **Status:** In force from 2026-11-16 for new work; the catch-up is planned (R-DX-7).
- **Changed 2026-11-20 (the maintainer):** on Android the standing native comparison is a Jetpack Compose app (`benchmarks/android-compose`, `dev.framebind.composetwin`, Material 3), and new comparison pages are Compose pages. Why: Compose is what Android developers write today and what readers compare against. The platform-views twin (`benchmarks/android-views`, `dev.framebind.nativetwin`) keeps its Home, List and Fields pages as a frozen reference of the leanest native app; no page is added to it, and its numbers stay in the results as context. This replaces the 2026-11-19 answer that made the Compose app a one-time comparison. Compose is a dependency of the comparison app only, never of the framework or of an app built on it. iOS is unchanged: its native twin is decided with the iOS host. What it costs: a Compose page per compared feature (Fields is not built in Compose; Home and List are); Compose's own fling physics, so the scroll distance of a fling is not equal to the gallery's; Compose versions move, so two results can differ by the Compose version alone. What stays: release build against release build, the same phone and the same script (`scripts/compare.sh`).
- **Detail:** [`roadmap.md`](roadmap.md) R-DX-7, §4.7.

<a id="d-test-10"></a>
### D-TEST-10: One native twin screen for the built-in composed components

- **Date:** 2026-11-18 (the maintainer).
- **Decision:** The built-in components of milestone 2.5 part K that are composed from other widgets and have no per-frame path of their own (the audit names `TextValue`, `safe_area`, `show_when` and `scaffold`; the screen of task 15 also shows the top bar, the notice, the list tiles and the empty state) are compared against native on one twin screen, not one twin page each. That screen mirrors the gallery's "Screen" page in platform views only: a `Toolbar` with a back arrow and two actions, a `ScrollView` form inside the system insets, a `ProgressBar` with a `TextView`, a live-region `TextView`, a message box, a `RecyclerView` of two-line rows and an empty view (part K plan task 15). It is a stated exception to the per-feature reading of [D-TEST-09](#d-test-09) (`AGENTS.md` rule 17).
- **Changed 2026-11-20:** the one twin screen is a Jetpack Compose screen in `benchmarks/android-compose` (a top app bar with a back arrow and two actions, a scrolling form inside the system insets, a progress indicator with a text, list items and an empty state), not a platform-views screen: the standing Android comparison is the Compose twin since that day (D-TEST-09). One screen for the composed parts stays the decision.
- **Why:** The built-in components audit recommended one screen for composed pieces with no per-frame path of their own (Q5), and the maintainer accepted the recommendation. No further reason was recorded.
- **Rejected:** A native twin page for each composed component.
- **Cost:** A regression in one composed piece shows only as a change in the one screen's numbers, not against a native page of its own.
- **Status:** In force; the twin screen and its comparison are not built (part K plan tasks 15 and 16, waiting for R-DX-7 part one and the phone).
- **Detail:** part K plan, "The maintainer's answers" and task 15.

<a id="d-test-11"></a>
### D-TEST-11: Fuzz targets for the decoders of outside input, in a crate outside the workspace

- **Date:** 2026-12-06 (part S task 16; the maintainer approved the tools and versions on 2026-11-19, spec §17 question 9).
- **Decision:** `fuzz/` is a Cargo package with its own `[workspace]`, lock file and the root's `[patch.crates-io]` entry for the vendored adapter. It holds five cargo-fuzz targets: `codec_reader` (`framebind_core::plugin::codec::Reader`, checked against `Writer`), `fonts_xml` (`fonts_xml::parse`, then the public `FontCollection::from_fonts_xml` with a loader that has no file), `colr` (a font opened by `Font::from_bytes`; when its `color_format` is COLRv1, the paint walk from a start glyph at a pixel size below the 1,024 px limit, both taken from the input), `ime_edit` and `decode_utf16` (the keyboard bridge's decoders). The private ones are reached through a `#[cfg(fuzzing)] #[doc(hidden)] pub mod fuzz_entry` in `framebind-text` and `framebind-android` (a file each, `src/fuzz_entry.rs`): cargo-fuzz sets `--cfg fuzzing`, so the entries exist only in its builds and never in the public-API lists or the stable build. The root `Cargo.toml` declares the cfg for `unexpected_cfgs` (`[workspace.lints.rust]`). `fuzz/Cargo.lock` is kept equal to the root `Cargo.lock` for every shared crate (the guide says how to re-sync it). Tools: cargo-fuzz 0.13.2, libfuzzer-sys 0.4.13, arbitrary 1.5.0, and the nightly `nightly-2026-11-15` in `fuzz/rust-toolchain.toml`, used for `fuzz/` only (the framework stays on 1.100.0). A target runs by hand for a fixed time; a crash becomes a unit test in the stable workspace first, then a fix.
- **Why:** The decoders read bytes that come from outside the process (the plugin channel, `fonts.xml`, a font file, the keyboard), and the secret-memory audit named them (G10). libFuzzer's coverage needs compiler flags only a nightly has, and `fuzz/` is outside the workspace, so the nightly, the fuzz dependencies and the sanitizer build never reach the framework's lock file, `cargo deny`, an APK or the stable checks.
- **Rejected:** `proptest` or hand-written random inputs in the stable tests (no coverage guidance; the reference renderer's seed fuzzer, D-TEST-12, stays for scenes); making the decoders public for the fuzz crate; a cargo feature instead of `cfg(fuzzing)` (the workspace checks unify a feature on, so they would see the entries); CI (there was none when this was decided, D-TEST-08).
- **Cost:** A second `Cargo.lock` to keep; a nightly toolchain and cargo-fuzz on the machine of whoever fuzzes; about 1 GB for the fuzz `target/` folder; two small source files that only a fuzz build compiles (stable checks them only through `RUSTFLAGS="--cfg fuzzing" cargo check` with a separate target folder, which is not in "Verify a change"). The `colr` target opens fonts through `Font::from_bytes`, as the framework does: parsing the bytes with `ttf_parser::Face::parse` directly trips a debug assertion in ttf-parser 0.25.1 on a count near `u32::MAX` that `Font::from_bytes` already refuses (`counts_fit`), so such an input is no finding.
- **Status:** In force. Since 2026-12-23 `fuzz/Cargo.toml` has no `[patch.crates-io]` entry ([D-OSS-18](#d-oss-18), item 2). Since 2026-12-21 five targets cover the font path on harfrust and read-fonts (`colr`, `font_open`, `shape`, `outline`, `strike_png`), each run for 600 s with no crash; the list of all targets is in the testing guide. The findings below are of the crates that left with the font move. Four targets ran for 60 s from their seeds on 2026-12-06 with no crash; `colr` reached a ttf-parser debug assertion in the cmap format 14 subtable through `Font::from_bytes`, which `counts_fit` now checks (a unit test); a 120 s `colr` run after that found an overflow in rustybuzz's `set_digest.rs` (a `GSUB` or `GPOS` coverage range that ends below its start), which `Font::from_data` now contains by building the shaper's face inside `catch_unwind` and refusing the font on a panic (a unit test); a second 120 s run found nothing (the plan's execution notes).
- **Detail:** [testing guide](guides/testing.md), "Fuzzing"; spec §12.1.

<a id="d-test-12"></a>
### D-TEST-12: A CPU reference renderer inside `framebind-render`, public as `testing::reference`

- **Date:** 2026-11-23 (renderer stage 0, task 2; the maintainer approved the stage order on 2026-11-22).
- **Decision:** A CPU renderer of a `Scene` lives in `framebind-render` as `src/testing/reference.rs` and `src/testing/reference/`, the public module `framebind_render::testing::reference` (a module named for tests, as `testing::instances` is, D-API-18) with no cargo feature, compiled in every build of the crate and with no `unsafe`. It replicates the shaders' fragment maths in `f32` (each replica guarded by a snapshot test of the WGSL function it copies), covers a pixel when its centre lies inside the rectangle (left and top edges included), runs the clip test at the pixel centre, blends premultiplied over in linear light and writes 8-bit sRGB per draw, and reads glyphs from a CPU copy of each atlas fed by the same upload stream the backend gets and reduced by the backend's own upload plan. Its images are compared with `compare_rgba` (`ImageDifference`: differing pixels, the largest channel difference, the first differing pixel), re-exported from `identity.rs`. It replaces the test-only `shown_at` of the clear-colour tests, so one model exists. Every kind is drawn: quads, shadows, lines, grey glyphs and colour glyphs, each with a replica and a snapshot test of the WGSL it copies.
- **What it proves, and what it does not:** two routings of one scene give the same bytes on the CPU (the same maths in both arms, deterministic). It does not prove what a GPU computes: the interpolator's rounding, sub-pixel snapping and the precision a tile keeps between draws are not modelled. Only a readback from the device shows those.
- **How exact:** coverage by the pixel-centre rule (differs from the GPU for an edge within 1/256 px of a centre; for a centre exactly on an edge the Vulkan specification, Rasterization, Basic Polygon Rasterization, requires only that exactly one of two polygons sharing the edge covers it, so the left-and-top rule is not confirmed for a device); the clip and the clear equal in form; quads equal in exact arithmetic (`local` from the pixel centre), the vertex snap not modelled (the snapped edge and the unsnapped `local` disagree by up to about 1/512 px at a fractional edge, about half an 8-bit step on an antialiasing ramp); grey glyphs by the nearest texel, equal in exact arithmetic; blending with per-draw 8-bit quantisation; sRGB by a decode table and a search of the encoded midpoints, alpha linear (a GPU's encode may differ by one level for a value at a midpoint; not confirmed). Shadows are equal in exact arithmetic with `exp` and `sqrt` from the platform's maths library; lines are drawn at the pixel centres inside their rotated quad, as a rasteriser gives them to the fragment stage (a pixel of the quad's bounding box outside the quad has coverage 0 and no fragment on a GPU); a shadow of negative height takes `min(max(e, low), high)` for its column's `clamp`, which WGSL leaves undefined for `low > high` (a GPU may return the median), so it is not claimed equal there; colour glyphs decode the texel's sRGB by the same table, which a GPU's own decode may differ from by the format's tolerance (close, not claimed equal). The full table is the module doc of `reference.rs`.
- **Why here:** later stages prove their routing by rendering the crate-private packer's output, which only code inside the crate reaches. A crate of its own would see public items only and need a workspace member; a copy in the gallery would split the replicas from the shaders they copy.
- **Rejected:** a separate reference crate; a copy in the gallery's tests; growing `shown_at`, which modelled only square borderless quads and solid glyph boxes in `f32`, with no quantisation.
- **Cost:** about 1,290 lines compiled in every build (the module's seven files, 1,232 lines, `coordinates.rs` 181 and `shaders.rs` 533 among them, and `identity.rs`, 61) and about 700 more of test code for the fuzz generator, plus their tests, that follow every shader change through the snapshot tests; images bind to the platform's `f32` maths where a replica calls `exp` or `sqrt`. 2026-11-25: the reference gains `SimulatedSwapchain` and `SimulatedFrame` (stage 3 task 3) and reaches the crate-private damage code, so the always-compiled part is larger than the "about 1,290 lines" measured above; the release library's size is not measured again for this change (no app calls the simulation, and the linker drops what nothing calls, as measured before). 2026-11-26: `render_ordered`, `OpaqueOrdering` and `OpaqueRendered` (stage 2 task 11, names approved that day) make the opaque orderings (`ordered.rs`, `depth_buffer.rs`, the flat shader's replica) part of the always-compiled module; a byte search of the stripped release library (5,460,496 bytes, built with that change) finds none of their names or panic texts, and finds a control string.
- **The fuzz harness (2026-11-24, stage 0 task 8):** `testing/reference/fuzz.rs` (test code) holds a splitmix64 generator written in the file (no dependency) and a scene generator: a scene is a function of its seed, and the build told the clear colour draws the same numbers as the one that is not, so the two differ only in the clear-colour rule. `testing/reference/tests/fuzz.rs` draws seeds 0 to 9,999 on a 64 by 64 px surface both ways and compares the images whole, and draws each seed kept in `testing/reference/tests/seeds.txt` (the seed, the date, what it found). A test counts what the generator reaches (a count per claimed case, including scenes whose overlaps forced extra layers), and the 10,000-scene test asserts that the rule dropped a quad in at least one scene in twenty, so equal images are not vacuous. The scenes run on `available_parallelism()` threads, and a failure reports the lowest failing seed whatever the timing. A kept seed carries the signature of its scene, so a changed generator fails loudly. The first runs found two real gaps in the rule (D-RENDER-12), both from an infinite number in a quad's shape, where the shader's maths is NaN and the reference writes transparent pixels: a background with a -inf radius (seed 2463) and one of infinite height (seed 2799). The rule now keeps a quad with any infinite number in its size, radii or border width. The same fuzzer is the harness the later stages add their routing comparisons to.
- **Public, with no feature (the maintainer, 2026-11-24):** the gallery's tests render the scene set with it, so the module is public. Task 6 of stage 0 proposed a cargo feature `reference` on `framebind-render`; the maintainer chose the pattern of D-API-18 instead: the item is public, in a module named for tests, with no feature, no manifest line and no change to `cargo tree` (the workspace checks unify a feature on, as D-API-18 records). The public items are `render`, `Rendered`, `Image`, `fnv1a_64`, `ReferenceAtlases`, `compare_rgba` and `ImageDifference`; the replicas, the blend and the CPU atlas stay crate-private. Each public item has a doc comment (`missing_docs`) and is in the public-API list. The renames made when the items became public: `ImageDiff { differing, max_delta, first }` is `ImageDifference { differing_pixels, max_channel_delta, first_differing_px }`, `CpuAtlas` is `ReferenceAtlas` (crate-private) and `Atlases` is `ReferenceAtlases`.
- **Size (measured 2026-11-25, on the module before `coordinates.rs`, about 180 lines, and the `Debug` impls were added):** the module is compiled into every build of `framebind-render`, so its library grows (`cargo build --release -p framebind-render`, the `rlib`: 1,161,624 bytes before, 1,316,336 after, +154,712). An app's release library does not carry it: `cargo ndk -t arm64-v8a build --release -p framebind-gallery-android` (`lto = true`, `strip = true`) gives a `.so` of 5,042,576 bytes both before and after, and its `.text`, `.rodata`, `.data.rel.ro`, `.data` and `.eh_frame` sections have the same sizes. The linker drops the code nothing calls. The two builds were of copies of one tree that differed only in this move, so no other change is in the numbers.
- **The hidden count and the golden format (2026-11-25, stage 0 task 7):** `render` returns a `Rendered { image, hidden_writes }`. `hidden_writes` counts the pixel writes that a later quad covers whole, the "hidden" class of the cost model (design §9.1), the work an opaque path can remove. Only a write of a quad (plain or rounded) hides what is under it, and only where its colour has alpha 1: an antialiased edge pixel, a translucent fill and an alpha of 254 of 255 hide nothing. A glyph texel, a colour glyph texel, a line and a shadow hide nothing even at alpha 1 (a shadow's four-sample integral never reaches 1), but every kind of write can be hidden. The caller of `Target::write` says whether a write may hide, as the colour cannot tell a quad from a glyph. The clear is not a write, and a quad of alpha 1 hides every write before it at that pixel, whatever their kind and alpha. The count is an upper bound of what stage 2 removes: stage 2 takes only the interiors of at least 256 pixels, clear of fractional edges, borders and corners, so it hides less, and its plan has its own interiors-only count, `hidden_under_interiors`. A line writes only the pixels whose centre is inside its rotated quad, as a rasteriser gives them to the fragment stage; its bounding box held zero-coverage writes that no GPU runs and that would have inflated the count (no image changes: those writes were no-ops). The scene set's golden file, `screenshots/reference/scene-set.txt`, keeps numbers and no image, as no image encoder is approved and lavapipe (D-TEST-05) is a tool not approved: an `image` line per scene, frame, configuration and theme holds the size, the FNV-1a 64 hash of the RGBA bytes and the hidden count; a `cost` line per scene, frame and configuration holds every number of `Scene::cost` (counts exact, areas within 1 px²). Lines are keyed by target triple, and a triple with no lines fails with the message to run `UPDATE_SCENE_SET=1`; the hashes bind to the platform's `exp` and `sqrt` through the shadow replica. A failing frame is written as a binary PPM under the target folder (`tmp/framebind-scene-set`), never in the repository: at most `MAX_FAILURE_IMAGES` (8) a run, each scene drawn once for its failing frames, and the run says how many frames got no image. The images hold only the gallery's fixture text. Where the target folder is not found, the folder is `framebind-scene-set-<process id>` in the system's temporary folder, made with `create_dir` (mode 0700 on Unix) and refused when a link is there, but a folder another user made there first under the guessed name is used on a shared `/tmp`. The costs and hidden counts sit in the file, not in tables in the test source: 80 cost lines of 22 numbers are not a table a person writes by hand, and the update flow shows each change as a line of a diff. Numbers that can be worked out by hand (the List meter's baselines, the calibration areas, the 398 hidden writes of the batches scene, the order of the stacked sheets) are asserted in the tests as well, so the file is not the only authority. The 160 images are drawn on one thread per core (the thread count follows the machine's cores); `framebind-render` is built with `opt-level = 2` in the dev profile for the gallery's tests (the maintainer, 2026-11-25): the first run took over 9 minutes on one thread unoptimised, and the whole `scene_set` test group takes about 9 s on 10 cores, about 67 CPU-seconds in all.
- **zeno optimised in dev (the maintainer, 2026-12-17):** `[profile.dev.package.zeno] opt-level = 2` beside the `framebind-render` override, chosen over a dev-only hash rule, a hash set per profile and a patched zeno: an optimised build merges the `sin_cos` of zeno's arc code into `__sincosf_stret`, 1 ulp from `sinf` and `cosf` on some inputs, which moved one byte of the `house` icon's 72 px mask and three S1 List hashes (Poco, light) in release only; now dev and release give the same hashes.
- **Status:** In force.
- **Changed 2026-12-07 ([D-RENDER-24](#d-render-24)):** the scene set is also drawn on Metal, on Apple targets, through `testing::metal`, and compared with `testing::reference::render`.
- **Detail:** stage 0 plan, tasks 2, 6, 7 and 8; design §5.

<a id="d-test-13"></a>
### D-TEST-13: The public test harness is the crate `framebind-test`

- **Date:** 2026-11-24 (the maintainer approved the spec with all eight recommendations of its §11; built in batch H1, task T2 of the grade A plan).
- **Decision:** The harness for app, widget and plugin tests is a crate, `crates/framebind-test` (Rust `framebind_test`), used only as a dev-dependency. `TestApp` owns an `App`, a fake clock and a Latin fixture font; it finds nodes in the accessibility tree by label and role, taps, drags and long-presses in dp, settles with a bound, and checks rule 11 (`assert_steady`, `assert_at_rest`). An opt-in counting allocator (`heap`) gives exact heap counts. `framebind-core` gains `framebind_core::testing::AppCounts` and the public `LONG_PRESS_MS` (a `u32` in ms) and `DOUBLE_TAP_NS`. `unsafe` is allowed in the crate's `heap` module only. `accesskit_consumer` is a normal dependency of the crate, so every tree is checked as the platform adapter takes it. `TestNative` stays at `framebind_core::plugin::TestNative`. The default viewport is the gallery's phone, 1080 by 2400 px at 2.75.
- **Why:** An author's tests need a font, a settle loop, finders, taps and the rule 11 checks, and the framework's own tests copy them (`painter` in 26 files, `tap` in 15). A crate that is only a dev-dependency keeps the font and the test code out of every app, so app size and rule 11 in production do not change, and keeps `unsafe` out of `framebind-core`.
- **Rejected:** `framebind_core::testing::TestApp`, always compiled (a test type with a 35 KB font in core's public surface, and core forbids `unsafe`); the same module behind a cargo feature of core (the workspace checks unify the feature on, so they see a surface the release does not have); the harness inside `examples/widget-pack` or each crate's test module (an outside app cannot reach it); the counts as `#[doc(hidden)]` methods on `App`, or behind a feature (still methods of a public type, rule 93); no counting allocator (step-pinning misses a `format!` in a paint callback); an allocator that counts marked threads (it needs a global lock).
- **Cost:** A sixth crate with a public-API list, a reference page and `missing_docs`; a third copy of the font (the widget-pack's copy stays until its last test moves); `unsafe` in one more crate (rule 9); the `src/` unit tests of `framebind-core`, `framebind-text`, `framebind-layout` and `framebind-render` cannot use it, because a crate's unit tests are a second build of that crate; the harness follows every rename; `AppCounts` and the six `App` diagnostics exist side by side until batch H3 removes the methods (a breaking change).
- **Status:** In force. Built on 2026-11-24 with one test in the widget-pack; the other tests move to it when each file is next changed (the scope rule of the plan). Departures from the spec are in the plan's execution note of that day. The maintainer approved the departure `TestApp::with_native` (2026-11-24), and the crate's licence `(MIT OR Apache-2.0) AND OFL-1.1` for its OFL 1.1 fixture font. The six `App` count methods were made `pub(crate)` the same day ([D-API-18](#d-api-18)). Since 2026-12-04 `framebind-widgets` takes the crate as a dev-dependency, with the counting allocator as the global allocator of its test binary (`src/tests.rs`), for the island dialog's heap pins (`src/tests/island_heap.rs`, [D-VIEW-13](#d-view-13)): the maintainer approved that build-file change and the dependency on 2026-12-04 (rules 3 and 4).
- **Detail:** the spec; [`reference/framebind-test.md`](reference/framebind-test.md); [`guides/testing.md`](guides/testing.md).

<a id="d-test-14"></a>
### D-TEST-14: The desktop twins, their measures, and the test machines

- **Date:** 2026-12-12 (the maintainer, answering the host spec's questions 33 to 41 and 46; [D-DESKTOP-05](#d-desktop-05) chose the twins' toolkits).
- **Decision:**
  - **Twins.** The GTK 4 twin with libadwaita is written in Rust (`gtk4-rs`, `libadwaita-rs`, in its own workspace, never a framework dependency). The WinUI 3 twin is in C#. Both start with the gallery's Home, List, Fields and Text pages.
  - **Measures.** Each slice's rule 17 measure (the spec's §21.3) runs on the physical Windows and Linux PCs once they exist. A virtual machine's GPU and energy numbers do not count.
  - **Linux checks.** They run in a Podman container (Mesa's `lavapipe`, weston, Xvfb) and in a UTM Linux virtual machine with GNOME, KDE Plasma, Orca, IBus, and Fcitx 5 with a Japanese input method.
  - **Accessibility.** Tree readers over AT-SPI and UI Automation write `ax-dump`'s line format for `scripts/ax-compare.ts`.
  - **Tools.** Each measurement and twin tool (the .NET SDK and Windows App SDK, PresentMon, an input injector, packaging tools) is asked for when its slice starts (rule 3). No cross-linking tool for now.
- **Why:** The maintainer's answers. Real hardware for numbers, free tools where they serve, and automatic accessibility comparison as on the Mac.
- **Rejected:** Measuring in virtual machines. Docker Desktop. Parallels for Linux. Accessibility checked by ear only. Approving the tools in bulk.
- **Cost:** No desktop number exists until physical PCs are measured. Two twin apps in two more languages. Two new reader tools in `benchmarks/`.
- **Status:** Decided. The plan's T1, T2, M1, RD1 and RD2 carry it. Changed 2026-12-22 (the maintainer): the Linux checks run on Linux machines, in place of the Podman container on a Mac; the container scripts stay ([the testing guide](guides/testing.md), section 18). Blaze was tried in place of forge and not taken: its last x86_64 Linux release that runs (v0.20261105.4) rejects code in `framebind-render` that rustc accepts.

<a id="d-test-15"></a>
### D-TEST-15: Where the desktop tests ran before this repository was public

Not in the public record: it does not concern the framework.

## Process

<a id="d-proc-01"></a>
### D-PROC-01: Who commits in the private repository

Not in the public record: a working rule of the private repository. [`../CONTRIBUTING.md`](../CONTRIBUTING.md) says how to contribute here.

<a id="d-proc-02"></a>
### D-PROC-02: Where working plans are kept

Not in the public record: plans and designs are kept in the private repository; this file, the guides and the references are the public record.

<a id="d-proc-03"></a>
### D-PROC-03: Every change is reviewed

- **Date:** Date not recorded (practised from M0, 2026-11-09).
- **Decision:** Each task is reviewed, then the whole milestone; a fix wave follows and a re-review closes it.
- **Why:** A repository rule.
- **Rejected:** Nothing.
- **Cost:** Time per milestone.
- **Status:** In force.
- **Detail:** Every plan's "Execution notes".

<a id="d-proc-04"></a>
### D-PROC-04: Minor findings are fixed, not deferred

- **Date:** Date not recorded.
- **Decision:** Minor review findings are fixed in the current work (promoted into fix rounds) rather than deferred; what is deferred is recorded in the backlog with a milestone, and nothing is dropped without a recorded decision.
- **Why:** Reason not recorded.
- **Rejected:** Silent deferral.
- **Cost:** Longer fix rounds.
- **Status:** In force.
- **Detail:** Plans' execution notes ("promote Minor … into fix round"); the backlog's header.

<a id="d-proc-05"></a>
### D-PROC-05: Ask first before sensitive changes

- **Date:** Date not recorded.
- **Decision:** Ask before touching cryptography, key handling, encrypted formats, or build, CI, release or Gradle configuration.
- **Why:** A repository rule.
- **Rejected:** Nothing.
- **Cost:** None.
- **Status:** In force.
- **Detail:** `AGENTS.md` rule 4.

<a id="d-proc-06"></a>
### D-PROC-06: No new dependency without asking

- **Date:** Date not recorded.
- **Decision:** No new Rust, Gradle or npm dependency, tool or third-party asset without asking first; anything added is pinned exactly and its size cost measured.
- **Why:** A repository rule, and the size budget (spec §4.3).
- **Rejected:** Nothing.
- **Cost:** In-tree code where a crate would be quicker (the codec, the hasher, the font mapping).
- **Status:** In force.
- **Detail:** `AGENTS.md` rule 3; `Cargo.toml` comments.


<a id="d-proc-07"></a>
### D-PROC-07: Limits on file and function length; three clean-up rules

- **Date:** 2026-11-16 (the maintainer).
- **Decision:** A source file holds at most 500 lines and a test file at most 1,000; a function at most 60 lines. Three rules go with it: a function that is too long is split with Extract Function; code that needs the same fix in several places is merged into one function; a name that does not say what it means is renamed. `scripts/check-size.sh` enforces the file limit; files that were already longer are listed with their length in `scripts/size-baseline.txt` and may only shrink.
- **Why:** The maintainer asked for a limit on file length and named the three rules. On that day 53 of the framework's code files were over the limit (78,816 lines in them; the longest 4,705), and 118 Rust functions were over 60 lines (the longest 429).
- **Rejected:** A limit without a check (it would not hold); splitting every long file at once inside feature work (unreviewable next to uncommitted features).
- **Cost:** The numbers 3,500 and 3,000 (since 2026-11-18; first 500 and 1,000) and 60 are each one line to change; the 60 is the project's choice. Existing code needs its own clean-up pass, largest files first; until then the list of older files stands.
- **Status:** In force for new and changed code; the clean-up pass is planned.
- **Changed 2026-11-18 (the maintainer):** a file holds at most 3,500 lines, new or old, source or test, with 3,000 as the size to aim for, and a test module is always a file of its own, never inline. The 500 and 1,000 above no longer apply; the function limit of 60 stands. The maintainer first set 2,500 with 1,500 to aim for, then 3,500 with 3,000 after comparing with Flutter and React (no file limit) and the Rust compiler (`tidy` enforces 3,000). The 500 limit had led to a plan to cut `framebind-android/src/host.rs` into about twelve files; with its tests in their own files it is 1,238 lines and stays whole.
- **Changed 2026-11-22 (the maintainer):** the function limit is 100 lines for new and changed non-test code, and existing functions are not split for length alone ([D-PROC-09](#d-proc-09)); a source file aims at 1,500 lines ([D-PROC-10](#d-proc-10)).
- **Detail:** `AGENTS.md` rules 18 to 21; `scripts/check-size.sh`.


<a id="d-proc-08"></a>
### D-PROC-08: The pinned toolchain and the minimum Rust version

- **Date:** 2026-11-19 (the maintainer).
- **Decision:** `rust-toolchain.toml` pins Rust 1.100.0 (released 2026-11-12) and `rust-version` in the root `Cargo.toml` is `1.100`. It was 1.99.0 and `1.99`.
- **Why:** The maintainer's instruction. The move also brings 1.99.1's fix for a miscompiled FFI `bool` return value on x86_64, the processor type of the emulator builds, where the JNI layer returns `jboolean`s.
- **Rejected:** Nothing.
- **Cost:** The minimum supported Rust version for an app on the framework is now 1.100 (a minor version once released, as the roadmap's MSRV line says). One change in the code: Cargo 1.100's new `cargo::missing_lints_inheritance` warning on the vendored `accesskit_android`, answered with an empty `[lints]` table in its `Cargo.toml` (listed in its `PATCHES.md`). No `Cargo.lock` changed. Cargo's error wording for a stale lock, a crate missing from the local registry, a locked crate not downloaded and a git source offline is the same as 1.99.0's, so the Gradle plugin's matching holds.
- **Changed 2026-12-14 (the maintainer):** the workspace pins Rust 1.100.1, the version forge's prebuilt plugin is built for (D-PROC-18, recorded by task 7 of the forge plan); the SDK tool's pin and the `framebind create` template follow it (the plan's question Q7). `rust-version` stays `1.100`. No `Cargo.lock` changed. Cargo 1.100.1's wording for a stale lock, a crate missing from the local registry, a locked crate not downloaded and a git source offline is 1.100.0's, so the Gradle plugin's matching holds. `std::time::Instant` on Android still follows `CLOCK_MONOTONIC`: `library/std/src/sys/time/unix.rs` is the same in both.
- **Changed 2026-12-26 (the maintainer):** both workspaces, the SDK tool's pin and the template of `framebind create` name Rust 1.101.0 (released 2026-12-24), and `rust-version` is `1.101`. It is the version forge 0.2.4's plugin is built for ([D-PROC-18](#d-proc-18)). No `Cargo.lock` changed. Checked in 1.101.0: cargo's wording for a stale lock, a missing crate, a locked crate not downloaded and a git source offline; `Instant` on Android on `CLOCK_MONOTONIC`; and `thread_local!` values on Android allocated with `System`, past `ZeroOnFree`.
- **Status:** In force.
- **Detail:** `rust-toolchain.toml`, `Cargo.toml`; [`../CHANGELOG.md`](../CHANGELOG.md).


<a id="d-proc-09"></a>
### D-PROC-09: Functions: at most 100 lines for new and changed non-test code; old functions are not split for length

- **Date:** 2026-11-22 (the maintainer; decision Q-1 of the grade A plan).
- **Decision:** A new or changed non-test function holds at most 100 lines, as `clippy::too_many_lines` counts them; functions aim to do one job. An existing longer function is not split for its length alone; a change that rewrites it brings it under 100. Test functions are not counted. The failing check (`cargo clippy --workspace -- -W clippy::too_many_lines` with the threshold at 100 in `clippy.toml`, and the NDK line with the same lint) joins "Verify a change" with the plan's task C8, once no non-test function over 100 lines remains; the plan's split tasks are reduced to the functions over 100 lines. `#[expect(clippy::too_many_lines, reason = "…")]` only for a state machine named in a decision.
- **Why:** 60 lines is strict for state machines and render walks; a limit of 100 (clippy's own default) holds new code to a size a reader can follow without a campaign over old code.
- **Rejected:** A hard check at 60 for all non-test code (the plan's first recommendation); 60 as the aim with a check at 100 (the audit's proposal).
- **Cost:** Functions between 61 and 100 lines stay as they are. Until task C8 the check is run by hand, and `clippy.toml` holds 60, so clippy lists more functions than the rule forbids.
- **Status:** In force for new and changed code; the failing check is planned (task C8). Changes the function limit of D-PROC-07.
- **2026-11-24:** The failing check is in "Verify a change" (step 4a, host and NDK line, non-test code, `-D` on `clippy::too_many_lines`, `clippy::excessive_nesting` and `clippy::cognitive_complexity`), with the thresholds in `lints/clippy.toml` (read through `CLIPPY_CONF_DIR=lints`, so the root has no `clippy.toml`: `clippy::excessive_nesting` is on by default and only a threshold of 0 holds it off). No non-test function in the framework crates is over 100 lines; the vendored `accesskit_android` is left out with `--exclude` and `--no-deps` (task C8, batch Z1).
- **Detail:** `AGENTS.md` rule 19; the grade A plan, Q-1, criterion Style-1, tasks C3 to C8.

<a id="d-proc-10"></a>
### D-PROC-10: Files: 3,500 lines stays the limit; a source file aims at 1,500

- **Date:** 2026-11-22 (the maintainer, accepting decision Q-2 of the grade A plan).
- **Decision:** A file holds at most 3,500 lines, as before. A source file aims at 1,500 lines, judged in review against one subject per file; a test file aims at 3,000, as before. `scripts/check-size.sh` gains a count of the source files over 1,500 that does not fail (task R4 of the plan, which edits the same script).
- **Why:** The 3,500 limit constrains almost nothing (the largest source file is `app.rs`, 2,951 lines on 2026-11-22); what hurts readers is subjects per file (code-quality audit §5).
- **Rejected:** A hard limit of 1,500 for source files.
- **Cost:** The aim is a review matter until the count is in the script.
- **Status:** In force; the count in `check-size.sh` is planned.
- **Detail:** `AGENTS.md` rule 18; D-PROC-07.

<a id="d-proc-11"></a>
### D-PROC-11: The wording rule stays and gets a check; every doc is brought up to date before the split

- **Date:** 2026-11-22 (the maintainer, decision Q-3 of the grade A plan).
- **Decision:** Guideline 63 (no "will", "yet", "soon" or "should" for facts, no em dashes, no marketing words) stays for comments and docs. Task R3 of the plan writes `scripts/check-wording.sh` with an allow file for words that are not statements of fact; it enters "Verify a change" after task C9 makes the tree pass. The docs are published with the code, so every doc (`docs/`, the README files, `CHANGELOG.md`, the guides and references) is checked against the code and brought up to date before the move to the separate repository (task D3 of the plan, before roadmap item R-OSS-2).
- **Why:** The rule is how the maintainer asks for wording; a check ends the drift the audit counted (132 raw hits). The docs go public with the repository.
- **Rejected:** Dropping the word list and the em-dash ban (code-quality audit §5).
- **Cost:** An allow file to keep; a docs pass before the split.
- **Changed 2026-11-23:** Working plans and designs stay internal; every other doc is published.
- **Status:** In force; the check and the docs pass are planned.
- **Detail:** `AGENTS.md` guideline 63; the grade A plan, tasks R3, C9, D3.

<a id="d-proc-12"></a>
### D-PROC-12: Comments carry no review rounds or review ids

- **Date:** 2026-11-22 (the maintainer, accepting decision Q-4 of the grade A plan).
- **Decision:** A comment names no review round, review id or plan task; a decision id appears only where it explains the choice. Task R3's script checks it; task C9 removes the existing ones.
- **Why:** Process history in code reads as noise to an outside reader; 52 "Fix round N" lines and 15 review ids were in comments on 2026-11-22.
- **Rejected:** Leaving it to review alone.
- **Cost:** One comment pass per crate (task C9).
- **Status:** In force for new and changed comments.
- **Detail:** `AGENTS.md` guideline 62.

<a id="d-proc-13"></a>
### D-PROC-13: Milestone status lives in `status.md`, not in `AGENTS.md`

- **Date:** 2026-11-22 (the maintainer, accepting decision Q-5 of the grade A plan).
- **Decision:** `AGENTS.md` holds the map, the commands and the rules, and points to [`status.md`](status.md) for what is built, in progress and next. Its milestone sentence (the old line 11) and the other status phrases in the map, the commands and the traps moved out or were dropped.
- **Why:** Status goes stale within days, in the file every contributor reads first.
- **Rejected:** Keeping a short status line in `AGENTS.md`.
- **Cost:** None.
- **Status:** In force.
- **Detail:** `AGENTS.md` "What this is"; `status.md`, "Milestone 2.5".

<a id="d-proc-14"></a>
### D-PROC-14: Guideline 40 names the host-facing enums; every other public enum is `#[non_exhaustive]`

- **Date:** 2026-11-22 (the maintainer, accepting decision Q-6 of the grade A plan).
- **Decision:** The exhaustive host-facing enums are exactly eight: the seven of [D-API-02](#d-api-02), `PlatformRequest`, `ImeEdit`, `InputKind`, `EnterAction`, `Capitalize`, `MenuAction` and `AccessibilityChange`, and `FlingAxis`. Every other public enum of the framework crates is `#[non_exhaustive]`; task P1 of the plan changes the exhaustive ones it finds (`SwipeEdge`, `Axis`, `ScrollStep` on 2026-11-22), with a `CHANGELOG.md` entry.
  - **2026-11-24 (the maintainer):** `FlingAxis` stays exhaustive: it travels in `PlatformRequest::FlingStart`, a host-facing message, so a host fails to compile on a new axis.
- **Why:** The guideline did not say which enums count as host-facing, and app-facing enums were exhaustive (code-quality audit M-5).
- **Rejected:** Deciding each enum in review.
- **Cost:** A breaking change for any outside `match` without a wildcard arm on those enums, before 0.1.0.
- **Status:** In force. Task P1 applied it on 2026-11-24: of the 47 public enums of the five framework crates, 8 are host-facing (the seven of D-API-02 and `FlingAxis`), 5 are errors and 34 are other, and eleven enums that were exhaustive are now `#[non_exhaustive]`: `Axis`, `PanPhase`, `ScrollStep`, `ImeText` (`framebind-core`), `AtlasKey`, `AtlasUpload`, `Motion` (`framebind-text`), `Kind`, `Atlas`, `TextureUpload` (`framebind-render`) and `SwipeEdge` (`framebind-widgets`), with a `CHANGELOG.md` entry. The decision covers the five framework crates only: `framebind-android`'s `ZeroOnFreeChoice`, which an app names, stays exhaustive under [D-SEC-09](#d-sec-09).
- **Detail:** `AGENTS.md` guideline 40; D-API-02, D-API-13; the table in [`architecture.md`](architecture.md) §14, "Public enums".

<a id="d-oss-16"></a>
### D-OSS-16: The parts for developers ship as one SDK

- **Date:** 2026-11-23
- **Decision:** The first public release carries the Framebind SDK as one product: the framework crates, the Android host artifact, the Gradle plugin, the command-line tool, the templates and samples, and the docs, at one version number, with one install step and a setup check (`framebind doctor`). Roadmap item R-PKG-10 defines it.
- **Why:** The roadmap planned the parts one by one (R-PKG-1, R-PKG-3, R-PKG-6, R-OSS-7) and no item said that they ship together. A developer installs a kit, not ten parts at hand-picked versions.
- **Rejected:** Leaving the parts separate and documenting the versions that fit together: every developer then repeats the team's setup by hand. A bundled download that carries its own Rust toolchain and NDK: large to host and to keep patched; the tool installs the pinned versions from their own hosts.
- **Cost:** An install step and an upgrade path to build and keep working; the lockstep version (R-PKG-6) binds every part to one release date.
- **Status:** Planned, with the first public release.

<a id="d-oss-17"></a>
### D-OSS-17: 0.1.0 is released on its own, before Android v1, on all three registries, after the font-crate move

- **Date:** 2026-12-11 (the maintainer).
- **Decision:** (1) "Release on its own": the first public release, 0.1.0 (Android only), is published once its release steps are done, before the first-party app's Android v1. (2) "Everything published": the framework crates on crates.io, the Kotlin host (Gradle module `:host`, package `dev.framebind.host`) on Maven Central, and the Gradle plugin `dev.framebind.app` (`android/build-logic`) on the Gradle Plugin Portal. (3) "Before 0.1.0": the font-crate move from `rustybuzz` and `ttf-parser` to `harfrust` and `skrifa` (roadmap R-OSS-4) lands before the release.
- **Why:** Reason not recorded.
- **Rejected:** The release right after Android v1 ([D-OSS-09](#d-oss-09)).
- **Cost:** The framework is published before the first-party app proves it end to end; a change the app needs after 0.1.0 is a 0.x minor version with a changelog entry (D-API-12). Two more registries, each with its own account, signing and rules, and each permanent once published. Affects D-OSS-01 ("after Android v1") and D-OSS-02 ("no release until the first-party app fully works"), whose lines are not changed by this entry.
- **Status:** Planned. Replaces D-OSS-09's timing. Part (1), "Android only", amended on 2026-12-14 by [D-OSS-20](#d-oss-20): 0.1.0 ships Android, iOS and a native AppKit Mac app; and on 2026-12-19 by [D-OSS-21](#d-oss-21): Linux and Windows too.
- **Detail:** `2026-12-11-first-public-release`; [`roadmap.md`](roadmap.md) phase 4; the font move's spec, `2026-12-11-font-crates-move` (being written on 2026-12-11).

<a id="d-oss-18"></a>
### D-OSS-18: The release's open questions answered: the adapter fork published, the SDK in 0.1.0

- **Date:** 2026-12-11 (the maintainer, answering section 7 of `2026-12-11-first-public-release`).
- **Decision:** (1) The name is Framebind. (2) The patched accessibility adapter is published as its own crate, `framebind-accesskit-android`, with pull requests opened upstream; the fork is yanked once upstream releases the patches. (3) Approved under rules 3 and 4: the crates' publish metadata and licence files; the Gradle publishing setup (`maven-publish` and `signing` for `:host`, `com.gradle.plugin-publish` for the Gradle plugin, the signing key never in the repository); an upload route to Maven Central (JReleaser or a script on the Central Portal API) and `gpg`; GitHub Actions CI in the public repository only. (4) The SDK ships in 0.1.0: [D-OSS-16](#d-oss-16) stands, and the plan's question 4 (the CLI and the SDK after 0.1.0) is answered no. (5) Every other recommendation of the plan's section 7 is accepted: D-OSS-01 and D-OSS-02 marked replaced by D-OSS-17 in the next docs pass; the React Native comparison (R-DX-9) after 0.1.0; a fresh history for the public repository; the docs public except working plans and designs; the published set `framebind-render`, `-layout`, `-text`, `-core`, `-widgets`, `-test`, `-look-glass`, `-host`, `-android` and the adapter fork, and since 2026-12-20 `framebind-desktop`, `framebind-linux` and `framebind-windows` ([D-OSS-22](#d-oss-22)); the full M+ 1p font with its OFL as one test fixture; the plugin keeps AGP as `implementation`.
- **Why:** The maintainer wants the release fast ([D-OSS-17](#d-oss-17)); the SDK is what a developer installs, as D-OSS-16 says.
- **Rejected:** Waiting for upstream accesskit releases; the SDK and CLI in a later 0.x version.
- **Cost:** crates.io names cannot be renamed or freed. The adapter fork is ours to maintain until upstream releases the patches. The SDK (the `framebind` command-line tool, templates and the setup check) is on the release's critical path beside the font move.
- **Status:** Answered. 2026-12-22, the published set is 19 crates: `framebind-render`, `-layout`, `-text`, `-core`, `-widgets`, `-test`, `-look-glass`, `-host` and `-android` (item 5 here); `framebind-desktop`, `-linux` and `-windows` ([D-OSS-22](#d-oss-22)); `framebind-cli` ([D-OSS-19](#d-oss-19)); `framebind-apple` ([D-OSS-20](#d-oss-20), task AR17); `framebind-motion` (task E10); `framebind-plugin-https` ([D-PLUGIN-18](#d-plugin-18)), `framebind-plugin-https-apple` (the Apple HTTPS tasks), `framebind-plugin-connectivity` and `framebind-plugin-file-picker` (the platform essentials). The adapter fork of item 2 comes on top of these. 2026-12-23, item 2 is built and the published set is 20 crates: `framebind-accesskit-android` 0.1.0 (`vendor/accesskit_android`, library name `accesskit_android`), under `(MIT OR Apache-2.0) AND BSD-3-Clause`; `framebind-android` depends on it by path and version, and no workspace has a patch entry. Nothing is published. AccessKit takes no pull requests from outside contributors (its `CONTRIBUTING.md`, read 2026-12-23), so the upstream texts are prepared as issues with a planned change; none is sent. The yank of item 2 stands (the maintainer, 2026-12-23), in this order: upstream releases the patches; a patch release of every `framebind-android` minor version in use depends on upstream's crate; then the fork is yanked. Yanked before that, a new project could not resolve `framebind-android`. 2026-12-26, the published set is 26 crates: `framebind-portal` and the plugins' halves `framebind-plugin-https-desktop`, `framebind-plugin-connectivity-apple`, `framebind-plugin-connectivity-desktop`, `framebind-plugin-file-picker-apple` and `framebind-plugin-file-picker-desktop` joined it; the Live Updates and demo halves are not published, as their Rust halves are not. 2026-12-27, the published set is 27 crates: `framebind-settings` joined it. 2026-12-27, the Gradle plugin and its marker also go to Maven Central (the maintainer), beside the Plugin Portal, whose review of a first version takes days: `dev.framebind:framebind-gradle-plugin` and `dev.framebind.app:dev.framebind.app.gradle.plugin`, at the same version and signed on the same route as `:host`.

<a id="d-oss-19"></a>
### D-OSS-19: The SDK in 0.1.0 installs with cargo on macOS, Linux and Windows

- **Date:** 2026-12-11 (the maintainer, answering section 7 of `2026-12-11-framebind-sdk`).
- **Decision:** (1) The SDK's command-line tool is the crate `framebind-cli` (binary `framebind`), installed with `cargo install framebind-cli --version <v> --locked`, and 0.1.0 supports macOS, Linux and Windows. (2) `framebind doctor --fix` installs the Rust toolchain and the Android targets, cargo-ndk and Android SDK packages after one confirmation; it never accepts a licence or installs a JDK or the Android command-line tools. (3) The template carries the Gradle wrapper JAR (`gradle-wrapper.jar`, a third-party file, approved under rule 3), kept byte-equal to `android/gradle/wrapper` by a test. (4) Plugins are added through a properties descriptor and one Kotlin file the tool owns (no TOML library). (5) The published Gradle plugin checks that the app's `framebind-android` version equals its own and fails the build when it differs (in 0.1.0, since a published plugin version cannot change).
- **Why:** [D-OSS-16](#d-oss-16) and [D-OSS-18](#d-oss-18) put the SDK in 0.1.0; the maintainer wants Windows developers from the first release.
- **Rejected:** prebuilt binaries in 0.1.0 (they follow in a 0.1.x); macOS and Linux only; `doctor` that only reports.
- **Cost:** Windows paths in the tool (`cargo.exe`, `gradlew.bat`, the NDK and SDK locations), a `cargo.exe` lookup in the Gradle plugin, and a Windows runner in the public CI, on the release's critical path beside the font move.
- **Status:** Built by 2026-12-27. The Windows commands ran on GitHub's Windows Server 2025 machine on 2026-12-27, not yet on a developer's own PC.

<a id="d-oss-20"></a>
### D-OSS-20: 0.1.0 ships three platforms: Android, iOS and the Mac, the Mac as a native AppKit app

- **Date:** 2026-12-14 (the maintainer).
- **Decision:** The first public release supports Android, iOS (iPhone) and the Mac. The Mac gets a native AppKit host, not Mac Catalyst: Catalyst is not a shipped platform. This amends part (1) of [D-OSS-17](#d-oss-17), where 0.1.0 was Android only; the rest of D-OSS-17 stands (released on its own, everything published, after the font-crate move).
- **Why:** The maintainer wants more than one platform in the first release, and a Mac app that is a Mac app: AppKit's windows, menus and controls behave as Mac users expect, where a Catalyst app keeps iPad habits. The Apple host is the furthest along after Android (the Metal backend, which presents to a `CAMetalLayer`, the Swift shell, touch, text input, accessibility, the Glass look with the Mac's sizes in its `Compact` density), and the SwiftUI twin already builds as a native Mac app (`twin-mac`) for rule 17.
- **Rejected:** Android only; Android and iOS only, with the Mac later; the Mac as Mac Catalyst; Android, Windows and Linux (the desktop hosts are early); Android, iOS and the desktop hosts together.
- **Cost:** 0.1.0 waits for the Apple release work and for a new host: the AppKit part of the Swift shell (`apple/FramebindHost/Sources/FramebindHost/macOS/`, reserved and not created: the window and its Metal layer, mouse, trackpad and scroll, keyboard and text input, accessibility through AccessKit's macOS adapter, the menu bar, resizing and full screen, the display link), its Rust side in `framebind-apple`, a Mac route in `scripts/build-apple.sh`, iOS and Mac in the SDK, signing and notarization, and rule 17's measures on an iPhone and on the Mac. Windows and Linux stay after 0.1.0 ([D-DESKTOP-04](#d-desktop-04)).
- **Status:** Decided. Planned on 2026-12-14: the spec and the plan, the maintainer's answers to their questions in each (questions 1 to 7 and 9 as recommended; question 8: the TestFlight upload and the Mac app's notarisation are untested in 0.1.0). To be built before 0.1.0. 2026-12-15: two widget sets reach the Mac: Framebind's own, which the AppKit host ships with the gallery, and gpui-kit's, through `framebind-gpui` after 0.1.0; whether 0.1.0 still ships the AppKit host is decided after the desktop spike. 2026-12-19: amended by [D-OSS-21](#d-oss-21): 0.1.0 ships five platforms, the AppKit host among them.

<a id="d-oss-21"></a>
### D-OSS-21: 0.1.0 ships five platforms: Android, iOS, the Mac, Linux on Wayland, and Windows

- **Date:** 2026-12-19 (the maintainer).
- **Decision:** The first public release supports Android, iOS, the Mac (the native AppKit host of [D-OSS-20](#d-oss-20)), Linux and Windows.
  - **Linux:** Wayland only. X11 (tasks L5a and L5b of the host plan) follows in a 0.1.x release.
  - **Windows:** both renderers, Direct3D 11 (task W1a) and Vulkan (task W5), are built now and tested on GitHub's Windows machine with its software drivers. 0.1.0 ships even if no real graphics card has run them.
  - **The host tasks in 0.1.0:** Linux L3a, L3b, L3c, L4a, L4b, L4c and L6; Windows W1a, W1b part 2, W2, W3, W4a, W4b, W5 and W6.
  - **The SDK** gains Linux and Windows: `create`, `doctor`, `build` and `run` for both, planned in `2026-12-20-framebind-sdk-desktop` ([D-OSS-22](#d-oss-22)).
  - **The desktop widgets** of [D-SCOPE-31](#d-scope-31) are not a gate: 0.1.0 ships those that are done, and the release notes name the rest.
- **Why:** The maintainer wants every platform in the first release.
- **Rejected:** Android, iOS and the Mac only (D-OSS-20); X11 in 0.1.0; waiting for a test on a real graphics card before the Windows renderers are built; holding 0.1.0 for every desktop widget.
- **Cost:**
  - 0.1.0 waits for 16 host tasks (7 on Linux, 8 on Windows, and H3 on both, added by [D-OSS-22](#d-oss-22)), the SDK's desktop parts, and the release work for two more platforms: release notes, and their test runs on GitHub's machines.
  - Windows ships untested on real graphics hardware. A driver difference then shows up only in users' hands, and its fix needs a 0.1.x release.
  - L3b's D-Bus client needs a dependency the maintainer has not approved (about 86 crates were counted, rule 3).
  - Linux desktops that run X11 only do not run 0.1.0 apps.
- **Status:** Decided; amends [D-OSS-20](#d-oss-20) (three platforms) and [D-DESKTOP-04](#d-desktop-04) (beside the release becomes inside it). The host tasks are planned in `2026-12-11-windows-linux-hosts`.

<a id="d-oss-22"></a>
### D-OSS-22: The SDK's desktop parts: three crates published, five platforms by default, a self-contained Windows exe, folder and archive, a title and app id

- **Date:** 2026-12-20 (the maintainer, answering the five questions of `2026-12-20-framebind-sdk-desktop`).
- **Decision:** (1) `framebind-desktop`, `framebind-linux` and `framebind-windows` join [D-OSS-18](#d-oss-18)'s published set, after `framebind-host`; `framebind-gallery-desktop` stays unpublished. (2) `framebind create` writes all five platforms by default. (3) A Windows app is built with the static C runtime, `/DEPENDENTLOADFLAG:0x800` and a resource file the tool writes itself (icon, version, a manifest with per-monitor v2 DPI, `longPathAware`, `supportedOS` and `asInvoker`), with no new crate and no `rc.exe`. (4) A release build writes a folder holding the binary alone and a `.tar.gz` or `.zip` of it made with the system's `tar`. (5) `framebind-desktop.properties` carries `desktop.title` and `desktop.id`; the Linux host sets the Wayland title and app id from them and the Windows host the window title (host task H3).
- **Why:** An app made by `create` must build from the registries (1); one project builds on every machine (2); the exe starts on a clean Windows and loads no DLL planted beside it (3); a developer hands one file to a tester (4); a desktop app shows its own name (5).
- **Rejected:** No desktop crates on crates.io (git dependencies in every app); the three phone platforms by default; Rust's default dynamic C runtime and no resource; `rc.exe` or a resource crate; a folder alone; Flatpak and MSIX in 0.1.0; the executable's name as title and app id (the plan's recommendation for question 5).
- **Cost:** Three more crates published and kept at one version. Every new app carries all five halves. A `.res` writer and a PE reader in the tool; the load flag and `link.exe`'s acceptance of the `.res` are proved on GitHub's Windows machine only. A 16th host task on 0.1.0's path (H3). The title is ASCII in 0.1.0.
- **Status:** Decided; amends [D-OSS-18](#d-oss-18) (the published set) and [D-OSS-21](#d-oss-21) (16 host tasks). Built on 2026-12-26 and 2026-12-27; the Windows commands ran on GitHub's Windows Server 2025 machine on 2026-12-27, not yet on a developer's own PC.

<a id="d-proc-16"></a>
### D-PROC-16: Nesting, arguments and complexity are limited, ahead of line count

- **Date:** 2026-11-23
- **Decision:** Rule 96 of `AGENTS.md`: a new or changed non-test function nests at most 4 levels, takes at most 7 arguments and stays at or under clippy's `cognitive_complexity` threshold of 25. An existing function is not rewritten for this alone. Task C8 of the grade A plan adds `clippy::excessive_nesting` (threshold 4) and `clippy::cognitive_complexity` to "Verify a change" with the line check of D-PROC-09.
- **Why:** The maintainer raised the line limit from 60 to 100 (D-PROC-09) and asked for the measures that say more than length. A flat function of 90 lines reads easily; a function of 40 lines with six levels of nesting does not. The audit of 2026-11-22 found `Arena::handle` at nesting depth 10.
- **Rejected:** A line limit alone. Lower thresholds than clippy's defaults for arguments (7) and complexity (25): they are the figures a Rust developer meets elsewhere.
- **Cost:** Two more lints to run; `cognitive_complexity` is in clippy's nursery group and its count can change between clippy versions, so a toolchain update may flag a function that passed before. The number of existing functions over each limit is not counted (task E8 of the plan counts them).
- **Status:** In force for new and changed code; the automatic check is in "Verify a change" since 2026-11-24 (task C8, batch Z1).
- **2026-11-24 (the maintainer):** The nesting threshold in `lints/clippy.toml` is 6, not 4. Clippy's `excessive_nesting` counts an `impl` block, an inline `mod` and the function's body as levels, so rule 96's "4 levels of blocks below its own body" is clippy's 5 for a free function and 6 for a method. One threshold cannot state the rule for both kinds. 6 is exact for a method and lets a free function nest 5 below its body, one level more than rule 96; 5 would let a method nest only 3. The check at 6 passes on the framework crates after batch G15's four splits. The complexity threshold is 25, clippy's default.

<a id="d-proc-15"></a>
### D-PROC-15: A naming guide in `AGENTS.md`; "native" means the platform side

- **Date:** 2026-11-22 (the maintainer: decisions Q-7, Q-8 and Q-11 of the grade A plan).
- **Decision:** `AGENTS.md` rules 79 to 91 are the naming guide: methods (`set_`, `bind_`, `on_`, `try_`, `take_`, the three `with_` forms), abbreviations, widget options (one name and one argument type per option; text a user sees takes `impl Into<TextValue>`; one form per kind of boolean option), types (`Spec` for a bag of parameters, over `Config`), files (no `mod.rs`, no file named for a round), folders, constants (the unit at the end; ns as `i64`, ms as `u32`, never `f32`), units (dp against physical px), tests, twins across languages, and process ids. "Native" means the platform side (Kotlin, Swift) everywhere (Q-7): the Kotlin `NativeBridge` becomes `RustBridge` with its JNI symbols, and `NativePlugin` and `NativeBridgePlugin` are renamed (tasks N4, N5). The `native` prefix of an `external fun` follows the Java term and stays. Folders: the platform-views twin is `benchmarks/android-views` (renamed 2026-11-24), and the gallery's Android module is `android/gallery` (Q-11, task N22). `create_scope` and `create_root_scope` keep their names (Q-8).
- **Changed 2026-11-24:** The Decision line above is as written on 2026-11-22. A bag of parameters is a `Config`, not a `Spec` (the maintainer, 2026-11-24; see D-API-17, and rule 83 in `AGENTS.md`).
- **Changed 2026-12-07:** files, see D-PROC-17 (a module with children is a folder with `mod.rs`).
- **Why:** The audit graded naming C: names that lie about units, "native" meaning opposite things in Rust and Kotlin, one kind of method named two ways (code-quality audit §3).
- **Rejected:** Rust `NativeSide` to `PlatformSide` (it leaves "native" meaning Rust in Kotlin); keeping `NativeBridge` as a JNI habit; `Config` over `Spec` (reversed on 2026-11-24: `Config` everywhere, see D-API-17).
- **Cost:** The renames of part N of the plan, each a breaking change before 0.1.0; the JNI symbol renames change `scripts/build-android.sh`'s symbol check (task N5).
- **Status:** In force for new names; the renames are planned.
- **Detail:** `AGENTS.md` "Naming guide"; [D-API-17](#d-api-17); the grade A plan, part N.

<a id="d-proc-17"></a>
### D-PROC-17: A module with children is a folder with `mod.rs`

- **Date:** 2026-12-07 (the maintainer)
- **Decision:** A module with children (its parts or its tests) is a folder `name/`, with its code in `name/mod.rs`; a module with no children is a file `name.rs`; a file `name.rs` never sits beside a folder `name/` that holds its child modules. It binds every framework crate (`crates/*`, `plugins/*/rust`, `examples/*`, `fuzz/`); `vendor/` stays as delivered. It replaces rule 84's "no new `mod.rs`" of 2026-11-24 and the file part of D-PROC-15. The 167 files `name.rs` that had a folder `name/` at commit `cb464a1b` move to `name/mod.rs`, one pure-move commit per crate. Clippy's `self_named_module_files`, in `[workspace.lints]`, checks it once every crate has moved. A panic in a `mod.rs` file is logged with its folder (D-SEC-16, 2026-12-07).
- **Why:** The maintainer asked why only tests had folders while the main code sat in long flat lists. Rule 18 puts every test module in a file of its own, so every module with tests already has a folder; with the module's code beside that folder as `name.rs`, 95 of the 175 tracked folders below the crates' `src/` hold only their tests (`tests.rs`, with or without `tests/`), and 87 hold `tests.rs` alone. With the code inside the folder, a module and all that belongs to it sit in one place.
- **Rejected:** Keeping `name.rs` beside `name/` (rule 84 as of 2026-11-24): every module with tests shows up twice in a listing, as a file and as a folder, and its code sits outside the folder that holds its tests.
- **Cost:** 167 files move in 10 crates, and 177 tracked files are named `mod.rs` (the 167 and the ten in the crates), so an editor needs the folder name to tell open files apart. Every doc path to a moved file changes; the dated records keep the old paths. Seven lines of two Kotlin tests and one Gradle input line read Rust files by path and change (approved 2026-12-07). The panic line changes for `mod.rs` files. `git log --follow` and `git blame` follow each file across its move commit.
- **Status:** In force; every framework crate moved by 2026-12-08; clippy's `self_named_module_files` in `[workspace.lints]` checks it.
- **Detail:** spec, plan; `AGENTS.md` rules 18 and 84, guideline 60.

---

## Open decisions

Things the documents show as undecided, with where each is discussed.

| Question | Where |
| --- | --- |
| A process-scoped host that survives activity recreation, and whether `density`, `locale` and `layoutDirection` go in `configChanges` | Backlog, "Host lifetime and failure", O-I4 |
| Whether a host poisoned by a UI-thread panic may keep keys | Backlog O-I3 |
| Where a `BlockingChannel` lives across activity recreation (the channel from core threads to the UI thread is decided: [D-PLUGIN-13](#d-plugin-13)) | Backlog O-I7, P1-D1 |
| The frame-rate hint's hysteresis and how mixed rates combine | Roadmap item 11 |
| Embedded native views: above or below the surface with a hole, or rendered into a texture | Roadmap item 4 |
| Which Rust image decoders, if any, after the decoder experiment (the platform's decoders are the default, D-RENDER-11) | [`roadmap.md`](roadmap.md) R-CORE-12 |
| A window-level overlay layer for dialogs, snackbars and menus, and the `show_snackbar` API | Backlog, milestone 2.5, "UI framework" |
| A numeric range on `Semantics` and a meter role | Backlog, "From P2" |
| Passing the system's "remove animations" setting; feeding thermal status and refresh rate into power saving | Backlog, "From P2" and milestone 2.5 |
| Golden screenshots (2d-2) and open-source preparation (2d-4): no plans (their order is in [`roadmap.md`](roadmap.md) R-DX-2 and phase 4) | Spec §9; `status.md` |
| Whether a text input's label and placeholder read twice on desktop screen readers | Backlog, "After Android v1" |
| When 1.0 happens (one version from 0.1.0 is decided, D-API-12) | [`roadmap.md`](roadmap.md) §8 question 17 |
| The design of hot reload, after the feasibility spike (D-SCOPE-15) | [`roadmap.md`](roadmap.md) R-DX-4 |

The merged list of the questions the planning documents of 2026-11-15 raised (15, from the roadmap, the parity triage and the completion check) is in [`roadmap.md`](roadmap.md) §8. The maintainer selected Framebind on 2026-11-15 (D-OSS-10), made it the name on 2026-11-16 (D-OSS-11 to D-OSS-14), and answered thirteen on 2026-11-16 (D-SCOPE-15 to D-SCOPE-20, D-RENDER-11, D-TEXT-08, D-LAYOUT-04, D-PLUGIN-09, D-PLUGIN-10, D-API-12, D-OSS-09, D-TEST-08). When 1.0 happens stays open. The table above keeps the older ones. The iOS host spec's eight decisions for the maintainer are all made (D-IOS-07 to D-IOS-15), and the way iOS code is verified is decided too (D-IOS-14). No iOS question is open: every item left in the table above is about Android, apps, the framework in general, desktop, CI or the open-source release. Whether the core refuses taps on a disabled element was answered on 2026-11-17: no, each widget handles it, with the `BuildCx::enabled_while` opt-in ([D-A11Y-07](#d-a11y-07), its update). Per-plugin executors and how cancels reach a busy plugin were decided on 2026-11-17: a pool per background plugin, sized by `Plugin.concurrency`, and one control thread ([D-PLUGIN-11](#d-plugin-11)). How a value from another thread reaches the UI thread was decided on 2026-11-17 and built on 2026-11-18: `ui_channel` and `spawn`, woken through the plugin queue ([D-PLUGIN-13](#d-plugin-13)). When the OpenGL backend comes was answered on 2026-11-19: it has no date and is looked at again only when a device or user shows Vulkan missing or broken ([D-RENDER-05](#d-render-05)).

<a id="d-proc-18"></a>
### D-PROC-18: Our own arm64 builds compile with forge, not LLVM

- **Date:** 2026-12-12 (the maintainer; <https://github.com/0xtlt/forge>). Written down here on 2026-12-26; the scripts and the spec named it before.
- **Decision:** The gallery's libraries for `aarch64-linux-android`, `aarch64-apple-ios`, `-ios-sim`, `-ios-macabi` and `aarch64-apple-darwin`, and the first-party app's for `aarch64-linux-android` (since 2026-12-16), are compiled by [forge](https://github.com/0xtlt/forge)'s plugin, loaded by a rustc wrapper from the install in `~/.forge` and checked against the hashes in `scripts/forge/pin.txt` before each build. There is no LLVM fallback, and LTO is off in those builds. LLVM stays for `x86_64-linux-android`, `x86_64-apple-ios`, the host, Linux and Windows, `fuzz/`, build scripts and proc-macros, and for the builds of app developers: the template of `framebind create` does not use forge. The toolchain is the Rust version the pinned plugin was built for ([D-PROC-08](#d-proc-08)).
- **Why:** The maintainer's choice.
- **Rejected:** forge as the SDK's default; the `forge` command for the shipped libraries (it does not drive `cargo ndk`); a global `RUSTC_BOOTSTRAP` (it changes what build scripts enable); a fallback for single crates (a shipped library is all forge, or the build stops).
- **Cost:** No optimisation across crates in those builds; a new trusted component, a young compiler; a run of the tests on forge-built code for each new version (`scripts/forge-test-host.sh`).
- **Versions:** 0.2.0, 0.2.1 from 2026-12-15, 0.2.2 from 2026-12-16, 0.2.3 from 2026-12-18, **0.2.4 from 2026-12-26**. By its release notes 0.2.3 gave wrong results when a program read and wrote overlapping `Cell`s, and 0.2.4 corrects it. A search of our crates found no code that views one `Cell` through another; the dependencies were not searched.
- **Status:** In force.
- **Detail:** the spec and the plan; `scripts/forge/`, `scripts/forge-rustc.sh`, `scripts/forge-pin.sh`, `scripts/forge-units.sh`.

<a id="d-proc-19"></a>
### D-PROC-19: Published crates accept newer patches of their dependencies; three stay exact

- **Date:** 2026-12-25 (the maintainer).
- **Decision:** A dependency in the workspace's `Cargo.toml` is written `"1.2.3"`, which takes any newer version that Cargo counts as compatible. `Cargo.lock` still fixes what we build and test. Exact versions (`"=1.2.3"`) stay for `harfrust` and `read-fonts`, whose code the checks against hostile fonts were made for ([D-TEXT-11](#d-text-11), [D-TEXT-12](#d-text-12)), for `naga`, which writes the shaders while an app builds, and for `accesskit_windows`, whose 0.35.3 asks for a newer `accesskit_consumer` than every host's ([D-DESKTOP-09](#d-desktop-09)). Framebind's own crates depend on each other with exact versions, since they are released together (D-API-12). A test in `framebind-cli` (`tests/pins.rs`) holds both lists.
- **Why:** Cargo allows one version of a crate in each compatible range. With `zeroize = "=1.9.1"` in our crates, an app that also uses a crate which needs `zeroize` 1.9.2 could not be built at all, and a security fix in a dependency would wait for a release of ours.
- **Rejected:** Exact pins everywhere, as [D-PROC-06](#d-proc-06) had it for what is added; no versions checked at all.
- **Cost:** An app can build with a patch version we never tested. The `objc2` crates are among them, which [D-IOS-08](#d-ios-08) had pinned exactly for "upgrades by choice"; the lock file still gives us that choice for our own builds.
- **Status:** In force. Changes the pinning half of D-PROC-06; a new dependency still needs the maintainer's word. Exact since then too, each with its reason in `Cargo.toml`: `blocking`, and the picture packages `zune-jpeg` and `image-webp` ([D-RENDER-30](#d-render-30)).

<a id="d-api-24"></a>
### D-API-24: Framebind's own lab is a Cargo feature, off by default

- **Date:** 2026-12-26 (approved by the maintainer).
- **Decision:** What only our galleries and measures use is behind one Cargo feature named `lab`, off by default, in `framebind-render`, `framebind-core`, `framebind-host`, `framebind-android`, `framebind-apple`, `framebind-linux`, `framebind-windows` and `framebind-desktop`. The galleries turn it on; the unit tests have it always.
  - **Behind it:** the lab property and its channels (`debug.framebind.renderer`, `--lab`, `FRAMEBIND_RENDERER`), `LabScreen` and `AppConfig::with_lab_root`; `RendererConfig`'s `with_lab_override`, `with_replay_passes`, `with_identity_check`, `with_retention_check`, `with_depth` and `with_incremental_present`; `RendererStage::PartialRedraw` and `PictureSrgbTexture`; `FrameReport::replay_median_ns` and `damage_pixels`; and all code behind them, the lab's log lines among it.
  - **In every build:** `RendererConfig::with_frame_report`, `FrameReport` with its `FrameCost`, `Env::frame_stats` and `Env::frame_report`, and the `frames=` and `report` lines. The guide "Reading the renderer's numbers" gives them to app developers, who measure their own app with them. The report line keeps the two lab keys, which read `--`.
  - **The override stays.** In a build with the feature an app still has to call `with_lab_override(true)` before anything of the lab is read or drawn.
  - **Apple.** `framebind_host_create_lab` and `framebind_host_lab_tick` are exported with the feature only. The Swift shell calls them under the compilation condition `FRAMEBIND_LAB`, which `scripts/build-apple.sh` sets for the gallery. With the condition and no feature the app does not link.
- **Why:** Security: a switch that is not in the app cannot be turned on by anyone. Efficiency: every app carried this code. Measured on 2026-12-26 with an app of one text and one button (arm64, stripped, linked with LLVM's linker and no NDK): 4,088,472 bytes without the feature and 4,223,928 with it, so 135 KB less, 78 KB of it code and 52 KB read-only data, the shaders of the second colour form among it. It breaks the API, so it comes before 0.1.0.
- **Rejected:** `cfg(framebind_lab)`, as for the HTTPS half's extra certificate ([D-PLUGIN-21](#d-plugin-21)): that rule is for a switch that weakens an app by being there. This feature only adds functions, and none of them does anything until the app's own config allows the override, so another crate that turns it on changes nothing in an app. The frame report behind the feature too: an app developer needs it.
- **Cost:** Two builds of the renderer and the hosts to keep right. A workspace build has the feature on, so the default build is checked crate by crate ("Verify a change", step 2a).
- **Status:** In force, with 0.1.0.

<a id="d-api-25"></a>
### D-API-25: Where the public API departs from the Rust API Guidelines on purpose

- **Date:** 2026-12-27 (from the pass over the 26 published crates before 0.1.0, R-PKG-6; decided in the release work; the maintainer can change it before 0.1.0).
- **Decision:** The published crates follow the [checklist of the Rust API Guidelines](https://rust-lang.github.io/api-guidelines/checklist.html). Each departure that stays is named here or in an entry of its own: field bags ([D-API-01](#d-api-01)), exhaustive enums ([D-API-02](#d-api-02)), constructors that take every size by position ([D-API-03](#d-api-03)), `Signal::get_untracked` and the `take_` methods (`AGENTS.md` rule 80), `TypeStyle::text_style` ([D-API-05](#d-api-05)) and types of `accesskit`, `ash` and `zeroize` in signatures ([D-API-23](#d-api-23)). The others:
  - **C-SERDE:** no type implements Serde's traits. It would be a dependency of every app, and a value that can be serialised by one line is one that can be stored or sent by mistake.
  - **C-DEBUG:** a type that holds an app's text or closures prints its name alone, or lengths (rule 7). Types outside the version promise (`framebind-host`, most of `framebind-render` and `framebind-text`) may have no `Debug`; `Scene`'s glyphs must not have one that tells the letter.
  - **C-COMMON-TRAITS:** `Signal`, `Memo`, `Animated` and the handles made of them have no `PartialEq`: `a == b` would compare the handles where a reader expects the values. A type that wipes itself has no `Clone` unless its use needs one (`PickedFile`, `Response`, `Request`), so a secret has no second copy that nobody asked for. A `Copy` type with `Eq` that an app can meet has `Hash`. Without it stay the types outside the version promise (most of them in `framebind-host` and `framebind-render`) and `SentCall`, which holds a payload. A settings type that may gain a number with a fraction (`InputConfig`, `Tween`, `FlingCurve`, `SearchStyle`, `LookInput`) has `PartialEq` alone, since `Eq` could not be taken back.
  - **C-DEREF:** `plugin::Payload` dereferences to `[u8]` and is no smart pointer. It owns bytes, as `Vec<u8>` does, and its only other methods are `is_sensitive` and `into_vec`.
  - **C-CONV-TRAITS, C-GOOD-ERR:** `Locale::parse`, `AutofillId::new` and `FlingId::new` return `Option`: there is one way to fail and nothing to say about it.
  - **C-GOOD-ERR, plugins:** every type a plugin gives as `Err` ends in `Error` and says what it is about: the call (`HttpsError`, `PickError`, `LiveUpdateError`), the config (`ConfigError`), the content (`ContentError`), the request (`RequestError`, `platform::WireRequestError`), the reply (`platform::ReplyError`). A plugin with no reasons of its own gives core's `PluginError`. Two names that sound like errors are not: `platform::ErrorCode` is the number on the wire, and Live Updates' `Refusal` is a value in a state (`LiveState`), which no function gives as `Err`.
  - **C-CASE, abbreviations:** a rectangle's fields are `x`, `y`, `w` and `h`, and a movement's `dx`, `dy`, `vx` and `vy`, the short forms of drawing code.
  - **C-RW-VALUE:** the file picker's `ItemReader::read` takes `&mut dyn Read`: one compiled copy for every source, and the caller keeps the file.
  - **C-CUSTOM-TYPE:** `clipboard_copy(text, sensitive)` takes a `bool`: most callers compute it (`EditBuffer::is_secret`), and every call has to say it, so nobody copies a password as plain text by leaving something out.
  - **C-NO-OUT:** `App::autofill_fields` fills a list the host keeps, so a frame allocates nothing. It is outside the version promise.
  - **C-EXAMPLE:** the crate docs and the items an app uses first have an example. The others have none; the guides and the gallery show them.
  - **C-METADATA:** no `documentation` key: crates.io links a crate without one to docs.rs.
- **Why:** A guideline is a default. Each line above says what it would cost here.
- **Rejected:** Following every point, or leaving the departures unwritten, so that the next pass finds them again.
- **Cost:** The list is kept by hand. Two lints hold parts of it: `missing_debug_implementations` in every published crate but `framebind-host`, `-render`, `-text`, `-portal` and the platform hosts, and `missing_docs`.
- **Status:** In force in the code, with 0.1.0.
