# framebind-android

The Android host of Framebind, a Rust GPU UI framework: the JNI entry points for
`dev.framebind.host.RustBridge` and Android's wrapper of the UI-thread host, which runs the app's
root view. The platform-free core of the host and the render thread are in `framebind-host`.

This is a library. An app is a `cdylib` crate that links it and declares its root view with
`framebind_android::app!`. The JNI entry points are exported from that library, whose name the
app's `HostActivity` loads. The Kotlin half is the Maven artifact `dev.framebind:host`, and the
Gradle plugin `dev.framebind.app` builds the Rust library and checks it against the app's
manifest.

## What it holds

- The JNI entry points and the UI-thread host's Android wrapper.
- The text input (IME) connection and the accessibility bridge, over AccessKit's Android adapter.
- The system font list, the NDK image decoder and the app's assets.
- The page lock for secret buffers.

## Patched accessibility adapter

The accessibility bridge calls functions that the upstream `accesskit_android` 0.10.0 does not
have. It uses [`framebind-accesskit-android`](https://crates.io/crates/framebind-accesskit-android),
a fork of that crate, which Cargo brings in as an ordinary dependency: an app adds nothing. The
fork goes away once upstream has its changes.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
