# Contributing to Framebind

Thank you for looking at the code. This page is the short way in. [`AGENTS.md`](AGENTS.md) holds the full map of the repository, every command and the numbered rules this page points to.

## Before you start

- **A bug:** open an issue with the platform, the version and the smallest code that shows it. A pull request with a failing test is even better.
- **A security problem:** do not open an issue. See [`SECURITY.md`](SECURITY.md).
- **How we treat each other:** [the code of conduct](CODE_OF_CONDUCT.md). Report a problem with it to conduct@framebind.dev.
- **A new feature, a new public name or a new dependency:** open an issue first and wait for an answer. [`docs/roadmap.md`](docs/roadmap.md) says what is planned, and [`docs/decisions.md`](docs/decisions.md) says what was decided and why.
- **A widget or a plugin of your own** does not have to be in this repository. A crate on the public API works the same way: [When something is missing](docs/guides/extending.md).

## Set up

Rust comes from `rust-toolchain.toml`. For Android you need the SDK, the NDK, JDK 17 and `cargo-ndk`; for Apple systems, a Mac with Xcode. The exact versions, and where the SDK lies on a Mac, Linux and Windows, are in [Working on the framework](docs/guides/working-on-the-framework.md#toolchain). The scripts in `scripts/` need bash: on Windows, Git Bash or WSL. Give the build scripts `--codegen llvm`: without it they ask for forge, a compiler that you do not need ([why](docs/guides/working-on-the-framework.md#build)).

## Tests first

1. Write a test that fails without your change, and see it fail.
2. Make the change.
3. See the test pass.

A bug fix comes with the test that would have caught the bug. A test is never weakened, ignored or deleted to make a change pass. Most tests need no device: [Testing](docs/guides/testing.md) shows the harness.

## A widget

Every widget in the framework meets [the component contract](docs/component-contract.md): colours from the theme only, a role and a label for screen readers, use by keyboard, large enough touch targets, dark mode, large and bold text, nothing allocated at rest, tests and a page in the gallery.

## A plugin

[Writing a plugin](docs/guides/writing-a-plugin.md) has the whole path. The rules that matter most:

- A plugin has a Rust half and a half for each platform, and they talk over one named channel.
- Both halves state the same message limit and the same choice of plain or secret.
- Nothing a user typed, no key and no token is ever logged, on either side.
- What comes from the other half is checked before it is used.

## What a version may change

All parts share one version number. Before 1.0:

- a **patch** version (0.1.0 to 0.1.1) breaks no app;
- a **minor** version (0.1 to 0.2) may break apps, and the changelog lists each break with the way to move.

The exact promise and its two exceptions are in the docs of [`framebind-core`](crates/framebind-core/src/lib.rs), "What is promised". Every public item is recorded in [`docs/public-api/`](docs/public-api/). A change to one updates that record and [`CHANGELOG.md`](CHANGELOG.md) in the same pull request.

## Run the checks

From the repository's root:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps
scripts/check-size.sh
cargo deny check
```

Changes to the Android code also need the NDK line and the Gradle tests, and changes to the Apple code the Apple lines. "Verify a change" in [`AGENTS.md`](AGENTS.md#verify-a-change-before-calling-it-done) lists them all, with the case for each.

Say in the pull request what you ran and what you could not run. "Not checked on a device" is a fine answer; leaving it out is not.

## Pull requests

- One subject for each pull request. Mention other problems you find; do not fix them in the same change.
- Update the docs that state a fact you changed.
- Write plain sentences about what is, in code comments and docs.

## Licence

Framebind is licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at the user's choice. Unless you say otherwise, a contribution you send in for this work, as the Apache-2.0 licence defines it, is licensed the same way, with no further terms.
