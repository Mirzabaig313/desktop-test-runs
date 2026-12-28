# Framebind docs

The documents of Framebind (the `framebind-*` UI framework) and its hosts for Android, the iPhone, the Mac, Linux and Windows. New here: read [the framework](framework.md), then [building an app](guides/building-an-app.md).

**What the records refer to.** The framework was built in a private repository beside a private app, its first user. The decisions, the roadmap, the status page and the results still name working papers of that time by their titles or dates ("the spec", "the plan", "backlog", `2026-12-03-island-dialog`) and its commit ids. Those papers and that history are not published. Each decision says what was decided and why without them.

## Read these three first

| You are | First | Then | Then |
| --- | --- | --- | --- |
| An app developer | [Building an app](guides/building-an-app.md): from `framebind create` to a small app with two screens | [`framebind-widgets`](reference/framebind-widgets.md): the theme and every widget | [Testing](guides/testing.md): tests that need no device |
| A plugin author | [Writing a plugin](guides/writing-a-plugin.md): both halves and the channel between them | [When something is missing](guides/extending.md): where the code lives, and how to share it | [Security](security.md): what the framework protects and what it cannot |
| A contributor | [Working on the framework](guides/working-on-the-framework.md): the tools, the gallery, the checks | [`AGENTS.md`](../AGENTS.md): the map and the rules of every change | [Architecture](architecture.md): how the crates, threads and hosts fit together |

## Start here

- [The framework](framework.md): the framework as a product: what it is, design choices, features (done, partial, planned), measured numbers, supported platforms, and a reading map.
- [Parity with Flutter](flutter-parity.md): 399 capabilities a Flutter team relies on, area by area, with this framework's status on the phone platforms (done, partial, planned, not planned); desktop-only rows are marked and deferred to a desktop parity map.
- [Completing the partial and planned rows](parity-completion.md): every Partial and Planned row of the parity map checked against the code and its cited plan: the exact remainder, where the code lives, size, priority and tier; the corrections applied to the map, quick wins and blocking chains.
- [Desktop capabilities](desktop-capabilities.md): 348 capabilities a desktop app expects from its UI framework, area by area, and which of seven desktop frameworks (Qt, GPUI, Flutter desktop, Electron, WPF, Avalonia UI, WinUI 3) builds each in; the batteries-included baseline. The input for the desktop parity map; not this framework's desktop status.
- [Parity with desktop frameworks](desktop-parity.md): the desktop parity map (R-DESK-5): the 348 desktop capabilities with this framework's status on 2026-12-11, where the work belongs, the desktop OS, and the rows and open questions of the Windows and Linux host spec.
- [Triage of the not-planned rows](parity-triage.md): every Not planned row of the parity map placed (core, package, app, tooling, declined, or deferred to the desktop parity map), with what the core must provide first, size, priority and tier, and package candidates.
- [Status](status.md): what is finished, in progress and next, the measured numbers, and every open item with a pointer to its detail.
- [Architecture](architecture.md): how the crates, threads, host and plugin channel fit together.
- [Decisions](decisions.md): every decision made for the framework and its hosts, with its date, reason, the options rejected, its cost and its status, and the decisions still open.
- [The host contract](host-contract.md): what every platform host must do, how the Android host does it today, and how the iOS host is to do it.
- [Security](security.md): the public security page: the threat model, each protection with its default and how an app turns it off, what the framework cannot protect, and where to report a problem.

## Guides

- [Building an app](guides/building-an-app.md): a new app from `framebind create`, its parts, and every topic of a screen.
- [Working on the framework](guides/working-on-the-framework.md): for people who change Framebind itself: the toolchain, the gallery's pages, building, the checks, measuring and Vulkan validation on a phone.
- [Signing and distributing an Apple app](guides/apple-signing-and-distribution.md): what `framebind build` does with identities and provisioning profiles, the ways to run and ship an iPhone and a Mac app, the privacy manifest check, and the steps 0.1.0 has not tested. The Apple commands themselves are in section 1.7 of Building an app.
- [Releasing Framebind](guides/releasing.md): for the maintainer: the keys and tokens, the order of the commands on Maven Central, the Gradle Plugin Portal and crates.io, what each step can still undo, and what to do when one stops in the middle.
- [Writing a plugin](guides/writing-a-plugin.md): a plugin's Rust crate and Kotlin module on the plugin channel.
- [Testing](guides/testing.md): how the framework is tested, and how to write tests with the `framebind-test` harness.
- [When something is missing](guides/extending.md): build a missing widget, layout, animation, plugin or library inside your own app on the public API, and package it so other apps can use it; with compiled worked examples and the known limits.
- [Reading the renderer's numbers](guides/renderer-numbers.md): the `vulkan=` line and the frame report, the switches that turn them on, what `depth=` and `hidden_pixels` mean, and how to copy them into an issue.
- [Framebind on GrapheneOS](guides/grapheneos.md): what the framework needs from a GrapheneOS phone, the settings a user can keep strict, what GrapheneOS adds to an app's own wipes, and what differs from stock Android; not tested on GrapheneOS.
- [Brief for coding agents](guides/app-agent-brief.md): a self-contained rulebook and recipe set an app developer copies into their own repository as `AGENTS.md` or `CLAUDE.md`.
- [The component contract](component-contract.md): the rules every widget meets (theme roles, accessibility, keyboard, touch targets, settings, no allocation at rest, the one-secret rule, tests and a gallery page), how to check each, and how to write a widget and a custom-drawn widget.

### Guide examples compiled

No check compiles the code in the guides: a change to a public signature searches the guides for the old form by hand (`AGENTS.md`, "Verify a change", step 10). This list records which examples were compiled, when, and how; an example not listed is not compiled.

| Example | Compiled | How |
| --- | --- | --- |
| Every Rust example of [`extending.md`](guides/extending.md) as it stood then | 2026-11-15 | Compiled and its tests run, as the guide's introduction says; its Kotlin was not compiled |
| [`building-an-app.md`](guides/building-an-app.md) §16, the complete app (part E's lines) | 2026-11-17 | Pasted into a scratch test in `framebind-gallery`, `cargo test --no-run`, then deleted (the docs review of parts B and E) |
| [`app-agent-brief.md`](guides/app-agent-brief.md), the form example | 2026-11-17 | Wrapped in a function in a scratch test and compiled, then deleted (the same review) |
| [`writing-a-plugin.md`](guides/writing-a-plugin.md) §5.3, the battery plugin's Kotlin half (`BatteryPlugin.kt`) | 2026-11-19 | Kept word for word in `:plugin-demo`'s test sources and compiled with them; `BatteryPluginGuideTest` fails when the guide's block and the copy differ, and runs the paths a JVM reaches (O-127). Its Rust half is not compiled |
| [`building-an-app.md`](guides/building-an-app.md) §16, with the built-in root (`.safe_area().background(..)`) and the navigator's root handle | 2026-11-19 | `include!`d into a scratch test in `framebind-widgets`, `cargo test` and `cargo clippy -- -D warnings` clean, then removed (part K, fix round 1 of tasks 4 and 1a) |
| [`building-an-app.md`](guides/building-an-app.md) §15 (`count_line`, `note_row`) and §18 (each mistake and its fix); [`extending.md`](guides/extending.md) §8.3, the `ui_channel` worker `start_word_counter` with its build line; [`component-contract.md`](component-contract.md), the custom-drawn strength meter | 2026-11-23 | A scratch crate outside the workspace (path dependencies, the workspace's `Cargo.lock`, Rust 1.100.0), `cargo check` and `cargo clippy -- -D warnings` (each §18 mistake checked alone to record its message), then deleted. On 2026-11-24 the names in these examples (`LiveRegion`, `Dimension::Dp`, `start` and `end`, the `bind_*` methods) were renamed by name; they have not been compiled since |
| [`building-an-app.md`](guides/building-an-app.md), the `AppConfig::with_renderer` example | 2026-11-25 | The same call compiled as the doc-test of `AppConfig::with_renderer` (`cargo test -p framebind-host --doc`), with `notes::app` replaced by the gallery and no stage; the `with_stage` line is covered by the unit tests of `RendererConfig`, not compiled in the guide's form |
| [`building-an-app.md`](guides/building-an-app.md), the `AppConfig::with_fling_curve` example | 2026-12-01 | The same call compiled as the doc-test of `AppConfig::with_fling_curve` (`cargo test -p framebind-host --doc`), with `notes::app` replaced by the gallery |
| [`testing.md`](guides/testing.md) §3's test (the widget-pack's `src/tests/harness.rs`) and the `heap` module's example in `framebind-test` | 2026-11-24 | Both run: the first is a test of `examples/widget-pack`, the second a doc-test of `framebind-test`. The other snippets of `testing.md` are not compiled |
| [`building-an-app.md`](guides/building-an-app.md) §3, "Values a subtree inherits" (`page`, `grid`) | 2026-12-16 | Pasted into a scratch test in `framebind-widgets` that shows `page` and reads its text, `cargo test` and `cargo clippy -- -D warnings` clean, then removed; the doc-test of `provide` compiles the same example with `BuildCx::text` |
| [`building-an-app.md`](guides/building-an-app.md) §4, "Aspect ratio and width classes" (`notes_and_secrets` on `width_layout`) | 2026-12-17 | Pasted into a scratch test in `framebind-widgets`, built and run at 320 dp (`cargo test`), then deleted |
| [`building-an-app.md`](guides/building-an-app.md) §4 and the reference's `width_layout` section, `tally` (state kept outside `make`) | 2026-12-17 | The doc-test on `width_layout` itself (`cargo test -p framebind-widgets --doc width_layout`): it taps Add at 320 dp, widens the window to 700 dp and finds "Taps: 1" |
| [`building-an-app.md`](guides/building-an-app.md) §5 and the reference's `theme_override` section, `danger_buttons` | 2026-12-18 | The doc-test on `theme_override` itself (`cargo test -p framebind-widgets --doc theme_override`) compiles the same function and row, with the line split as `rustfmt` splits it |
| [`building-an-app.md`](guides/building-an-app.md) §13, "Secrets" and "Notifications" (every Rust example) | 2026-12-28 | Pasted into a scratch crate of the workspace on Linux: `cargo test` (the first screen with seven answers of a stand-in store, the notifications' buttons with a stand-in half) and `cargo clippy -- -D warnings` clean, then deleted. The `app!` line with `forget_registration` was compiled for Linux only |

Not compiled in the guide's form: [`building-an-app.md`](guides/building-an-app.md) §1.2 (the counter and its test, which are the app template's with a fixed name, shortened) and §1.9 (the desktop crate), and the counter in the [`README`](../README.md) (2026-12-26).

Not compiled: the `spawn` example and the counting-hook tests in [`extending.md`](guides/extending.md) §8.3 (its `ui_channel` worker is compiled, row above), and the `ui_channel` and `spawn` snippets of [`reference/framebind-core.md`](reference/framebind-core.md) §17 (2026-11-19, part C's documentation; a docs-only pass with no cargo run); every other example changed after the date in its row.

## Reference

- [`framebind-core`](reference/framebind-core.md): the complete reference for `framebind-core`, by topic.
- [`framebind-widgets`](reference/framebind-widgets.md): the theme and every widget.
- [`framebind-layout`](reference/framebind-layout.md): `LayoutStyle`, the flex rules, and the differences from CSS.
- [`framebind-text`](reference/framebind-text.md): fonts, text layout, editing, and icon data.
- [`framebind-render`](reference/framebind-render.md): the scene, the instance types, and the Vulkan backend's public surface.
- [`framebind-test`](reference/framebind-test.md): the test harness, by topic.
- [`framebind-motion`](reference/framebind-motion.md): the motion helpers' crate: `animated_show`, `cross_fade` and `animated_size`.
- [`framebind-android`](reference/framebind-android.md): the Android host, for an app author.
- [The recorded public API](public-api/): one list for each published crate with a library, one line for each item an app can reach, with its signature, checked by each crate's `public_api` test. The item-level docs come from `cargo doc` (see `AGENTS.md`).

## Backlog and roadmap

- [Roadmap](roadmap.md): the one ordered plan: the strategy, what an app can do today, every item by track and phase, the core work that unblocks the most, everything still to build ranked in three tiers, and the decisions the maintainer needs to make.
