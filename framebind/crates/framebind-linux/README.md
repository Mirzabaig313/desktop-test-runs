# framebind-linux

The Linux host of Framebind, a Rust GPU UI framework, over `framebind-host`. An app reaches it
through `framebind_desktop::app!`, whose `fn main` calls `run` on Linux.

It opens a Wayland window and runs the app in it, drawing with the Vulkan backend. It reads the
system's fonts through fontconfig, takes text input through the Wayland text-input protocol and
handles the clipboard and the window's own frame where the compositor draws none. The system's
settings (dark style, contrast, reduced motion, text scale, power saver) come from the settings
portal over D-Bus.

An app with an app id gets its own folders at the places of the XDG Base Directory Specification.
Picture files (PNG, JPEG, WebP, the first frame of a GIF) are decoded with the feature `pictures`,
which `framebind-desktop` turns on.

Wayland only: a desktop that runs X11 only does not run an app. Not there: screen reader support,
HEIF and AVIF pictures, and a block of screenshots, which Wayland does not have. The host ran with
a test display and a software graphics driver only, on no real desktop.

The crate builds on every target, so its tests run on any machine; only the OS calls are
`cfg(target_os = "linux")`. The system libraries it needs (`libwayland-client`, `libxkbcommon`,
`libfontconfig`) are found at run time with `dlopen`, so a build links none of them.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
