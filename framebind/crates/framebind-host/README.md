# framebind-host

The host code that the platforms of Framebind, a Rust GPU UI framework, share. The host crates
`framebind-android`, `framebind-apple`, `framebind-linux` and `framebind-windows` build on it. An
app depends on one of those, not on this crate.

## What it holds

- The app's config (`AppConfig`) and the core of the UI-thread host (`HostCore`).
- The render thread.
- The plugin queue, and the threads of plugins' platform halves written in Rust.
- Memory helpers: mapped font files, locked pages for secrets, and `ZeroOnFree`, an allocator that
  zeroes memory when it is freed.
- Readers for picture files and an app's assets.
- For desktops: the driver between a window and the app, frame scheduling, key codes, and the
  clearing of sensitive clips.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
