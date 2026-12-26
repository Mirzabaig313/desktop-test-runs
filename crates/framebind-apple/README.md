# framebind-apple

The Apple host's Rust half for Framebind, a Rust GPU UI framework, over `framebind-host`, on the
iPhone and the Mac. An app's `staticlib` links this crate and declares its root view with
`framebind_apple::app!`. The C functions the Swift shell calls (`framebind_host_*`, declared in
`framebind_host.h`) are exported from that archive.

The shell runs on the main thread, and every function runs on it. The UI thread owns the app; the
render thread owns the Metal backend.

## What it holds

- The C functions of the shell's interface and `AppleHost` over `HostCore`.
- The key rules and the text input connection, which checks every edit the shell sends.
- The accessibility mapping from AccessKit's tree to UIKit's accessibility elements.
- The font entries with their allowed folders, the C log sink and Darwin's page lock.

Off Apple targets only the constants and the macro are built. The Swift shell itself is not part
of this crate: the `framebind` tool writes it into an app.

## Third-party code

Parts of the accessibility mapping are derived from `accesskit_ios` (MIT OR Apache-2.0) and the
Flutter engine (BSD-3-Clause). `THIRD-PARTY.md` holds their notices, and the crate's `license`
field names BSD-3-Clause beside its own licences.

## Repository-only tests

The package leaves out the four tests that read the Swift shell and the C header from the
Framebind repository (`tests/header.rs`, `tests/page_colors.rs`, `tests/secure_input.rs` and
`tests/mac_menu.rs`). They run there. Some unit tests under `src/` stay in the package and also
read repository files, so they do not run from a package either.

## Licence

The code is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your
option, with the third-party notices above.
