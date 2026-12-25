# framebind-host

The host code every platform shares, for Framebind, a Rust GPU UI framework. A platform host
crate (`framebind-android`, `framebind-apple`, `framebind-linux`, `framebind-windows`) builds on
it and adds its own entry points, input codes and accessibility adapter. An app does not depend
on it directly.

## What it holds

- The app's config (`AppConfig`) and the platform-neutral core of the UI-thread host
  (`HostCore`).
- The render thread, the surface slot and the plugin queue.
- The router and threads of plugins' platform halves written in Rust.
- Mapped font files and strict UTF-16 decoding.
- The handle table, the panic hook's and the page lock's neutral parts, and the `ZeroOnFree`
  allocator, which wipes memory when it is freed.
- The accessibility pacing.
- For the desktop hosts: the arming of the frame source, the checked step from a window's size
  and scale to the viewport, the guard around every callback from the OS, the window's title
  and app id, and the desktop driver.

## Repository-only tests

The package leaves out `tests/half_secrets.rs`, which reads the full test font from outside this
crate. It runs in the Framebind repository.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
