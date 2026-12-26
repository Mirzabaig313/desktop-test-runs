# framebind-accesskit-android

A fork of [`accesskit_android`](https://crates.io/crates/accesskit_android) 0.10.0, the Android
adapter of [AccessKit](https://accesskit.dev/). It is AccessKit's code, written by the AccessKit
contributors, with a set of changes that [Framebind](https://github.com/Framebind/Framebind), a
Rust GPU UI framework, needs. It is not an AccessKit release, and the AccessKit project does not
maintain it: report a problem with this crate to Framebind.

- **Based on:** `accesskit_android` 0.10.0, AccessKit commit
  `6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8`, folder `adapters/android`. The fork's own version
  number says nothing about the upstream version.
- **Changes:** [PATCHES.md](PATCHES.md) lists each one, with its reason and its tests.
  [CHANGELOG.md](CHANGELOG.md) is upstream's, up to 0.10.0.

## Why it exists

`framebind-android` calls functions that upstream does not have, and Android's screen reader,
TalkBack, needs information that upstream does not pass on: the size of a list and the position
of an item in it, a text field's hint and error, the value of a progress bar or a slider, a partly
checked checkbox, and a mark on the nodes and events of an app with sensitive data. Cargo's
`[patch]` works only in the workspace that declares it, so an app that takes Framebind from
crates.io would get the upstream crate. A crate with a name of its own reaches every app.

## How long it stays

Until upstream has these changes. A new Framebind release then depends on `accesskit_android`
again, and after it the versions of this crate are yanked: a project with a lock file keeps
building, and a new one gets the newer Framebind. If you do not use Framebind, use upstream's
crate.

## Use

The package is `framebind-accesskit-android`; the library in it keeps upstream's name:

```rust
use accesskit_android::{Adapter, PlatformAction, QueuedEvents};
```

A package that also depends on upstream's `accesskit_android` itself has to rename one of the two
(`other_name = { package = "...", version = "..." }`), as both libraries have the same name. Their
types are different types. Two packages of one app can use one each.

`Adapter` is the low-level adapter, which Framebind uses. `InjectingAdapter` wraps it, so it has
this fork's behaviour too; its own code is upstream's, without the `embedded-dex` feature: the
application package must hold the Java class `dev.accesskit.android.Delegate`, whose source is in
`adapters/android/java` of the [AccessKit repository](https://github.com/AccessKit/accesskit).

## Licence

`(MIT OR Apache-2.0) AND BSD-3-Clause`.

- AccessKit's code, copyright the AccessKit Authors, is under either of the Apache License,
  Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)),
  at your option. The changes of this fork are under the same terms.
- `src/inject.rs` is derived in part from jni-rs, copyright 2016 Prevoty, Inc. and jni-rs
  contributors, under the same two licences.
- `src/node.rs` is derived in part from Chromium, copyright 2018 The Chromium Authors, and
  `src/adapter.rs` and `src/event.rs` from the Flutter engine, copyright 2013 The Flutter Authors,
  under the BSD 3-Clause License ([LICENSE.chromium](LICENSE.chromium)).

The licence files are the ones of the AccessKit repository, unchanged, and each source file keeps
its own copyright lines.
