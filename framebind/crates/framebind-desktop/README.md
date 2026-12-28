# framebind-desktop

Makes an app for Windows and Linux with Framebind, a Rust GPU UI framework.

The app is a binary crate with one line in its `src/main.rs`:

```rust
framebind_desktop::app!(|| framebind_desktop::AppConfig::new(my_app::root));
```

The line installs the global allocator and writes `fn main`, which runs the host for the target:
`framebind-windows` or `framebind-linux`. An app also builds for any other target, but there it only
exits with `UNSUPPORTED_PLATFORM_EXIT_CODE`.

`framebind create` makes such a crate. `framebind build` and `framebind run` take the window's title
and app id from its `framebind-desktop.properties`. A plain `cargo build` names the window after the
program's file.

The default feature `pictures` decodes picture files (PNG, JPEG, WebP, the first frame of a GIF) and
adds about 0.8 MB. An app without picture files can turn it off with `default-features = false`.

`framebind-app.toml` in this folder is a fixture for the doc tests.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
