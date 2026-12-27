# framebind-desktop

The desktop facade of Framebind, a Rust GPU UI framework: one `app!` line makes an app for
Windows and Linux.

On a desktop an app is a binary crate. Its `src/main.rs` holds one `framebind_desktop::app!`
line, which installs the global allocator and writes `fn main`, and `fn main` calls `run`: the
Windows host's (`framebind-windows`) on Windows, the Linux host's (`framebind-linux`) on Linux.
This crate holds no platform code: its manifest names the host crate of the target being built.
On any other target `run` starts nothing and returns `UNSUPPORTED_PLATFORM_EXIT_CODE`, so an app
still builds there.

The window's title and app id come from the app's `framebind-desktop.properties`: `framebind build`
and `framebind run` hand them to the compiler. Built by cargo alone, the window has the program's
file name as its title. `framebind create` writes such a crate.

The default feature `pictures` brings the decoder of picture files (PNG, JPEG, WebP, the first frame
of a GIF), about 0.8 MB. An app that shows none turns it off with `default-features = false`.

## Fixture

`framebind-app.toml` is a test fixture for this crate's own doc tests, not an app's manifest.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
