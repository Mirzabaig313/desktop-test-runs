# framebind-apple

The Apple host of [Framebind](https://github.com/Framebind/Framebind), a Rust GPU UI framework, on
the iPhone and the Mac. An app's `staticlib` links this crate and declares its root view with
`framebind_apple::app!`:

```rust
framebind_apple::app!(|| framebind_apple::AppConfig::new(my_app::root));
```

The Swift shell calls the C functions of that library (`framebind_host_*`, declared in
`framebind_host.h`) on the main thread. The shell is not part of this crate: the `framebind` tool
writes it into an app. A render thread owns the Metal backend.

The crate holds these C functions, the key and text input rules, the accessibility elements for UIKit
and AppKit, the system's fonts and the picture decoder over ImageIO. Off Apple targets only the
constants and the macro are built.

## Third-party code

Parts of the accessibility mapping are derived from `accesskit_ios` (MIT OR Apache-2.0) and the
Flutter engine (BSD-3-Clause). `THIRD-PARTY.md` holds their notices, and the crate's `license`
field names BSD-3-Clause beside its own licences.

## Licence

The code is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your
option, with the third-party notices above.
