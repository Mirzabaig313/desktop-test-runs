# Roadmap

Date: 2026-11-15; the maintainer's decisions of 2026-11-16 applied (§8), and the move and rename of 2026-11-16 (R-OSS-1, done); the renderer efficiency item R-CORE-33 added on 2026-11-29. The complete, ordered roadmap for **Framebind**, its hosts and its package ecosystem. "The first-party app" is a private app, Framebind's first user: its own items are named by their ids only, and it is named where it set an order. The name is decided ([D-OSS-11](decisions.md#d-oss-11)). The designs, plans, reviews ("Spec", "CD", "BL") and commit ids an entry names belong to the private repository the framework was built in and are not published. This file replaces the short table in `2026-11-13-components-plugins-future` as the place that says what comes, in what order, and why; that file keeps the detailed write-ups of its numbered items.

**The four planning documents.** This file is the one ordered plan. [`flutter-parity.md`](flutter-parity.md) lists 399 capabilities a Flutter team relies on, with this framework's status today. [`parity-triage.md`](parity-triage.md) gives every Not planned row an owner and a size, and [`parity-completion.md`](parity-completion.md) says what finishing each Partial and Planned row takes. Their proposals (`R-TRI-n`, `R-CMP-n`) are folded into this file's ids, and each of the two keeps a mapping table at its end, so any of the three leads to the same item. Reconciled on 2026-11-15; the strategy of §2.1 was corrected the same day. On 2026-11-16 the maintainer answered thirteen of §8's fifteen questions; the answers are applied here and in the three files, and recorded in [`decisions.md`](decisions.md) (D-OSS-09 and the others listed in §8).

**Platforms, changed since this roadmap was written (2026-12-25).** Framebind is built for five platforms side by side: Android, the iPhone, the Mac, Linux and Windows. The first public release, 0.1.0, ships all five ([D-OSS-21](decisions.md#d-oss-21), 2026-12-19). The order of 2026-11-15 and 2026-11-16 (Android, then iOS, then macOS, then Windows and Linux, with an Android-only release) no longer stands. Where an entry below still speaks of it, this paragraph is the newer one. What each platform has today: [`status.md`](status.md#platforms). "Android v1" means the first version of the first-party app on Android, not a limit of the framework.

Links are relative to `docs/`; paths in code font are relative to the repository's root. "The maintainer" is the project's owner, who approves designs and commits.

## 1. Purpose and how to read it

**Who it is for.**
- **App developers** who want to know what an app can do today, what arrives later, and how they can fill a gap themselves meanwhile.
- **Package authors** who want to build and share widgets, plugins or logic crates, and need to know what the framework will promise them.
- **Contributors and coding agents** who pick up an item: each entry says what to build, what it depends on, what it must not break, and when it is done.

**Status words.** Each item has exactly one:

| Status | Meaning |
| --- | --- |
| **Done** | In the code today, with tests. |
| **In progress** | Being built now, or built with its native comparison (`AGENTS.md` rule 17) still open: [`status.md`](status.md). |
| **Next** | The item [`status.md`](status.md) names to start now. Exactly one item has it. |
| **Planned** | Named in a spec, the roadmap, the backlog or a decision; the entry cites it. The order may be decided or proposed: §5 says which. |
| **Proposed** | Not in any document before this one. This file proposes it; the maintainer has not decided it. |
| **Not planned** | Decided against, or out of scope; the entry cites the decision. |

An item marked **Planned\*** is planned in its core, with parts added here that are proposed; each such part says "(proposed)" in the entry.

**No dates.** No schedule has been decided, so this file gives order and dependencies only, never dates or durations. Each item has a relative size with one line of reasoning:

| Size | Rough meaning |
| --- | --- |
| small | One plan task or a few; touches one or two crates; no new design question. |
| medium | Its own plan; several crates, or one new design choice; the host and tests change. |
| large | Its own spec and plan; new primitives, a new platform API or a new dependency, and a device check. |

**Ids.** Items have ids `R-<TRACK>-<n>` that never change and never reuse the old numbers. Section 4.5 maps every old id (roadmap items 1 to 11, P3, milestones, I0 to I12) to the new ones.

**Short names for sources.** "Roadmap n" is item n of `2026-11-13-components-plugins-future`. "CD §n" is `2026-11-13-components-plugins-design`. "Spec §n" is `2026-11-09-rust-native-clients-design`. "iOS §n" is `2026-11-15-ios-host-design`. "BL …" is a section of `2026-11-11-mobile-review-backlog` ("BL 2.5" for "Milestone 2.5", "BL P2" for "From P2", "BL docs" for "From the documentation pass (2026-11-15)", "BL OSS" for "Open-source preparation", "BL M4", "BL after v1"). "D-…" is an entry in [`decisions.md`](decisions.md). "Parity" is [`flutter-parity.md`](flutter-parity.md). "Extending" is [`guides/extending.md`](guides/extending.md).

## 2. Strategy in one page

### 2.1 What the framework ships, and who builds it

The maintainer's direction (2026-11-15), recorded in [D-SCOPE-12](decisions.md#d-scope-12), [D-SCOPE-13](decisions.md#d-scope-13) and [D-SCOPE-14](decisions.md#d-scope-14):

1. **A small core and opt-in packages decide where code lives.** The core ships what nearly every app needs and what a package cannot do well by itself: rendering, layout, text and text input, the reactive model, gestures, accessibility, navigation, the plugin channel, the host for each platform, and the common widgets under the [component contract](component-contract.md). Everything else is a separate, opt-in package (a widget crate, or a plugin with a Rust half and a native half per platform), so an app pays in size and API surface only for what it uses. The size budget (S2) and this reasoning decide where code lives, not who writes it.
2. **The framework team builds everything, ranked by priority.** Nothing waits for a community that does not exist yet. No capability's plan is "wait for a community package". Section 4.7 ranks every capability still to build in three tiers: what the first-party app needs for Android v1 now, what a typical product app needs next, and the rest later. Packages are built by the team ("package (ours)") in the framework's repository, under the same rules and version line.
3. **Self-extension stays a first-class path, for others.** The maintainer's reasons: the team cannot build everything at once, and developers now write code with AI agents, so building a missing piece inside their own app is practical. The guides keep that easy ([Extending](guides/extending.md), the [app-agent brief](guides/app-agent-brief.md), and the package path, track B). It is an option for an app team that needs something sooner, not the plan for delivery.
4. **An item stays on the list until it is covered.** Maintainer, 2026-11-15: if the community builds it first, the team drops it from its plan; if nobody builds it, the team builds it and supports it officially. In practice:
   - **Covered means** (decided 2026-11-16, [D-SCOPE-18](decisions.md#d-scope-18)) a package that (a) uses only the public API; (b) passes the component contract for widgets, or the plugin rules for plugins; (c) has tests that run without a device; (d) works on every platform the framework supports at that time; (e) has a licence compatible with `MIT OR Apache-2.0`; (f) is maintained against the current framework version. A package that misses any of them does not remove the item.
   - **Tracking.** The ranked list (§4.7) has a "covered by" column, empty for every row today because no outside package exists. Covering packages are recorded in the package listing (R-PKG-4). When a covering package falls behind the current framework version or is abandoned, its items return to the list at their old priority.
   - **What never leaves the list this way:** tier 1 (the first-party app's needs are built by the team regardless), and core work only the framework can provide (§4.6, column "Only the framework can provide it?").
5. **Flutter is the parity reference for phones only** (Android and the iPhone). Desktop parity is measured against desktop frameworks, in the desktop parity map (R-DESK-5, [`desktop-parity.md`](desktop-parity.md)): Qt for features, GPUI for measured performance, Flutter's desktop support, Electron, and .NET through WPF, Avalonia UI and WinUI 3, with a batteries-included widget kit (a complete built-in widget set) as the aim on desktop. The Mac is built, Linux and Windows are in progress (D-OSS-21). Nothing in this roadmap promises Flutter parity on desktop.

Earlier on 2026-11-15 the maintainer approved putting the package path at the front of this roadmap. Point 2 reverses the part of that approval that relied on others filling gaps; §5.1, conflict 7, says what moved.

Two rules from earlier decisions shape the package path and are not reopened: plugins are listed explicitly by each app, never discovered automatically, and every permission a plugin brings is allowlisted by the app (D-PLUGIN-02, CD §3 anti-goals); a plugin author writes safe Rust and plain Kotlin, with no JNI and no `unsafe` (D-PLUGIN-01).

### 2.2 Where a capability belongs

Ask the questions in order; the first "yes" decides.

| Home | Test (answer "yes" to place it here) |
| --- | --- |
| **Core** | Does it need something no package can reach: the renderer's primitives, the layout engine, the element tree, the gesture arena, the accessibility tree, the keyboard contract, or a host duty? Or do other packages build on it (the overlay layer, the texture primitive, embedded native views)? Or do nearly all apps need it **and** would a wrong version break a framework promise (accessibility, keyboard use, secret handling, no frames at rest)? |
| **Package (ours)** | Can it be built on the public API alone (if not, the missing API is a core gap to close first), and does only a share of apps need it, or is it a platform feature with a native half, or a vendor SDK with its own terms or keys? It lives in its own opt-in crate (and native module) in the framework's repository. The team builds it in the order of §4.7, unless a community package covers it first (§2.1, point 4). |
| **The app** | Is it specific to one product (its business logic, its tokens, its server's protocol), or is it a few lines of composition that a package would not save? |

An app module can grow into a package ([Extending §13.6](guides/extending.md)), and a community package that meets the criteria of §2.1 covers an item. Until 2026-11-15 this table had two package rows (official and community); they are one now, because the team builds both kinds.

### 2.3 Five worked placements

- **Text input: core.** It needs the host's keyboard contract (IME composition, selection, the clipboard), which stays a built-in contract between the host and `framebind-core` and is not on the plugin channel (D-INPUT-07). It holds secrets, so it carries the one-secret rule (D-SEC-02), and every form needs it. It is Done.
- **A date picker: a package (decided, D-SCOPE-17).** For core: forms need it and Flutter's Material library has it. Against: it needs locale data the core does not have (week start, 12/24-hour time, month names, Roadmap 2), it is pure composition of public pieces (the dialog, the virtual list, the overlay layer, the theme), and it can evolve faster than the core. The maintainer decided it on 2026-11-16 for app size (D-SCOPE-17): the gallery is at about 4.84 MB of the 5 MB budget, and a widget in a package reaches only the apps that add it. A second argument: it depends on localisation that the core should not carry, while everything it needs from the core (overlay layer, numeric ranges for accessibility, the locale in `Env`) is core work anyway. So the core ships those three, and the pickers ship as a package (R-OFF-6). Roadmap 2 planned them in `framebind-widgets`; D-SCOPE-17 moves them.
- **Maps: a package on embedded native views.** Map SDKs are vendor code with their own keys and store terms, so a map lives in a package, never in the core. Roadmap 9 called maps "good candidates for community plugins after the release"; under §2.1 the team builds the package (R-OFF-8, tier 3) unless a community package covers it first. The framework's part is the embedded-native-view mechanism (R-PKG-8) that any map package needs.
- **HTTP: the app, or a plugin.** Rust apps can use a Rust HTTP client directly on their own thread; on Android it would have cost +1.5 MiB (spec §6.2, measured in M1c). The alternative is a plugin over the platform's HTTPS stack, with the system trust store and no TLS code in the app (D-REUSE-04). Since 2026-12-11 that plugin is the framework's, `framebind-plugin-https` ([D-PLUGIN-18](decisions.md#d-plugin-18), [D-PLUGIN-20](decisions.md#d-plugin-20); built, not measured), and the first-party app keeps only its adapter and configuration. The core itself ships no HTTP client. What the core ships is the way back from a Rust thread to the UI thread: `spawn` and `ui_channel` (R-CORE-2, built in milestone 2.5 part C). Network images over the plugin are R-OFF-5.
- **Charts: a package on the canvas.** Pure Rust drawing on `Painter`, no native half, many styles and opinions. The core's part is the drawing primitives charts need: arcs and paths (R-CORE-13), which the canvas lacks today (D-RENDER-10).

## 3. What an app can do today

On 2026-11-15, checked against `docs/public-api/*.txt` and the crates. "Build it yourself" points to [`guides/extending.md`](guides/extending.md) unless another guide is named.

| Need | Today | Detail |
| --- | --- | --- |
| Screens and navigation | **Available** | `navigator`, `push`, `pop`, predictive back, `BuildCx::on_back`. The root closure receives the navigator's handle (D-API-15). No result API, no deep links (R-CORE-19). No nested navigators (R-CORE-19, tier 1 since 2026-11-16). Tabs and a bottom bar: not possible (R-CORE-11). |
| Lists | **Available** | `scroll_view`, `virtual_list` with fixed row heights (10,000 rows at `frames=120` on the test phone), `swipe_row`. Built 2026-12-12 to 2026-12-26 and measured on the phone: rows as tall as their content (`measured`), pull to refresh (`refresh`), a lazy and a fixed grid (`virtual_grid`, `grid`), sticky headers (`sticky_rows`), scroll phases (`on_phase`) and jumps and animated scrolls (`ScrollHandle`). Slivers, a pager and a reorderable list: not possible (R-CORE-25, R-OFF-11). |
| Forms and text input | **Available** | `text_field`, `secret_field`, keyboard kinds and Enter actions, IME (typed in Latin, CJK and emoji on the phone), copy and paste menu. Built in milestone 2.5 part E (2026-11-17; looked at by eye on the phone once, 2026-11-17, nothing measured; not done by rule 17 until its native comparison, R-DX-7): an error line under a field (`TextField::error`), a focus handle (`FocusHandle`, `TextField::focus_handle`), a disabled field (`TextField::enabled`), a secret field's eye label (`reveal_label`) and copy refused (`allow_copy`). Helper text and a read-only field: R-CORE-9. Switch, checkbox, radio, dropdown: build it yourself, or R-CORE-11. Of their accessibility roles only `Role::Switch` exists; checkbox, radio, menu and list-box roles are R-CORE-24, so a control built today is announced with the wrong role. Autofill into the framework's fields: not possible (the host gives autofill an empty structure on purpose; R-APP-5, tier 3). An app built on the framework acting as an autofill provider for other apps: R-OFF-23, tier 2. |
| Buttons and controls | **Available** | `button` (filled, tonal, text), `icon_button`. `Button::enabled` dims a disabled button and stops it on every path (built in milestone 2.5 part E, 2026-11-17; not done by rule 17 until its native comparison, R-DX-7). No slider widget (R-CORE-22); an app builds an accessible one on `BuildCx::on_adjust` with `Semantics::range` (R-CORE-10). |
| Dialogs and messages | **Available** | `dialog` (up to three actions), `snackbar_host`, `show_snackbar`, `announce`. A dialog must be built outside any scroll view and a snackbar during a dialog is out of reach (R-CORE-4). Menus, dropdowns and bottom sheets: not possible (R-CORE-4, R-CORE-11). |
| Theming and dark mode | **Available** for dark mode; looks in part | `Env::system_dark`, `Env::dark_override`. `set_look` installs a `Look` (`Look::with_accent`, `Look::with_adjust`); the built-in widgets follow it, and `theme_override` themes one widget or a part of the screen (R-CORE-15). Your own widgets may take your own colours. |
| Custom drawing | **Available** | `BuildCx::canvas` and `Painter`: filled and stroked rounded rectangles, lines, polylines, shadows, text, icons, rectangular clips. Arcs, paths, gradients, scale and rotation: not possible (R-CORE-13). |
| Icons | **Available** | 40 bundled Lucide icons; your own icons from SVG path data with `IconData::new` (Extending §10). |
| Images | **Available on Android, the iPhone and the Mac** | The `image` element, decoded by the platform's own decoders (R-CORE-12, D-RENDER-11). Linux and Windows do not decode picture files yet: planned for 0.1.0 with PNG, JPEG, WebP and a GIF's first frame, and without HEIC, which can follow later (R-CORE-34). |
| Animation | **Available** | `spring`, `tween`, `ticker` with `Ticker::sleep` for stepped motion, `after` timers. Scale and rotation: not possible (R-CORE-13). Ready-made implicit animations: build it yourself (R-CORE-21). |
| Gestures | **Available** | Tap, double tap, long press, pan with velocity, a gesture arena. Pinch, rotation, drag and drop, raw move events: not possible (R-CORE-20). |
| Accessibility | **Available** | `Semantics` roles, labels, values, live regions, actions, `announce`, TalkBack through AccessKit, checked by automated tests. A numeric range (`Semantics::range`) and an adjustable element (`BuildCx::on_adjust`) are built (R-CORE-10). |
| Platform features | **Available by building it yourself** | A plugin: a Rust crate on `Channel` plus a Kotlin class ([`guides/writing-a-plugin.md`](guides/writing-a-plugin.md), Extending §7). No ready-made plugin exists except the demo; the team's packages are track H. |
| Storage | **Available by building it yourself** | `std::fs` from Rust; the app's files directory must come from a small plugin (R-OFF-4). Secure storage: not possible (R-OFF-1). |
| Networking | **Available by building it yourself** | A plugin whose Kotlin half makes the request (Extending §7), or a Rust client on your own thread that hands its result back through `spawn` or `ui_channel` (Extending §8.3; R-CORE-2). |
| Background work | **Available by building it yourself**, in part | Rust threads while the app runs; results return through `spawn` or `ui_channel` (Extending §8.3; R-CORE-2). Work while the app is closed: not possible from Rust (no document plans it; §7). |
| Notifications | **Available by building it yourself** | A plugin around Android's notification manager, with the permission allowlisted. The team's package: R-OFF-3. The Live Updates plugin (`plugins/live-update`) already posts live status notifications this way. Push notifications: §7. |
| Localisation | **Not possible** in the framework | Built-in strings are English; no locale in `Env` (R-CORE-17). An app's own strings are its own Rust code; reading the user's locale needs a plugin (Extending §7.3). |
| Testing | **Available** | `cargo test` with `App`, `TestNative`, the accessibility tree and allocation counts ([`guides/testing.md`](guides/testing.md)). Shared test helpers: copied, not a library (R-DX-1). A plugin's Kotlin half: JVM tests with `:host`'s test fixtures (R-PKG-5, in progress; the demo plugin's calls that post to its main-looper `Handler` are not covered). Golden images: not possible (R-DX-2). |
| Building and releasing | **Available** for the gallery | `scripts/build-android.sh debug` or `release`; `--app <folder>` builds an app with its own manifest and Gradle project, such as the first-party app's, with no edit to a framework file (R-PKG-2, built in milestone 2.5 part A). Store signing and an App Bundle: not available (R-APP-4). |
| More than one platform | **Partly** | Android, the iPhone and the Mac are built; Linux and Windows are in progress ([status](status.md#platforms)). Web is not a target (D-SCOPE-04). |

## 4. The roadmap at a glance

### 4.1 Tracks

| Track | Content | Runs in parallel with |
| --- | --- | --- |
| **B** Package path | Building, sharing and installing packages (the maintainer's items a to h, plus two prerequisites found since). The items the team needs for its own packages and the first-party app come early; those that serve only outside authors come with the release (§5.1, conflict 7) | everything |
| **A** First-party app on Android to v1 | Milestones 2.5, 1d, 3, 4 | C items it needs |
| **C** Core capabilities | Widgets, lists, text, layout, drawing, overlay, images, theming, localisation, navigation, animation, host duties | A, B, D |
| **D** Developer experience and tooling | Test library, goldens, diagnostics, fast restart and a hot-reload attempt, measuring any app | B, C |
| **E** iOS | The iOS host, milestones I0 to I12 (I12 needs an iPhone) | beside A; it ships with F (0.1.0, D-OSS-21) |
| **F** Open-source release | Name, repository split, licences, docs, CI for the public repository; the first public release (0.1.0, on all five platforms, D-OSS-21) once its release steps are done, before Android v1 (D-OSS-17; plan) | A (no longer after it); needs the hosts of E and G |
| **G** Desktop | The Mac, Linux and Windows hosts, measured against the desktop parity map (R-DESK-5, done), and the desktop widgets | beside A and E; the hosts ship with F |
| **H** Packages (ours) | Plugins and widget packages the framework team builds and maintains, in the order of §4.7 (a track this file adds) | A, C |

### 4.2 Every item, in order

Order: by phase (§5). "Size" and "Status" follow §1. "Tier" is the tier of the item's rows in the ranked build list (§4.7); "—" marks an item with no parity row of its own (a prerequisite, a process or a milestone). Every id below has a write-up in §6.

| Id | Item | Track | Status | Tier (§4.7) | Size | Depends on | Source |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Phase 0: now** | | | | | | | |
| R-CORE-1 | Frame-rate hint for the display | C | Planned | 1 | medium | P2 | Roadmap 11; D-ANIM-05 |
| R-PKG-5 | Unit tests for a plugin's Kotlin half | B | Built but for one test (device info) | 1 | small | — | BL docs |
| R-PKG-9 | Package conventions: channel names and package metadata | B | Partly built | 1 | small | — | Extending §16 |
| R-OSS-5 | Framework tests stop loading a font from outside the workspace | F | Done | — | small | — | BL docs |
| R-DX-7 | Native twin apps and a native comparison for every feature (existing features caught up here) | D | Planned | 1 | large | — | D-TEST-09 |
| R-CORE-33 | Renderer efficiency, stages 0 to 3: the measuring tools, then the clamped clip, the opaque path with depth and partial redraw, each made the default only after its gates on the phone | C | In progress (stages 0b, 1 and 2 are the default; stage 3 built and paused in the Lab state on 2026-11-30; focus moved to CPU) | 1 | large | — | Renderer efficiency design; D-RENDER-13 to D-RENDER-20; D-PERF-08, D-PERF-09 |
| **Phase 1: milestone 2.5** | | | | | | | |
| R-PKG-2 | Adding an app or a plugin without editing framework files | B | Built (milestone 2.5 part A; its last tasks not reviewed, the phone check not run) | 1 | medium | build-file approval (AGENTS.md rule 4) | BL docs; D-PLUGIN-09 |
| R-CORE-24 | Accessibility roles and states for standard controls | C | Planned\* | 1 | small to medium | — | Triage proposal 1; completion proposal 2; D-SCOPE-16 |
| R-CORE-2 | Work off the UI thread with its result delivered to a signal | C | Built; the native comparison is open (R-DX-7, rule 17) | 1 | medium | — | BL 2.5 O-I7; Extending §8.3; D-SCOPE-16; D-PLUGIN-13 |
| R-CORE-3 | Per-plugin executors and a cancel path | C | Built; the native comparison is open (R-DX-7, rule 17) | 1 | medium | P1 | Roadmap 10; BL P1-I3 |
| R-CORE-4 | Window-level overlay layer | C | Planned | 1 | medium | P2 | BL 2.5 UI |
| R-CORE-10 | Keys, adjustable role and numeric ranges for custom controls | C | Planned\* | 1, 2 | medium | R-CORE-24 | BL P2; Extending §16 |
| R-CORE-26 | More host values in `Env`: window size (built 2026-12-09: `Env::window_size`, written by `App::set_viewport`; no host change), lifecycle states, locale, high contrast | C | Planned\* | 1, 2, 3 | small | R-CORE-7 (the locale) | Completion proposal 3, completion proposal 4, completion proposal 14; triage proposal 5; D-SCOPE-16 |
| R-CORE-9 | App-author API gaps | C | Planned\* | 1, 2 | medium | — | BL docs; Extending §16 |
| R-CORE-5 | Allocation-free signal writes and navigator publish | C | Planned | — | medium | — | BL 2.5 UI; BL docs |
| R-DX-8 | Size and clarity clean-up: long functions split, duplicates merged, names fixed, core's test file split (pure moves, each its own change) | D | Planned | — | large | — | D-PROC-07; sweep O-20, O-21, O-22 |
| R-DX-9 | Before the first public release: the comparison pages written in Flutter and in React Native, measured once with the same script on the same phone | D | In progress | 1 | medium | R-DX-7 complete; Android v1 | D-PERF-02 |
| R-CORE-6 | Motion, power and reduce motion | C | Planned | 1 | small | R-CORE-1 | BL 2.5 UI; BL P2; D-IOS-12 |
| R-CORE-7 | Host lifetime, failure and the start-up seam | C | Planned | 1 | large | — | BL 2.5 O-I4, O-I3, O-I7 |
| R-CORE-8 | Wipe path, re-masking, clipboard and screen safety | C | Partial | 1 | medium | R-CORE-7 | BL 2.5 O-I1, F-M11, O-I6, O-M11 |
| R-APP-1 | The first-party app's first real screens | A | Planned | — | large | R-CORE-3, R-PKG-2 (proposed) | Spec §9; CD §6 |
| **Phase 2: P3** | | | | | | | |
| R-CORE-25 | Scroll phase and overscroll events; later a public scroller core | C | Events built, not measured; the rest planned\* | 1, 3 | small, then medium | — | Completion proposal 5; triage proposal 2; D-SCOPE-16 |
| R-CORE-18 | Right-to-left: the start and end API now; bidirectional text and mirrored layout in phase 5 | C | Planned | 1, 2 | large | R-OSS-4, R-CORE-26 | BL docs; D-LAYOUT-04 |
| R-CORE-29 | Paragraph alignment | C | Planned | 1 | small | — | Triage proposal 11; D-SCOPE-20 |
| R-CORE-19 | Navigation extras and the incoming-intent hook | C | Planned\* | 1, 2 | medium | — | Parity; iOS §17 R7; D-SCOPE-20 |
| R-CORE-11 | P3: the second widget group (core part) | C | Planned | 1 | large | R-CORE-4, R-CORE-24, R-CORE-25 | CD §5.4; D-SCOPE-17 |
| R-OFF-7 | Common widgets package: app bar, chip, search field, empty state (the segmented control moved to `framebind-widgets` on 2026-12-09, D-SCOPE-17) | H | Planned | 1 | small | R-PKG-9, R-CORE-24 | CD §5.4; D-SCOPE-17 |
| R-CORE-15 | Custom themes (more colour roles first) | C | Planned\* | 1, 2 | medium | — | BL P2; D-API-06 |
| R-DX-3 | Diagnostics: an overflow warning first; the inspector later | D | Proposed | 1, 3 | medium | — | Parity §5 gap 15 |
| R-OFF-13 | Motion helpers package | H | Proposed | 1, 2, 3 | small | — | Triage §5; completion §4 |
| R-OFF-3 | Permissions, camera, image picker, local notifications | H | Planned | 1, 2, 3 | large | R-CORE-12 (camera, picker) | Roadmap 5 |
| R-OFF-14 | Device plugins: device info first, the rest later | H | Proposed | 1, 3 | medium | — | Triage §5; completion §4 |
| R-OFF-10 | Haptics package | H | Proposed | 1 | small | — | Completion proposal 12 |
| **Phase 3: the rest of Android v1** | | | | | | | |
| R-OFF-4 | App directories; then preferences and a file picker | H | In progress: the file picker is built, the app's folders on Android | 1, 2 | small | — | Triage proposal 3 |
| R-OFF-9 | Connectivity | H | Built; the native comparison is open (rule 17) | 1 | small | — | Triage proposal 14 |
| R-OFF-1 | Secure storage and biometrics | H | Planned | 1 | large | R-CORE-3 | CD §5.3 |
| R-APP-2 | Work on the first-party app | A | Planned | — | large | R-APP-1, R-OFF-1, R-OFF-4, R-OFF-9 | Spec §9 |
| R-OFF-2 | Open URL and share text | H | Planned | 1 | small | — | CD §5.3 |
| R-CORE-12 | Images | C | Planned | 1, 3 | large | R-CORE-2, R-CORE-7, R-CORE-8 | Roadmap 1; D-RENDER-11; D-SCOPE-20 |
| R-CORE-34 | HEIC and HEIF pictures (an iPhone's photos) on Linux and Windows; Android and Apple have them | C | After 0.1.0 | 3 | medium | R-CORE-12 | The maintainer, 2026-12-26; design, section 3.4 |
| R-CORE-14 | Lists and layout gaps | C | Row heights done; the rest planned\* | 1, 2, 3 | medium | — | BL docs; BL P2; D-SCOPE-20 |
| R-APP-3 | The first-party app's screens | A | Planned | — | large | R-CORE-11, R-OFF-7, R-APP-2, R-OFF-2 | Spec §9 |
| R-PKG-7 | Generator for the two halves of a plugin's interface | B | Planned | 1 | medium | R-OFF-1, R-OFF-2 | Roadmap 3 |
| R-PKG-8 | Embedded native views (spec and spike here, build in phase 5) | B | Planned | 2 | large | R-CORE-7 | Roadmap 4 |
| R-APP-4 | Work on the first-party app | A | Planned | 1 | medium | R-APP-3 | Spec §9; BL M4 |
| R-DX-5 | Release baselines, start-up time and measuring any app | D | Planned\* | 1, 3 | small | R-PKG-2 | `status.md` "Measuring" |
| R-DX-2 | Golden images | D | Planned (reference-renderer hashes since stage 0: D-TEST-12) | 2 | medium | — | D-TEST-05; D-TEST-12; D-IOS-13 |
| **Phase 4: the first public release (0.1.0, five platforms)** | | | | | | | |
| R-PKG-6 | One version line from 0.1.0; the API stability promise; the Rust API Guidelines conformance pass | B | Planned | 2 | medium | — | Extending §13.4; D-API-12 |
| R-PKG-0 | The patched `accesskit_android` reaching outside workspaces (the need confirmed 2026-11-16) | B | Built 2026-12-23 as the crate `framebind-accesskit-android`; not published | — | small | — | D-OSS-09; D-OSS-18 |
| R-OSS-4 | Font crates to `harfrust` and `read-fonts`, with script itemisation | F | Built 2026-12-21; the device measures are open (rule 17), and real Bold files are not built | 2 | large | — | D-TEXT-05; D-TEXT-10; D-TEXT-11; BL OSS |
| R-IOS-1 | I0: prerequisites and the shared host crate `framebind-host` | E | Done | 2 | medium | R-APP-4 (Android v1) | iOS §16; D-IOS-07 |
| R-OSS-3 | Android code out of the `framebind-*` crates | F | Built in two parts (2026-12-11, 2026-12-25); not run on a device | — | medium | R-IOS-1 | D-OSS-06 |
| R-OSS-1 | The Framebind rename and the move to a workspace of its own (done 2026-11-16, `05a2980c`) | F | Done | 2 | medium | — | Roadmap 6; D-OSS-11 to D-OSS-14 |
| R-OSS-10 | The name's reservations; the reverse-domain Kotlin rename at publish time | F | Planned | 2 | small | — | D-OSS-11, D-OSS-13 |
| R-OSS-2 | The repository split: the framework in its own repository | F | Done | 2 | medium | R-OSS-3 | D-OSS-01, D-OSS-12 |
| R-OSS-6 | Licence files, notices and publish metadata | F | Partly built: the Cargo half | — | small | R-OSS-2 | BL OSS; D-OSS-07 |
| R-OSS-8 | CI for the public repository | F | Planned | 2 | medium | R-OSS-2 | D-TEST-08 |
| R-OSS-7 | Docs site, guides, contribution guide, security policy | F | Proposed | 2, 3 | medium | R-OSS-2 | Roadmap 7 (site, later) |
| R-PKG-3 | Command-line tool: templates, adding packages, building | B | Partly built: `crates/framebind-cli` | 2, 3 | medium | R-PKG-2, R-PKG-9 | Extending §13.5 |
| R-DX-4 | Fast restart first; then a hot-reload attempt, after a feasibility spike | D | Planned | 2, 3 | medium | R-PKG-3 | Parity; D-SCOPE-15 |
| R-PKG-1 | Framework crates published under the public name | B | Planned | 2 | medium | R-OSS-10, R-OSS-2, R-PKG-6 | Roadmap 6, 7; D-API-12 |
| R-PKG-4 | A package listing, which also records covering packages | B | Planned | 2 | small | R-PKG-1, R-PKG-9 | Roadmap 7 |
| R-PKG-10 | The SDK: one kit with one install, one version and a setup check | B | Partly built: the tool and its setup check; nothing published | 2 | medium | R-PKG-1, R-PKG-3, R-PKG-6, R-OSS-7 | D-OSS-16 |
| R-OSS-9 | The first public release | F | Planned | 2 | small | all of phase 4 | D-OSS-01, D-OSS-02; D-OSS-09 |
| **Phase 5: tier 2, and the iPhone's items (built since 2026-12-05)** | | | | | | | |
| R-OFF-23 | Autofill provider package: an app as an Android autofill service (later the iOS credential provider) | H | Planned | 2 | large | R-CORE-7, R-CORE-2, R-PKG-2, R-OFF-1 | D-PLUGIN-10 |
| R-APP-6 | Work on the first-party app, left out here | A | Planned | — | medium | — | — |
| R-IOS-2 | I1: the Metal backend | E | In progress | 2 | large | R-IOS-1 (may run beside it) | iOS §16 |
| R-IOS-3 | I2 to I5: first frame, frames, touch, host state | E | In progress | 2 | large | R-IOS-2 | iOS §16 |
| R-IOS-4 | I6, I7: text input, clipboard, fonts | E | In progress | 2 | large | R-IOS-3 | iOS §16 |
| R-IOS-5 | I8: plugins on iOS, the Swift half | E | In progress | 2 | medium | R-IOS-3 | iOS §16; Roadmap 8 |
| R-IOS-6 | I9: VoiceOver | E | In progress | 2 | medium | R-IOS-3 | iOS §16; D-IOS-15 |
| R-IOS-7 | I10, I11: lifecycle, security, the conformance checklist | E | In progress | 2 | medium | R-IOS-4 to R-IOS-6 | iOS §16 |
| R-IOS-9 | The package path on iOS | E | Proposed | 2 | medium | R-IOS-5, R-PKG-2 | — |
| R-IOS-8 | I12: device measurements | E | Planned | 2 | medium | an iPhone | iOS §16 |
| R-IOS-10 | The iOS look, step 1: the system's own navigation bar, tab bar and sheets around Framebind's content | E | Planned | 2 | medium | R-IOS-3 | D-IOS-17 |
| R-IOS-11 | The iOS look, step 2: an Apple-style theme for Framebind's own widgets | E | In progress | 2 | medium | R-IOS-3, P3 widgets | D-IOS-17 |
| R-IOS-12 | The iOS look, step 3: the glass pass, Framebind's own glass drawn by the renderer on Metal and Vulkan (design section 17) | E | Built and compared with Compose's glass; the start of a fling is behind, and the comparison with SwiftUI is open (rule 17) | 3 | large | R-IOS-2, R-IOS-10, R-IOS-11 | D-IOS-17 |
| R-IOS-13 | The HTTPS plugin's Apple half (iPhone, Mac Catalyst and the Mac): Rust over `NSURLSession` (`framebind-plugin-https-apple`) on the plugin's channel, wire and vectors | E | Built; the native comparison is open (rule 17) | — | medium | R-IOS-3 | D-PLUGIN-19; D-PLUGIN-20 |
| R-CORE-17 | Localisation: built-in strings | C | Planned\* | 2 | medium | R-CORE-26 | BL 2d T6/T7; `status.md` |
| R-CORE-13 | Drawing: arcs, paths, strokes, gradients, scale and rotation | C | Planned\* | 2, 3 | large | — | BL P2; BL docs; spec §4.2 |
| R-DX-1 | A shared test library for app and package authors | D | Proposed | 2 | medium | — | BL P2 (one helper) |
| R-CORE-22 | Slider | C | Planned (built 2026-12-15, not measured) | 2 | medium | R-CORE-10 | Roadmap 2 |
| R-OFF-6 | Date and time pickers | H | Planned | 2 | medium | R-CORE-4, R-CORE-10, R-CORE-26 | Roadmap 2; D-SCOPE-17 |
| R-CORE-31 | Core widget additions: outlined button, list tile, long-press context menu, scroll indicator | C | Proposed | 2, 3 | small | R-CORE-11 | Triage proposal 13 |
| R-OFF-12 | Widget extras and icons package | H | Proposed | 2, 3 | medium | R-CORE-12 (avatar photos) | Triage §5 |
| R-OFF-11 | Lists and paging package | H | Proposed | 2, 3 | medium | R-CORE-25 (part 2) | Triage §5 |
| R-CORE-16 | Text styling: spans, style fields, selectable text | C | Planned\* | 2, 3 | large | R-OSS-4 | Parity §5 gap 9; D-TEXT-08 |
| R-OFF-15 | Localisation package: message catalogues, plurals, date and number formats | H | Proposed | 2 | medium | R-CORE-26 | Triage §5 |
| R-OFF-5 | Platform HTTPS package and network images (the HTTPS client is built as `framebind-plugin-https` and measured on the phone, [results](../benchmarks/results/android/2026-12-12-https-plugin.md); network images are not built) | H | Partial | 2 | medium | R-APP-1, R-CORE-3, R-CORE-12 | CD §5.3; D-REUSE-04 |
| R-OFF-17 | Routing and deep links package | H | Proposed | 2, 3 | medium | R-CORE-19 | Triage §5 |
| R-OFF-21 | Push notifications package | H | Proposed | 2 | medium | R-CORE-19 | Triage row 92 |
| R-OFF-22 | Web view and video player packages | H | Proposed | 2, 3 | large | R-PKG-8 | Roadmap 4 |
| R-DX-6 | An on-device test driver | D | Proposed | 2, 3 | medium | R-DX-3 | Completion proposal 11; triage proposal 8 |
| **Phase 6: tier 3, and the desktop items (built since 2026-12-08)** | | | | | | | |
| R-CORE-27 | Offscreen layers and effects | C | Proposed | 3 | large | R-CORE-12 | Triage proposal 6; completion proposal 10; spec §4.2 |
| R-CORE-30 | A custom layout delegate and baseline alignment | C | Proposed | 3 | medium | — | Triage proposal 10 |
| R-CORE-20 | Input extras: multi-touch, raw pointer events, recognisers, pointer kind | C | Proposed | 3 | medium | — | Parity §6; triage proposal 12 |
| R-CORE-21 | Animation helpers in the core: custom curves, friction | C | Proposed | 3 | small | — | Parity |
| R-OFF-18 | Form and data extras package: autocomplete, range slider, tooltip, table | H | Proposed | 3 | medium | R-CORE-4, R-CORE-10, R-CORE-22, R-CORE-30 | Triage §5 |
| R-OFF-16 | Glass look package (`framebind-look-glass`) | H | In progress | 1 | large | R-CORE-24, R-CORE-25, R-CORE-13 | Triage §5; iOS §15.4 |
| R-OFF-19 | Theme tools package: seed colours, dynamic colour | H | Proposed | 3 | small | R-CORE-15 | Triage §5 |
| R-OFF-20 | Vector animation and vector graphics packages | H | Proposed | 3 | large | R-CORE-13 | Triage §5 |
| R-OFF-8 | Payments and maps | H | Planned | 3 | large | R-PKG-8 | Roadmap 9 |
| R-CORE-32 | A headless entry point for Rust work while the app is closed | C | Proposed | 3 | large | R-CORE-7 | Triage MP-HEADLESS |
| R-CORE-28 | An embeddable host and iPad scenes | C | Proposed | 3 | large | R-IOS-1 | Triage proposal 9 |
| R-CORE-23 | OpenGL fallback renderer (the Android part; Windows and Linux in track G) | C | Planned, not scheduled (2026-11-19: lowest priority, no date) | 3 | large | R-DX-2 | D-RENDER-05 |
| R-APP-5 | Text fields receiving autofill from another provider | C | In progress | 3 | small | R-CORE-7 | Spec §2; D-PLUGIN-10 |
| R-DESK-5 | The desktop parity map against desktop frameworks | G | Done | — | medium | — | Completion proposal 18; D-SCOPE-13 |
| R-DESK-1 | Desktop input: hover, mouse buttons, wheel, cursors | G | In progress | — | medium | R-DESK-5 | BL 2d O-M26; D-DESKTOP-02 |
| R-DESK-2 | macOS host | G | In progress | — | large | R-IOS-2, R-DESK-1, R-DESK-5 | D-DESKTOP-01 |
| R-DESK-3 | Windows and Linux hosts | G | In progress | — | large | R-DESK-2 | D-DESKTOP-01 |
| R-DESK-4 | Desktop screen-reader adapters | G | In progress | — | medium | R-DESK-2 | BL after v1 |
| R-DESK-6 | The HTTPS plugin's Windows and Linux half: `framebind-plugin-https-desktop`, over WinHTTP on Windows and the system's libcurl on Linux, on the same channel and wire; in 0.1.0 | G | Built; the native comparison is open (rule 17) | — | medium | R-DESK-3 | D-PLUGIN-19; D-DESKTOP-03 |

### 4.3 Not planned, on purpose

| Capability | Why | Source |
| --- | --- | --- |
| Automatic plugin discovery | An app that pulls in native code or a permission without listing it is a failure for a security app | CD §3 anti-goals; D-PLUGIN-02 |
| JNI or `unsafe` in plugin code | Plugins are safe Rust plus plain Kotlin | CD §3; D-PLUGIN-01 |
| The keyboard path on the plugin channel | Hot, synchronous, hard-won; revisited only if a second host shows the contract does not fit | Roadmap "Not planned"; D-INPUT-07 |
| Web as a platform | Decided | D-SCOPE-04 |
| Android below API 30, 32-bit Arm | Decided | D-SCOPE-02 |
| Bundled fonts chosen per text, in the first-party app | System fonts only; other apps may ship their own font as an opt-in (D-TEXT-08) | D-TEXT-01, D-TEXT-08 |
| An async runtime | Plain threads and bounded channels | D-REUSE-03 |
| iPad layouts, multiple windows on iPad | Non-goal of the first iOS host; "recommended for a later spec" | iOS §1.4 |
| A per-platform look in the core | One look in the core; a Cupertino-look package is R-OFF-16 (tier 3) | iOS §15.4, R8 |
| Switching to another framework to save effort | Decided | D-SCOPE-06 |

### 4.4 Dependencies

The main lines only; §4.2 has every item's dependencies.

```
Now:      R-DX-7 (part one)   R-CORE-33   R-PKG-5   R-PKG-9   R-OSS-5

M2.5:     R-PKG-2   R-CORE-24 ─► R-CORE-10        R-CORE-2   R-CORE-3   R-CORE-4   R-CORE-26   R-CORE-9
             │          │                            │          │          │
             │          │      R-CORE-7 ─► R-CORE-8  │          │          │
             ▼          │                            ▼          ▼          │
          R-APP-1 (M2.5) ◄───────────────────────────┴──────────┘          │
             │          ▼                                                  ▼
P3:          │      R-CORE-25 (events) ─► R-CORE-11 (P3) ◄─────────────────┘     R-OFF-7   R-CORE-18 (start, end)   R-CORE-19 (nested)   R-CORE-29   quick wins
             ▼                                │
v1:       R-OFF-4, R-OFF-9, R-OFF-1 ─► R-APP-2 (1d) ─► R-APP-3 (M3) ◄── R-OFF-2, R-CORE-12 (images), R-CORE-14 (row heights)
                                                    │       └──► R-PKG-7 (generator)   R-PKG-8 spec
                                                    ▼
                                           R-APP-4 (M4)   R-DX-5   R-DX-2   R-CORE-1 (frame-rate hint)
                                                    │
Release:   R-PKG-6, R-PKG-0, R-OSS-4, R-IOS-1 (built) ─► R-OSS-10, R-OSS-3 ─► R-OSS-2 ─► R-OSS-8, R-PKG-1 ─► R-PKG-4 ─► R-OSS-9 (0.1.0; on its own, before Android v1 ends, not after R-APP-4: D-OSS-17)
                                                    │
iOS + tier 2:  R-OFF-23      R-IOS-2 ─► R-IOS-3 ─► R-IOS-4..7      R-CORE-18 (bidi), R-CORE-13, R-CORE-17 ...
                                                    │
Tier 3 and desktop:  R-DESK-5 ─► R-DESK-1 ─► R-DESK-2 ─► R-DESK-3, R-DESK-4      R-CORE-27, R-APP-5, the hot-reload spike ...
```

### 4.5 Old ids to new ids

| Old id | New id | Note |
| --- | --- | --- |
| Roadmap 1 (images) | R-CORE-12 | |
| Roadmap 2 (slider, date picker, time picker) | R-CORE-22 (slider), R-OFF-6 (pickers) | The pickers are a package (D-SCOPE-17) |
| Roadmap 3 (generator) | R-PKG-7 | |
| Roadmap 4 (embedded native views) | R-PKG-8 | |
| Roadmap 5 (camera, image picker, permissions, notifications) | R-OFF-3 | |
| Roadmap 6 (public name and rename) | R-OSS-1 (done), R-OSS-10; publishing in R-PKG-1 | |
| Roadmap 7 (package listing) | R-PKG-4 | |
| Roadmap 8 (Swift side of plugins) | R-IOS-5 | |
| Roadmap 9 (payments and maps) | R-OFF-8 | |
| Roadmap 10 (per-plugin executors) | R-CORE-3 | |
| Roadmap 11 (frame-rate hint) | R-CORE-1 | |
| P1, P2 | Done | Commits `4502636d`, `1f3cd219`, clean-up `60d8c882` |
| P3 (second widget group) | R-CORE-11, R-OFF-7 | Split decided (D-SCOPE-17) |
| Milestones 0, 1a, 1b, 1c, 2a, 2b, 2c, 2d-1, 2d-3 | Done | `status.md` "Finished" |
| 2d-2 (golden screenshots) | R-DX-2 | |
| 2d-4 (open-source preparation) | R-OSS-1 to R-OSS-10 | Parts done in 2d-3, P1, P2 |
| 2.5 | R-APP-1, with R-CORE-2 to R-CORE-8 and R-PKG-2 | |
| 1d | R-APP-2, with R-OFF-1 | |
| 3 | R-APP-3, with R-OFF-2 | |
| 4 | R-APP-4 | |
| I0 | R-IOS-1 | |
| I1 | R-IOS-2 | |
| I2, I3, I4, I5 | R-IOS-3 | |
| I6, I7 | R-IOS-4 | |
| I8 | R-IOS-5 | |
| I9 | R-IOS-6 | |
| I10, I11 | R-IOS-7 | |
| I12 | R-IOS-8 | |
| OpenGL (spec §9, D-RENDER-05) | R-CORE-23 | Not scheduled since 2026-11-19 |
| D-DESKTOP-01 | R-DESK-2, R-DESK-3 | |

The parity map's fifteen largest gaps (Parity §5):

| Gap | Items |
| --- | --- |
| 1 Networking from the UI | R-CORE-2, R-CORE-3, R-APP-1, R-OFF-5 |
| 2 Secure storage and biometrics | R-OFF-1 |
| 3 Form controls | R-CORE-11, R-CORE-9 |
| 4 Screen structure | R-CORE-11 |
| 5 Images | R-CORE-12 |
| 6 An overlay layer | R-CORE-4 |
| 7 Lists beyond fixed rows | R-CORE-14, R-CORE-11 (pull-to-refresh) |
| 8 Host lifetime and failure | R-CORE-7, R-CORE-8 |
| 9 Text styling | R-CORE-16 |
| 10 Custom themes | R-CORE-15 |
| 11 Localisation | R-CORE-17 |
| 12 Right-to-left | R-CORE-18 (tier 1 for the start and end API, tier 2 for the rest; D-LAYOUT-04) |
| 13 Drawing primitives | R-CORE-13, R-CORE-27 |
| 14 Platform plugins a product needs early | R-OFF-1 to R-OFF-5, R-OFF-9, R-OFF-10 |
| 15 Developer tooling | R-PKG-3, R-DX-1 to R-DX-6, R-OSS-8 |

The package-ecosystem gaps of Extending §13.5, and the findings of Extending §16 that are not in the backlog:

| Gap | Items |
| --- | --- |
| Crates published under the final name | R-PKG-1 (with R-OSS-10) |
| A package listing | R-PKG-4 |
| A command-line tool | R-PKG-3 |
| Adding an app or plugin without editing framework files | R-PKG-2 |
| Unit tests for a plugin's Kotlin half | R-PKG-5 |
| A generator for both plugin halves | R-PKG-7 |
| A check that both halves' limit and sensitive flag agree | R-PKG-7 (generated), R-PKG-2 (checked at build) |
| The Swift half and iOS | R-IOS-5, R-IOS-9 |
| Embedded native views | R-PKG-8 |
| Images | R-CORE-12 |
| Semantic versioning and a compatibility promise | R-PKG-6 |
| The patched adapter reaching outside workspaces | R-PKG-0 |
| Framework tests independent of files outside the workspace | R-OSS-5 |
| A widget cannot take arrow keys outside a text field | R-CORE-10 |
| No adjustable role or numeric range | R-CORE-10: built 2026-12-12 and 2026-12-14 (`Semantics::range`, `BuildCx::on_adjust`; the other roles: R-CORE-24) |
| No supported way back from a Rust thread to the UI thread | R-CORE-2: built in milestone 2.5 part C (`ui_channel`, `spawn`) |
| No checked convention for channel names | R-PKG-9 |
| A disabled `Button` cannot dim | R-CORE-9: built in milestone 2.5 part E (`Button::enabled`, 2026-11-17) |
| A plugin call in a handler inside `bind_children` is cancelled on rebuild, silently | R-CORE-9 |

The proposals of the two parity checks are folded into the ids above. Each of [`parity-triage.md`](parity-triage.md) and [`parity-completion.md`](parity-completion.md) ends with a table that maps its proposals, with their text, to these ids; in this file they are cited as "triage proposal n" and "completion proposal n". The short form:

| Proposal | Became |
| --- | --- |
| R-TRI-1 | R-CORE-24 |
| R-TRI-2 | R-CORE-25 |
| R-TRI-3 | R-OFF-4 |
| R-TRI-4 | R-CORE-19 |
| R-TRI-5 | R-CORE-26 |
| R-TRI-6 | R-CORE-27 |
| R-TRI-7 | R-CORE-19 |
| R-TRI-8 | R-DX-3 |
| R-TRI-9 | R-CORE-28 |
| R-TRI-10 | R-CORE-30 |
| R-TRI-11 | R-CORE-29 |
| R-TRI-12 | R-CORE-20 |
| R-TRI-13 | R-CORE-31 |
| R-TRI-14 | R-OFF-9 |
| R-TRI-15 | R-OSS-7, R-PKG-3 |
| R-TRI-16 | R-PKG-4, R-OSS-7 |
| R-CMP-1 | Applied on 2026-11-15 (document fixes; no item) |
| R-CMP-2 | R-CORE-24 |
| R-CMP-3 | R-CORE-26 |
| R-CMP-4 | R-CORE-26 |
| R-CMP-5 | R-CORE-25 |
| R-CMP-6 | R-CORE-9 |
| R-CMP-7 | R-CORE-12 |
| R-CMP-8 | R-CORE-9 |
| R-CMP-9 | R-CORE-13 |
| R-CMP-10 | R-CORE-27 |
| R-CMP-11 | R-DX-6 |
| R-CMP-12 | R-OFF-10 |
| R-CMP-13 | R-CORE-9 |
| R-CMP-14 | R-CORE-26 |
| R-CMP-15 | R-OFF-7 |
| R-CMP-16 | R-CORE-12 |
| R-CMP-17 | R-DX-5 |
| R-CMP-18 | R-DESK-5 |

### 4.6 The core work that unblocks the most

One row per missing primitive, merged from the triage's "missing primitives" (`MP-…`) and the completion check's "blocking chains" on 2026-11-15, and recounted by a script from the rows of both files' tables. A row of the parity map counts once for each primitive it waits on. Rows deferred to the desktop parity map are left out. "Tier 1 / 2 / 3 rows" counts the rows by their tier in §4.7; rows that are an app's own work and wait on a primitive count in tier 1. The ranking: first by tier 1 rows, then by a weight of 3 for each tier 1 row, 2 for tier 2 and 1 for tier 3, then by the total. The M-numbers are used in §4.7; they are ids fixed on 2026-11-15, so after the re-sort of 2026-11-16 (the decisions of §8 moved rows between tiers and statuses) they no longer run in order.

| # | Core work (primitive) | Not planned rows | Partial rows | Planned rows | Total | Tier 1 / 2 / 3 rows | Only the framework can provide it? | Planned before today, and where | Roadmap | Size |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| M1 | Accessibility roles and states: checkbox, radio, tab, menu, list box, combo box, table, tooltip, expanded | 9 | 1 | 9 | 19 | 7 / 4 / 8 | yes | No document before the roadmap; P3 implies some | R-CORE-24 (adjustable role: R-CORE-10) | small to medium |
| M12 | Texture primitive, image widget and decoding | 5 | 1 | 8 | 14 | 6 / 4 / 4 | yes | Roadmap 1; tier 1 since 2026-11-16 (D-SCOPE-20) | R-CORE-12 | large |
| M2 | A result from another thread delivered to the UI thread | 4 | 2 | 0 | 6 | 6 / 0 / 0 | yes | BL 2.5 O-I7 (for the app core); built in milestone 2.5 part C, native comparison open | R-CORE-2 | medium |
| M3 | Window-level overlay layer | 6 | 0 | 8 | 14 | 5 / 4 / 5 | yes | BL 2.5 UI (milestone 2.5) | R-CORE-4 | medium |
| M4 | Numeric range, adjustable role, claimed keys, merged semantics (built 2026-12-15), core-refused disabled taps (not built, by decision of 2026-11-17: D-A11Y-07; the opt-in `BuildCx::bind_enabled` is built) | 4 | 4 | 4 | 12 | 4 / 4 / 4 | yes | BL P2 (range, disabled); the rest proposed | R-CORE-10 | medium |
| M5 | Host lifetime and failure | 0 | 4 | 2 | 6 | 4 / 2 / 0 | yes | BL 2.5 O-I4, O-I3, O-I7 | R-CORE-7 | large |
| M6 | Adding an app or a plugin without editing framework files | 2 | 3 | 0 | 5 | 3 / 1 / 1 | yes (build files) | BL docs | R-PKG-2 | medium |
| M7 | Scroll phase and overscroll events; a public scroller core | 7 | 2 | 1 | 10 | 2 / 0 / 8 | yes | No document before the roadmap | R-CORE-25 | small (events), medium (scroller core) |
| M8 | App data and cache directories | 5 | 0 | 0 | 5 | 2 / 2 / 1 | no: a package | No document before the roadmap | R-OFF-4 | small |
| M9 | The window size in `Env` | 0 | 3 | 0 | 3 | 2 / 0 / 1 | yes | No document before the roadmap | R-CORE-26 | small |
| M16 | Arcs, paths and strokes | 2 | 5 | 2 | 9 | 1 / 3 / 5 | yes | BL P2; strokes in no plan | R-CORE-13 | medium to large |
| M10 | Installable custom themes | 4 | 2 | 0 | 6 | 1 / 2 / 3 | yes | BL P2; D-API-06 | R-CORE-15 | medium |
| M18 | Navigator hooks: replace the stack, nested stacks, transition progress | 4 | 0 | 1 | 5 | 1 / 1 / 3 | yes | In part (`Navigator::reset`, BL 2.5 O-I1) | R-CORE-19 | medium |
| M21 | Gradient fills | 1 | 1 | 1 | 3 | 1 / 1 / 1 | yes | Spec §4.2, no item | R-CORE-13 | medium |
| M25 | Paragraph alignment and more text style fields | 1 | 0 | 1 | 2 | 1 / 1 / 0 | yes | No | R-CORE-29 (alignment), R-CORE-16 (style fields) | small (alignment), medium |
| M11 | `Flex` size options | 0 | 1 | 0 | 1 | 1 / 0 / 0 | yes (a core widget) | BL docs | R-CORE-9 | small |
| M13 | The locale (with changes) and high contrast in `Env` | 4 | 1 | 6 | 11 | 0 / 9 / 2 | yes | BL 2.5 O-I4 (`configChanges` only) | R-CORE-26 | small |
| M14 | The iOS host (I0 to I8) | 0 | 2 | 5 | 7 | 0 / 7 / 0 | yes | iOS spec §16 | R-IOS-1 to R-IOS-5 | large |
| M15 | Scale and rotation in `Transform` | 7 | 1 | 2 | 10 | 0 / 3 / 7 | yes | BL docs limit line | R-CORE-13 | medium |
| M17 | Embedded native views | 1 | 0 | 6 | 7 | 0 / 2 / 5 | yes | Roadmap 4 | R-PKG-8 | large |
| M19 | A shared test library | 0 | 3 | 0 | 3 | 0 / 3 / 0 | no: tooling | One helper in BL P2 | R-DX-1 | medium |
| M20 | Offscreen layers | 3 | 1 | 1 | 5 | 0 / 0 / 5 | yes | Spec §4.2 names blur; no item | R-CORE-27 | large |
| M22 | Styled spans in one paragraph | 3 | 0 | 0 | 3 | 0 / 2 / 1 | yes | No | R-CORE-16 | large |
| M23 | New intents (links, shortcuts, notification taps) delivered to plugins | 3 | 0 | 0 | 3 | 0 / 2 / 1 | yes | No | R-CORE-19 | small |
| M24 | The font-crate move with script itemisation (built 2026-12-21) | 0 | 1 | 2 | 3 | 0 / 2 / 1 | yes | BL OSS; D-TEXT-05 | R-OSS-4 | large |
| M29 | Bidi text and mirrored layout | 0 | 0 | 2 | 2 | 0 / 2 / 0 | yes | Bidi in BL docs; full support decided 2026-11-16 (D-LAYOUT-04) | R-CORE-18 | large |
| M26 | A debug inspection and automation hook | 3 | 0 | 0 | 3 | 0 / 0 / 3 | yes | No | R-DX-3 | medium |
| M27 | An embeddable host; iPad scenes | 3 | 0 | 0 | 3 | 0 / 0 / 3 | yes | In part (`framebind-host`, D-IOS-07) | R-CORE-28 | large |
| M28 | A headless entry point for Rust code | 2 | 0 | 0 | 2 | 0 / 1 / 1 | yes | No | R-CORE-32 | large |
| M30 | A custom layout delegate | 2 | 0 | 0 | 2 | 0 / 0 / 2 | yes | No | R-CORE-30 | medium |
| M31 | An aspect-ratio option in layout | 1 | 0 | 0 | 1 | 0 / 1 / 0 | yes | No; built 2026-12-14 (L1), not measured (D-SCOPE-29) | R-CORE-14 | small |
| M32 | An app-chosen font family | 0 | 0 | 1 | 1 | 0 / 1 / 0 | yes | No (D-TEXT-01 for the first-party app) | R-CORE-16 (opt-in, D-TEXT-08) | medium |
| M33 | Baseline alignment | 1 | 0 | 0 | 1 | 0 / 0 / 1 | yes | No | R-CORE-30 | medium |
| M34 | Several pointers in the gesture arena | 1 | 0 | 0 | 1 | 0 / 0 / 1 | yes | No | R-CORE-20 | medium |
| M35 | A public pipeline for app shaders | 1 | 0 | 0 | 1 | 0 / 0 / 1 | yes | No | R-CORE-27 | large |
| M36 | A public gesture recogniser API | 1 | 0 | 0 | 1 | 0 / 0 / 1 | yes | No | R-CORE-20 | medium |

**What the table changes.** M1 to M5 are all core work that no package can supply, and each blocks the first-party app: they come in phase 1, before the P3 plan. Against the order before 2026-11-15:
- **Accessibility roles (M1) are the largest single blocker**, with 19 rows, 7 of them in tier 1. No document planned them before today. `Role` is a closed enum in `framebind-core` with 11 variants and only one control role (`Role::Switch`), so no package can add a checkbox, radio, tab or menu role. New item R-CORE-24 in phase 1, ahead of P3.
- **Ranges, merged semantics and the core refusing disabled taps (M4)** move from phase 2 to phase 1: four tier 1 rows, most of them quick wins. The disabled taps were decided against on 2026-11-17 (D-A11Y-07).
- **Scroll phase and overscroll events (M7)** move ahead of P3: pull-to-refresh needs them. The public scroller core, the second half of M7, unblocks eight tier 3 rows and comes later.
- **The window size in `Env` (M9)** joins phase 1 as part of R-CORE-26: it is small and finishes two common rows.
- **App directories (M8)** move earlier: an app with a local database needs a path (R-OFF-4).
- **Images (M12)** joined tier 1 on 2026-11-16 (D-SCOPE-20) and now rank second, with 6 tier 1 rows. They come after the core primitives they need: results from another thread (M2), the host's lifetime (M5) and the wipe path for secret pictures (R-CORE-8).

### 4.7 Everything still to build, ranked

**The list.** Every capability in the parity map that is not Done, not Declined, not the app's work, not Not applicable and not deferred to the desktop parity map: 247 rows (tier 1: 71, tier 2: 78, tier 3: 98; on 2026-11-15 they were 61, 86 and 100). Generated by a script on 2026-11-15 from the three files' tables, and re-ranked by a script on 2026-11-16 after the maintainer's decisions, with each row's name exactly as in the parity map. A script checks that these 247 rows plus the 102 Done, 13 Declined, 16 app-owned, 10 Not applicable and 11 desktop-deferred rows make the parity map's 399.

**Native comparison (D-TEST-09).** Every row, when it is built, includes a native version of the same feature and a recorded benchmark against it, on Android and iOS (R-DX-7). The catch-up for features that exist today is in tier 1.

**How it is ranked.**
- **Tier 1, now.** What the first-party app needs to reach Android v1 (milestones 2.5, 1d, 3 and 4); the core work those depend on; and the completion check's quick wins, which cost little and finish common needs. The maintainer confirmed this definition on 2026-11-16 and moved four more lines into tier 1: images, variable row heights, nested navigators and paragraph alignment (D-SCOPE-20). The logical start and end edges of the layout API are in tier 1 too, because they rename public fields and must land before 0.1.0 (D-LAYOUT-04). The team builds tier 1 whatever outside packages appear.
- **Tier 2, next.** First the release line (ranks 2.1 to 2.7): the first public release, on five platforms and before Android v1 (D-OSS-17, D-OSS-21). Then what a typical product app needs that the first-party app does not strictly need: the autofill provider package, right-to-left, the rest of the common controls and screen structure, lists beyond variable rows, theming, text styling, localisation, the remaining common plugins; the iOS host with the iOS halves of tiers 1 and 2.
- **Tier 3, later.** Everything else, to full coverage.

Inside a tier the lines of work are ranked: core work that unblocks the most rows first (§4.6), then by how common the need is, as the two parity checks record it ("nearly every app" and "many" before "some" and "rare"). Rows that are built together form one line of work, with every row listed. "Where the code lives" is core or package (ours), as §2.2 decides; "tooling" and "project" are the team's own tools and documents. Each row gives its status and the core work it waits on (the M-numbers of §4.6). The size is the line's.

**Covered by.** Under §2.1, point 4, a community package that meets the criteria (D-SCOPE-18) takes a row off this list, and the listing (R-PKG-4) records it. The column is empty today: no outside package exists. Tier 1 rows and core work only the framework can provide never leave the list this way.

#### Tier 1

| Rank | Line of work | Where the code lives | Roadmap | Size | Covered by | Rows (status; core work it waits on) |
| --- | --- | --- | --- | --- | --- | --- |
| 1.1 | Frame-rate hint for the display | core | R-CORE-1 | medium | — | Refresh-rate control (`FlutterView.display`, platform hints) (planned) |
| 1.2 | Accessibility roles and states for standard controls | core | R-CORE-24 | small to medium | — | none of its own (core work; see §4.6) |
| 1.3 | Work off the UI thread, result delivered to a signal | core | R-CORE-2 | medium | — | Async results (`FutureBuilder`, `StreamBuilder`) (partial; M2); Background work (`Isolate`, `compute`) (partial; M2) |
| 1.4 | Window-level overlay layer | core | R-CORE-4 | medium | — | Modal routes and overlays (`Overlay`, `OverlayEntry`, `ModalRoute`) (planned; M3) |
| 1.5 | Numeric ranges, merged semantics, the core refusing disabled taps (not built, by decision of 2026-11-17: D-A11Y-07) | core | R-CORE-10 | medium | — | Merge and exclude (`MergeSemantics`, `ExcludeSemantics`) (done 2026-12-15; M4); Numeric ranges (`Semantics.value` with increase and decrease) (planned; M4); Disabled elements (partial; M4) |
| 1.6 | Host lifetime, failure and the start-up seam | core | R-CORE-7 | large | — | Error handling (`FlutterError.onError`, `ErrorWidget.builder`) (partial; M5); Surviving configuration changes (activity recreation) (partial; M5) |
| 1.7 | Adding an app or a plugin without editing framework files | core (build) | R-PKG-2 | medium | — | Plugin packages (federated plugins, `plugin_platform_interface`) (partial; M6); Build and run (`flutter run`, `flutter build`) (partial; M6) |
| 1.8 | Scroll phase and overscroll events | core | R-CORE-25 | small | — | Scroll notifications (`NotificationListener<ScrollNotification>`) (done 2026-12-12; M7) |
| 1.9 | App directories | package (ours) | R-OFF-4 | small | — | App directories (`path_provider`, first-party) (not planned) |
| 1.10 | Host values in `Env`: window size and lifecycle states | core | R-CORE-26 | small | — | `MediaQuery` (size, padding, text scale, brightness) (partial; M9); App lifecycle (`AppLifecycleListener`, `WidgetsBindingObserver`) (partial); Responsive layout (`LayoutBuilder`, `MediaQuery.sizeOf`, breakpoints) (partial; M9) |
| 1.11 | App-author gaps: forms, focus, sizes, show and hide, animated scroll, edit filter (the form lines and the focus handle built in milestone 2.5 part E, 2026-11-17) | core | R-CORE-9 | medium | — | `Container` (partial; M11); `Visibility`, `Offstage` (partial); `ScrollController` (offset, `jumpTo`, `animateTo`) (done 2026-12-14); Disabled buttons (`onPressed: null`) (partial); `TextFormField`, `Form` (validation, error text) (partial); Input formatters and max length (`inputFormatters`, `maxLength`) (partial); Focus (`FocusNode`, `FocusScope`, `requestFocus`) (partial); Hint and helper text (`InputDecoration.hintText`, `helperText`, `errorText`) (partial) |
| 1.12 | Logical start and end edges in the layout API (before 0.1.0: `Edges` and `Insets` had public `left` and `right` fields; since 2026-11-24 the sides are named start and end, `Insets` is `Offsets`, and mirroring stays with R-CORE-18) | core | R-CORE-18 | small | — | none of its own (API change for the right-to-left rows of rank 2.9) |
| 1.13 | Per-plugin executors and a cancel path | core | R-CORE-3 | medium | — | Background task queues (`makeBackgroundTaskQueue`) (planned) |
| 1.14 | Wipe path, clipboard and screen safety | core | R-CORE-8 | medium | — | Sensitive clipboard copies (partial; M5); Wipe on lock (caches, atlases, scene) (partial; M5); Overlay (tapjacking) protection (partial; part S) |
| 1.15 | Images: texture primitive, platform decoders through the host, the Rust-decoder experiment, cache, widget, density variants, rounded clips | core | R-CORE-12 | large | — | Images on the canvas (`drawImage`, `drawImageRect`) (planned; M12); Clips (`clipRect`, `clipRRect`, `clipPath`, `ClipRRect`) (partial; M16); Box decoration (`BoxDecoration`, `DecoratedBox`, `Container.decoration`) (partial; M12, M21); Image widget (`Image`, `Image.asset`, `Image.file`, `Image.network`, `Image.memory`) (planned; M12); Image formats (`dart:ui` codecs) (planned; M12); Image cache (`ImageCache`) (planned; M12); Resolution-aware images (`AssetImage` 1.0x, 2.0x, 3.0x) (not planned; M12) |
| 1.16 | Motion, power and reduce motion | core | R-CORE-6 | small | — | Reduce motion (`MediaQuery.disableAnimations`) (planned); Reduce motion (`MediaQuery.disableAnimations`) (planned) |
| 1.17 | Unit tests for a plugin's Kotlin half | core (host) | R-PKG-5 | small | — | Native-side plugin tests (partial) |
| 1.18 | Package conventions: channel names and metadata | core (rules) | R-PKG-9 | small | — | none of its own (package-path work) |
| 1.19 | Paragraph alignment | core | R-CORE-29 | small | — | Text alignment (`TextAlign`: start, end, center, justify) (planned; M25) |
| 1.20 | Nested navigators: tabs with their own stacks | core | R-CORE-19 | medium | — | Nested navigators (`Navigator` in a tab, `StatefulShellRoute`) (planned; M18) |
| 1.21 | P3: the second widget group, core part | core | R-CORE-11 | large | — | `RefreshIndicator` (pull to refresh) (done 2026-12-25; M7); `BottomNavigationBar`, `NavigationBar` (planned; M1); `TabBar`, `TabBarView` (planned; M1); `MenuAnchor`, `PopupMenuButton` (planned; M1, M3); `DropdownButton`, `DropdownMenu` (planned; M1, M3); `Checkbox` (planned; M1); `Radio` (planned; M1); `Switch` (planned); `BottomSheet`, `showModalBottomSheet` (planned; M3) |
| 1.22 | Common widgets package: app bar, search field, chips, empty state, segmented control | package (ours) | R-OFF-7 | small | — | `AppBar` (planned); `SegmentedButton`, `ToggleButtons` (partial; M1, M4); `SearchBar`, `SearchAnchor` (planned; M3); Chips (`Chip`, `FilterChip`, `InputChip`, `ChoiceChip`, `ActionChip`) (planned) |
| 1.23 | Variable row heights | core | R-CORE-14 | large | — | Variable row heights in a lazy list (done 2026-12-16) |
| 1.24 | Secure storage and biometrics | package (ours) | R-OFF-1 | large | — | Secure storage (`flutter_secure_storage`, community) (planned); Biometrics (`local_auth`, first-party) (planned); Secure storage, certificate pinning (planned) |
| 1.25 | Connectivity | package (ours) | R-OFF-9 | small | — | Connectivity (`connectivity_plus`, community) (not planned) |
| 1.26 | Open URL and share text | package (ours) | R-OFF-2 | small | — | Open URLs (`url_launcher`, first-party) (planned); Share (`share_plus`, community) (planned) |
| 1.27 | Generator for both halves of a plugin's interface | tooling | R-PKG-7 | medium | — | Message codec (`StandardMessageCodec`, `JSONMessageCodec`, `BinaryCodec`) (partial); Type-safe generated bindings (Pigeon, first-party) (planned) |
| 1.28 | More colour roles | core | R-CORE-15 | small | — | Colour schemes and Material 3 (`ColorScheme`) (partial; M10) |
| 1.29 | A debug overflow warning | core (debug) | R-DX-3 | small | — | Overflow handling (`OverflowBox`, `ClipRect`, the debug overflow stripe) (partial) |
| 1.30 | Implicit animation helpers | package (ours) | R-OFF-13 | small | — | Implicit animations (`AnimatedContainer`, `AnimatedOpacity`, `AnimatedPadding`, `TweenAnimationBuilder`) (partial) |
| 1.31 | Shared permissions plugin | package (ours) | R-OFF-3 | small | — | Runtime permissions (`permission_handler`, community package) (partial) |
| 1.32 | Device and package info | package (ours) | R-OFF-14 | small | — | Device and package info (`device_info_plus`, `package_info_plus`, community) (partial) |
| 1.33 | Haptics | package (ours) | R-OFF-10 | small | — | Haptics (`HapticFeedback`) (partial) |
| 1.34 | Store build, release baselines and start-up time | core (build, measuring) | R-APP-4, R-DX-5 | small | — | Startup time (partial); Release baselines (partial; M6); Android App Bundle (partial) |
| 1.35 | Renderer efficiency, stages 0 to 3: the measuring tools, the clamped clip, the opaque path with depth, partial redraw (in progress; stages 0b, 1 and 2 are the default, stage 3 is paused in the Lab state since 2026-11-30, and the focus is CPU efficiency) | core | R-CORE-33 | large | — | none of its own (core work; the parity map has no row for it, so no row count changes) |

#### Tier 2

| Rank | Line of work | Where the code lives | Roadmap | Size | Covered by | Rows (status; core work it waits on) |
| --- | --- | --- | --- | --- | --- | --- |
| 2.1 | Font crates to `harfrust` and `read-fonts`, with script itemisation (built 2026-12-21) | core | R-OSS-4 | large | — | Mixed scripts in one run (built; M24) |
| 2.2 | API stability promise and versioning | project | R-PKG-6 | medium | — | none of its own (package-path work) |
| 2.3 | CI for the public repository | tooling | R-OSS-8 | medium | — | CI and coverage (`flutter test --coverage`, CI recipes) (planned) |
| 2.4 | Public name, split, publishing, listing, first release | project | R-OSS-1, R-OSS-10, R-OSS-2, R-PKG-1, R-PKG-4, R-OSS-9 | large | — | Public repository (planned); Public name (planned); Published releases and versions (planned); Maturity (partial) |
| 2.5 | Command-line tool: new app, add, build, doctor | tooling | R-PKG-3 | medium | — | Project creation (`flutter create`) (built; M6); Environment check (`flutter doctor`) (built) |
| 2.6 | Fast restart (the fallback and first deliverable of the hot-reload work) | tooling | R-DX-4 | medium | — | Hot restart (planned) |
| 2.7 | Docs site, guides for the profiler and debugger, contribution guide, security policy | project | R-OSS-7 | medium | — | CPU profiler (DevTools) (not planned); Debugger (DevTools debugger, IDE breakpoints) (not planned); Governance (not planned); Community and contributors (not planned); Learning material (partial); Support and security disclosure (not planned) |
| 2.8 | Autofill provider package: an app built on the framework as an Android autofill service | package (ours) | R-OFF-23 | large | — | none of its own (no Flutter row; see roadmap R-OFF-23) |
| 2.9 | Right-to-left: bidirectional text and mirrored layout (the start and end API is rank 1.12) | core | R-CORE-18 | large | — | Text direction and RTL layout (`Directionality`, `TextDirection.rtl`) (planned; M29); Bidirectional text (Arabic, Hebrew) (planned; M13, M24); Right-to-left locales (planned; M13, M29) |
| 2.10 | Aspect-ratio option in layout | core | R-CORE-14 | small | — | `AspectRatio` (done 2026-12-14; M31) |
| 2.11 | The locale in `Env`, with changes | core | R-CORE-26 | small | — | Locale switching (`Localizations.override`, `Localizations.localeOf`) (not planned; M13) |
| 2.12 | Built-in strings localised | core | R-CORE-17 | medium | — | Built-in widget strings (`flutter_localizations`, `GlobalMaterialLocalizations`) (planned; M5, M13) |
| 2.13 | The iOS host, I0 to I12, with the iOS halves of tier 1 and 2 | core | R-IOS-1 to R-IOS-9 | large | — | Scroll physics per platform (`ScrollPhysics`, `ScrollBehavior`) (partial; M14); Platform adaptation (`Theme.platform`, `defaultTargetPlatform`) (planned; M14); iOS screen reader (VoiceOver) (planned; M14); iOS side of plugins (Swift, Objective-C) (planned; M14); iOS (planned; M14); A host contract for new platforms (partial; M14); Building iOS code without a device (planned; M14) |
| 2.14 | Golden images | tooling | R-DX-2 | medium | — | Golden image tests (`matchesGoldenFile`) (planned) |
| 2.15 | Drawing: arcs, paths, gradients, scale and rotation | core | R-CORE-13 | large | — | Arcs (`drawArc`) (planned; M16); Paths (`Path`, `drawPath`) (planned; M16); Gradients (`LinearGradient`, `RadialGradient`, `SweepGradient`) (planned; M21); Scale and rotation (`Transform.scale`, `Transform.rotate`, `Matrix4`) (planned; M15); `CircularProgressIndicator` (partial; M16); Scale and rotation animations (`ScaleTransition`, `RotationTransition`) (planned; M15) |
| 2.16 | Shared test library and guideline checker | tooling | R-DX-1 | medium | — | Guideline tests (`meetsGuideline`: tap targets, labels, contrast) (partial; M19); Widget tests (`testWidgets`, `WidgetTester`, `find`, `pumpWidget`) (partial; M19); Accessibility tests (`ensureSemantics`, `meetsGuideline`) (partial; M19) |
| 2.17 | Navigation extras: results, transitions, replacing the stack, the link hook | core | R-CORE-19 | medium | — | Page transitions (`MaterialPageRoute`, `CupertinoPageRoute`, `PageRouteBuilder`) (partial; M15); Returning a result (`Navigator.pop(result)`) (partial) |
| 2.18 | Custom themes: constructors, installing, per-widget overrides | core | R-CORE-15 | medium | — | Theme data (`ThemeData`, `Theme.of`) (partial; M10); Per-widget themes (`FilledButtonTheme`, `Theme` on a subtree) (partial: `theme_override`; M10) |
| 2.19 | A focused widget claiming keys | core | R-CORE-10 | medium | — | Hardware keys (`KeyboardListener`, `HardwareKeyboard`) (partial; M4) |
| 2.20 | Slider | core | R-CORE-22 | medium | — | `Slider` (built 2026-12-15, not measured; M1, M4) |
| 2.21 | Date and time pickers | package (ours) | R-OFF-6 | medium | — | `showDatePicker`, `DatePickerDialog` (planned; M1, M3, M4, M13); `showTimePicker` (planned; M1, M3, M4, M13); Locale-aware pickers (planned; M3, M13) |
| 2.22 | Core widget additions: outlined button, list tile, long-press context menu | core | R-CORE-31 | small | — | `OutlinedButton` (not planned); Popovers and context menus (`CupertinoContextMenu`, `ContextMenuRegion`) (not planned; M3); `ListTile` (not planned) |
| 2.23 | Widget extras and icons: scaffold, floating action button, badge, avatar, expansion tile, more icons | package (ours) | R-OFF-12 | small | — | `Scaffold` (not planned); `FloatingActionButton` (and `.extended`) (not planned); `Badge` (not planned); Icon set (`Icons`, `CupertinoIcons`) (partial); `CircleAvatar` (not planned; M12); `ExpansionTile`, `ExpansionPanelList` (not planned; M1) |
| 2.24 | Lists and paging: pager (the lazy grid and the grid helper are built in `framebind-widgets`, D-VIEW-17) | package (ours) | R-OFF-11 | small | — | `GridView` (non-scrolling grids, `SliverGrid`) (partial); Lazy grid (`GridView.builder`) (done 2026-12-25); `PageView` (not planned) |
| 2.25 | Switch animations | package (ours) | R-OFF-13 | small | — | Switch animations (`AnimatedSwitcher`, `AnimatedCrossFade`) (not planned) |
| 2.26 | Text styling: spans, style fields, an app-chosen font family (opt-in) | core | R-CORE-16 | large | — | Rich text (`Text.rich`, `RichText`, `TextSpan`) (not planned; M22); Italic, underline, strike-through, letter and word spacing, shadows (`TextStyle`) (not planned; M22, M25); Bundled fonts (`pubspec.yaml` `fonts:`, `fontFamily`) (planned; M32) |
| 2.27 | Localisation package: message catalogues, plurals, date and number formats | package (ours) | R-OFF-15 | medium | — | Message catalogues (`gen-l10n`, ARB files, `AppLocalizations`) (not planned; M13); Plurals and selects (`intl` `Intl.plural`, ICU syntax) (not planned); Date and number formats (`DateFormat`, `NumberFormat`) (not planned; M13) |
| 2.28 | App-defined inherited values (built 2026-12-16) | core | R-CORE-9 | medium | — | Inherited values (`InheritedWidget`, `InheritedModel`, `Provider.of`) (done 2026-12-16) |
| 2.29 | Key-value storage and file picker | package (ours) | R-OFF-4 | small | — | File picker (`file_selector`, first-party; `file_picker`, community) (not planned; M8); Key-value storage (`shared_preferences`, first-party) (not planned; M8) |
| 2.30 | Image picker and local notifications | package (ours) | R-OFF-3 | medium | — | Image picker (`image_picker`, first-party) (planned; M12); Local notifications (`flutter_local_notifications`, community) (planned) |
| 2.31 | Platform HTTPS package and network images | package (ours) | R-OFF-5 | medium | — | Network images and their cache (`Image.network`; `cached_network_image` package) (planned; M12); Network image cache (planned; M12) |
| 2.32 | Routing and deep links | package (ours) | R-OFF-17 | medium | — | Deep links and app links (`go_router`, Android App Links, iOS Universal Links) (not planned; M18, M23) |
| 2.33 | Push notifications (while running; taps through the link hook) | package (ours) | R-OFF-21 | medium | — | Push notifications (`firebase_messaging`, Firebase package) (not planned; M23, M28) |
| 2.34 | Embedded native views | core | R-PKG-8 | large | — | Platform views (`AndroidView`, `UiKitView`) (planned; M5, M17) |
| 2.35 | Web view | package (ours) | R-OFF-22 | large | — | Web view (`webview_flutter`, first-party) (planned; M17) |
| 2.36 | On-device test driver | tooling | R-DX-6 | medium | — | On-device integration tests (`integration_test`) (planned) |

#### Tier 3

| Rank | Line of work | Where the code lives | Roadmap | Size | Covered by | Rows (status; core work it waits on) |
| --- | --- | --- | --- | --- | --- | --- |
| 3.1 | A public scroller core | core | R-CORE-25 | medium | — | none of its own (core work; see §4.6) |
| 3.2 | Offscreen layers and effects: group opacity, blur, colour filters, blend modes, cached layers, app shaders | core | R-CORE-27 | large | — | Image filters and blur (`ImageFilter.blur`, `BackdropFilter`) (planned; M20); Blend modes (`BlendMode`) (not planned; M20); Colour filters (`ColorFilter`, `ColorFiltered`) (not planned; M20); Custom fragment shaders (`FragmentProgram`) (not planned; M35); Opacity (`Opacity`, `saveLayer` with alpha) (partial; M20); Layers and repaint isolation (`RepaintBoundary`, `saveLayer`) (not planned; M20) |
| 3.3 | Drawing extras: ellipses, stroke caps and dashes, per-side borders | core | R-CORE-13 | medium | — | Circles and ovals (`drawCircle`, `drawOval`) (partial; M16); Lines and polylines (`drawLine`, `drawPoints`) (partial; M16); Borders (`Border`, `BorderSide`, `ShapeBorder`) (partial) |
| 3.4 | Layout extras: baseline, column wrap, fractional alignment, percentage children, custom layout, layout builder | core | R-CORE-30, R-CORE-14 | medium | — | Main and cross alignment (`MainAxisAlignment`, `CrossAxisAlignment`) (partial); `Wrap` (partial); `Align`, `Center` (partial); `FractionallySizedBox` (partial); Baseline alignment (`Baseline`, `CrossAxisAlignment.baseline`) (not planned; M33); `LayoutBuilder` (partial; M9); `CustomMultiChildLayout`, `CustomSingleChildLayout`, `Flow` (not planned; M30) |
| 3.5 | Scroll extras: slivers, nested scrolling, scroll indicator | core | R-CORE-25, R-CORE-31 | large | — | `CustomScrollView` and slivers (`SliverList`, `SliverGrid`, `SliverAppBar`, `SliverPersistentHeader`) (not planned; M7); `Scrollbar`, `CupertinoScrollbar` (not planned); Nested scrolling (`NestedScrollView`) (partial; M7) |
| 3.6 | Lists and paging, part 2: carousel, reorderable list, animated list (sticky headers are built in `framebind-widgets`, D-VIEW-17) | package (ours) | R-OFF-11 | medium | — | `ReorderableListView` (not planned; M7); Sticky headers (`SliverPersistentHeader`, `pinned`) (done 2026-12-26); `CarouselView` (not planned; M12); `AnimatedList` (not planned; M7) |
| 3.7 | Widget extras, part 2: banner, stepper, tooltip, drawer, navigation rail, collapsing bar, autocomplete, range slider, table, fitted box | package (ours) | R-OFF-12, R-OFF-18 | medium | — | `FittedBox` (not planned; M15); `Table` (not planned; M1, M30); `SliverAppBar` (collapsing) (not planned; M7, M15); `NavigationRail` (not planned); `Drawer`, `NavigationDrawer` (not planned; M3); `RangeSlider` (not planned; M1, M4); `Autocomplete` (not planned; M1, M3, M4); `MaterialBanner` (not planned); `Tooltip` (not planned; M1, M3); `Stepper` (not planned) |
| 3.8 | Cupertino look package | package (ours) | R-OFF-16 | large | — | Adaptive constructors (`Switch.adaptive`, `Slider.adaptive`) (not planned); `CupertinoPageScaffold`, `CupertinoNavigationBar`, `CupertinoSliverNavigationBar` (not planned; M7, M15); `CupertinoTabScaffold`, `CupertinoTabBar` (not planned; M1, M18); `CupertinoButton` (not planned); `CupertinoSwitch`, `CupertinoCheckbox`, `CupertinoRadio` (not planned; M1); `CupertinoSlider`, `CupertinoSlidingSegmentedControl` (not planned; M1, M4); `CupertinoTextField`, `CupertinoSearchTextField` (not planned); `CupertinoAlertDialog`, `CupertinoActionSheet` (not planned; M3); `CupertinoDatePicker`, `CupertinoPicker`, `CupertinoTimerPicker` (not planned; M1, M4, M15); `CupertinoActivityIndicator` (not planned); `CupertinoListSection`, `CupertinoListTile`, `CupertinoFormSection` (not planned); `CupertinoSliverRefreshControl` (not planned; M7) |
| 3.9 | Text extras: inline widgets, selectable text, overflow choices, variable-font axes, Thai line breaking | core | R-CORE-16 | large | — | Inline widgets in text (`WidgetSpan`) (not planned; M22); Max lines and ellipsis (`maxLines`, `TextOverflow.ellipsis`) (partial); Variable fonts (`FontVariation`) (partial; M24); Selectable text (`SelectableText`, `SelectionArea`) (not planned); Line breaking for CJK and Thai (partial; M13) |
| 3.10 | Animation extras: custom curves, friction, animated layout, Hero, vector animation, animated icons | core and package (ours) | R-CORE-21, R-OFF-13, R-OFF-20 | large | — | `Hero` (not planned; M3, M15, M18); Tweens and curves (`Tween`, `CurvedAnimation`, `Curves`) (partial); Physics (`SpringSimulation`, `FrictionSimulation`, `GravitySimulation`) (partial); Animated layout (`AnimatedSize`, `AnimatedPositioned`, `AnimatedAlign`) (partial); Lottie and Rive (packages) (not planned; M15, M16, M21); Animated icons (`AnimatedIcon`) (not planned; M16) |
| 3.11 | Input extras: multi-touch, raw pointer events, recognisers, stylus, focus traversal, drag and drop, ripple | core and package (ours) | R-CORE-20, R-OFF-12 | medium | — | Scale and rotation (`onScaleUpdate`) (not planned; M15, M34); Custom recognisers (`RawGestureDetector`, `GestureRecognizer` subclasses) (not planned; M36); Raw pointer events (`Listener`) (partial); Drag and drop (`Draggable`, `DragTarget`, `LongPressDraggable`) (not planned); Ink ripple (`InkWell`, `InkRipple`) (partial); Focus traversal (`FocusTraversalGroup`, `FocusTraversalOrder`) (partial); Stylus (`PointerDeviceKind.stylus`, pressure, tilt; Scribble) (partial) |
| 3.12 | Theme extras: seed colours, dynamic colour, high contrast, system bars | core and package (ours) | R-OFF-19, R-CORE-26 | medium | — | Seed colours (`ColorScheme.fromSeed`) (not planned; M10); Dynamic colour (`dynamic_color` package) (not planned; M10); System bars (`SystemChrome.setSystemUIOverlayStyle`, `setEnabledSystemUIMode`) (partial); High contrast (`MediaQuery.highContrast`) (not planned; M10, M13) |
| 3.13 | Declarative routing | package (ours) | R-OFF-17 | medium | — | Declarative routing (`Router`, `go_router` first-party package) (not planned; M18) |
| 3.14 | Device plugins, part 2: sensors, orientation lock, foldables, quick actions, root detection, sign-in | package (ours) | R-OFF-14 | medium | — | Orientation lock (`SystemChrome.setPreferredOrientations`) (not planned); Foldables (`MediaQuery.displayFeatures`) (not planned); Sensors (`sensors_plus`, community) (not planned); Sign-in (`google_sign_in`, first-party) (not planned); Quick actions (`quick_actions`, first-party) (not planned; M23); Root and jailbreak detection (not planned) |
| 3.15 | Camera, video, maps, payments, animated images, external textures, vector graphics | package (ours) and core | R-OFF-3, R-OFF-8, R-OFF-22, R-OFF-20, R-CORE-12 | large | — | Vector graphics (`flutter_svg` package; first-party `vector_graphics`) (partial; M16); Animated images (GIF, animated WebP) (not planned; M12); Video (`video_player`, first-party package) (planned; M17); External textures (`Texture` widget) (not planned; M12, M17); Camera (`camera`, first-party) (planned; M12, M17); Maps (`google_maps_flutter`, first-party) (planned; M17); In-app purchase (`in_app_purchase`, first-party) (planned); Video player (`video_player`, first-party) (planned; M17) |
| 3.16 | Headless entry point and background work | core | R-CORE-32 | large | — | Background execution (`workmanager`, community; background isolates) (not planned; M28) |
| 3.17 | Embeddable host, iPad scenes, custom embedders | core | R-CORE-28 | large | — | Add to an existing native app (add-to-app) (not planned; M27); iPad layouts, multiple windows, Split View (not planned; M27); Embedded and custom embedders (not planned; M27) |
| 3.18 | OpenGL fallback renderer (Android part); not scheduled since 2026-11-19, so its rank is a place, not a date | core | R-CORE-23 | large | — | Fallback renderer (planned, not scheduled) |
| 3.19 | Tooling beyond the basics: inspector, semantics debugger, driver tests, timeline, heap view, size tool, profile mode, flavours, the hot-reload spike | tooling | R-DX-3, R-DX-4, R-DX-5, R-DX-6, R-PKG-3 | large | — | Semantics debugger (`showSemanticsDebugger`) (not planned; M26); Hot reload (planned); Widget inspector (DevTools) (not planned; M26); Performance view and overlay (DevTools, `showPerformanceOverlay`) (partial); Memory view (DevTools) (partial); App size tool (DevTools) (partial); Build modes (debug, profile, release) (partial); Flavours (`--flavor`, `--dart-define`) (not planned; M6); Driver tests (`flutter_driver`, Patrol, community) (not planned; M26) |
| 3.20 | Text fields receiving autofill from another provider (opt-in hints per field) | core (host API) | R-APP-5 | small | — | Autofill (`AutofillGroup`, `autofillHints`) (not planned) |
| 3.21 | Hiring pool (nothing to build; follows adoption) | project | R-OSS-7 | none | — | Hiring pool (not planned) |

## 5. Sequencing

The decided order (status.md "Next, in order"; D-SCOPE-07, D-SCOPE-08, D-OSS-01, D-OSS-02, D-OSS-09): milestone 2.5 (with per-plugin executors), then P3, then the rest of Android v1 (1d, 3, 4, and roadmap item 11, the frame-rate hint, which was first in this order until the maintainer moved it later on 2026-11-16; D-ANIM-05), with the iPhone (since 2026-12-05, D-IOS-01), Linux and Windows (since 2026-12-11, D-DESKTOP-04) and the Mac (since 2026-12-14, D-OSS-20) built beside that work, and the first public release, on all five platforms, once its steps are done and before Android v1 (D-OSS-17, D-OSS-21). Everything else in this section is proposed and says so. The phases follow the tiers of §4.7: phases 0 to 3 build tier 1, phase 4 is the release (the first lines of tier 2), phase 5 builds the rest of tier 2, and phase 6 is tier 3 and the rest of the desktop work.

**What the first public release contains, and what it does not** (D-OSS-09, D-API-12). Version 0.1.0 of every framework crate and artifact, one version number for all, published under the public name. It contains: the hosts for Android, the iPhone, the Mac, Linux on Wayland and Windows (D-OSS-21), and the framework crates as tier 1 leaves them (with images, variable row heights, nested navigators, paragraph alignment and the logical start and end edges); the team's tier 1 packages (secure storage and biometrics, open URL and share, app directories, connectivity, permissions, device info, haptics, the common widgets and the motion helpers); the plugin generator; the app manifest and Gradle convention plugins; the Kotlin test support; a changelog and the stability policy for 0.x; CI on the public repository. It does not contain: X11 (a 0.1.x release), the desktop widgets that are not finished (the release notes name them), tier 2 and tier 3 capabilities (right-to-left text and layout beyond the start and end API, drawing, custom themes, localisation, the autofill provider package, pickers, slider), hot reload, and a 1.0 promise (when 1.0 comes is open, §8). Before 1.0, a minor version may break the API, and every break is listed in the changelog.

### Phase 0: now

- **Order: decided** for R-DX-7 part one (the native twin of the gallery, the comparison script and the release baselines; approved 2026-11-16, in progress). R-CORE-1 was first here until 2026-11-16, when the maintainer moved it to phase 3 (D-ANIM-05). **Proposed** beside it, because each is small and touches nothing R-DX-7 touches: R-PKG-5 (the team's plugins need Kotlin tests), R-PKG-9 (the team's packages and R-PKG-2's check need the naming rule and metadata), R-OSS-5 (the release needs the tests' font inside the repository). **In progress beside it, since 2026-11-22:** R-CORE-33, the renderer efficiency stages (its placement in phase 0 and tier 1 is decided, the maintainer, 2026-11-29; §8, question 21): the design is approved, stage 0 (the tools) is built, stages 0b, 1 and 2 are built and the default, stage 3 is built and paused in the Lab state (2026-11-30), and the renderer work has moved to CPU efficiency. Its comparisons with a native app run against the twins R-DX-7 builds.
- **An app developer gains:** measured numbers against a native app; Kotlin plugin halves that can be unit-tested; a naming rule for channels; a cheaper frame for the same pixels, and the renderer switches and the frame report to read it on their own screens (R-CORE-33).
- **Exit:** R-DX-7 part one done with release baselines of both apps; the proposed items done or explicitly deferred by the maintainer; R-CORE-33's stages 2 and 3 made the default or left in the Lab state with a recorded reason.

### Phase 1: the first real slice (milestone 2.5)

- **Order: decided** for R-APP-1 with R-CORE-3 (roadmap 10 "must land with that transport") and the backlog's 2.5 section (R-CORE-4 to R-CORE-8); R-CORE-2, R-CORE-24 and R-CORE-26's window size and lifecycle states in tier 1 (D-SCOPE-16); the wiring mechanism of R-PKG-2, one manifest per app (D-PLUGIN-09). **Proposed:** R-PKG-2 as the first step of 2.5, because 2.5 adds a second app and the backlog records that a second app cannot be wired without editing framework files; R-CORE-10's ranges, merged semantics and disabled taps; the form gaps of R-CORE-9 that a form needs first (`Button` enabled with a dimmed look, error text, a focus handle) and its other quick wins.
- **An app developer gains:** a second app beside the gallery with no edits to framework files; results from a Rust thread delivered to a signal; slow plugins that no longer block each other; dialogs, snackbars and menus placed against the window; controls announced with their real roles; a host that survives activity recreation and fails visibly.
- **Exit:** the first-party app runs on the phone; the gallery and the first-party app both build from their own folders with no edit to `scripts/` or `android/host`; the 2.5 backlog items are closed or moved with a recorded reason.

### Phase 2: widgets for the screens (P3)

- **Order: decided** for P3 before milestone 3; the split of P3 into a core part (R-CORE-11) and the common widgets package (R-OFF-7, D-SCOPE-17); R-CORE-25's scroll events (D-SCOPE-16); nested navigators (R-CORE-19) and paragraph alignment (R-CORE-29) in tier 1 (D-SCOPE-20); the logical start and end edges (R-CORE-18) in tier 1 (D-LAYOUT-04). **Proposed:** the scroll events, nested navigators and paragraph alignment before the P3 widgets that use them (pull-to-refresh, tabs, the empty state); the start and end edges before P3, so its widgets are written against them; R-CORE-10's key claiming beside it; the remaining tier 1 quick wins: more colour roles (R-CORE-15), an overflow warning (R-DX-3), implicit animation helpers (R-OFF-13), the permissions plugin (R-OFF-3), device info (R-OFF-14), haptics (R-OFF-10).
- **An app developer gains:** switch, checkbox, radio, menu or dropdown, bottom sheet, tabs with a stack each and a bottom bar, pull-to-refresh, centred and justified paragraphs; app bar, chips, a search field, an empty state and a segmented control as a package.
- **Exit:** every P3 widget meets the component contract with a gallery page; the common widgets package builds from public API only.

### Phase 3: the rest of Android v1 (1d, 3, 4)

- **Order: decided** for 1d, then 3, then 4. Secure storage and biometrics with 1d, open URL and share with 3 (CD §6); images (R-CORE-12) and variable row heights (R-CORE-14) in tier 1 (D-SCOPE-20). **Proposed:** app directories (R-OFF-4) and connectivity (R-OFF-9) early, since an app with local data needs a path and a network signal; images and variable row heights before milestone 3, whose screens use them, with R-CORE-12's decoder experiment first; R-PKG-7 (the generator) once the 1d and 3 plugins exist, since tiers 1 and 2 hold about seventeen plugins, each with a Kotlin and later a Swift half; the R-PKG-8 spec and its feasibility spike (no build), because its answer may touch the host's surface design; R-DX-2 before the iOS phase, since I1 compares Metal with Vulkan frames.
- **An app developer gains:** images, lists with rows of any height; secure storage, biometrics, open URL, share, app directories and connectivity packages; a generator for new plugins; store-ready signing and App Bundle builds; release-build baselines.
- **Exit:** every tier 1 item is done, or deferred with a recorded reason.

### Phase 4: the first public release (0.1.0, five platforms)

- **Order: decided** that the release comes once its steps are done, before Android v1 (D-OSS-17), on Android, the iPhone, the Mac, Linux and Windows (D-OSS-21); one version for all framework crates, starting at 0.1.0 (D-API-12); CI for the public repository from the release (D-TEST-08). **In it:** the public name and the rename (R-OSS-1, done on 2026-11-16; what remains is R-OSS-10), the repository split (R-OSS-2), the Android pieces out of the `framebind-*` crates (R-OSS-3), the font-crate move (R-OSS-4), licences and notices (R-OSS-6), CI (R-OSS-8), the stability policy and its "API before publishing" list (R-PKG-6), the patched adapter reaching outside workspaces (R-PKG-0), publishing (R-PKG-1), the package listing (R-PKG-4) and the release itself (R-OSS-9); the test font inside the repository (R-OSS-5) was already in phase 0. The shared host crate `framebind-host` (R-IOS-1) is done. **Proposed:** the docs site (R-OSS-7), the command-line tool (R-PKG-3) and its fast-restart command (R-DX-4) with the release, as before.
- **An app developer gains:** crates on crates.io and a host artifact on Maven under the public name, a package listing, a command-line tool with fast restart, a docs site, a stated policy for 0.x, CI on the public repository.
- **Exit:** R-OSS-9's checklist complete; an app outside this repository builds against the published framework.

### Phase 5: tier 2, and the iPhone

- **The iPhone's host is built** (Metal, touch, text input, clipboard, VoiceOver, the plugins; run on two Test Lab iPhones by scripted tests, not measured). It ships with 0.1.0, in phase 4.
- **Order: decided** for right-to-left in full in tier 2 (D-LAYOUT-04); the autofill provider package early in tier 2 (D-PLUGIN-10). **Proposed:** the autofill provider package (R-OFF-23) first: it may start beside phase 4; then tier 2 in the order of §4.7, each plugin with its halves for every platform. Each step ships as a 0.x minor version.
- **An app developer gains:** an app that fills other apps' sign-in forms as an autofill provider; the same app on iPhone (checked through Mac Catalyst until a device exists, D-IOS-14), plugins with Swift halves, VoiceOver; right-to-left languages, custom themes, drawing, localisation, richer lists and text, the remaining common plugins.
- **Exit:** I11 done (every line of host contract §18 ticked with evidence or "waits for a device"); tier 2's core lines done.

### Phase 6: tier 3 and desktop

- **The desktop hosts ship with 0.1.0, in phase 4** (D-OSS-21): the Mac is built, Linux and Windows are in progress. What stays here is the desktop widget set (D-SCOPE-31), X11 and packaging. **Order: decided** for a hot-reload attempt, starting with a feasibility spike (D-SCOPE-15). **Proposed:** tier 3 in the order of §4.7, with the hot-reload spike in it unless something needs it earlier; R-CORE-23 not scheduled (decided 2026-11-19: no date; looked at again only when a device or user shows Vulkan missing or broken, D-RENDER-05).
- **An app developer gains:** effects, the long tail of widgets and plugins, autofill into the framework's own fields, desktop apps, and hot reload if the spike finds a way.
- **Exit:** per item.

### 5.1 Where the new strategy conflicts with the earlier order

1. **P3's long widget list against "a small core".** P3 (CD §5.4) puts eleven widgets into `framebind-widgets` before milestone 3. Under the placement rule (§2.2), seven pass the core test (they need the overlay layer, the scroll view's internals or core accessibility roles); the app bar, chip, search field and empty state are composition of public items. **Resolution, decided 2026-11-16 (D-SCOPE-17):** keep the timing and change only the home of those four: the common widgets package (R-OFF-7).
2. **The package path against D-OSS-02 (no release until the app works).** Publishing and the listing cannot come before the release. **Resolution:** they come with the release (phase 4 since 2026-11-16); see conflict 7. D-OSS-09 reads D-OSS-02's "fully working" as the Android v1 app.
3. **The generator (roadmap 3: "after Android v1, before the open-source release").** Its precondition, "enough real plugins", is met once 1d and 3 add secure storage, biometrics, open URL and share. **Proposed:** start it inside phase 3.
4. **Embedded native views (roadmap 4: "after Android v1") against the memory design.** The host draws into the window's own surface with hardware acceleration off for the activity (D-MEM-01). Whether an Android `WebView` or map view can draw at all in such an activity, and at what memory cost, is unknown. **Proposed:** the spec and a feasibility spike in phase 3 (no build); the build in phase 5, since a web view is a tier 2 need.
5. **Roadmap 2 places the pickers in `framebind-widgets`.** **Decided 2026-11-16:** a package (R-OFF-6, D-SCOPE-17).
6. **R-PKG-2 moves build configuration** (`scripts/build-android.sh`, Gradle files), which needs the maintainer's approval (AGENTS.md rule 4). The mechanism is decided (one manifest per app, D-PLUGIN-09); doing it with 2.5 is proposed, and each build-file change still needs the approval.
7. **The team builds everything (2026-11-15) against "the package path first".** Earlier on 2026-11-15 the maintainer approved putting the package path at the front, because others would fill the gaps. The same day the maintainer decided that nothing waits for others. That reverses the part of the approval that relied on others (D-SCOPE-14). Self-extension stays a first-class option for others. Each package-path item, re-ranked on its own merits:

   | Item | Case | Phase before | Phase now | Why |
   | --- | --- | --- | --- | --- |
   | R-PKG-2 app and plugin wiring | the team's own need | 1 | 1 | The first-party app is a second app; the team's packages are added to apps the same way |
   | R-PKG-5 Kotlin plugin tests | the team's own need | 0 | 0 | Tier 1 holds about ten plugins with Kotlin halves |
   | R-PKG-9 conventions and metadata | the team's own need | 0 | 0 | R-PKG-2's consistency check reads the metadata; the team's packages use the reserved prefix |
   | R-PKG-7 generator | the team's own need | 3 | 3 | Tiers 1 and 2 hold about seventeen plugins, each with two halves to keep in step; the generator saves more than it costs |
   | R-PKG-8 native views | a capability (tier 2) | 3 (spec), 6 (build) | 3 (spec), 5 (build) | A web view is a tier 2 need |
   | R-PKG-0 patched adapter outside workspaces | outside authors | 0 | 4 (the release) | Built 2026-12-23: a crate of its own, so no workspace needs a patch entry |
   | R-PKG-6 stability promise | outside authors | 0 | 4 (the release) | A promise to outside authors; the team's packages move with the framework in one repository. Its "API before publishing" list is still fixed before 0.1.0 |
   | R-PKG-3 command-line tool | outside authors | 2 | 4 (the release) | The team creates its two apps by hand once R-PKG-2 exists |
   | R-PKG-1 publishing, R-PKG-4 listing | outside authors | 5 | 4 (the release) | Unchanged in substance; the release moved before iOS on 2026-11-16 (D-OSS-09); the listing also records covering packages (§2.1) |
   | R-IOS-9 package path on iOS | the team's own need | 4 | 5 | The team's packages need their Swift halves added the same way |

   ("Phase now" was updated on 2026-11-16, when the release became phase 4 and iOS phase 5.)

8. **The release right after Android v1 (D-OSS-09) against the order before 2026-11-16.** It resolves §8's former question 2 (release before or after iOS). It creates these conflicts:
   - **R-OSS-3 depends on I0.** The Android pieces of the `framebind-*` crates move into the layer that I0 (R-IOS-1) creates, and I0 was the first step of iOS. **Proposed:** do I0 before the split; it is a pure move with no iOS code and a phone check (D-IOS-07 asks only that it precede the iOS host). The alternative is to move the pieces into `framebind-android` now and again at I0. §8, question 18.
   - **API-shaping work before 0.1.** Phase 5's old plan landed R-CORE-13, R-CORE-14, R-CORE-15 and R-CORE-17 before 0.1, because a break after publishing costs every outside author. With the release before tier 2, that would pull most of tier 2 forward. **Resolution:** before 0.1.0 only the "API before publishing" list (R-PKG-6) and the logical start and end edges (R-CORE-18, tier 1); the rest arrives later as additions where possible, and as listed breaks in a 0.x minor version where not (D-API-12).
   - **The plugin interface is published before its second platform.** The old recommendation waited for I8 so that the Swift half proved the interface first. **Accepted:** if the Swift half needs a change to the plugin API or the wire format, it is a breaking 0.x minor version with a changelog entry and a migration note (D-API-12).
   - **The font-crate move is on the release's path.** R-OSS-4 (large) was tier 2 beside iOS; it came before 0.1.0, because the two unmaintained crates had to leave `deny.toml`'s ignores before publishing (BL OSS). Built 2026-12-21.
   - **CI starts with the release, not before it.** The split itself is checked by hand, as today (D-TEST-08); R-OSS-8 lands with the new repository.
   - **The documents that said "iOS, then the release"** (`status.md`, `framework.md`, `AGENTS.md`, the guides) were updated on 2026-11-16.

### 5.2 Placement differences between the planning documents, resolved

The three documents written on 2026-11-15 placed some capabilities differently. Each is resolved here with the test of §2.2 (core only if it needs engine access no public API gives, or nearly every app needs it and a package version would split the ecosystem). All are **Proposed** unless the row says "decided"; the maintainer decided the app bar, the bundled fonts and the image decoders on 2026-11-16.

| Capability | The documents said | Resolution (Proposed) | Reason |
| --- | --- | --- | --- |
| App bar | Roadmap: core (R-CORE-11). Completion check: package | Package (ours), in R-OFF-7; decided 2026-11-16 (D-SCOPE-17) | Built only from public items (`row`, `text`, `icon_button`, `Role::Heading`, `Navigator::can_pop`, `Env::safe_area`); the team keeps the one package, so nothing splits |
| Haptics | Roadmap: core (R-CORE-20). Completion check: package | Package (ours), R-OFF-10, tier 1 quick win | `performHapticFeedback` through `PluginHost.activity` needs nothing from the core. If built-in widgets come to need haptic feedback, a host-level call moves into the core then |
| App directories | Triage: now, for milestone 1d. Roadmap: after v1 | Package (ours), R-OFF-4, before milestone 1d | A local database needs a path, and no document said where it comes from |
| Connectivity | Triage: official package, now. Roadmap §7: community | Package (ours), R-OFF-9, before milestone 1d | An app that works offline needs to know when the network is back. Under §2.1 the official and community distinction is gone |
| Bundled fonts | Triage: core, opt-in. Roadmap §4.3: not planned (D-TEXT-01) | Decided 2026-11-16: an opt-in for any app; system fonts stay the default and the first-party app keeps them (D-TEXT-08) | Reverses part of D-TEXT-01 for other apps |
| Cross-fade and switch animations | Triage: package, buildable today. Roadmap: core (R-CORE-21) | Package (ours), R-OFF-13; R-CORE-21 keeps custom curves and friction | `bind_keyed_children`, `tween`, `bind_visual` and `after` are public, and a package can keep the no-frame-at-rest rule. Custom curves extend the core's `Easing`, so they stay core |
| Drag and drop | Triage: package, inside one app. Roadmap: core (R-CORE-20) | Package (ours), in R-OFF-12; between windows is desktop | `on_long_press_drag`, `frame_signal`, `set_on_top` and `bind_transform` cover it |
| Lazy grid, sticky headers | Triage: packages on a public scroller core. Roadmap: core decisions (R-CORE-14) | Packages (ours), R-OFF-11, after R-CORE-25's scroller core; changed 2026-12-12: in `framebind-widgets` for 0.1.0 (D-VIEW-17) | Both use the list's private scroller, and 0.1.0 needs them before that scroller is public |
| Image decoders | Completion check: optional crates behind a decoder trait. Roadmap: decoders in the image work | Decided 2026-11-16 (D-RENDER-11): the platform's own decoders by default, through the host; the core defines the decoding interface and the texture primitive; decoding in Rust is an experiment inside R-CORE-12 | No decoder ships in the app and the OS keeps the decoders patched; about 0.16 MB of the 5 MB per-phone budget is left before SQLite and the crypto crates (spec §4.3, checked 2026-11-15) |
| HTTP client | Parity map: Planned. Completion check C8: the app's | The app's choice: a Rust client on its own thread, or the framework's plugin `framebind-plugin-https` (R-OFF-5; decided 2026-12-11, D-PLUGIN-18) | Until 2026-12-11 the transport was planned as an app's own, not the framework's (CD §5.3); D-PLUGIN-18 made it a framework plugin, and the app keeps its adapter and configuration |
| `ListTile`, `OutlinedButton` | Triage: core | Core, R-CORE-31 | An outlined variant changes a core widget; a list row is the most common row |

### 5.3 What the recount changed in the order

Compared with this roadmap as first written on 2026-11-15:
1. **R-CORE-24 (accessibility roles) is new and comes in phase 1**, before the P3 plan: §4.6 ranks it first (19 rows, 7 in tier 1).
2. **R-CORE-10's ranges, merged semantics and disabled taps move from phase 2 to phase 1** (§4.6 M4, four tier 1 rows). The disabled taps were decided against on 2026-11-17 (D-A11Y-07: each widget handles it, with the `enabled_while` opt-in).
3. **R-CORE-26 (window size, lifecycle states, later the locale) is new in phase 1** (M9 and the quick wins).
4. **R-CORE-25's scroll events come before P3** (M7: pull-to-refresh needs them).
5. **R-OFF-4 and R-OFF-9 move from after v1 to before milestone 1d** (M8).
6. **The package-path items that serve only outside authors move to the release** (§5.1, conflict 7): R-PKG-0 and R-PKG-6 from phase 0, R-PKG-3 from phase 2.
7. **R-PKG-8's build moves from phase 6 to phase 4**, and the tier 2 items from "after the release" to phase 4, beside iOS: the team builds them now rather than waiting. (Phase numbers as on 2026-11-15; since 2026-11-16 that phase is phase 5.)

The maintainer's decisions of 2026-11-16 (§8) changed the order again:
1. **The release moved before iOS** (D-OSS-09): it is phase 4, and iOS with tier 2 is phase 5. What it pulled forward is listed in phase 4 and conflict 8.
2. **Four lines joined tier 1** (D-SCOPE-20): images (phase 3, before milestone 3, after the core primitives they need), variable row heights (phase 3), nested navigators and paragraph alignment (phase 2, before P3's tabs and empty state). Tier 1 grew from 61 to 71 rows.
3. **Right-to-left moved from tier 3 to tier 2** (D-LAYOUT-04), with the start and end API in tier 1, since `Edges` and `Insets` had public `left` and `right` fields that 0.1.0 would otherwise publish (since 2026-11-24 the sides are named start and end, `Insets` is `Offsets`, and mirroring stays with R-CORE-18).
4. **Autofill** (D-PLUGIN-10): the provider package (R-OFF-23, new) early in tier 2; fields receiving autofill (R-APP-5) moved to tier 3.
5. **Hot reload** (D-SCOPE-15): fast restart with the release (tier 2), the feasibility spike in tier 3.
6. **Statuses:** R-CORE-2, R-CORE-24, R-CORE-11, R-OFF-6, R-OFF-7, R-PKG-0, R-PKG-2, R-PKG-6, R-OSS-8, R-DX-4, R-CORE-12, R-CORE-18 and R-CORE-29 became Planned; R-CORE-16, R-CORE-19, R-CORE-25 and R-CORE-26 Planned\* (the decided part). Tiers now: 71, 78 and 98 rows.

## 6. Every item in full

### 6.0 Conventions for every entry

**Standing promises.** "Must not break" lists only what is specific to an item; these six apply to every item:

- **S1 Performance.** The target is the same as native, or better (D-PERF-02). No frames at rest; zero UI-thread heap operations per steady frame for repaints and stepped animations; both tested (D-PERF-04).
- **S2 The device budget** (AGENTS.md "Verify a change"): List page fling at `frames=120` with `ui_avg_us` under 1,000; settled memory within 3 MB of 102 MB PSS and 82 MB GPU memory; at most 5 MB per phone for the v1 app, and any change that grows it by more than 1 MB is flagged (spec §4.3). About 0.16 MB is left before SQLite and the crypto crates land.
- **S3 The public-API record.** A public change regenerates `docs/public-api/*.txt`; every public item has a doc comment (D-API-04, D-API-11).
- **S4 Security.** Nothing secret logged; one rule decides what is secret; secret text masked and wiped; `FLAG_SECURE` by default; every message across a boundary treated as hostile; least privilege with an allowlist (D-SEC-01 to D-SEC-07, D-PLUGIN-02).
- **S5 Names and platforms.** No app's name in framework names (D-OSS-03); each platform's dependencies never reach another platform's build (D-SCOPE-11).
- **S6 Android behaviour.** Existing Android behaviour and tests are unchanged unless the item says otherwise.

**Every "Done when"** also includes: the AGENTS.md verification list passes; the item's spec and plan exist where its size is medium or large; `status.md`, this file and the affected rows of `flutter-parity.md` are updated; a decision taken is recorded in `decisions.md`; widgets meet the component contract.

No entry promises performance numbers for unbuilt work: where a budget applies, it is the existing one (S1, S2).

### 6.1 Track B: the package path

#### R-PKG-0. Prerequisite: the patched accessibility adapter outside this workspace

Status: Built 2026-12-23 (way 1 below: `framebind-android` depends on `framebind-accesskit-android` by path and version, and no workspace has a patch entry; publishing it is part of the release, D-OSS-18) · Size: small (one of three known fixes) · Source: Extending §13.2, §13.5. · Phase 4, the release (moved from phase 0 on 2026-11-15): it serves outside authors.

- **What will be built:** a way for an app or package in its own Cargo workspace to get the framework's patched `accesskit_android` without repeating a `[patch.crates-io]` entry.
- **Why** (as it was before 2026-12-23): the framework replaces `accesskit_android` 0.9.1 with a vendored, patched copy through `[patch.crates-io]` in `Cargo.toml` (D-A11Y-03). Cargo applies patches only from the root workspace, so an app in another workspace silently gets the unpatched crate unless it copies the entry. **Confirmed on 2026-11-16** (D-OSS-12): a temporary crate in another workspace, depending on `framebind-core` and `framebind-android` by path, built against the vendored copy with the entry in its `Cargo.toml`; without it Cargo resolved `accesskit_android` 0.9.1 from crates.io. Copying the entry works.
- **For:** every app outside this repository; package authors.
- **How:** one of: (1) `framebind-android` depends on the vendored copy by path under its own crate name (a renamed package, for example `framebind-accesskit-android`), which works for path and git dependencies and, once published, as its own crate; (2) the four patches go upstream (BL after v1 already plans to drop the vendored copy once AccessKit releases them) and the pin moves; (3) the patched crate is published under another name at the release. Recommended: (1) now, (2) as the lasting fix.
- **Depends on:** nothing.
- **Must not break:** S6; the vendored copy's `PATCHES.md` and `LICENSE.chromium` stay with it.
- **Done when:** an outside workspace builds with the patched adapter and no patch entry; `cargo deny check` passes; the guides drop the "repeat the patch" step.
- **Out of scope:** upstreaming the patches (tracked in BL after v1).

#### R-PKG-1. (a) Framework crates published under the public name

Status: Planned (Roadmap 6, 7; D-OSS-01) · Size: medium (metadata, version fields and a publishing order for about ten crates plus a Maven artifact) · Sources: Roadmap 7 "Rust crates are published on crates.io and Android modules on Maven"; BL OSS; D-OSS-09; D-API-12. · Phase 4: the release, before Android v1 (D-OSS-17), on all five platforms (D-OSS-21).

- **What will be built:** the framework's Rust crates on crates.io under the public name (today `framebind-render`, `framebind-layout`, `framebind-text`, `framebind-core`, `framebind-widgets`, `framebind-android`, `framebind-host`, `framebind-apple`, `framebind-linux`, `framebind-windows`, `framebind-desktop` and the rest of the 19 published crates), the Kotlin host (`:host`) on Maven Central, the Gradle build logic of R-PKG-2 as a Gradle plugin, and the CLI of R-PKG-3, all with one version number, starting at 0.1.0 (D-API-12). The first release has all five platforms (D-OSS-21).
- **Why:** an app or package outside the repository cannot depend on the framework except by path or git today (Extending §13.2); every crate inherits `publish = false`.
- **For:** app and package authors.
- **How:** after the split (R-OSS-2): path dependencies get a `version` and `allow-wildcard-paths` is dropped from `deny.toml` (BL OSS); crates are published bottom-up (`framebind-render` first); the Maven artifact is signed; the gallery, the examples and the first-party app stay unpublished (`publish = false`). Open: the Maven group id (reverse-domain, with the Kotlin packages, R-OSS-10, D-OSS-13), and whether the Gradle plugin goes to the Gradle Plugin Portal or Maven Central.
- **Depends on:** R-OSS-10, R-OSS-2, R-PKG-0, R-PKG-6 (the version policy).
- **Must not break:** S3, S5.
- **Done when:** a new app outside the repository, created by the CLI, builds against the published versions only; `cargo deny check` passes with no wildcard paths.
- **Out of scope:** publishing the first-party app (D-OSS-01).

#### R-PKG-2. (b) Adding an app or a plugin without editing framework files

Status: Planned (the gap: BL docs "A second app cannot be wired in…", "`scripts/build-android.sh` hard-codes `framebind-gallery-android`"; the mechanism decided on 2026-11-16: one manifest per app, read by the build, listing its library, plugins and permissions, checked against the Rust dependencies, D-PLUGIN-09) · Size: medium (Gradle build logic, a manifest and a build-script change; no Rust API change) · Sources: BL docs; building-an-app §1.4; Extending §12, §13.2. · Phase 1: the team's own need (the first-party app is a second app).

- **As built (milestone 2.5 part A, plan):** the manifest is `framebind-app.properties` (a Java properties file; no TOML reader was added), read by the Gradle plugin `dev.framebind.app`, written in Java in the included build `android/build-logic` (Kotlin forms did not build with what the project already has). The plugin checks the plugin list against `cargo metadata` rather than generating it, checks the merged manifest and the permissions, builds the Rust library and checks its entry point, and generates unit tests that compare each plugin's Kotlin half with its crate's `[package.metadata.framebind]`. `scripts/build-android.sh --app <folder>` builds any app that has a manifest. The first-party app is the second app, in a repository of its own. Adding it edited nothing under `scripts/` or `android/host/`.
- **What will be built:** an app lives in a folder of its own; adding one, or adding a plugin to one, edits only that folder. Sketch (names are placeholders):

  ```
  apps/notes/
    framebind-app.toml            the one explicit list: app id, its cdylib crate, its plugins, its permissions
    rust/notes/            views crate
    rust/notes-android/    cdylib: one app! line and build.rs
    android/               Gradle build of the app; build.gradle.kts applies id("framebind.android.app")
  ```

  ```toml
  # framebind-app.toml (format proposed)
  [app]
  android-id = "com.example.notes"
  rust-crate = "notes-android"

  [[plugin]]
  crate = "framebind-plugin-demo"                      # its Rust half is already a Cargo dependency
  android = "../../plugins/demo/android"     # later: Maven coordinates
  android-class = "dev.framebind.plugin.demo.DemoPlugin"

  [android]
  permissions = []                           # replaces the module's permissions.allowlist
  ```
- **Why:** today a second app needs edits to `scripts/build-android.sh`, `android/settings.gradle.kts` and the single app module `android/gallery` (Extending §12). Milestone 2.5 adds the first-party app as a second app, so the gap blocks the first-party app as much as outside apps.
- **For:** app authors, package authors, the first-party app.
- **How, and the options:**

  | Option | How | Trade-offs |
  | --- | --- | --- |
  | 1. A manifest read by a shell script | The build script reads the app's manifest and generates the Kotlin plugin list | Small; but Gradle and Android Studio do not know the apps; the scripts grow |
  | 2. Gradle convention plugins only | `framebind.android.app` and `framebind.android.plugin` in an included `build-logic` build; the app's Gradle file lists plugins in a Kotlin block | Gradle-native and publishable; but the list lives in Kotlin, and iOS would need a second list |
  | 3. A neutral manifest read by convention plugins (decided, D-PLUGIN-09) | As option 2, but the plugin list and permissions come from `framebind-app.toml`, which the iOS build also reads (R-IOS-9) and the CLI edits | One list per app for every platform; explicit, so no discovery (D-PLUGIN-02); costs a manifest format and its reader in Gradle |
  | 4. Cargo metadata as the manifest | The list lives in `[package.metadata.framebind]` of the app's cdylib crate | No new file; but Gradle must run `cargo metadata` to read it |

  With option 3, the `framebind.android.app` convention: sets the application id and the manifest entries the host needs (`hardwareAccelerated="false"`, the `configChanges` set); builds the Rust library with `cargo ndk` for the app's crate (replacing the hard-coded crate in `scripts/build-android.sh`); checks the exported `Java_dev_framebind_host_RustBridge_nativeCreate` symbol; generates the Kotlin plugin list the activity reads; runs today's permission check against the manifest's list; writes each app's libraries to its own `jniLibs` folder (the stale-library trap of building-an-app §1.4 goes away). A **consistency check** fails the build when a plugin crate in the app's Cargo tree (known by its package metadata, R-PKG-9) has no entry in the manifest, or the reverse; this catches a widget package that brings a plugin transitively (as `framebind-widget-pack-example` brings `framebind-plugin-demo`) without the app listing it. It also compares each plugin's message limit and sensitive flag on both halves where both are declared (BL docs "Nothing checks that Kotlin's `Plugin.maxMessage` and `sensitive` agree").
- **Open choices:** the manifest's name and format, and how Gradle reads it without a new dependency (a TOML reader is a new dependency; a JSON or properties format is not); whether the gallery and the first-party app move under `apps/` (proposed) or stay in `crates/`; the Gradle property for screenshots, `framebind.allowScreenshots` since 2026-11-16 (D-OSS-14), which the convention plugin takes over.
- **Depends on:** the maintainer's approval (build configuration, AGENTS.md rule 4). R-PKG-0 (phase 4) later makes the same layout work outside this workspace.
- **Must not break:** S2 (the gallery's APK and measurements), S4 (the permission check stays a build failure), S6; `scripts/measure.sh` keeps working for the gallery.
- **Done when:** the gallery builds from its own folder; a second app (the first-party app, or a test app made for the purpose and deleted) builds beside it with no edit outside its folder; adding a plugin to an app edits that app's own files only (its Cargo dependencies, its manifest's `plugin.<crate>.*` lines, its Gradle settings and module dependencies and its activity's `plugins`); the consistency check has a failing test for each mismatch; `building-an-app.md` §1, `writing-a-plugin.md` §5.4, `Extending` §12 and §13.2 and `reference/framebind-android.md` are updated.
- **Out of scope:** publishing (R-PKG-1); iOS (R-IOS-9); automatic discovery (never).

#### R-PKG-3. (c) A command-line tool

Status: Partly built: `crates/framebind-cli` has `doctor`, `create`, `build`, `run` and `add` for Android, the iPhone, the Mac, Linux and Windows (D-OSS-22); the Windows commands ran on GitHub's Windows Server 2025 machine on 2026-12-27, not yet on a developer's own PC. The templates for a plugin and a widget package, `check` and `--json` are not built, and the commands below are the proposal, not the tool's (Extending §13.5) · Size: medium (a new binary crate, templates, and a dependency or two to approve) · Sources: Extending §13.5. · Phase 4, with the release (moved from phase 2 on 2026-11-15): it serves outside authors; the team creates its two apps by hand once R-PKG-2 exists. The environment check (`framebind doctor`) covers the script of triage proposal 15.

- **What will be built:** one tool, working name `framebind`, written in Rust as a workspace crate, so app authors need only the Rust toolchain they already have. Commands:

  | Command | Does |
  | --- | --- |
  | `framebind new app <name>` | Creates the R-PKG-2 folder: views crate with a first screen and its tests, cdylib, Android build, manifest, and a copy of `docs/guides/app-agent-brief.md` for the app's coding agent |
  | `framebind new plugin <name> --channel com.example.name` | A plugin package: Rust half with `TestNative` tests, Kotlin half with unit tests (R-PKG-5), package metadata (R-PKG-9) |
  | `framebind new widgets <name>` | A widget package with its own test font and licence, contract tests and a demo page |
  | `framebind add <crate>` | Adds the Cargo dependency, reads the package's metadata, adds its native halves to the manifest, **prints the permissions it requests and stops for confirmation** before adding them, and checks that its supported framework versions include the app's |
  | `framebind build android [debug\|release]` | Runs the R-PKG-2 build |
  | `framebind check` | Runs the app's share of the AGENTS.md checks (format, clippy, tests, NDK clippy, the per-target dependency check) |
  | `framebind doctor` | Checks the toolchain: Rust 1.101.0 from `rust-toolchain.toml`, NDK 30.0.16248370, cargo-ndk 4.1.2, JDK 17 |

  Every command has a non-interactive mode and machine-readable output (`--json`), because many users will drive it through a coding agent.
- **Why:** today an author copies `examples/widget-pack` or `plugins/demo` and does every step of Extending §13.2 by hand.
- **For:** app and package authors.
- **What it does not do:** host or query a registry (it reads crates.io and Maven through Cargo and Gradle only); add permissions silently; edit framework files; install on a device without an explicit command; hot reload (R-DX-4's attempt; `framebind run --fast` is its fast restart); generate plugin interfaces until R-PKG-7 lands (then `framebind gen plugin`).
- **Open choices:** argument parsing and TOML editing crates, or hand-written code (each crate is a new dependency to approve, D-PROC-06); whether `bun scripts/gen-icons.ts` moves into the CLI (`ui icons`) so app authors need no Bun.
- **Depends on:** R-PKG-2, R-PKG-9; R-PKG-5 for the plugin template.
- **Must not break:** S4 (no silent permissions), S5.
- **Done when:** `framebind new app` followed by `framebind build android debug` gives an APK with no other step; `framebind new plugin` gives a plugin whose Rust and Kotlin tests pass; `framebind add` on the demo plugin produces the same files R-PKG-2's manual steps do; the CLI's own tests run with no device and no network; a guide section documents every command.
- **Out of scope:** iOS commands until R-IOS-9; a package search.

#### R-PKG-4. (d) A package listing

Status: Planned (Roadmap 7) · Size: small (a curated file and its rules) · Sources: Roadmap 7; CD §3 ("Crates.io and Maven are enough"; no registry). · Phase 4 (the release): it serves outside authors, and records the community packages that cover a ranked item (§2.1, point 4).

- **What will be built:** first a curated file in the framework's repository (for example `PACKAGES.md`, generated from a `packages.toml` so the CLI can read it), later a page of the docs site (R-OSS-7) if the ecosystem grows (Roadmap 7). Each entry: name; kind (widget, plugin, logic); platforms (Android, iOS); supported framework versions; licence; links to crates.io, Maven and the source; official or community; the permissions it requests; whether any channel is sensitive; the framework version it was last checked with.
- **Why:** a place to find packages, without running a registry.
- **For:** app authors; package authors who want to be found.
- **How:** entries arrive by pull request with a checklist taken from Extending §13.3 (public API only, contract tests, plugin rules, tests without a device, docs, licence, no app names, a stated framework version). A community entry is listed, not endorsed. An entry that meets the covering criteria of §2.1 names the §4.7 rows it covers, and those rows show it in their "covered by" column; the listing marks it when it falls behind the current framework version, and the rows return to the list. The first entries are the team's own packages (track H), seeded from the triage's package candidates (triage proposal 16). A package states the framework versions it supports through its own dependencies: the Rust half's `framebind-core` version requirement is the machine-readable statement, and the Kotlin half depends on the matching host artifact version; the listing records the same range, and `framebind add` checks it.
- **Depends on:** R-PKG-1, R-PKG-9.
- **Must not break:** S4 (an entry states its permissions and data use).
- **Done when:** the file exists with the team's packages; the checklist is in the contribution guide; `framebind add` reads it.
- **Out of scope:** hosting packages; ratings; automatic publishing.

#### R-PKG-5. (e) Unit tests for a plugin's Kotlin half

Status: Built but for one test (BL docs "The Kotlin half of a plugin cannot be unit-tested"): the fixtures are built (2026-11-17), and the demo plugin's tests cover the failure, the slow call, its cancel and the tick; device info with the device's strings has no unit test · Size: small (a test-support class or artifact in `:host`) · Sources: BL docs; writing-a-plugin §8. · Phase 0: the team's own need (tier 1 holds about ten plugins).

- **What will be built:** a test-support API for plugin authors, for example `dev.framebind.host.plugin.testing`: a `TestPluginCall` that records `reply`, `error`, `unknownMethod` and `badMessage`, and a fake `PluginHost` that records emitted events and permission requests. JUnit tests of a plugin then run on the JVM, as `:host`'s own `PluginBridgeTest` does.
- **Why:** `PluginCall`'s constructor is internal (`android/host/src/main/java/dev/framebind/host/plugin/PluginCall.kt`), so a plugin module cannot build one; the Kotlin half is checked only on a device.
- **For:** plugin authors; the team's packages (track H).
- **How:** a `testFixtures` source set of `:host` (the maintainer's decision 23 of the milestone 2.5 spec, 2026-11-17), built by task 7 of the part B plan: `PluginTesting` (`forTest`, `runOnCall`, `cancelForTest`), `PluginAnswer` and `TestPluginHost` in `android/host/src/testFixtures/`; the fixtures reach `PluginCall`'s internal constructor, and nothing of them is in `:host`'s main artifact. A plugin module adds `testImplementation(testFixtures(project(":host")))` and JUnit. `DemoPlugin`'s `Handler` is created lazily, so `DemoPluginTest` covers the failure method, the two bad-message cases, an unknown method and a cancel of an unknown id. Since 2026-11-19 (the open-items sweep, O-64 and O-127): `DemoPlugin` takes a posting seam, and `DemoPluginPostingTest` runs the slow call, its cancel and the tick on a manual queue; the battery example's Kotlin half is compiled in `:plugin-demo`'s tests and checked against the guide (`BatteryPluginGuideTest`). Left: device info with the device's strings, which reads the activity, the package manager and `Build`.
- **Depends on:** nothing.
- **Must not break:** the one-reply rule and the gate of `PluginBridge`; S4.
- **Done when:** the demo plugin's Kotlin half has unit tests through the new API (device info, the failure, a cancelled slow call, the tick); the battery example in `writing-a-plugin.md` gets its Kotlin tests; the guide's "no unit-test harness" paragraph is replaced.
- **Out of scope:** Swift (R-IOS-5 brings `swift test` for the bridge).

#### R-PKG-6. (f) API stability promise and versioning

Status: Planned (decided 2026-11-16, D-API-12: one version number for all framework crates, starting at 0.1.0 at the first public release; before 1.0, breaking changes allowed in minor versions and listed in a changelog; when 1.0 comes is open, §8) · Size: medium (a policy, a changelog, and extending the API record to signatures and to Kotlin) · Sources: D-API-*; D-API-12; BL docs "API before publishing"; Extending §13.4. · Phase 4, the release (moved from phase 0 on 2026-11-15): a promise to outside authors; the team's own packages move with the framework in one repository.

- **What will be built:**
  - **One version line.** All framework crates, the host artifact, the Gradle plugin and the CLI share one version (lockstep), so "framework 0.4" means one thing.
  - **At 0.x** (decided, D-API-12; the details below are proposed): Cargo's rules apply, so `0.MINOR` may break and `0.x.PATCH` never does. Every breaking change is listed in a `CHANGELOG.md` with a migration note; where it can, a removal is first a `#[deprecated]` item for one minor version. Host-facing enums stay exhaustive on purpose (D-API-02): a new variant is a minor (breaking) version. Field-bag structs (D-API-01) may gain fields in a patch, because the rule is `..Default::default()`. The plugin wire format (codec and reply statuses) is part of the promise: a change is breaking for every plugin's halves.
  - **At 1.0** (when is open, §8 question 17; these criteria are a recommendation only): two platforms (Android and iOS) done; the generator shipped; the BL docs "API before publishing" list empty; signatures recorded; no breaking change planned in the backlog. After 1.0, breaking changes only in a new major version, announced in the changelog of the minor version before.
  - **MSRV:** 1.101.0 is the toolchain the workspace pins; raising it is a minor version.
- **Why:** package authors pin a revision and move forward by hand today; nobody can tell what may break.
- **For:** package authors, app authors.
- **How the public-API record supports it:** the lists hold every item an app can reach with its signature, for each published crate with a library, `framebind-android` and `framebind-host` among them (D-API-04, 2026-12-26). Proposed: a record of the Kotlin `dev.framebind.host` public declarations (tool open). A diff in any record is then a visible API change in review, and the changelog entry is checked against it.
- **Also in this item:** the BL docs "API before publishing" list: `SpringConfig::is_settled` without `self` (done 2026-12-27: a method, D-API-25); `Channel::listen` returning no handle; `Snackbar::new` as the only method-style constructor (done 2026-11-24: it is the free function `snackbar(..)`, D-API-17); `Direction` defaulting to `Column`; `LayoutFrame` as a second name for `framebind_layout::Frame`; `MAX_DP` public while the other caps are not; `LayoutTree::node_count` scanning capacity; `Scene` without `new` and the primitive structs deriving nothing; the `TextureUpload` variant prefixes; builder setters for `EditColors` and `InputConfig` (BL 2.5 M19).
- **The Rust API Guidelines conformance pass** (approved by the maintainer on 2026-11-18): before 0.1.0, each framework crate's public API is checked item by item against the Rust API Guidelines checklist, and each departure is fixed or recorded in `decisions.md` (done 2026-12-27, D-API-25). The departures `AGENTS.md` guideline 40 names are recorded already (D-API-01, D-API-02, D-API-13).
- **Depends on:** nothing for the policy; R-PKG-1 for the first published version.
- **Must not break:** S3.
- **Done when:** the policy is in the contribution guide and `decisions.md`; the records hold signatures and cover `framebind-android` and the Kotlin host; each "API before publishing" line is fixed or decided; the conformance pass is done and its result recorded; `Extending` §13.4 states the promise.
- **Out of scope:** long-term support branches.

#### R-PKG-7. (g) The generator for the two halves of a plugin's interface

Status: Planned (Roadmap 3) · Size: medium (a parser, three emitters later, and codec-vector tests) · Sources: Roadmap 3; CD §4 approach C; D-PLUGIN-01. · Phase 3: the team's own need. Tiers 1 and 2 hold about seventeen plugins, each with a Kotlin and later a Swift half; the generator removes the hand-encoding of both.

- **What will be built:** a generator, run through the CLI (`framebind gen plugin`), that reads one interface description and writes the Rust wrapper and the Kotlin handler (later the Swift handler), so authors never encode messages by hand. Flutter's Pigeon is the model (Roadmap 3). Sketch of an input in Rust syntax (proposed):

  ```rust
  #[channel(name = "com.example.battery", max_message = 64)]
  trait Battery {
      fn level() -> BatteryLevel;          // a call
      #[event] fn level_changed(percent: u8);
  }
  struct BatteryLevel { percent: u8, charging: bool }
  ```

  Output: the typed Rust API (`level(callback)`, `level_blocking`, `on_level_changed(listener)`), a Kotlin abstract class with typed `onLevel(call)` and the encoding, and tests that run the codec's shared vectors.
- **Why:** both halves are encoded by hand and can drift (writing-a-plugin §9); limit and sensitive flag are kept equal by eye.
- **For:** plugin authors; the team's packages (track H).
- **How:** the output uses the existing codec and must pass `plugins/codec-vectors.txt`; it sits on top of the channel and changes nothing below it; hand-written plugins keep working (Roadmap 3). Generated files are written into the package and checked in, so they are reviewed and the app's build pays no generation step. Open: input as Rust syntax read by the CLI (needs a Rust parser; `syn` is already in the lock file at build time, but as a direct dependency it needs approval) or a small own format; which shapes to support first, chosen from the real plugins of milestones 2.5 to 3.
- **Depends on:** enough real plugins (Roadmap 3): R-OFF-1, R-OFF-2, the HTTPS transport. It runs as a build-time tool until R-PKG-3 gives it a `framebind gen plugin` command.
- **Must not break:** the wire format (R-PKG-6); S4 (sensitive channels use byte strings, never `String`, on the Kotlin side).
- **Done when:** the demo plugin is regenerated from a description and passes its existing Rust and Kotlin tests unchanged; the generated code's limit and sensitive flag come from one place; `writing-a-plugin.md` documents both ways.
- **Out of scope:** Swift output until R-IOS-5.

#### R-PKG-8. (h) Embedded native views

Status: Planned (Roadmap 4; open decision in `decisions.md`) · Size: large (a new host capability, touch routing, accessibility and security on every platform) · Sources: Roadmap 4; Extending §9.

- **What will be built:** a widget that shows a platform view (an Android `WebView`, a map view, a video player) inside the GPU-drawn screen, scrolling and clipping with it. Flutter calls these platform views. A package (a web view, a map, a video player) is then a plugin plus a native view.
- **Why:** maps, web content, video and ads cannot be done on the canvas (Extending §9 lists today's full-screen workarounds).
- **For:** the team's packages (R-OFF-8, R-OFF-22), app authors and other package authors. · Phase 3 for the spec and spike, phase 5 for the build (a web view is a tier 2 need).
- **How:** the spec chooses between placing the native view above or below the app's surface with a hole cut for it, or rendering it into a texture (Roadmap 4). Whichever: touch routing, the accessibility tree and `FLAG_SECURE` (Roadmap 4). New constraint (proposed for the spec): the host draws into the window's own surface with hardware acceleration off for the activity (D-MEM-01); whether a `WebView` or a map view draws at all in such an activity, and the memory cost of each method, must be measured in a spike before the method is chosen.
- **Depends on:** R-CORE-7 (a host that survives recreation), R-CORE-12 if the texture method is chosen; the plugin channel (P1).
- **Must not break:** S1 and S2 for apps that embed no view; S4 (a native view under `FLAG_SECURE`; nothing secret reaches it).
- **Done when:** the spike's results are recorded; a demo web view and a demo map package scroll and clip in a gallery page; touch and accessibility tests pass; the memory cost of one embedded view is measured on the test phone with the maintainer's go-ahead.
- **Out of scope:** the map and payment packages themselves (R-OFF-8).

#### R-PKG-9. Package conventions: channel names and package metadata

Status: Partly built in milestone 2.5 part A (the four keys `kind`, `channel`, `sensitive` and `max-message` of `[package.metadata.framebind]` are read and checked by the Gradle plugin, the `framebind.` prefix is refused for a crate not named `framebind-*`, and the demo and Live Updates plugins carry the keys; the Android module and class stay in the app's manifest, and the rest of what the section lists, such as the permissions per package, is not built) · Size: small (a rule, metadata keys and checks) · Sources: Extending §7, §16; D-OSS-03. · Phase 0: the team's own need (R-PKG-2's consistency check reads the metadata; the team's packages use the reserved prefix).

- **What will be built:** (1) a naming rule: the `framebind.` channel prefix is reserved for the framework and the team's packages; app-local and community channels use the author's reverse-DNS name (`com.example.battery`). (2) Package metadata in the Rust crate's `Cargo.toml`, for example `[package.metadata.framebind]`: kind, channels, message limit and sensitive flag per channel, the Android module or Maven coordinates and the plugin class, later the Swift package, and the permissions requested. (3) Checks: the bridge refuses an empty or malformed channel name at start (it already refuses duplicates); the R-PKG-2 build warns when a package outside the framework's repository uses the reserved prefix; the CLI templates follow the rule.
- **Why:** packages from different authors must not collide on a channel name, and the build and the CLI need to know a plugin's native halves without guessing.
- **For:** package authors; the CLI and the build.
- **Depends on:** nothing.
- **Must not break:** existing channels (`framebind.demo`).
- **Done when:** the rule is in `writing-a-plugin.md` and `Extending` §7; the demo plugin carries the metadata; the checks have tests.
- **Out of scope:** a registry of names.

#### R-PKG-10. The SDK: one kit

Status: Partly built (the maintainer, 2026-11-23; D-OSS-16): the tool with `framebind doctor`, the app template for all five platforms (D-OSS-22) and one version for every part exist; `upgrade` and the other templates do not, and nothing is published · Size: medium (no new framework code: it joins R-PKG-1, R-PKG-3, R-PKG-6 and R-OSS-7 into one product, and adds the install step and the setup check) · Sources: the maintainer's question of 2026-11-23; D-OSS-16. · Phase 4, with the first public release.

- **What will be built:** the Framebind SDK, meaning one kit a developer installs to build apps on the framework. It holds:
  1. the libraries: the framework crates (R-PKG-1), the Android host artifact and the Gradle plugin `dev.framebind.app`;
  2. the tools: the command-line tool (R-PKG-3) with `new`, `build`, `run`, `add`, `doctor` and `upgrade`;
  3. the templates and samples: an app, a plugin and a widget pack, each created by `framebind new`, and the gallery as the sample app;
  4. the docs: the guides and references (R-OSS-7) at the same version;
  5. one version number for all of it (R-PKG-6): "SDK 0.4" names one tested set of crates, host artifact, Gradle plugin, tool and templates.
- **The install step:** one documented command installs the tool. The tool then states, and where the developer agrees installs, the exact versions the SDK is tested with: the Rust toolchain and its Android targets, the Android NDK, `cargo-ndk`, the JDK and the Gradle wrapper. Today these are pinned in this repository and installed by hand ([Working on the framework](guides/working-on-the-framework.md#toolchain)).
- **The setup check:** `framebind doctor` names each missing or wrong-version tool and the command that fixes it, and nothing else.
- **What it also carries from the work of 2026-11-22:** the renderer's experiment switches and the frame report (the renderer efficiency design, §10), efficiency budgets as tests (the same design, §11), the shared test library for app authors (R-DX-1), and the security profile with its named opt-outs checked by the build (D-SEC-09; the seized-phone design). They are parts of the kit, not separate downloads.
- **Why:** a developer judges a framework by the first ten minutes. The parts are planned one by one; without this item nothing says that they ship together, at one version, with one install.
- **For:** app developers and plugin authors outside the team.
- **Depends on:** R-PKG-1, R-PKG-3, R-PKG-6, R-OSS-7; R-PKG-2 and R-PKG-9 through them.
- **Must not break:** an app that depends on the crates directly through Cargo and Gradle, without the tool. The tool is the easy path, not the only one.
- **Security:** the install step downloads only from crates.io, Maven Central or Google's Maven, and the toolchains' own hosts, with checksums where the host gives them; the tool sends nothing about the developer or the project anywhere (no telemetry); `doctor` and `upgrade` print versions and paths only.
- **Done when:** on a clean Mac a developer runs the install command, `framebind new app demo`, then `framebind run android`, and sees the app on a phone with no other step; `framebind doctor` on a machine without the NDK names it and its fix; `framebind upgrade` moves an app from one SDK version to the next and prints the changelog's migration lines for what changed; one version number is on every part.
- **Out of scope:** an IDE plugin; a hosted registry; building a Linux or a Windows app on another system; signing, and installers for Linux and Windows.

### 6.2 Track A: the first-party app on Android to v1

#### R-APP-1. The first-party app's first real screens

Work on the private app, left out here. The id stays, because other entries name it for the order of work.

#### R-APP-2. Work on the first-party app

Work on the private app, left out here. The id stays, because other entries name it for the order of work.

#### R-APP-3. The first-party app's screens

Work on the private app, left out here. The id stays, because other entries name it for the order of work.

#### R-APP-4. Work on the first-party app

Work on the private app, left out here. The id stays, because other entries name it for the order of work.

#### R-APP-5. Text fields receiving autofill from another provider

Status: In progress: the core, the widgets and the Android host are built ([D-SEC-24](decisions.md#d-sec-24), design, 2026-12-25); the fill works on a phone (2026-12-26, Android 17 with a password manager). The iPhone's part is built, not checked on a device (2026-12-26). Windows and Linux take what a password manager types. The Mac's trial is open · Tier 3 · Size: small (host work and a field API) · Sources: Parity "Autofill"; D-PLUGIN-10. The id keeps its old prefix; the work is framework host work (track C).

- **What will be built:** framework text fields that another app's autofill service (a password manager) can fill: an opt-in autofill hint per field (username, password, one-time code, and the like) and a host that reports only the hinted fields in its autofill structure.
- **Why low:** a field without a hint keeps `HostView`'s autofill structure empty (host contract §7 and §14), and a vault app would normally keep it that way. Apps that are not vaults may want their sign-in fields filled.
- **Constraints:** hints are opt-in per field, off by default; the host never exposes a field's current text beyond what the platform requires for a fill or a save, and never for a field the app did not hint; a secret field's value is never offered to a save request unless the app opts that field in; the content-capture and assistant exclusions stay (S4).
- **Depends on:** R-CORE-7.
- **Done when:** a spec with a threat model is approved; a test app's hinted fields fill from a password manager; fields without hints stay absent from the structure, tested.

#### R-APP-6. Work on the first-party app

Work on the private app, left out here. The id stays, because other entries name it for the order of work.

### 6.3 Track C: core capabilities

#### R-CORE-1. A frame-rate hint for the display

Status: Planned, phase 3 (moved later by the maintainer on 2026-11-16; Roadmap 11; D-ANIM-05) · Size: medium (a new `framebind-core` output, a host call, hysteresis design, a device check) · Sources: Roadmap 11; iOS §4.4, §15.2.

- **What will be built:** `framebind-core` reports the rate the picture really changes at; the Android host passes it to the platform's surface frame-rate call (Android 11 and later), only when it changes: a stepped animation's rate while only that moves, the full rate on touch, fling or any per-frame animation, nothing at rest (Roadmap 11). The iOS spec names the API `App::content_rate() -> ContentRate { Rest, Full, Steps(hz) }` (iOS §15.2).
- **Why:** the test phone's panel has four fixed modes (30, 60, 90, 120 Hz) and stays at 120 Hz while a spinner or a bar shows, although it drops to 60 Hz by itself at rest (measured 2026-11-16, status.md; the earlier "120 Hz at rest" was wrong). Design: `2026-11-16-frame-rate-hint`.
- **Open choices:** hysteresis, mixing rates, how the rate is measured on a device (Roadmap 11; decisions.md "Open decisions").
- **Must not break:** S1 (no frames requested by the hint itself).
- **Done when:** the spec settles the open choices; host tests cover each rate change; the display's active mode is read on the test phone while the spinner shows.

#### R-CORE-2. Work off the UI thread, with its result delivered to a signal

Status: Built; the native comparison is open (R-DX-7, rule 17). Built and reviewed in milestone 2.5 part C, committed in `965552d3` (plan; [D-PLUGIN-13](decisions.md#d-plugin-13)) · Size: medium · Sources: BL 2.5 O-I7; Extending §8.3; P1-D1.

- **What is built:** `ui_channel(on_value)` returns a `UiSender<T>` that any thread sends through; each value runs in `on_value` on the UI thread at the next delivery (`App::deliver_plugin` or `App::frame`), in order, exactly once, or comes back in `UiSendError` (`Closed`, `Full`). `spawn(work, done)` runs `work` on the app's bounded pool and `done` with its result on the UI thread, in the scope that owns what outlives the current handler call. The first send since the last delivery calls the host's wake hook (`App::set_wake`); on Android it sets a flag in the plugin queue, and the Kotlin pump posts the delivery, with no `JavaVM` attach (D-PLUGIN-04). Example:

  ```rust
  let notes = signal(None::<Vec<Summary>>);
  let queued = spawn(move || load_page(0), move |page| notes.set(Some(page)));
  // `done` runs on the UI thread; when its scope ends first it never runs. `queued` is false
  // when nothing was queued (64 jobs already wait, no thread could start, a disposed scope).
  ```

- **Why:** signals are `!Send`, and before part C nothing in the public API woke the UI thread from another thread; the guide's workaround polled with a sleeping ticker, one frame per poll. Networking, databases and anything slow need this.
- **For:** every app; the first-party app's core threads (O-I7); package authors of logic crates.
- **Open choices, as answered:** a small bounded pool for `spawn` (`SPAWN_THREADS` 2, `SPAWN_QUEUE_CAPACITY` 64, idle threads end after 30 s), not a thread per call; a long-lived worker with its own thread and a `ui_channel` sender for repeated or ordered work; `UiSender::is_closed` as the worker's signal that its receiver is gone; no async runtime (D-REUSE-03). Where a `BlockingChannel` lives across activity recreation (P1-D1) stays with R-CORE-7.
- **Depends on:** nothing.
- **Must not break:** S1 (no frame until a value arrives; none at rest); S4 (values are not logged).
- **Done when:** a result from another thread reaches a signal with exactly one wake and at most one frame, tested with a fake host (done); the polling pattern in Extending §8.3 is replaced (done); the host contract (§3, §12) states the wake duty for iOS too (done); the native comparison of spec §15.2, release against release (open: part C plan task 8).

#### R-CORE-3. Per-plugin executors and a cancel path

Status: Built; the native comparison is open (R-DX-7, rule 17). Built and reviewed in milestone 2.5 part B, committed on 2026-11-17 (plan; D-PLUGIN-11 replaces D-PLUGIN-07): a pool per background plugin sized by `Plugin.concurrency`, the `plugin-control` thread for cancel, listen, unlisten and `PluginHost.schedule`, `CancelToken` with `BlockingChannel::call_with`, and the claim and deferred wipe in `PluginCall` (`isCancelled`). On the phone only the app started with this code, without a crash (2026-11-17); nothing of it was exercised. · Size: medium · Sources: Roadmap 10.

- **What will be built:** each background plugin gets an executor of its own (one thread, or a bounded pool for plugins that allow concurrent calls), and cancel, listen and unlisten reach a plugin on a path of their own, while its `onCall` may still run (Roadmap 10).
- **Why:** before part B, one shared background thread let a slow HTTPS request block every other background plugin, and a blocked `onCall` could not be cancelled.
- **Depends on:** P1. **Must land with** the HTTPS transport (Roadmap 10).
- **Done when:** the backlog's tests: a blocked `onCall` on one plugin does not delay another's call; a cancel reaches a plugin while its `onCall` blocks (BL P1-I3); the 2 s shutdown budget and the gate cover several executors.

#### R-CORE-4. A window-level overlay layer

Status: Planned (BL 2.5 UI, P2 Task 6 review) · Size: medium · Sources: BL 2.5 UI; the design note in `2026-11-13-components-plugins-future` §12 (2026-11-19, open item O-62).

- **What will be built:** dialogs, snackbars and menus placed against the window and ordered among themselves; replaces the dialog's window cover (`BuildCx::set_covers_window`); defines a snackbar shown during a dialog and chained dialogs' focus order; revisits the `show_snackbar` API (M8) and how long an actionable snackbar stays while a screen reader is active (M7).
- **Why:** menus, dropdowns, bottom sheets and pickers all need it. Until it is built, the widgets warn (`DialogInScrollView`, `SnackbarUnderDialog`, `DialogOverDialog`) when one of the three traps happens.
- **Done when:** the tests that pin today's behaviour (`a_snackbar_shown_during_a_dialog_paints_above_it_but_is_out_of_reach` and the chained-dialog tests) are replaced by tests of the defined order; the AGENTS.md traps about dialogs and snackbars are removed.

#### R-CORE-5. Allocation-free signal writes

Status: Planned (BL 2.5 UI; BL docs) · Size: medium · Sources: BL 2.5 UI "An allocation-free `Signal::set` notify path"; BL docs "A running spring allocates every frame"; sweep row O-23 (a redesign of the notify path, closed into this item on 2026-11-20).

- **What will be built:** `Signal::set` without heap operations (reuse the runtime's mark stack and visited set), then an allocation-free `Navigator::publish`, and `Clock::step` without a `Vec`. Today a ticker that sets a signal every frame costs about 12 UI-thread heap operations a frame (BL 2.5 UI).
- **Why:** extends S1 to flings and springs, which still allocate (architecture §8).
- **Done when:** a host heap test over a push transition and over a running spring counts zero UI-thread heap operations per steady frame; the spinner may drop its `Cell` workaround.

#### R-CORE-6. Motion, power and reduce motion

Status: Planned (BL 2.5 UI; BL P2; D-IOS-12) · Size: small · Sources: as listed.

- **What will be built:** `Ticker::sleep_until(frame_ns)`, an absolute wake time (then `STEP_SLACK_NS` goes); thermal status and the display's refresh rate fed into the power-saving decision; other motion (transitions, springs, tweens) shortened while saving power; `Env::reduce_motion` from the system's "remove animations" setting, with animations jumping to their end (BL P2; iOS §15.2).
- **Depends on:** R-CORE-1 for the refresh-rate input.
- **Done when:** each has a host test; `Env::reduce_motion` is set on Android from the animator scale.
- **Built (2026-12-01):** `Env::reduce_motion` and `App::set_reduce_motion`, set on Android from `Settings.Global.ANIMATOR_DURATION_SCALE` (`ReduceMotion.kt`, `nativeReduceMotion`); only the dialog reads it. The navigator, the snackbar and the other motion do not read it.

#### R-CORE-7. Host lifetime, failure and the start-up seam

Status: Planned (BL 2.5 "Host lifetime and failure": O-I4, O-I3, O-I7; P1-D1; O-M8, O-M9, O-M13) · Size: large (a lifecycle model change: spec first, BL 2.5) · Sources: BL 2.5; decisions.md "Open decisions"; sweep rows O-143 and O-153 (the process-scoped host, which needs a spec, and the fatal-state report with the failure screen; closed into this item on 2026-11-20).

- **What will be built:** a process-scoped host that survives activity recreation (the activity only attaches and detaches the surface), and the decision on `density|locale|layoutDirection` in `configChanges` (O-I4); a fatal state reported to Kotlin, one backend re-creation on a render failure, a poisoned and wiped host with a failure screen after a UI-thread panic, and the decision whether a poisoned host may keep keys (O-I3); a handle table or generation-checked global host and a thread assert (O-I7); where a `BlockingChannel` lives across recreation (P1-D1); a null-surface check (O-M8); a panic hook that logs only the location (O-M9); release builds without the stats line (O-M13).
- **Done when:** the spec and threat model are approved; each point has a host test; an unlisted configuration change keeps the app's state.

#### R-CORE-8. Wipe path, re-masking, clipboard and screen safety

Status: Partial (BL 2.5 O-I1, F-M11, O-I6, O-M11, F-M2, F-M3, F-M10, F-M6; built by part S: `App::wipe_sensitive`, `wipe_sensitive()`, `TextPainter::wipe`, `Backend::purge`, the Android host's wipe, purge and frame block on the move to the background, the clipboard clear without a return, obscured touches and hidden overlays, D-SEC-10, D-SEC-11, D-SEC-13 and D-SEC-15; the public page is [`security.md`](security.md); part H keeps the sensitive text element, `Navigator::reset` without animation, re-masking on lock and the `ui_channel` inbox wipe; F-M6 is not part of part S) · Size: medium (secret handling: spec and threat model first) · Sources: BL 2.5.

- **What will be built:** a sensitive text element that wipes on replace and drop; `TextPainter::wipe`, `Backend::purge`, `Navigator::reset` without animation, one `App::wipe_sensitive` (O-I1); re-masking on lock (F-M11); clearing a copied secret while the app is in the background (built: a blind clear and an inexact alarm, D-SEC-13; the choice goes on the security page, O-I6); overlay (tapjacking) protection (O-M11); the keyboard items F-M2, F-M3, F-M10, F-M6.
- **Depends on:** R-CORE-7 (the lock path runs through the host).
- **Must not break:** S4.
- **Done when:** tests for each wipe; the threat model in spec §7.3 updated.

#### R-CORE-9. App-author API gaps

Status: Planned\* (BL docs app-author gaps; the lines marked proposed come from Extending and the completion check) · Size: medium (many small additive APIs in `framebind-core` and `framebind-widgets`) · Sources: BL docs; Extending §16; completion proposal 6, completion proposal 8, completion proposal 13.

- **What will be built:**
  - `Button::enabled`, **with a dimmed look while disabled**. **Built in milestone 2.5 part E** (2026-11-17; plan), on the core's opt-in `BuildCx::bind_enabled`; with it `TextField::enabled`, a secret field's eye label (`TextField::reveal_label`) and copy refused on a field (`TextField::allow_copy`). Not done by rule 17 until its native comparison (R-DX-7).
  - A widget that shows or hides its child from a signal (the gallery's private `shown_while`).
  - A handle for the root screen to push from. **Built in milestone 2.5 part K** (2026-11-19): the root closure receives the `Navigator` (D-API-15).
  - A focus handle on `TextField`. Getting a field's `ElementId` and moving the focus already work: `View::build` returns the id and writing `Env::focus` moves the focus (building-an-app §10; the gallery's `focus_next` until part E replaced it with focus handles). The BL docs line "no way to get a field's `ElementId`" is inaccurate (completion check C1). What is missing is a handle on the field itself, so an app need not keep the id from `build`, and focus scopes. **The handle is built in milestone 2.5 part E** (2026-11-17): `FocusHandle`, `BuildCx::bind_focus_handle`, `TextField::focus_handle`. Focus scopes: to do.
  - An error and helper text slot on `TextField`. **The error slot is built in milestone 2.5 part E** (2026-11-17): `TextField::error`, with `Semantics::error`. Helper text: to do. A read-only field (focusable and copyable, not editable): to do.
  - Width, height, min and max options on `Flex`.
  - Fixed text without a closure (`text("Save")`). **Built in milestone 2.5 part K** (2026-11-19): text arguments take `impl Into<TextValue>` (D-API-14).
  - A sleeping ticker's callback given its own handle.
  - `PluginError::Cancelled` either produced or removed: **produced since milestone 2.5 part B** (built, 2026-11-17): a cancelled `CancelToken` produces it. `Channel::listen` returning a handle (with R-PKG-6): to do.
  - Effects running only at a flush: documented today; decide whether to change.
  - **(Built 2026-12-14)** Animated scroll to an offset or a row: `ScrollHandle`, bound with `ScrollView::handle`, `VirtualList::handle` and `VirtualGrid::handle` (completion proposal 6).
  - **(Proposed)** An edit filter hook on `TextField` and a limit in characters, not bytes (completion proposal 13).
  - **(Built 2026-12-16)** App-defined inherited values: a typed context on scopes, `provide` and `inherited` ([D-VIEW-14](decisions.md#d-view-14); completion proposal 8; Parity "Inherited values", now Done).
  - **(Proposed)** A lifetime rule or warning for plugin calls made in handlers of elements built inside `bind_children`: such a call is cancelled as soon as the element is rebuilt, and nothing says so. Either the call belongs to a scope the author chooses, or a debug warning names the cancellation.
- **For:** app authors (a form needs `Button::enabled`, the error slot and the focus handle).
- **Depends on:** nothing; the form gaps are proposed for milestone 2.5, the rest beside P3.
- **Done when:** each line has a test and a reference entry; Extending §16's rows are removed.

#### R-CORE-10. Keys, an adjustable role and numeric ranges for custom controls

Status: Planned\* (numeric range and meter role: BL P2; `Semantics::disabled` refusing taps: BL P2, not built by decision of 2026-11-17; claiming keys: built 2026-12-12; the adjustable element, `BuildCx::on_adjust`: built 2026-12-14; merged semantics, `BuildCx::set_merge_semantics`: built 2026-12-15) · Size: medium (`framebind-core` focus and semantics, the patched Android adapter's mapping) · Sources: BL P2; D-A11Y-07; Extending §16. · Phase 1 for ranges, merging and disabled taps (tier 1); key claiming in phase 2 and tier 2. The other control roles are R-CORE-24.

- **What will be built:**
  - **Built (2026-12-12):** a focused widget claims keys (any key but Tab, `Key::PageUp` and `Key::PageDown` among them) with `BuildCx::on_key`, before they move the focus.
  - An optional numeric range on `Semantics` (min, max, now), mapped to AccessKit's numeric value and to Android's `RangeInfo`; `progress_bar` served with it; a meter role (BL P2).
  - **(Built 2026-12-14)** An adjustable element (`BuildCx::on_adjust`, `Adjust`): a service's increment, decrement and set value, and the arrows, Home, End, Page Up and Page Down, reach one handler; a slider is `Role::Slider` with `Semantics::range`.
  - `Semantics::disabled` refusing taps and activation in the core, so a widget cannot forget (BL P2). **Not built, by decision (2026-11-17): each widget handles it, with the `bind_enabled` opt-in** (spec decision 13 answered no; [D-A11Y-07](decisions.md#d-a11y-07) stays in force).
  - **(Built 2026-12-15)** Merging a subtree's semantics into one node (`BuildCx::set_merge_semantics`; Parity "Merge and exclude", now Done).
- **Why:** the slider (R-CORE-22), the pickers and every outside control widget need them; Extending's star rating is a `Role::Slider` with a range and one `on_adjust` handler (2026-12-14).
- **Done when:** the star rating of Extending §4.3 can be written with arrow keys and the adjustable role; accessibility tests check the range and the role through `accesskit_consumer`.

#### R-CORE-11. P3: the second widget group (core part)

Status: Planned (CD §5.4, before milestone 3; the split decided 2026-11-16, D-SCOPE-17) · Size: large (eight widgets under the contract, each with a gallery page) · Sources: CD §5.4; status.md "Next".

- **What will be built:** in `framebind-widgets`: bottom sheet, tabs and bottom bar, switch, checkbox, radio, menu or dropdown, pull-to-refresh. The app bar, chip, search field and empty state go to the common widgets package R-OFF-7 (D-SCOPE-17; §5.2).
- **Done (2026-12-26):** pull to refresh, `refresh` on `scroll_view`, `virtual_list` and `virtual_grid` ([D-VIEW-17](decisions.md#d-view-17)).
- **Depends on:** R-CORE-4 (menu, dropdown, bottom sheet); R-CORE-24 for the checkbox, radio, tab, menu and list-box roles (only `Role::Switch` exists); R-CORE-25 for pull-to-refresh's overscroll and drag-end events.
- **Must not break:** S1, S6 and the component contract.
- **Done when:** each widget meets every contract rule with its tests and a gallery page; the first-party app's screens can be built from them.

#### R-CORE-12. Images

Status: Planned (Roadmap 1; tier 1 since 2026-11-16, D-SCOPE-20; decoders decided the same day, D-RENDER-11) · Size: large (a texture primitive, a decoding interface on each host, a threat model, the decoder experiment) · Sources: Roadmap 1; completion proposal 7, completion proposal 16; D-RENDER-11; D-SCOPE-20.

- **When:** tier 1, before milestone 3 (D-SCOPE-20, 2026-11-16), after the core primitives it needs: R-CORE-2 for decode results, R-CORE-7 for the host's lifetime, R-CORE-8 for wiping secret pictures.

- **What will be built:** an `image(...)` widget for pictures from the bundle, a file or the network, with a placeholder and an error state; a texture primitive behind the `Backend` trait; decoding off the UI thread with size limits checked before any pixel is allocated; a picture cache with a memory budget; secret pictures wiped on eviction; network images through a plugin (Roadmap 1).
- **Decoders (decided 2026-11-16, D-RENDER-11):** the platform's own decoders by default: Android's (`ImageDecoder`, through the host) and later iOS's (ImageIO), so no decoder ships in the app and the OS keeps them patched. The core defines the decoding interface (bytes in, a bounded pixel buffer out, through the host) and the texture primitive. The formats are those the platform decodes.
- **The decoder experiment (planned, inside this item).** For decoding in Rust (platforms with no system decoder, or identical output everywhere), the maintainer chose the method of the Apple bindings and VoiceOver adapter experiments: build our own, compare it side by side with the existing options (third-party crates, the platform decoders), measure, then decide. Measure: app size per format; peak and settled memory; decode time on the test phone; correctness on a test corpus (reference images per format, compared pixel by pixel); behaviour on malformed and hostile files, since decoders are a security surface (fuzzing, bounded allocation, no panic across the boundary); upkeep (lines of code, dependencies, advisories, maintainers). The decision follows the results. The phone is used only with the maintainer's go-ahead.
- **Needs first:** a spec with a threat model; any Rust decoder through the dependency rules and `cargo deny`, with fuzzed input tests (Roadmap 1).
- **Proposed, for the spec:** about 0.16 MB of the 5 MB per-phone budget is left (spec §4.3), which the platform decoders do not touch. Density variants (1x, 2x, 3x by `Env.scale`) and corner radii on pictures, which round avatars need (triage row 6). An anti-aliased rounded-rect clip, for pictures in rounded cards (completion proposal 7). The aspect-ratio option in layout is built (2026-12-14, R-CORE-14).
- **Depends on:** P2; R-CORE-2 helps for decoding results.
- **Must not break:** S1, S2 (each decoder's size is measured), S4.
- **Done when:** the spec's tests pass, a gallery page shows images, and the memory budget holds on the test phone.

#### R-CORE-13. Drawing: arcs, paths, scale and rotation

Status: Planned\* (arc or path: BL P2, D-RENDER-10; scale and rotation: BL docs lists "`Transform` translates only" as a known limit that needs a decision, no milestone; gradient fills: spec §4.2 "planned, not built"; stroke options proposed) · Size: large (new renderer primitives and shaders) · Sources: BL P2; BL docs; BL 2d T7; spec §4.2; completion proposal 9.

- **What will be built:** an arc or a general path, filled and stroked, on `Painter`, behind the `Backend` trait; scale and rotation in `Transform`; then the round caret handle replaced by the platform shape (T7, waits on rotation); linear and radial gradient fills in the quad primitive (spec §4.2 names gradient fills as "planned, not built"; the triage places them in the core, since no package can add a fill type). **(Proposed)** stroke caps, joins and dashes (completion proposal 9); ellipses and per-side borders later (tier 3). Blur regions, the other half of spec §4.2's line, need offscreen layers: R-CORE-27.
- **Design input:** icons already rasterise SVG paths, arcs included, into atlas masks (D-RENDER-09), which may serve static paths.
- **Must not break:** S1 (no per-frame allocation for steady paths), the golden images once R-DX-2 exists.
- **Done when:** a determinate ring and a pie chart can be drawn in the example crate; transforms have hit-testing tests.

#### R-CORE-14. Lists and layout gaps

Status: Partly built: variable row heights and the aspect ratio, not measured; the rest Planned\* (BL docs, BL P2) · Size: medium · Sources: BL docs; BL P2; Parity.

- **What will be built:** variable row heights in `virtual_list` and a row's content clipped to its row (BL docs); column wrap and percentage children of a content-sized row (BL P2); the `Direction` default decided (BL docs, with R-PKG-6). Variable row heights are tier 1, before milestone 3 (D-SCOPE-20).
- **Built (2026-12-16):** variable row heights, `VirtualList::measured`, with the rows on screen kept in place when a row above them changes height. The virtualised grid and sticky headers are built too, in `framebind-widgets` ([D-VIEW-17](decisions.md#d-view-17)). Open: a fixed row's content clipped to its row, column wrap, percentage children, the `Direction` default.
- **Built (2026-12-14):** `LayoutStyle::aspect_ratio` and `Flex::aspect_ratio`; Material 3's five width classes (`WidthClass`, `WindowSize::width_class`, the `MIN_*_WIDTH_DP` edges) and the recipe that rebuilds a layout only on a class change (the building guide). **Built (2026-12-17):** the layout builder, `width_layout`, which builds its child per width class. Built, not measured ([D-SCOPE-29](decisions.md#d-scope-29)).
- **Done when:** a list of mixed-height rows keeps `frames=120` on the test phone with the maintainer's go-ahead; layout tests cover each case.

#### R-CORE-15. Custom themes

Status: Planned\* (constructors and installing a theme: BL P2, BL docs, D-API-06; per-widget and subtree overrides built 2026-12-18) · Size: medium · Sources: BL P2; D-API-06; essentials drawing plan task H1.

- **What will be built:** constructors or builders for `Colors`, `TypeScale`, `TypeStyle`, `Space`, `Radius` and `Theme`, and a way to install a theme for the app (built: the constructors, `Look` and `set_look`; every built-in widget reads its colours and tokens through `ThemeSource`, none calls `theme(dark)`, and `Flex::shadow` draws the theme's raised level since 2026-12-18 (read 2026-12-18)). **(Proposed)** first, as a tier 1 quick win, more colour roles than the 11 `ColorRole`s (secondary, containers, error container).
- **Built (2026-12-18): per-widget and subtree overrides.** `theme_override(adjust, child)` draws `child`, one widget or a part of the screen, with the theme around it passed through `adjust` (`fn(LookInput, Theme) -> Theme`, the form `Look::with_adjust` takes), on core's `provide` (D-VIEW-14). `theme_source(cx)` gives the nearest override's memo, else the app's. Nested overrides apply from the outside in; the installed look, dark mode and the density reach the subtree with no rebuild; the density's target floor holds; a list row or a `show_when` child built later and a dialog built inside take the override, and a navigator's screens and a snackbar take the theme where the navigator or the host was built. Tested under Soft and a Glass-like look (Soft with Glass's control sizes) at both densities (`framebind-widgets` `src/tests/theme_override.rs`), and under the Glass look itself (`framebind-look-glass` `tests/theme_override.rs`), with heap pins (a look or dark switch costs an override 2 heap operations, the frame after it 0) and the gallery's Theme override card. Built, not measured (Q19 of the plan: twin cards, no measure). There is no theme per widget kind (Flutter's `FilledButtonTheme`): an override changes the roles every widget in it reads. The contrast of the colour pairs `adjust` sets, and honouring Increase Contrast and Reduce Transparency in it, are the app's job; the framework checks neither.
- **Must not break:** dark mode, font scale and bold text without a rebuild (component contract).
- **Done when:** an app installs its own theme and every built-in widget follows it, light and dark, tested.

#### R-CORE-16. Text styling

Status: Planned\* (the app-chosen font family decided on 2026-11-16, D-TEXT-08; the rest proposed: Parity gap 9, "no document mentions them") · Size: large · Sources: Parity §5 gap 9, §6; D-TEXT-08.

- **What will be built:** rich text spans (several styles in a paragraph), italic, underline and strike-through, letter spacing, selectable static text; inline widgets in text later (tier 3); an app-chosen font family, shipped by the app as an opt-in, while system fonts mapped read-only stay the default and the first-party app keeps them (D-TEXT-08). Paragraph alignment is split out into R-CORE-29, since it needs no font-crate move (triage proposal 11). Spans need the shaper and the line breaker, so they are core.
- **Depends on:** R-OSS-4 (the shaping move).
- **Done when:** per its spec; spans, style fields and selectable text each have layout and editing tests.

#### R-CORE-17. Localisation: built-in strings and the locale

Status: Planned\* (localised built-in strings: BL 2d T6/T7, "Strings go through localisation once it exists", and `status.md` "Before the open-source release"; the backlog's open-source section has no such item, completion check C7; the locale in `Env` is R-CORE-26) · Size: medium · Sources: BL 2d T6/T7; `status.md`; Parity "Internationalisation".

- **What will be built:** the framework's own strings ("Show", "Hide", the text menu, and the patched Android accessibility adapter's "Partially checked" and "Tab", constants in `vendor/accesskit_android/src/node.rs`) translated, with a way for an app to supply or override them, following the locale R-CORE-26 puts in `Env`. App message catalogues, plurals and date and number formatting are the localisation package (R-OFF-15), outside the core.
- **Depends on:** R-CORE-26 (the locale in `Env`).
- **Done when:** the built-in strings follow the locale in tests.

#### R-CORE-18. Bidirectional text and right-to-left layout

Status: Planned (full support decided 2026-11-16, D-LAYOUT-04) · Size: large · Sources: BL docs; D-LAYOUT-01 cost; D-TEXT-02; D-LAYOUT-04.

- **What will be built:** logical start and end edges in the layout API; mirrored flex layout and widgets for right-to-left locales; bidirectional paragraphs in `framebind-text` (the Unicode bidirectional algorithm, caret and selection rules). `slider` lays out left to right only (2026-12-16); its part is three places: the value under a touch, the thumb's and the track's place, and the Left and Right keys.
- **When:** the start and end edges in tier 1 (phase 2, before P3), the rest early in tier 2 (phase 5). Why the API part is tier 1: `Edges` and `Insets` had public `left` and `right` fields (`docs/public-api/framebind-layout.txt`; since 2026-11-24 the sides are named start and end, `Insets` is `Offsets`, and mirroring stays with R-CORE-18), the first public release comes before tier 2 is built (D-OSS-17), and renaming them after 0.1.0 would be a breaking change for every outside author. Bidi and mirroring add behaviour without changing those names, so they can follow in tier 2.
- **Depends on:** R-OSS-4 (script itemisation) and R-CORE-26 (the locale) for the tier 2 part; nothing for the API part.
- **Done when:** Arabic and Hebrew text lay out and edit correctly in tests, and a right-to-left locale mirrors the layout.

#### R-CORE-19. Navigation extras

Status: Planned\* (nested navigators decided for tier 1 on 2026-11-16, D-SCOPE-20; the rest proposed: Parity "Navigation and routing"; the per-platform transition is iOS §17 R7) · Size: medium · Sources: Parity; iOS §17 R7; triage proposal 4, triage proposal 7; D-SCOPE-20.

- **What will be built:** a result from a popped screen; nested navigators for tabs, a stack per tab (tier 1, decided 2026-11-16, D-SCOPE-20; one level first); a per-platform transition chosen by the host (iOS's interactive pop, iOS §17 R7); replacing the whole stack in one step, and transition progress for shared-element transitions (triage proposal 4, with R-CORE-8's `Navigator::reset`); a host hook that hands any new intent (links, shortcuts, notification taps) to the plugins that ask for it (triage proposal 7). The routing and push packages (R-OFF-17, R-OFF-21) build on it.
- **Done when:** decided per point; each with navigator tests.

#### R-CORE-20. Input extras

Status: Proposed (Parity §6 "Later") · Size: medium · Sources: Parity "Gestures and input"; triage proposal 12.

- **What will be built:** multi-touch scale and rotation gestures; raw move, up and cancel handlers with the pointer id and kind (so app code can tell a pen from a finger, completion check C3); a public gesture recogniser API in the arena (triage proposal 12). Moved out on 2026-11-15 (§5.2): haptics to a package (R-OFF-10), drag and drop inside one app to a package (R-OFF-12). App-defined shortcut maps are deferred to the desktop parity map; a hardware keyboard on a phone or tablet is served by R-CORE-10's key claiming. Desktop hover, mouse buttons and the wheel are R-DESK-1.
- **Done when:** decided per point; gesture-arena tests for each recogniser.

#### R-CORE-21. Animation helpers

Status: Proposed (Parity "Animation": custom curves, implicit widgets, switch animations, "no document mentions them") · Size: small · Sources: Parity.

- **What will be built:** custom easing curves beside the four `Easing` values, and a public friction or decay simulation. They extend core types, so they are core. The implicit helpers (animated opacity, size, position) and the cross-fade moved to the motion helpers package (R-OFF-13) on 2026-11-15: they need only public items (§5.2).
- **Done when:** each has an allocation test while moving and a no-frame test at rest.

#### R-CORE-22. Slider

Status: Planned (Roadmap 2, after milestone 3; built 2026-12-15 with the essentials: `slider`, one thumb, continuous or stepped, adjustable by keys and services through `BuildCx::on_adjust`, with a gallery card; built, not measured until the Compose twin and its measure, tasks T1 to T4 of the essentials plan) · Size: medium · Sources: Roadmap 2.

- **What will be built:** `slider` in `framebind-widgets` under the contract, using the pan gesture and the canvas (Roadmap 2), with the adjustable role, the numeric range and arrow keys of R-CORE-10.
- **Depends on:** R-CORE-10.
- **Done when:** contract tests and a gallery page.

#### R-CORE-23. OpenGL fallback renderer

Status: Planned, not scheduled (D-RENDER-05). On 2026-11-19 the maintainer dropped its priority: it is the lowest, it has no date, and it is not required for Android v1, the 0.1.0 release, iOS or desktop. It is looked at again only when a real device or a user shows that Vulkan is missing or broken there; it is not cancelled. Until then an app built on the framework needs Vulkan 1.1 (D-RENDER-08), on Android 11 (API 30) or later, 64-bit. · Size: large · Sources: spec §9 "OpenGL"; D-RENDER-05.

- **What it builds, when brought back:** an OpenGL backend behind the `Backend` trait (OpenGL ES 3.0 on Android, 3.3 core on Windows and Linux), shaders from the same WGSL, chosen when Vulkan device creation or the first frame fails. This item measures the Android fallback against the phone parity map; the Windows and Linux use belongs to track G and the desktop parity map (R-DESK-5).
- **Depends on:** R-DX-2 (golden images keep the backends pixel-identical).
- **Done when:** its spec decides the Android API floor it would allow, once a device or user need brings it back.

#### R-CORE-24. Accessibility roles and states for standard controls

Status: Planned\* (built 2026-12-12 with the essentials: `Role::{Checkbox, RadioGroup, Radio, Slider, TabList, Tab, Menu, MenuItem, ListBox, ListBoxOption}`, `Semantics::mixed` and `range`, mapped by AccessKit, the patched Android adapter and the Apple mapping, and the segmented control and tab bar on the radio and tab roles; still planned: combo box, table and cell, tooltip, the expanded state; decided for tier 1 on 2026-11-16, D-SCOPE-16; triage proposal 1, completion proposal 2) · Size: small to medium (new `Role` variants and states, the patched Android adapter's mapping, tests) · Sources: §4.6 M1; triage §3 MP-ROLES; completion §8.

- **What will be built:** roles for checkbox, radio button with its group, tab and tab list, menu and menu item, list box and option, combo box, table and cell, tooltip; an expanded state. Mapped by AccessKit and the patched Android adapter; tested through `accesskit_consumer`. The adjustable (slider) role is R-CORE-10.
- **Why:** before 2026-12-12 `Role` had 11 variants and only one control role, `Role::Switch`. A checkbox, radio, tab bar, menu or dropdown built then was announced with the wrong role, and no package can add a role, because `Role` is a closed enum in `framebind-core`. §4.6 ranks it first: 19 rows, 7 of them in tier 1.
- **Depends on:** nothing. Before the P3 plan (phase 1).
- **Must not break:** S3 (a new variant is additive; `Role` is not a host-facing enum).
- **Done when:** every role and state has an accessibility test; R-CORE-11's widgets use them.

#### R-CORE-25. Scroll phase and overscroll events; then a public scroller core

Status: The events built (2026-12-12: `ScrollPhase`, `ScrollView::on_phase`, `VirtualList::on_phase`, `VirtualGrid::on_phase`); the wheel on a phone and the public scroller core open (the events decided for tier 1 on 2026-11-16, D-SCOPE-16; the scroller core proposed; completion proposal 5, triage proposal 2) · Size: small for the events, medium for the scroller core · Sources: §4.6 M7.

- **What will be built:** first (tier 1, before P3), public drag-start, drag-end, fling-end and overscroll events on `scroll_view` and `virtual_list`, which pull-to-refresh needs; a mouse wheel on a phone or tablet scrolling them (the phone part of the Scroll wheel row). Later (tier 3), the offset-driven scroll container that `scroll_view` and `virtual_list` use (`scroll_view_over`, today `pub(crate)` in `framebind-widgets`) made public, with its fling and overscroll, so slivers, collapsing bars and animated lists are packages, not copies of the fling.
- **Must not break:** S1, S6 (Android's fling: the platform's scroller, with the in-tree spline as the fallback, D-ANIM-06).
- **Done when:** the events have scroll tests (they do); later, a package in the repository builds a collapsing bar on the public scroller core alone.

#### R-CORE-26. More host values in `Env`

Status: Planned\* (the window size and lifecycle states decided for tier 1 on 2026-11-16, D-SCOPE-16; the rest proposed; completion proposal 3, completion proposal 4, completion proposal 14; triage proposal 5) · Size: small · Sources: §4.6 M9, M15.

- **What will be built:** tier 1: the window size (the host already passes it to `App::set_viewport`), and lifecycle states beyond `Env::foreground` (inactive, hidden; iOS I5 maps them). Tier 2: the user's locale and 12/24-hour preference, changed without recreation if O-I4 lists `locale` in `configChanges`, and a platform value for per-platform behaviour (with D-IOS-10). Tier 3: high contrast.
- **Built (2026-12-08; no host sets them):** the display values the Glass look needs: `Env::increase_contrast` (tier 3's high contrast, in core; its sources are phase 1e of the Apple look design, section 5.2), `Env::reduce_transparency` and `Env::density` (`Touch` or `Compact`), with `App::set_increase_contrast`, `App::set_reduce_transparency` and `App::set_density`.
- **Depends on:** R-CORE-7 for the locale's `configChanges` decision.
- **Done when:** each value has a host test on Android and its line in the host contract.

#### R-CORE-27. Offscreen layers and effects

Status: Proposed (triage proposal 6, completion proposal 10; blur regions in spec §4.2 "planned, not built") · Size: large (render targets on every backend) · Sources: §4.6 M20, M35.

- **What will be built:** one design for rendering a subtree to a target and compositing it: true group opacity, blur (spec §4.2), colour filters, blend modes, cached layers; then app shaders through a public pipeline. Tier 3, after images, unless a screen needs blur sooner.
- **Must not break:** S1, S2.
- **Done when:** its spec measures the memory cost of a target on the test phone (with the maintainer's go-ahead).

#### R-CORE-28. An embeddable host and iPad scenes

Status: Proposed (triage proposal 9) · Size: large · Sources: §4.6 M27.

- **What will be built:** a host that is a view, not a whole activity (add-to-app), several scenes on iPad (iOS §1.4 "recommended for a later spec"), and a host API for custom embedders, built on R-IOS-1's `framebind-host`.
- **Depends on:** R-IOS-1. Tier 3.

#### R-CORE-29. Paragraph alignment

Status: Planned (tier 1, decided 2026-11-16, D-SCOPE-20; triage proposal 11) · Size: small (justify: medium) · Sources: triage row 56 (moved to the completion check on 2026-11-16).

- **What will be built:** start, end, center and justify alignment of a paragraph's lines in `framebind-text`, through `TextStyle` or the text element. It needs no font-crate move, so it is split out of R-CORE-16. Tier 1 (D-SCOPE-20), before P3's empty state.
- **Done when:** layout tests for each alignment, and right-to-left ready (start and end, not left and right).

#### R-CORE-30. A custom layout delegate and baseline alignment

Status: Proposed (triage proposal 10) · Size: medium · Sources: §4.6 M30, M33.

- **What will be built:** baseline alignment in `framebind-layout` with a baseline from text leaves; an app-defined layout delegate (`Measure` sizes leaves only today). Tier 3.

#### R-CORE-31. Core widget additions

Status: Proposed (triage proposal 13) · Size: small · Sources: triage rows 18, 26, 33, 34.

- **What will be built:** `ButtonVariant::Outlined`; a `list_tile`; a long-press context menu on P3's menu (the right-click part is desktop); a fading scroll indicator and a fast-scroll thumb on `scroll_view` and `virtual_list` (tier 3).
- **Depends on:** R-CORE-11.
- **Done when:** each meets the component contract with a gallery page.

#### R-CORE-32. A headless entry point

Status: Proposed (triage MP-HEADLESS; it was "not planned" in §7 until 2026-11-15) · Size: large · Sources: triage rows 92, 97.

- **What will be built:** a way for the host to run Rust app code with no UI, for background work and notifications that arrive while the app is closed. Kotlin-only background work already works through a plugin's Kotlin half. Tier 3.
- **Depends on:** R-CORE-7.

#### R-CORE-33. Renderer efficiency, stages 0 to 3

Status: In progress. Stage 0 (the measuring tools) is built; stage 0b (position coordinates in the shaders) is the default since 2026-11-28; stage 1 (the clamped clip, no fragment `discard`) is the default since 2026-11-29; stage 2 (the opaque path with depth) is the default since 2026-11-30; stage 3 (partial redraw) is built and paused in the Lab state since 2026-11-30, off by default; the maintainer moved the renderer work from the GPU to CPU efficiency on that day, and CPU efficiency is the next renderer work in this item · Size: large (its own spec and four plans, and a phone check for each stage) · Sources: the design (approved 2026-11-22); the plans stage 0, stage 1, stage 2 and stage 3; [D-RENDER-13](decisions.md#d-render-13) to [D-RENDER-20](decisions.md#d-render-20); [D-PERF-08](decisions.md#d-perf-08), [D-PERF-09](decisions.md#d-perf-09); [`status.md`](status.md) "GPU energy". · Phase 0 and tier 1 (decided by the maintainer on 2026-11-29: §8, question 21): it runs now and no phase 1 item waits for it. Track C because every stage changes `framebind-render`'s frame path, as R-CORE-1, R-CORE-5 and R-CORE-23 do; the tools of stage 0 are the means, not the item (track D holds the test library, goldens, diagnostics and measuring, §4.1).

- **What is built:**
  1. **Stage 0, the tools, with no change to the pixels drawn:** the cost model `Scene::cost` ([D-PERF-08](decisions.md#d-perf-08)), the scene set S1 to S7, a reference renderer on the CPU with golden hashes ([D-TEST-12](decisions.md#d-test-12); R-DX-2), GPU time from two Vulkan timestamps with the frame report and the replay mode ([D-RENDER-13](decisions.md#d-render-13)), the renderer config and the lab property ([D-RENDER-14](decisions.md#d-render-14)), the readback check ([D-RENDER-15](decisions.md#d-render-15)) and the lab page. The switches and the frame report reach app developers through R-PKG-10.
  2. **Stage 0b:** the four shaders that draw quads, shadows, glyphs and colour glyphs compute their local and atlas coordinates from the fragment's position. It is the one stage allowed a bounded pixel difference: on the Poco X8 Pro it measured at most 4 levels on at most 0.132% of the pixels, inside the device bound the maintainer set on 2026-11-27 (4 levels, 0.15%; [D-RENDER-15](decisions.md#d-render-15)); no second GPU confirms it.
  3. **Stage 1** ([D-RENDER-17](decisions.md#d-render-17); present fences where the device has them, [D-RENDER-16](decisions.md#d-render-16)): the vertex stage clamps each quad to the clip snapped to whole pixels, so quads, shadows and glyphs run no clip test and no `discard`; a line inside its clip draws with a clamped line shader. On the Poco X8 Pro every replayed frame's GPU time falls by 4.4% to 10.5% against stage 0b alone, and settled PSS is 0.44 MiB lower ([the read of 2026-11-29](../benchmarks/results/android/2026-11-29-poco-clean-read.md)).
  4. **Stage 2** ([D-RENDER-18](decisions.md#d-render-18), [D-RENDER-19](decisions.md#d-render-19), [D-PERF-09](decisions.md#d-perf-09)): an opaque quad is cut into a flat interior and up to four strips; with depth, one pass draws the interiors front to back with a depth test and a second pass draws the rest, so hidden area is not shaded; a device without depth draws in runs. It is the default since 2026-11-30 (the maintainer's word, on gates A to D); an app opts out with `StageChoice::Off` or the lab key `opaque=0`, and the stage always warns (one `RendererStageNeeds`) when stage 1 or stage 0b is opted out. Gates A, C and D were read on the Poco and gate B on the host: against stage 1, GPU time falls by 47.9% to 66.7% on the card feed, the stacked sheets and the transition's feed frame, by 23.4% on the List, and does not change beyond the spread on the text page ([the same read](../benchmarks/results/android/2026-11-29-poco-clean-read.md); the identity checks and gate D in [sitting 2](../benchmarks/results/android/2026-11-27-poco-round-sitting2.md)). Gate C is read in µs (the maintainer, 2026-11-29): the fall in µs per pass against half the modelled saving in µs. Gate E is not measurable on the Poco's charge counter: two battery runs gave no verdict (+8.0 and +7.5 mAh, each inside the spread; [2026-11-29](../benchmarks/results/android/2026-11-29-poco-battery-opaque.md), [2026-11-30](../benchmarks/results/android/2026-11-30-poco-battery-opaque-short.md)).
  5. **Stage 3** ([D-RENDER-20](decisions.md#d-render-20)): damage comes from the packed instances, a second render pass that loads redraws only the changed region, and, for a lab check only, `VK_KHR_incremental_present` carries the region with the lab key `present=1` on a device that lists it ([D-RENDER-20](decisions.md#d-render-20)). Lab key `partial=1`. On the spinner's steps (scene S6 of the scene set) the GPU time per frame falls 97.8%, 5.61 ms to 0.126 ms ([sitting 3](../benchmarks/results/android/2026-11-27-poco-round-sitting3.md)). On frames that change whole (the List's flings, the transition) the GPU time does not rise and the render thread's time rises by 160 to 430 µs a frame, which fails gate D on the List ([checks of 2026-11-29](../benchmarks/results/android/2026-11-29-poco-stage3-checks.md)).
- **What is open:**
  - **CPU efficiency is the next renderer work (the maintainer, 2026-11-30):** the GPU part is wrapped up. On a Pixel 8 in Firebase Test Lab stage 2 lowers the gallery's GPU power by 26% and the GPU is under 2% of the app parts (about 9 mW against about 259 mW of CPU), so the CPU is where the remaining saving is; the first step is to measure where the CPU power goes during flings on the Test Lab Pixel ([results](../benchmarks/results/android/2026-11-30-pixel8-energy-ab.md)).
  - Stage 3 is paused in the Lab state (2026-11-30); nothing more of it is built now. Its default waits for the fix for depth devices and the reads that wait for it, and the maintainer's word. With stage 2 the default, every app frame on a device with depth is a depth frame, which `FrameLayout::pass_plan` makes a full redraw, so `partial=1` redraws the whole surface there; stage 3 is measured with `opaque=0` or `depth=0` until the fix (the maintainer chose it on 2026-11-30, not built: a frame that redraws only a region draws without depth, in runs; [D-RENDER-20](decisions.md#d-render-20)). The whole-frame fix (option A: stop hashing during runs of whole-damage frames) is built and gate D passes with it on the Poco (2026-11-29). The production rule is decided (2026-11-29): an allow-list keyed on GPU name, driver version, device model and Android SDK level, whose first entry is the Poco X8 Pro; every device not listed keeps full redraw, and the allow-list is not built (stage 3 task 10). Incremental present (`present=1`) ran on the Poco with the bottom-left fix (2026-11-30).
  - Gate E is not measurable on the Poco's charge counter (the maintainer, 2026-11-30), and stage 2 became the default on gates A to D. Its first reading is on a Pixel 8 in Firebase Test Lab (2026-11-30): stage 2 lowers GPU power by 26% and the app parts by 1.6%, and Framebind's app parts read 576.8 mW against Compose's 646.0 and Flutter's 639.1 ([results](../benchmarks/results/android/2026-11-30-pixel8-energy-ab.md)). No energy result is claimed for stage 1 or stage 3.
- **Measured on one phone:** gates A, C and D of every stage are read on the Poco X8 Pro (gate B on the host). The Pixel 6, the one phone that reports GPU energy, is not available (the maintainer, 2026-11-25), so no stage is measured on it; the energy reading of stage 2 is from a Pixel 8 in Firebase Test Lab (above).
- **Results:** [`benchmarks/results/android/`](../benchmarks/results/android/), the files of 2026-11-26 to 2026-11-30, the main ones [`2026-11-29-poco-clean-read.md`](../benchmarks/results/android/2026-11-29-poco-clean-read.md) (gates C and D for stages 1 and 2), [`2026-11-29-poco-stage3-checks.md`](../benchmarks/results/android/2026-11-29-poco-stage3-checks.md) (stage 3 on whole frames) and [`2026-11-29-defaults-vs-twins.md`](../benchmarks/results/android/2026-11-29-defaults-vs-twins.md) (the gallery at the new defaults against the Compose and Flutter twins; stage 2 was not the default then), and the stage 2 battery runs [`2026-11-29-poco-battery-opaque.md`](../benchmarks/results/android/2026-11-29-poco-battery-opaque.md) and [`2026-11-30-poco-battery-opaque-short.md`](../benchmarks/results/android/2026-11-30-poco-battery-opaque-short.md).
- **Why:** on a Pixel 6 the gallery's GPU part read 0.82 mAh for a window of flings and rest, against 0.20 mAh for the Compose twin, over about the same number of frames (1,597 and 1,609), so the cost is per frame, in the drawing ([`status.md`](status.md) "GPU energy"; design §1.1). Efficiency is the second pillar, and a measure behind native is an open defect (rule 17, R-DX-7).
- **For:** every app on the framework; the app developers who read the numbers for their own screens through the switches and the frame report.
- **Depends on:** nothing. R-DX-7's twins are the comparison; R-CORE-1 makes the low-rate frames that partial redraw makes cheaper.
- **Must not break:** S1 and S2; every stage draws the same pixels as the stage before it (stage 0b: within its accepted bound; proved by the reference renderer on the host and by the readback check on the phone), zero UI-thread heap operations per steady frame and no frame at rest; no stage adds more than 0.5 MiB of settled memory unless the maintainer accepts its stated cost (design §2.1).
- **Done when:** each stage passes gates A to D of design §9.5 before it becomes the default, or is left in the Lab state with the maintainer's recorded reason; gate E is reported, and a rise beyond the spread blocks the default (stage 2's gate E gave no verdict and the maintainer made it the default on gates A to D, 2026-11-30); the stage plans' closing tasks are done; `architecture.md` §15 and `status.md` name where each stage lives.
- **Out of scope:** stage 4 (shadow fringe profiles, built only if the card feed's shadow class stays among its two costliest after stage 2), layer caching (design §4.6), relaxed precision, and a measurement on a phone that reports GPU energy.

### 6.4 Track D: developer experience and tooling

#### R-DX-1. A shared test library

Status: In progress (BL P2's helper is built as `TestNative::install_with`; the crate `framebind-test` is built, 2026-11-24, from `2026-11-23-test-harness` and D-TEST-13, with one widget-pack test; the demo plugin and the other copies move to it when each file is next changed) · Size: medium (moving helpers into a published crate under the stability promise) · Sources: testing.md §2; BL P2.

- **What will be built:** a test-support crate for app and package authors (working name `framebind-test`): an app with a test font, `settle`, tap and drag helpers, finders by role and label, the accessibility tree checked as the adapter does, `assert_steady` (no heap operations per steady frame) and "nothing at rest", and `TestNative::install_with`, which sets the answers before the calls held at start-up are sent (BL P2, built in `framebind-core`). Today these helpers are copied between crates (testing.md §2).
- **Open choices:** which font the crate ships for tests (it must carry its licence, as `examples/widget-pack/tests/fixtures/` does).
- **Depends on:** R-PKG-6 before it is published (it becomes public API); the team's own packages use it before that.
- **Done when:** `examples/widget-pack` and the demo plugin use it instead of copies; the CLI templates use it.

#### R-DX-2. Golden images

Status: Planned (D-TEST-05: 2d-2, no plan; D-IOS-13) · Size: medium · Sources: spec §8, §9; D-IOS-13; iOS §14.3.

- **What will be built:** golden screenshots of the real Vulkan backend on Mesa's software renderer (lavapipe), and Android reference frames captured once from the test phone (D-IOS-13), so Metal output (and OpenGL output, if that fallback is ever built; not scheduled, R-CORE-23) can be compared.
- **Proposed:** a golden-test helper in R-DX-1, so packages can test their own widgets' pixels.
- **Done when:** a golden test per primitive kind runs on the Mac; the reference frames are recorded.

#### R-DX-3. Diagnostics

Status: Proposed (Parity "Tooling": no inspector) · Size: medium · Sources: Parity §5 gap 15; triage proposal 8; completion §4 (quick win 14).

- **What will be built:** first (tier 1, phase 2), a debug warning when content overflows its box. Later (tier 3): a debug-only overlay and dump the framework draws itself: the element tree with layout boxes, the accessibility tree, and why the last frame ran (signal, animation or input); and input injection through the same hook for driver tests (triage proposal 8; R-DX-6 uses it). It shows structure and counts, never text content (S4), and is compiled out of release builds.
- **Done when:** the overflow warning has a test; then a debug build shows the overlay on the gallery.

#### R-DX-4. Fast restart first; then a hot-reload attempt

Status: Planned (decided 2026-11-16: plan an attempt, D-SCOPE-15; the design is open) · Size: medium (fast restart in the CLI), large (the attempt) · Sources: Parity "Hot reload", "Hot restart"; D-SCOPE-15.

- **What is feasible in this design, and what is not:**
  - **Fast restart: feasible.** Rebuild only the Rust library, push it to the device and restart the activity, skipping the APK packaging. State is lost, as on any restart.
  - **Stateful hot reload as Flutter has it: not feasible in today's design without new work (the spike tests these limits).** App code is compiled Rust in one native library. Flutter reloads because a VM can inject new code into a running isolate. Loading a second `.so` into the running process would leave the old code's signals, closures and thread-locals behind, and a changed type layout is undefined behaviour. Function-level hot patching exists in the Rust ecosystem (general knowledge, not checked for this document), with limits on type changes; it would be a large tool to adopt and needs a new dependency.
  - **A desktop preview: feasible later.** Once the macOS host exists (R-DESK-2), a views crate can run in a window on the development machine and restart in a second or two.
- **The plan (D-SCOPE-15):** fast restart is the fallback and the first deliverable, with the release (tier 2). Then a **feasibility spike** (tier 3, unless something needs it earlier) on what is technically possible for Rust native code on Android and iOS: reloading a dynamic library into the running process (and what iOS allows at all, since it does not load new native code at run time outside development); an interpreter for the view layer only; restoring the state on a fast restart (signals saved and read back). The design stays open until then.
- **Done when:** `framebind run --fast` restarts the app with a new library; the spike's results are recorded and the maintainer has chosen a design or recorded why none fits.

#### R-DX-5. Release baselines and measuring any app

Status: Planned\* (release baselines and the settled state: status.md "Measuring"; measuring any app proposed) · Size: small · Sources: status.md; building-an-app §1.4.

- **What will be built:** release-build baselines; a repeatable start-up time measurement in a release build (completion proposal 17); `scripts/measure.sh` reading the settled state (it reads memory on the List page today); a way to measure any app, not only the gallery (proposed, through the CLI). Later (tier 3): a profile build mode.
- **Done when:** baselines recorded in `status.md` with the maintainer's go-ahead for the phone.

#### R-DX-8. Size and clarity clean-up

Status: Planned (D-PROC-07; the open-items sweep of 2026-11-19, rows O-20, O-21 and O-22, closed into this item on 2026-11-20) · Size: large (three passes, each a pure move of its own) · Sources: the sweep rows O-20, O-21, O-22; `status.md` "Size and clarity clean-up".

- **What is built:** (1) the non-test functions over 100 lines by clippy's count (rule 19 as changed on 2026-11-22, D-PROC-09; the earlier list of functions over 60 lines in `framebind-core`, `framebind-layout` and `framebind-text` is kept here as the starting survey: (O-20: `app/mod.rs` `accessibility_action`, `editable/mod.rs:491`, `flex.rs` `intrinsic_uncached`, `flow`, `place_line`, `place_lines`, `icon/mod.rs` `parse_path`, `layout/mod.rs` `rasterise`, `font/mod.rs` `store_fits` and about ten more; a function under 100 lines is not split for its length alone)) split by Extract Function, largest first; (2) one survey of duplicated code and unclear names across the crates (rules 20 and 21, O-21), then each merge and rename; (3) `framebind-core/src/tests/mod.rs` (3,030 lines) split by subject under `tests/` (O-22; the widgets file was split on 2026-11-19).
- **How:** each step is a pure move in its own change, with no behaviour change, rename or reformat inside it (guideline 61), checked by diff, with the same test names before and after.
- **Done when:** `cargo clippy --workspace -- -W clippy::too_many_lines` reports nothing at the threshold of 100 (test functions are not counted), no file is over 3,500 lines, and the survey's list is worked through. The tasks are in `2026-11-22-code-quality-to-grade-a`.


#### R-DX-9. A Flutter and a React Native comparison before the first public release

Status: In progress, the Flutter app built 2026-11-20 (the maintainer, 2026-11-20) · Size: medium · Sources: D-PERF-02; `framework.md` "Compared with Flutter and React Native".

- **What is built:** the comparison pages (Home, List, Fields and the pages added by then) as a Flutter app and as a React Native app, each written the way its own documentation teaches, release builds, in `benchmarks/android-flutter` and `benchmarks/android-react-native`. `compare.sh` runs the same scenarios for them as for the native twin: cold start, settled memory, the List fling, rest, background, APK size.
- **Why once, and why then:** native is the bar for every feature (rule 17, D-PERF-02). Readers of a first release also ask how the framework stands beside the two frameworks they know, so the numbers are measured for the release and published with it. They are not a standing comparison, and no feature waits on them.
- **Exists today:** the Flutter app, Home and List, in `benchmarks/android-flutter` since 2026-11-20 on Flutter 3.50.1, with `compare.sh --apps gallery,flutter`; not yet measured on the phone. One earlier Flutter measurement: the release size of a 10,000-row list app (14.8 MB, Flutter 3.47.1, in `framework.md`). The React Native app is not built.
- **Needs the maintainer's yes when it starts:** the Flutter and React Native toolchains and their exact versions (new tools, rule 3), in the comparison apps only.
- **Done when:** a results page holds both apps' numbers beside the native twin's and the gallery's, with versions, conditions and each fairness caveat, and `framework.md`'s comparison table quotes it.

#### R-DX-7. Native twin apps and a native comparison for every feature

Status: Planned (D-TEST-09, the maintainer, 2026-11-16) · Size: large (the twin apps and the catch-up), then small per feature · Sources: D-TEST-09; the list comparison in `2026-11-14-memory-optimisation`.

- **The rule (D-TEST-09):** every framework feature is compared and benchmarked against a native version of the same feature, on Android and on iOS. A feature is not done until its comparison is recorded. From today this is part of every item's "done when" in this roadmap, whether or not the item says so.
- **What will be built:**
  1. `benchmarks/android-views/`: a native Android app (Kotlin, platform views, no third-party UI library) with the same pages as the gallery, the same content and the same scripted input. Later `benchmarks/ios/`: a native iOS app (Swift, UIKit or SwiftUI) mirroring the gallery's iOS build.
  2. Native versions of an app's key screens once those screens exist, compared with the same screens built on Framebind.
  3. A measuring script that runs the same scripted input on both apps of a pair and writes one results file per feature, with the verdict per measure: ahead, level or behind.
- **Changed 2026-11-20 (the maintainer; [D-TEST-09](decisions.md#d-test-09)):** on Android the standing native comparison is the Jetpack Compose app in `benchmarks/android-compose` (`dev.framebind.composetwin`, Material 3), because Compose is what Android developers write today. The remaining twin pages are Compose pages: Fields (Home and List are built in Compose), the two pages parts B and C need (a direct plugin call; a worker handing a value to the UI), part K's screen, and every later compared feature. The platform-views app in item 1 keeps its Home, List and Fields pages as a frozen reference of the leanest native app; no page is added to it, and its numbers stay in the results as context. Compose is a dependency of the comparison app only, never of the framework or of an app built on it. iOS is unchanged.
- **The measures (decided):** release build against release build, on the same phone, with the same scripted input: frame time (average and 99th percentile), CPU while active and at rest, memory (total PSS, graphics, GPU memory), battery over a fixed script, start-up time, and the app size the feature adds.
- **iOS (decided):** day to day, both apps run on the Mac through Mac Catalyst (labelled Mac numbers, a development check). The recorded comparison comes from real iPhones on cloud device farms, LambdaTest (TestMu AI) and AWS Device Farm (D-IOS-16, 2026-11-16); what those services can measure for a custom-rendered surface is to be verified with a trial upload when the iOS host exists.
- **Catch-up, in tier 1:** the features that exist today get their native counterparts and comparisons here: the list and scrolling, text and text fields, the canvas and lines, icons, the six P2 widgets, gestures and swipe, navigation and Back, the plugin channel, and stepped animation. The first comparison (the list, 2026-11-14) mixed our debug-profile build with a debuggable native build; it is repeated release against release.
- **Behind means keep optimising (the maintainer, 2026-11-16):** a measure that reads "behind" native is an open defect; the work continues until it reads level or ahead, or the maintainer accepts a recorded exception (D-TEST-09). App size is the one accepted exception (2026-11-16), for what cannot be removed; the size audit and the budget still apply (D-PERF-07).
- **Later, not now (the maintainer, 2026-11-16):** a small Flutter twin of the headline pages (List, Motion, Text, Fields, with launch, size, memory and battery), measured with the same script, so the results show ours, native and Flutter side by side. Not one per feature: the per-feature rule stays native only.
- **Done when:** the twin app exists for Android with every gallery page (the Compose app since 2026-11-20); every existing feature has a results file; the measuring script runs both apps from one command; the results are summarised in `framework.md`'s scorecard.

#### R-DX-6. An on-device test driver

Status: Proposed (completion proposal 11; triage proposal 8 for the hook) · Size: medium · Sources: parity "On-device integration tests", "Driver tests".

- **What will be built:** official tooling that drives an app on an Android device through the host and asserts on the accessibility tree, using R-DX-3's debug hook for input. Today nothing is planned on Android, and iOS §2.3 has only a gallery UI-test target that waits for a device.
- **Depends on:** R-DX-3's hook; R-DX-1.
- **Done when:** the gallery has an on-device test that runs with the maintainer's go-ahead for the phone.

### 6.5 Track E: iOS

The iOS host design (`2026-11-15-ios-host-design`) is not approved as a whole, but all eight of its decisions are made (D-IOS-07 to D-IOS-15). Minimum iOS 16, Metal, Apple APIs through the `objc2` crates pinned exactly and declared for Apple targets only, VoiceOver through `accesskit_ios` `=0.2.2` with a small glue fix, checked through Mac Catalyst and real-target builds with no Simulator; what Catalyst cannot prove waits for an iPhone. Each milestone's done-when is the spec's (§16); this file does not restate it.

**Common to R-IOS-1 to R-IOS-8.** For: every app (the gallery first, the first-party app after). Must not break: S5 (no Apple crate in the Android tree, `ash` out of the iOS build, with a per-target check, D-SCOPE-11), S6 (iOS §15: Android tests, the NDK clippy and the next device session unchanged). Out of scope: iPad layouts, the system edit menu (a later spec, D-IOS-11), a per-platform look, device numbers before an iPhone exists (iOS §1.4).

| Id | Milestones | What | Size | Sources |
| --- | --- | --- | --- | --- |
| R-IOS-1 | I0 | Prerequisites; the shared host crate `framebind-host`, a pure move out of `framebind-android` with a phone check | medium: a move, no behaviour change | D-IOS-07; iOS §15.1 |
| R-IOS-2 | I1 | The Metal backend on the Mac, MSL from the same WGSL; may run in parallel with I0 | large: a new backend | iOS §3 |
| R-IOS-3 | I2 to I5 | First frame through Catalyst, frame scheduling, touch and the iOS fling curve (D-IOS-10), host state | large: the host itself | iOS §4, §5, §7 |
| R-IOS-4 | I6, I7 | `UITextInput`, the new `framebind-core` text queries (D-IOS-12), the pasteboard, system fonts through CoreText | large: the keyboard contract on a new platform | iOS §6, §8 |
| R-IOS-5 | I8 | Plugins on iOS: the Swift bridge, the demo plugin's Swift half, the allowlist of usage keys (Roadmap 8) | medium: a twin of the Kotlin bridge | iOS §10; D-IOS-06 |
| R-IOS-6 | I9 | VoiceOver through `accesskit_ios` with the 11-line glue fix | medium | D-IOS-15; iOS §9 |
| R-IOS-7 | I10, I11 | Lifecycle and security (privacy cover, capture detection, background GPU release), then the conformance checklist and docs | medium | iOS §11, §12; host contract §18 |
| R-IOS-8 | I12 | Device measurements next to Android's, when an iPhone exists | medium | iOS §14.4 |
| R-IOS-13 | — | Built (`fa1ab5e52`), rule 17 open. The HTTPS plugin's Apple half: Rust over `NSURLSession` (`framebind-plugin-https-apple`, `plugins/https/apple`), registered in the app's `app!` line, with an ephemeral configuration (no cookie store, no cache) and no redirects, the same checks, caps, error codes and vectors as the Kotlin half, its allowed hosts from its initializer or an `Info.plist` key, App Transport Security left on; rule 17 against the SwiftUI twin. Nothing published changes: the crate's API, the wire and the vectors stay (D-PLUGIN-19) | medium: a second platform half | D-PLUGIN-19; D-PLUGIN-20; the plugin's plan, section 9 |
| R-IOS-12 | — | Built (`3ffad9a7c`), rule 17 open. The glass pass: Framebind's own glass on Metal (iPhone, Mac) and on Vulkan (Android, Linux, Windows), with the pictures behind it, held to the CPU reference. An app gets it with the Glass look; the Android gallery starts with Soft and has Glass on its Lab page. Looked at on one Android phone and two Test Lab iPhones; measured against Compose's glass on 2026-12-26 (4.49 against 9.62 ms of processor time a frame; behind at the start of a fling, 13 late frames against 2 in 50 flings; [result](../benchmarks/results/android/2026-12-26-compose-glass.md)); the comparison with SwiftUI's is the open half of the plan's task 12 (plan, [status](status.md)) | large: a renderer pass on two backends | D-IOS-17; design section 17 |

#### R-IOS-9. The package path on iOS

Status: Proposed · Size: medium (the R-PKG-2 manifest read by the iOS build; Swift package templates) · Sources: iOS §10.3, §10.4.

- **What will be built:** the app manifest of R-PKG-2 also drives iOS: each plugin entry names its Swift package and class; the iOS build adds the packages to the generated XcodeGen `project.yml` (D-IOS-09), generates the scene delegate's plugin list, and checks usage keys, entitlements and background modes against the manifest (iOS §10.4). The CLI's `new plugin` gains a Swift half; the generator (R-PKG-7) gains Swift output.
- **Why:** iOS §10.3 registers a plugin in three places by hand, the same problem R-PKG-2 solves on Android.
- **Depends on:** R-IOS-5, R-PKG-2, R-PKG-9.
- **Done when:** adding the demo plugin to an iOS app edits only the app's manifest and Cargo file, and a Catalyst build passes the allowlist check.

### 6.6 Track F: the open-source release

**Common to track F.** Decided: the framework only, in its own repository, `MIT OR Apache-2.0`, before Android v1 (D-OSS-17) and on all five platforms (D-OSS-21), with nothing published before an explicit go-ahead (D-OSS-01, D-OSS-02); one version for all framework crates from 0.1.0 (D-API-12); CI for the public repository (D-TEST-08). The first-party app stays private.

#### R-OSS-1. The public name and the rename

Status: Done on 2026-11-16 (`05a2980c`; D-OSS-11 to D-OSS-14) · Size: medium (mechanical, but every crate, package, channel prefix and doc) · Sources: Roadmap 6; brand guide.

- **What was done:** the name is Framebind (D-OSS-11). The framework moved to its own Cargo workspace (D-OSS-12). Every placeholder `ui` identifier was replaced in one pass of exact patterns (about 880 hits in 141 code and build files), each hit reviewed; the documents followed the same day. Every check passed, and both Android builds were made; nothing ran on the phone.
- **What was renamed** (the full table is in D-OSS-14):

  | Kind | Old | New |
  | --- | --- | --- |
  | Crates and folders | `ui-core`, `ui-layout`, `ui-text`, `ui-render`, `ui-widgets`, `ui-gallery`, `platform-android`, `gallery-android`, `plugin-demo`, `widget-pack-example` | `framebind-core` … `framebind-gallery`, `framebind-android`, `framebind-gallery-android`, `framebind-plugin-demo`, `framebind-widget-pack-example` (folders `plugins/demo/rust` and `examples/widget-pack` unchanged) |
  | Rust paths | `ui_core::` …, `platform_android::app!` | `framebind_core::` …, `framebind_android::app!` |
  | Library, macro symbol | `libgallery_android.so`, `__platform_android_app` | `libframebind_gallery_android.so`, `__framebind_android_app` |
  | JNI | `Java_ui_host_NativeBridge_*` | `Java_framebind_host_NativeBridge_*` |
  | Kotlin packages, class | `ui.host`, `ui.host.plugin`, `ui.plugin.demo`, `ui.gallery`; `UiView` | `framebind.host`, `framebind.host.plugin`, `framebind.plugin.demo`, `framebind.gallery`; `HostView` |
  | Android | application id `ui.gallery`, label "UI Gallery" | `framebind.gallery`, "Framebind Gallery" |
  | Gradle | `rootProject.name = "ui"`; property `ui.allowScreenshots` | `"framebind"`; `framebind.allowScreenshots` (modules `:host` and `:plugin-demo` unchanged; the gallery's module was `:app`, now `:gallery`, task N22) |
  | Channels | `ui.demo`, the reserved prefix `ui.` | `framebind.demo`, the prefix `framebind.` |
  | Runtime names | log tag `UiHost`; thread and Vulkan name `ui-render`; saved-state key `ui.host.graphicsFailed`; AccessKit toolkit name `ui-core` | `Framebind`; `framebind-render`; `framebind.host.graphicsFailed`; `framebind-core` |
  | Files | `docs/public-api/ui-*.txt`, `docs/reference/ui-*.md`, `docs/reference/platform-android.md` | `docs/public-api/framebind-*.txt`, `docs/reference/framebind-*.md`, `docs/reference/framebind-android.md` |

  Not renamed: the `frames=` stats fields (`ui_avg_us` and the others), the Rust variable `ui` in the plugin channel, "UI" in English, third-party names.
- **Second step, 2026-11-16:** with the project's domain `framebind.dev`, the Kotlin packages, the application id and the JNI prefix gained the `dev.` prefix: `dev.framebind.host`, `dev.framebind.plugin.demo`, `dev.framebind.gallery`, `Java_dev_framebind_host_NativeBridge_*` (D-OSS-15). Crates, channels, the Gradle property and runtime names are unchanged.
- **What remains:** R-OSS-10 (reservations); R-OSS-2 (the split).

#### R-OSS-10. The name's reservations; the publish-time Kotlin rename

Status: The Kotlin packages, the application id and the Maven group use `dev.framebind` (D-OSS-15). The crate names are taken with the first publish.

#### R-OSS-2. The repository split

Status: This repository is the result. The framework was built in a folder of a private repository; it starts here with a fresh history (D-OSS-18). Issue numbers, plans and commit ids in older records are the private repository's.

#### R-OSS-3. Android code out of the `framebind-*` crates

Status: Built, not run on a device: part 1 built on 2026-12-11 (D-RENDER-26: `VulkanBackend::new` with the `PlatformSurface` port, Android's surface in `framebind-android`; not run on a device); part 2 built on 2026-12-25 (the `fonts.xml` parser is in `framebind-android`, `system_fonts/`, and gives `FontCollection::from_chain` a list, so no trait was needed; not run on a device); the spline tests already keep Android's spline as named reference data (D-OSS-06) · Size: medium · Sources: BL OSS "Android code still in the `framebind-*` crates"; iOS §15.4.

- **What will be done:** the `fonts.xml` parser moves to the Android layer behind a font-list trait (iOS adds the generic `from_chain` first, iOS §15.2); `VulkanBackend::new_android` moves behind a per-platform surface constructor; the fling tests keep Android's spline as named reference data (one of two curves since D-IOS-10).
- **Depends on:** R-IOS-1 (where the Android layer's shared parts live). Since the release now comes before iOS (D-OSS-09), this pulls I0 before the split (proposed; §5.1 conflict 8, §8 question 18).
- **Done when:** no `framebind-*` crate mentions Android outside named reference data.

#### R-OSS-4. Font crates to `harfrust` and `read-fonts`

Status: Built 2026-12-21, the device measures open (D-TEXT-05, D-TEXT-10, D-TEXT-11; the plan) · Size: large · Sources: BL OSS "Unmaintained font crates".

- **What is built:** shaping on `harfrust`, font reading on `read-fonts`, and the framework's own rasteriser: outlines filled by zeno, a `COLR` painter for versions 0 and 1, and a PNG decoder for colour bitmaps. In the same work: script itemisation (UAX #24), one kept font model per font, wiped scratch buffers, and variable `CFF2` fonts with hostile-font tests. The two advisory ignores of the old crates left `deny.toml`.
- **Left:** the device measures against the native twins (plan task 13); real Bold files per weight, a task of its own (a static family with a Bold file is emboldened synthetically). The guard against fonts whose glyphs are slow to draw is built ([D-TEXT-12](decisions.md#d-text-12)).
- **Must not break:** S1, S4 (hostile fonts, D-SEC-05), every text test.
- **Done when:** the device measures are recorded and read (rule 17).

#### R-OSS-5. Framework tests without a font from outside the workspace

Status: Done on 2026-12-25 (BL docs) · Size: small · Sources: BL docs; D-OSS-18 item 5.

- **What was done:** the full M+ 1p Regular, with its licence, is one test fixture, `crates/framebind-text/tests/fixtures/MPLUS1p-Regular.ttf`, and 36 test files read it. The bytes are the same, so no test's expected value changed. The fixture is not in the published package of `framebind-text`, so the unit tests of a crate downloaded from crates.io do not compile on their own; they run from the repository.

#### R-OSS-6. Licence files, notices and publish metadata

Status: Partly built (BL OSS; D-OSS-05, D-OSS-07): every published crate has both licence files, its metadata and a `version` on its normal path dependencies; the notice of the licence texts an app must carry is not written, and `deny.toml` still sets `allow-wildcard-paths` · Size: small · Sources: BL "Licence review".

- **What will be done:** `LICENSE-MIT` and `LICENSE-APACHE` in the new repository and with each crate; the Lucide licence with the icons; `LICENSE.chromium` with the vendored adapter while it exists; a notice listing the licence texts an app must carry (including Unicode-3.0 and the Apache-2.0-only `unicode-linebreak`); `version` on every path dependency and no `allow-wildcard-paths`.
- **Done when:** `cargo deny check` passes in the new repository; the notice is reviewed.

#### R-OSS-7. Docs site, contribution guide and security policy

Status: Proposed (a site for the listing "later": Roadmap 7) · Size: medium · Sources: Roadmap 7; Parity "Project and community".

- **What will be built:** a static docs site from the guides, references and `cargo doc`; a contribution guide (tests first, the component contract, the plugin rules, the stability policy, the package checklist and the covering criteria of §2.1), seeded with the triage's package candidates (triage proposal 16); guide pages for the native profiler and the debugger (triage proposal 15); a governance note; a security policy with a private disclosure address; issue templates for "asking for a framework change" (Extending §15).
- **Done when:** published with the release.

#### R-OSS-8. CI for the public repository

Status: Planned (decided 2026-11-16, D-TEST-08: CI for the public repository only, from the release) · Size: medium · Sources: D-TEST-01; D-TEST-08; BL 2d "CI release run".

- **What will be built:** CI that runs the AGENTS.md checks that need no device: format, clippy (host and NDK), tests (including the `--release` run of the validator test, BL 2d), docs, `cargo deny`, the per-target dependency check (D-SCOPE-11), the public-API records, the Kotlin tests, later `swift test` and the Catalyst build, and the golden images (R-DX-2).
- **Why:** outside contributions cannot be checked by hand on the maintainer's machine.
- **Done when:** every pull request to the public repository runs it; the provider (a third-party service) is the maintainer's choice.

#### R-OSS-9. The first public release

Status: Planned (D-OSS-01; before Android v1, D-OSS-17; five platforms, D-OSS-21) · Size: small (a checklist over the items above) · Sources: D-OSS-01, D-OSS-02, D-OSS-09.

- **Checklist:** R-OSS-1 to R-OSS-8 and R-OSS-10 done; R-PKG-0 to R-PKG-6 and R-PKG-9 done; R-PKG-7 done or explicitly deferred; the "API before publishing" list and the logical start and end edges (R-CORE-18) done; a changelog; the docs state what each of the five platforms has and lacks; the public-API records reviewed; no app's name in framework names; `cargo deny` clean; the docs state what is not supported; the maintainer's go-ahead.
- **Done when:** version 0.1.0 is published and listed.

### 6.7 Track G: desktop

**Common to track G.** Decided: the Mac on the Metal backend, and Windows and Linux on Vulkan, built side by side (D-DESKTOP-04, D-OSS-20), with Direct3D 11 beside Vulkan on Windows (D-DESKTOP-05) (the OpenGL fallback is not scheduled since 2026-11-19, R-CORE-23); each with its own spec and a platform crate beside `framebind-android`, with no change to the framework's own crates (D-DESKTOP-01). **What the desktop hosts must match is set by the desktop parity map (R-DESK-5), not by the Flutter parity map** (D-SCOPE-13). Must not break: S5 (the macOS app's build excludes `ash`, designed with the macOS host, D-SCOPE-11), S6.

#### R-DESK-5. The desktop parity map against desktop frameworks

Status: Done on 2026-12-11, as [`desktop-parity.md`](desktop-parity.md) (completion proposal 18; the decision to measure desktop separately is D-SCOPE-13) · Size: medium (a document in the shape of `flutter-parity.md`) · Sources: D-SCOPE-13.

- **What will be written:** a parity map for macOS, Windows and Linux, in the shape of [`flutter-parity.md`](flutter-parity.md) (capability, status, what exists, the gap), against the references the maintainer named: **Qt** for features, **GPUI** for measured performance, **Flutter's desktop support**, **Electron**, and **.NET through WPF, Avalonia UI and WinUI 3**. The aim on desktop is a **batteries-included widget kit**: a complete built-in widget set, since desktop apps expect one. It takes over the 11 rows the phone map marks "desktop: deferred to the desktop parity map" and the desktop parts of 7 more (hover and cursors, mouse buttons and right click, the wheel and trackpad, several windows, keyboard shortcut maps and menus, desktop screen readers, `DataTable`, density, the desktop platforms' own rows).
- **When:** before the first desktop work: before R-DESK-1 and the macOS host's spec, so they can cite it.
- **Done when:** the map exists with its own summary and ranked gaps, and track G's items cite it as their measure.

| Id | What | Status | Size | Sources |
| --- | --- | --- | --- | --- |
| R-DESK-5 | The desktop parity map (above) | Done | medium | D-SCOPE-13 |
| R-DESK-1 | Hover, mouse buttons, the wheel and trackpad, cursor shapes (O-M26); measured against R-DESK-5. A mouse wheel on a phone or tablet is R-CORE-25 | In progress | medium: new input kinds through the arena | BL 2d O-M26; D-DESKTOP-02 |
| R-DESK-2 | The macOS host | In progress | large: a new host | D-DESKTOP-01 |
| R-DESK-3 | Windows and Linux hosts | In progress | large: two hosts | D-DESKTOP-01; D-RENDER-05 |
| R-DESK-4 | Desktop screen-reader adapters, measured against R-DESK-5; check label and placeholder read twice; drop the vendored Android adapter once upstream has its patches | In progress | medium | BL after v1 |
| R-DESK-6 | The HTTPS plugin's Windows and Linux half: the crate `framebind-plugin-https-desktop` (`plugins/https/desktop`), registered in the app's `app!` line on the plugin's channel, over WinHTTP on Windows and the system's libcurl, loaded at run time, on Linux; in 0.1.0 (`488140379`). Its loopback tests pass on Linux and on Windows Server 2022 and 2025. Rule 17, a measure against a direct WinHTTP and libcurl call, is open. Depends on R-DESK-3 | Built; the native comparison is open | medium: a platform half in Rust | D-PLUGIN-19; D-PLUGIN-20; the plugin's plan, section 9 |

Multiple windows (made possible by O-M22, BL 2d) are for the desktop parity map and the desktop specs to decide.

#### R-DESK-1. Desktop input

See the table above. Status: In progress: built on the Mac and on Linux; Windows is in work.

Built ahead of R-DESK-5's map, because the Mac window needs them (2026-12-08): hover and cursor shapes in `framebind-core` (`App::hover`, `App::hover_end`, `App::cursor`, `BuildCx::on_hover_change`, `BuildCx::set_cursor`, `Cursor`); no host sends hover. Mouse buttons (right click, middle click) stay planned; the wheel and the trackpad scroll exist (`App::scroll_input`).

#### R-DESK-2. The macOS host

See the table above. Status: In progress: the native AppKit host is built (D-OSS-20, plan); its measures are open.

#### R-DESK-3. Windows and Linux hosts

See the table above. Status: In progress (plan, [state](status.md#platforms)). The OpenGL fallback (R-CORE-23) is not required for it since 2026-11-19.

#### R-DESK-4. Desktop screen-reader adapters

See the table above. Status: In progress: VoiceOver works on the Mac (`a1368f85`); Linux and Windows have no adapter yet.

### 6.8 Track H: packages (ours)

**Common to track H.** The team's packages ("package (ours)") live in the framework's repository (today `plugins/<name>/` with `rust/` and `android/`, D-PLUGIN-08), follow the plugin rules and the component contract, share the framework's version line, and are listed. The team builds them in the order of §4.7; a community package that meets the covering criteria of §2.1 takes an item off the list, except in tier 1. Each new permission needs the maintainer's approval and each app's allowlist. The first-party app ships only first-party plugins (D-PLUGIN-08), and the team's packages count as first-party.

#### R-OFF-1. Secure storage and biometrics

Status: Planned (CD §5.3, with milestone 1d) · Size: large (key storage; the design needs the maintainer's approval, CD §5.3) · Sources: CD §5.3; spec §7.1; iOS §12.4.

- **What will be built:** Keystore-backed secure storage and biometric unlock, on sensitive channels: biometrics unlock a hardware key through `BiometricPrompt` with a `CryptoObject`, never a yes or no in app code (spec §7.1). The iOS halves (Keychain) come with the iOS host.
- **Done when:** its threat model is approved; tests on both halves (R-PKG-5).

#### R-OFF-2. Open URL and share text

Status: Planned (CD §5.3, with milestone 3) · Size: small · Sources: CD §5.3; Extending §9.

- **What will be built:** open a URL in the browser (scheme and length validated on both sides) and share text through the system sheet; never secrets in an intent's extras.

#### R-OFF-3. Permissions, camera, image picker, local notifications

Status: Planned (Roadmap 5, after Android v1) · Size: large · Sources: Roadmap 5.

- **What will be built:** a shared permissions plugin every other plugin uses (tier 1, a quick win); image picker and local notifications (tier 2); camera (tier 3), handing pictures over as files and showing them through the image widget (Roadmap 5).
- **Depends on:** R-CORE-12 for the camera and the image picker.
- **Started:** the Live Updates plugin (`plugins/live-update`, [D-PLUGIN-16](decisions.md#d-plugin-16)) holds the first channel and permission code of local notifications: a notification channel made on the first post and renamed from Rust (`set_channel_name`), the `POST_NOTIFICATIONS` request through `PluginHost.requestPermission` with a refusal as an answer (`request_notifications`, `access`), the lock-screen modes, and a posted-id set kept in step with `getActiveNotifications()`. That is its Android half. Since 2026-12-26 it has a half for Apple (a Live Activity on an iPhone, else a notification), Linux (a notification of the desktop portal) and Windows (an icon in the notification area and the taskbar's progress). It posts live status only; it has no scheduling and no tap routing. R-OFF-3's plan starts by folding this code in, so the two plugins do not duplicate it (design §3.1 option C and risk R9).

#### R-OFF-4. App directories and preferences

Status: In progress · Size: small · Sources: Parity; triage proposal 3.

- **Built:** the file picker plugin `framebind-plugin-file-picker` (one file with its name, type and bytes, at most 32 MiB), with a half for Android, Apple systems, Linux and Windows, each over the system's own dialog; it opens a file and saves none. The app's folders (`app_folders`), which the Android host alone fills: on the other hosts it answers `None`.

- **What will be built:** first (tier 1, early, since a local database needs a path), the app's files, cache and temporary directories from the host. Then (tier 2) a small non-secret key-value store and a file picker (`ACTION_OPEN_DOCUMENT` on Android). Secrets go to R-OFF-1 instead.

#### R-OFF-5. Platform HTTPS package

Status: Partial: the HTTPS client is built as the framework plugin `framebind-plugin-https` (2026-12-11 and 2026-12-12; [D-PLUGIN-18](decisions.md#d-plugin-18), [D-PLUGIN-20](decisions.md#d-plugin-20); its rule 17 measure has not run); the network images are not built · Size: medium · Sources: CD §5.3; D-REUSE-04; spec §6.2.

- **Built:** the HTTPS client, first for Android: allowed hosts and ports, full `https://` URLs, the response headers a request names, a connect bound, a deadline and a body cap set by the app within the framework's caps, cancellation with a `CancelToken`, a sensitive channel of 33,619,968 bytes, nothing logged; the Kotlin half's Maven publication is `dev.framebind:plugin-https`, set up and not uploaded. Its Apple half is R-IOS-13 and its Windows and Linux half R-DESK-6. Its rule 17 measure (2026-12-12, [results](../benchmarks/results/android/2026-12-12-https-plugin.md)) reads level in latency at 1 MiB and 32 MiB and in peak memory at 32 MiB, and behind in peak memory at 1 MiB, which is the gallery's memory right after launch (the same with no request). The maintainer accepted that reading as a recorded exception on 2026-12-14 and kept the recorded exception for the extra copies of a reply, with a chunked reply (the body as several replies, each wiped) as the item that closes it ([D-PLUGIN-20](decisions.md#d-plugin-20)). Since the plugin's task N17 (2026-12-14) the Kotlin half runs two calls at once by default, 1 to 8 by its constructor. After 0.1.0: a phone probe of a per-connection platform socket factory, so that process-wide TLS defaults set by other code in an app's process no longer decide the plugin's trust, then a decision (the maintainer, 2026-12-14).
- **What will be built:** fetching and disk caching of network images for R-CORE-12's widget, over the plugin (completion §7). Tier 2. Which HTTP client an app uses stays the app's choice (completion check C8): the plugin, or a Rust client on its own thread.
- **Depends on:** R-APP-1, R-CORE-3.

#### R-OFF-6. Date and time pickers

Status: Planned (Roadmap 2; the package home decided 2026-11-16, D-SCOPE-17) · Size: medium · Sources: Roadmap 2; D-SCOPE-17.

- **What will be built:** date and time pickers built from the dialog, the virtual list and the theme, following the locale's week start and 12/24-hour time (Roadmap 2).
- **Depends on:** R-CORE-4, R-CORE-10, R-CORE-26.

#### R-OFF-7. Common widgets package: chip, search field, empty state

Status: Planned (CD §5.4 as part of P3; the package home decided 2026-11-16 for app size, D-SCOPE-17) · Size: small · Sources: CD §5.4; completion proposal 15; D-SCOPE-17.

- **What will be built:** the P3 widgets that are pure composition of public items: the app bar (proposed on 2026-11-15, §5.2), chip, search field and empty state; and a segmented control (a completion check quick win, after R-CORE-24's radio role). A package under the component contract, before milestone 3 for the first-party app.
- **Done when:** the package depends on public API only and its contract tests pass; the first-party app uses it.

#### R-OFF-8. Payments and maps

Status: Planned (Roadmap 9: "good candidates for community plugins after the release") · Size: large · Sources: Roadmap 9.

- **What will be built:** in-app purchases and a map view, wrapping vendor SDKs, as packages (ours) in tier 3, unless a community package covers them first (§2.1).
- **Depends on:** R-PKG-8 for maps.


#### R-OFF-9. Connectivity

Status: Built; the native comparison is open (rule 17) · Size: small · Sources: triage row 94; spec §6.6.

- **Built:** the plugin `framebind-plugin-connectivity` (whether the device is online, whether the network is metered, and its kind; once or on each change), with a half for Android, Apple systems (Network framework), Linux (the desktop portal, which names no kind) and Windows (the system's hint, from Windows 10 version 2004 on; before it the state is "not known").

- **What will be built:** network state as events (on Android `ConnectivityManager.NetworkCallback` in the Kotlin half, with `ACCESS_NETWORK_STATE` allowlisted, the maintainer's approval; `Channel::listen` in Rust). Tier 1: an app that works offline needs to know when the network is back.

#### R-OFF-10. Haptics

Status: Proposed (completion proposal 12; moved out of R-CORE-20 on 2026-11-15) · Size: small · Sources: completion §4 quick win 20.

- **What will be built:** light, medium, heavy and selection feedback through `performHapticFeedback` on `PluginHost.activity`. Tier 1 quick win. If built-in widgets come to need haptic feedback, a host-level call moves into the core.

#### R-OFF-11. Lists and paging

Status: Proposed (triage §5 "Lists and paging") · Size: medium · Sources: triage rows 15, 17, 20, 21, 40, 69.

- **What will be built:** tier 2: a pager. Tier 3: a carousel, a reorderable list and an animated list, on R-CORE-25's public scroller core.
- **Built in `framebind-widgets` instead (2026-12-25 and 2026-12-26), measured on the phone:** the lazy grid (`virtual_grid`), the grid that does not scroll (`grid`, columns by count) and sticky headers (`VirtualList::sticky_rows`) ([D-VIEW-17](decisions.md#d-view-17)).

#### R-OFF-12. Widget extras and icons

Status: Proposed (triage §5 "Widget extras" and "App chrome") · Size: medium · Sources: triage rows 22 to 25, 27, 31, 35, 37 to 39, 74; completion "Icon set", "Ink ripple".

- **What will be built:** tier 2: a scaffold, a floating action button, a badge, an avatar with initials (photos after R-CORE-12), an expansion tile (with R-CORE-24's expanded state), a larger icon set. Tier 3: a banner, a stepper, a drawer, a navigation rail for tablets, a collapsing app bar, a fitted box, drag and drop inside one app, an ink ripple.

#### R-OFF-13. Motion helpers

Status: Proposed (triage §5; completion §4 quick win 16; moved out of R-CORE-21 on 2026-11-15) · Size: small · Sources: triage rows 68, 71.

- **What will be built:** tier 1: implicit helpers (animated opacity, size and position from a signal). Tier 2: a cross-fade switcher. Tier 3: animated layout helpers. Each has an allocation test while moving and a no-frame test at rest.

#### R-OFF-14. Device plugins

Status: Proposed (triage §5 "Small device plugins") · Size: medium · Sources: triage rows 79, 81, 93, 95, 96, 122; completion "Device and package info", "System bars".

- **What will be built:** tier 1: device and package info (a quick win). Tier 3: sensors, orientation lock, foldables, quick actions, root and jailbreak detection, provider sign-in. Each Maven library or permission needs the maintainer's approval.

#### R-OFF-15. Localisation

Status: Proposed (triage §5 "Localisation") · Size: medium · Sources: triage rows 83 to 85.

- **What will be built:** message catalogues, plurals and selects, date and number formats, as plain Rust reading the locale from `Env` (R-CORE-26). Tier 2. Its locale data against the 5 MB budget (spec §4.3) is the first design point.

#### R-OFF-16. Glass look package

Status: In progress (the crate `framebind-look-glass` has `GLASS` with Apple's tokens, and its surfaces are real glass on Metal and Vulkan (R-IOS-12); the Apple gallery starts with it, and the Android gallery offers it on the Lab page) · Size: large · Sources: triage rows 41 to 52.

R-CORE-24, R-CORE-25 and R-CORE-13 stay with the Apple components, not with the tokens. The glass pass is built (R-IOS-12).

- **What will be built:** iOS-styled widgets (page scaffold and navigation bar, tab bar, button, switch, checkbox, radio, slider, segmented control, text fields, alert and action sheet, wheel pickers, activity indicator, grouped lists, refresh control) and adaptive constructors. Tier 3.
- **Depends on:** R-CORE-24, R-CORE-10, R-CORE-25, R-CORE-13, R-CORE-4.

#### R-OFF-17. Routing and deep links

Status: Proposed (triage §5 "App chrome and routing") · Size: medium · Sources: triage rows 63, 64.

- **What will be built:** deep links and app links on R-CORE-19's intent hook (tier 2); declarative routing with a typed route enum (tier 3).

#### R-OFF-18. Form and data extras

Status: Proposed (triage §5 "Form extras", "Tables") · Size: medium · Sources: triage rows 12, 28, 29, 32.

- **What will be built:** autocomplete, a range slider, a tooltip on long press, a table. Tier 3.
- **Depends on:** R-CORE-4, R-CORE-10, R-CORE-22, R-CORE-24, R-CORE-30.

#### R-OFF-19. Theme tools

Status: Proposed (triage §5 "Theme tools") · Size: small · Sources: triage rows 75, 76; completion "System bars".

- **What will be built:** seed colours, dynamic colour on Android 12 and later, and app control of the system bars. Tier 3, after R-CORE-15.

#### R-OFF-20. Vector animation and vector graphics

Status: Proposed (triage §5 "Vector animation") · Size: large · Sources: triage rows 7, 70, 71; completion "Vector graphics".

- **What will be built:** Lottie and Rive playback, SVG read at run time, animated images (GIF, animated WebP), animated icons. Tier 3, after R-CORE-13 and R-CORE-12.

#### R-OFF-21. Push notifications

Status: Proposed (triage row 92; CD §3 lists push as later) · Size: medium · Sources: triage §5 "Push and background".

- **What will be built:** tokens and messages while the app runs, and notification taps through R-CORE-19's intent hook (tier 2). Delivery while the app is closed waits for R-CORE-32 (tier 3). The FCM and APNs SDKs are vendor code, so this is a package, never core.

#### R-OFF-22. Web view and video player

Status: Proposed (Roadmap 4 names both as embedded views; no package was planned) · Size: large · Sources: Roadmap 4; completion §7.

- **What will be built:** a web view (tier 2) and a video player (tier 3) on R-PKG-8's embedded native views.
- **Depends on:** R-PKG-8.

#### R-OFF-23. Autofill provider package: an app as an Android autofill service

Status: Planned (decided 2026-11-16, D-PLUGIN-10) · Tier 2, early: after Android v1, independent of iOS · Size: large (a Kotlin service, a plugin, a window-less entry into Rust, an unlock screen, a threat model) · Sources: D-PLUGIN-10; spec §2 ("Android Autofill (its own milestone)"); Android's autofill framework (`AutofillService`, developer.android.com, "Build autofill services").

- **What will be built:** the building block that lets any vault or password-manager app built on the framework act as Android's autofill provider, filling sign-in forms in other apps and in browsers. Later the iOS equivalent, a credential provider extension (`ASCredentialProviderViewController`), with the iOS host.
- **Why:** an app that keeps logins fills other apps with them, and one built on the framework needs a way to do it (the maintainer, 2026-11-16).
- **Why tier 2, early:** no tier 1 item needs it, and it does not depend on iOS, so it comes first in tier 2 after the release lines and may start beside the release work.
- **How Android's autofill works, and what the package provides:**
  - **The service.** An `AutofillService` declared in the app's manifest, protected by `android.permission.BIND_AUTOFILL_SERVICE`, with its `android.autofill` meta-data; the user picks the app in the system settings. The package ships the Kotlin service class and its manifest entry, added through the app manifest (R-PKG-2, D-PLUGIN-09).
  - **Fill requests.** The system calls `onFillRequest(FillRequest, CancellationSignal, FillCallback)` with the other app's view structure (`AssistStructure`). The package parses it **in Kotlin**: it finds the username and password fields by autofill hints, input types, ids and the web domain (`ViewNode.getWebDomain`), and passes to Rust only the minimum: the requesting package name, its verified signing identity, the web domain, and the kinds of fields found, never the structure itself.
  - **The answer.** A `FillResponse` with `Dataset`s. Each dataset's presentation (the suggestion row) is drawn **by the system**, from `RemoteViews` or, on Android 11 and later with a keyboard that supports it, an inline presentation (`InlinePresentation`). **This is a limit to state plainly:** the suggestion rows are not drawn by the framework's renderer, so the package offers a small set of row layouts built from `RemoteViews`, not framework widgets.
  - **Unlocking first.** While the vault is locked, the response carries only an authentication `IntentSender` (on the whole response or on a dataset). The system starts an authentication activity; **that activity is a framework screen** (a host activity running the app's Rust unlock view), which unlocks the vault, builds the datasets with their values and returns them through `AutofillManager.EXTRA_AUTHENTICATION_RESULT`.
  - **Saving.** A `SaveInfo` in the response asks the system to offer a save when the user submits new credentials; `onSaveRequest(SaveRequest, SaveCallback)` hands them to the app, which stores them only after its own confirmation and unlock.
  - **Rust without a window.** The service runs in the app's process outside any activity, so the app's Rust logic must be callable with no window and no surface: this needs the process-scoped host of **R-CORE-7** and the thread-to-UI result delivery of **R-CORE-2** (a fill request is answered from a background lookup). Both are prerequisites; neither is a full headless entry point (R-CORE-32), since the service runs while the app's process lives.
- **Security rules (constraints on the design):**
  - Never log the view structure, any field value, the requesting package's data or any credential (S4, D-SEC-01).
  - Verify the requester before offering a credential: the requesting app's package name **and** its signing certificate, against the credential's stored app identity; for a web page, the web domain the browser reports, against the credential's stored domain; and an app's claim to a domain through Digital Asset Links (link association). When they cannot be verified (an unknown signature, no domain, a browser the package does not trust to report domains, an app claiming a domain without an association), offer nothing automatically: at most an explicit search inside the unlock screen, with the mismatch shown.
  - Nothing is filled while the vault is locked: a locked vault answers with the authentication intent only.
  - A dataset holds secret values only after authentication; datasets offered before it carry labels at most, and the labels are not secret.
  - Least privilege in the manifest: the bind permission and the service, no other permission for this feature.
  - Follows the plugin rules (D-PLUGIN-01, D-PLUGIN-02): the app lists the package; a sensitive channel carries any credential.
- **Depends on:** R-CORE-7, R-CORE-2, R-PKG-2, R-OFF-1 (the unlock key in Keystore).
- **Must not break:** S1, S2 for apps that do not add it; S4; the host's empty autofill structure for its own views (R-APP-5 is a separate item).
- **Done when:** its spec and threat model are approved; tests of the structure parsing (field detection) and of the matching logic (package, signature, domain, the unverified cases) run without a device; a demo vault app fills a test app's sign-in on the phone with the maintainer's go-ahead; `writing-a-plugin.md` or a guide of its own documents it.
- **Out of scope:** an app's own lookup and policy; fields receiving autofill (R-APP-5); passkeys (a later item if asked).

## 7. Capabilities placed outside the core on purpose

Where the code lives, not who builds it: under §2.1 the team builds each of these in the order of §4.7 unless a community package covers it first. Rows marked "not a parity row" are not in the ranked list; they are listed so a reader knows where they would live.

| Capability | Where the code lives, and the item | What in the framework it needs first |
| --- | --- | --- |
| Maps | Package (ours), R-OFF-8, tier 3 | R-PKG-8 |
| Web view | Package (ours), R-OFF-22, tier 2 | R-PKG-8 |
| An app as an autofill provider for other apps | Package (ours), R-OFF-23, tier 2 (not a parity row) | R-CORE-7, R-CORE-2 |
| Video playback | Package (ours), R-OFF-22, tier 3 | R-PKG-8 |
| Payments, in-app purchase | Package (ours), R-OFF-8, tier 3 | R-PKG-2 |
| Push notifications (FCM, APNs) | Package (ours), R-OFF-21, tier 2 (vendor SDKs) | R-CORE-19; R-CORE-32 for delivery while the app is closed |
| Sign-in with a provider (Google, Apple) | Package (ours), R-OFF-14, tier 3 | A full-screen activity through a plugin, or R-PKG-8 |
| Analytics and crash reporting | A package; not a parity row; never with user text (S4) | R-CORE-2 |
| HTTP client | The app (a Rust client on its own thread), or the framework's plugin `framebind-plugin-https` (R-OFF-5) | R-CORE-2 |
| WebSocket | The app | R-CORE-2 |
| JSON and serialisation | The Rust ecosystem | — |
| Local database | The app | R-CORE-2, R-OFF-4 |
| App message catalogues, plurals, date and number formatting | Package (ours), R-OFF-15, tier 2 | R-CORE-26 (the locale in `Env`) |
| Charts | A package on the canvas; not a parity row | R-CORE-13 |
| Vector animation files (Lottie, Rive) | Package (ours), R-OFF-20, tier 3 | R-CORE-13 |
| Markdown or rich content views | A package; not a parity row | R-CORE-16 |
| QR and barcode scanning | A package on the camera package; not a parity row | R-OFF-3 |
| Sensors, device and package info | Package (ours), R-OFF-14 (device info tier 1, sensors tier 3) | — |
| Connectivity | Package (ours), R-OFF-9, tier 1 | — |
| File picker | Package (ours), R-OFF-4, tier 2 | — |
| Work while the app is closed | Kotlin-only work: a plugin's Kotlin half today. Rust work: R-CORE-32, tier 3 | R-CORE-7 |
| State-management libraries | Not needed: signals and memos are the model (Parity "Not applicable") | — |

## 8. Decisions the maintainer needs to make

One list, merged on 2026-11-15 from this roadmap's twelve questions, the triage's eleven and the completion check's eight; those two files point here. The maintainer selected Framebind on 2026-11-15, answering question 1 (D-OSS-10), then answered thirteen more questions on 2026-11-16; the answers are listed below with their decision ids and applied throughout. What is left, with the questions the new order raises, is the list "Still open". The numbers of the first fifteen are kept, so older references still lead here.

### Still open

16. Closed; it was not about the framework.
17. **When 1.0 happens.** Decided: one version for all framework crates from 0.1.0, breaking changes allowed in 0.x minor versions with a changelog (D-API-12). Not decided: when 1.0 comes. **Recommended (a recommendation only):** after iOS works and the plugin generator exists, with the "API before publishing" list empty and signatures recorded (R-PKG-6).
18. **I0 before the release.** Answered: done, `framebind-host` exists and every host uses it (2026-12-25). As it was asked: The release before iOS (D-OSS-09) puts R-OSS-3 (the Android pieces out of the `framebind-*` crates) before R-IOS-1, whose shared host crate `framebind-host` it moves them into. Options: I0 before the split, so 0.1.0 publishes `framebind-host`; or move the pieces into `framebind-android` now and again at I0, adding `framebind-host` in a later 0.x version. **Recommended:** I0 before the split: it is a pure move with a phone check and no iOS code (D-IOS-07 only asks that it precede the iOS host), and it fixes the published crate set once. (New, from the re-ranking of 2026-11-16; §5.1 conflict 8.)
19. **The reverse-domain root for the Kotlin packages and the application id.** Decided 2026-11-16: `dev.framebind.*`, after the maintainer bought `framebind.dev` (D-OSS-15).
20. **The name.** Closed: 0.1.0 is published as Framebind (D-OSS-18).
21. **Where the renderer efficiency item sits.** Decided 2026-11-29: R-CORE-33 stays in phase 0 and tier 1 (rank 1.35 of §4.7), since efficiency is the second pillar and rule 17 makes a measure behind native an open defect. The work has been under way since the design was approved (2026-11-22). (Asked 2026-11-29.)

The older technical questions are in [`decisions.md`](decisions.md) "Open decisions".

### Decided on 2026-11-15 and 2026-11-16

| # | Question | Answer | Decision |
| --- | --- | --- | --- |
| 1 | The public name | **Framebind**, with the slogan “Build once. Render change.” (2026-11-15); made the name and renamed in the code on 2026-11-16 | [D-OSS-10](decisions.md#d-oss-10), [D-OSS-11](decisions.md#d-oss-11) |
| 2 | Release before or after iOS | Right after Android v1, Android only; iOS follows (the recommendation, after the iOS gallery, was not taken). Replaced: before Android v1, on five platforms | [D-OSS-09](decisions.md#d-oss-09), replaced by [D-OSS-17](decisions.md#d-oss-17) and [D-OSS-21](decisions.md#d-oss-21) |
| 3 | The API stability policy | One version for all framework crates, starting at 0.1.0; before 1.0, breaking changes in minor versions, listed in a changelog; when 1.0 comes stays open (question 17) | [D-API-12](decisions.md#d-api-12) |
| 4 | The new core items | R-CORE-2, R-CORE-24, R-CORE-25 (the events), R-CORE-26 (window size, lifecycle states) in tier 1, Planned | [D-SCOPE-16](decisions.md#d-scope-16) |
| 5 | Where pure-composition widgets live | Separate opt-in packages built by the team, not the core widget crate, for app size | [D-SCOPE-17](decisions.md#d-scope-17) |
| 6 | Image decoders | The platform's own decoders by default; the core defines the decoding interface and the texture primitive; decoding in Rust is an experiment inside R-CORE-12 | [D-RENDER-11](decisions.md#d-render-11) |
| 7 | The criteria for "covered" | The six criteria of §2.1, point 4; an item returns at its old priority when the package falls behind | [D-SCOPE-18](decisions.md#d-scope-18) |
| 8 | May an app choose its own font? | Yes, as an opt-in; system fonts stay the default; the first-party app keeps system fonts | [D-TEXT-08](decisions.md#d-text-08) |
| 9 | Right-to-left | Full support in tier 2 (start and end edges, mirrored layout, bidi text), with the start and end API in tier 1, before 0.1.0 | [D-LAYOUT-04](decisions.md#d-layout-04) |
| 10 | The app-and-plugin wiring mechanism | One manifest file per app, read by the build, listing its library, plugins and permissions, checked against the Rust dependencies | [D-PLUGIN-09](decisions.md#d-plugin-09) |
| 11 | Hot reload | Plan an attempt: a feasibility spike (tier 3), fast restart as the fallback and first deliverable | [D-SCOPE-15](decisions.md#d-scope-15) |
| 12 | CI for the public repository | Yes, for the public repository only, from the release | [D-TEST-08](decisions.md#d-test-08) |
| 13 | Four borderline rows of the parity map | They stay Partial; "Done" means a ready-made, tested piece exists | [D-SCOPE-19](decisions.md#d-scope-19) |
| 14 | Which Android Autofill | The framework provides the building block for an app to be an autofill provider (R-OFF-23, tier 2); fields receiving autofill is a separate low-priority item (R-APP-5, tier 3) | [D-PLUGIN-10](decisions.md#d-plugin-10) |
| 15 | Tier 1 and the rows that may join it | Tier 1 confirmed; images, variable row heights, nested navigators and paragraph alignment join it | [D-SCOPE-20](decisions.md#d-scope-20) |

## 9. How this roadmap is kept current

| Document | Source of truth for |
| --- | --- |
| This file | The order of all work and each item's scope |
| `2026-11-11-mobile-review-backlog` | Review findings, each assigned to a milestone |
| [`status.md`](status.md) | What is done, in progress and next today |
| [`flutter-parity.md`](flutter-parity.md) | Coverage against Flutter on the phone platforms, row by row |
| [`parity-triage.md`](parity-triage.md) | Where each Not planned row belongs, and what the core must provide first |
| [`parity-completion.md`](parity-completion.md) | What finishing each Partial and Planned row takes |
| [`decisions.md`](decisions.md) | Every decision, including the ones §8 asks for |
| [`guides/extending.md`](guides/extending.md) | What an app or package author can do today, and its workarounds |

The rule: a change in one updates the others in the same piece of work. When an item's status changes, update its row in §4.2, its entry in §6, the "Next" list in `status.md`, and the parity rows that cite it. When a row is built or covered (§2.1), update its row in §4.7 and the parity map. When the maintainer decides a §8 question, record it in `decisions.md`, change "Proposed" to "Planned" (or "Not planned") here, and remove the question. When a backlog finding is added that fits an item, name it in that item. An id is never reused or renumbered; a dropped item stays with status "Not planned" and the decision that dropped it.
