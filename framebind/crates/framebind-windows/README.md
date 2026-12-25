# framebind-windows

The Windows host of Framebind, a Rust GPU UI framework, over `framebind-host`. An app reaches it
through `framebind_desktop::app!`, whose `fn main` calls `run` on Windows.

`run` installs the panic hook and the log sink, starts the app's config, opens the app's Win32
window and runs it until it closes. The window's title is the app's title, else the program's file
name. The host reads the system's fonts through DirectWrite and takes the compositor's clock for
frame timing.

The crate builds on every target, so its pure parts are tested on any machine; only the OS calls
are `cfg(target_os = "windows")`.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
