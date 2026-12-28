# framebind-android

The Android host of Framebind, a Rust GPU UI framework. It connects an Android activity to the
app's root view: the JNI entry points for `dev.framebind.host.RustBridge`, text input,
accessibility, the system fonts, the image decoder and the app's assets.

An app is a `cdylib` crate that links this library and declares its root view:

```rust,ignore
framebind_android::app!(|| framebind_android::AppConfig::new(root));
```

The app's `HostActivity` loads the resulting library. The Kotlin half is the Maven artifact
`dev.framebind:host`. The Gradle plugin `dev.framebind.app` builds the Rust library and checks it
against the app's manifest.

The platform-free core of the host and the render thread are in
[`framebind-host`](https://crates.io/crates/framebind-host). Accessibility uses
[`framebind-accesskit-android`](https://crates.io/crates/framebind-accesskit-android), a fork of
`accesskit_android` 0.10.0 with functions that upstream does not have yet.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
