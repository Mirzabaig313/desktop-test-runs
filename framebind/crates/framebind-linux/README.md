# framebind-linux

The Linux host of Framebind, a Rust GPU UI framework. An app reaches it through
`framebind_desktop::app!`, whose `fn main` calls `run` on Linux.

It opens a Wayland window and draws the app with Vulkan. Fonts come from fontconfig, and input
methods work through the Wayland text-input protocol. Where the compositor draws no window frame, as
on GNOME, the app draws its own. The dark style, contrast, reduced motion, text scale and power
saver follow the desktop's settings portal.

An app with an app id gets its own folders as the XDG Base Directory Specification asks. The feature
`pictures`, on by default in `framebind-desktop`, decodes PNG, JPEG, WebP and the first frame of a
GIF.

Limits:

- Wayland only, no X11.
- No screen reader support, and no HEIF or AVIF pictures.
- Screenshots cannot be blocked, because Wayland has no way to ask for it.
- Tested with a test compositor and a software graphics driver, not on a real desktop.

`libwayland-client`, `libxkbcommon` and `libfontconfig` are loaded at run time with `dlopen`, so
they are not needed to build an app.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or the
MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
