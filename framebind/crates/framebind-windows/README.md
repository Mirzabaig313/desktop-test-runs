# framebind-windows

The Windows host of Framebind, a Rust GPU UI framework, over `framebind-host`. An app reaches it
through `framebind_desktop::app!`, whose `fn main` calls `run` on Windows.

`run` opens the app's Win32 window and runs it until it closes. The host

- draws with Direct3D 11, or with Vulkan when that does not start;
- takes text input through the Text Services Framework and serves screen readers through UI
  Automation;
- reads the system's fonts through DirectWrite and follows the system's settings;
- asks Windows to keep the window out of screen captures, and sensitive copies out of the clipboard
  history.

An app with an id gets its own folders in the user's local app data. Windows finds that place through
the variable `USERPROFILE`, so whoever starts the program chooses it.

The feature `pictures`, which `framebind-desktop` turns on, decodes PNG, JPEG, WebP and the first
frame of a GIF.

## Limits

- No HEIF or AVIF pictures.
- On Direct3D 11 the Glass look draws solid surfaces.
- Tested only on GitHub's Windows machines, with software graphics drivers. Not tested with a real
  input method or a screen reader.

The crate builds on every target, so the parts without OS calls are tested on any machine.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
