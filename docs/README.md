# Framebind documentation

Find what you came to do, and start with the first link.

What each system has today: [what works where](platforms.md).

## You build an app

1. [Building an app](guides/building-an-app.md): from `framebind create` to a working app.
2. [When something is missing](guides/extending.md): your own widget, layout, animation or plugin.
3. [Testing](guides/testing.md): tests that need no device.

Also:

- [Brief for coding agents](guides/app-agent-brief.md): copy it into your app's repository.
- [Signing and distributing an Apple app](guides/apple-signing-and-distribution.md)
- [Reading the renderer's numbers](guides/renderer-numbers.md): what to paste into a performance report.
- [Framebind on GrapheneOS](guides/grapheneos.md)

## You write a plugin

1. [Writing a plugin](guides/writing-a-plugin.md): the Rust half, the platform halves and the channel between them.
2. [Testing](guides/testing.md): a plugin under test.
3. [Security](security.md): what a plugin must not undo.

## You change the framework

1. [Working on the framework](guides/working-on-the-framework.md): tools, builds and checks.
2. [`AGENTS.md`](../AGENTS.md): the repository map, the commands and the rules of a change.
3. [Architecture](architecture.md): crates, threads, the frame and the hosts.

Also:

- [Component contract](component-contract.md): the rules every widget meets, and how to write one.
- [Host contract](host-contract.md): what every platform host must do.
- [Testing](guides/testing.md): sections for golden images, shaders, fuzzing and devices.
- [Releasing](guides/releasing.md)

## You review its security

1. [Security](security.md): the threat model, each protection, and what the framework cannot protect.
2. [Architecture](architecture.md): where secrets travel and what is wiped.
3. [Host contract](host-contract.md): what a host must do with input from its platform.

To report a problem, see [`SECURITY.md`](../SECURITY.md).

## The API

The reference of each item comes from `cargo doc`. [`public-api/`](public-api/) records the public API of each published library, one line per item.
