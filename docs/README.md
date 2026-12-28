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

### The guides' examples

No check compiles the code in the guides, except the battery plugin's Kotlin in [`writing-a-plugin.md`](guides/writing-a-plugin.md), which a test compares with a compiled copy. After a change to a public signature, search the guides for the old form.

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
