# framebind-look-glass

The Glass look for Framebind, a Rust GPU UI framework: the colours, type scale and control sizes
of Apple's design language, as a package.

An app installs `GLASS` with `framebind_widgets::set_look`, or gives it to a root that does.
`GLASS` makes a theme for each of the two densities. At `Density::Touch` it takes the iPhone's
values and at `Density::Compact` the Mac's. Where Apple gives no number, the comment in
`src/tokens.rs` says where a value comes from.

The glass pass in the renderer draws glass surfaces, on Metal and on Vulkan; on Direct3D 11,
and where a device cannot run it, a glass surface paints its opaque fallback. The look also covers the fallbacks for Reduce Transparency, Increase
Contrast, power saving and a platform that blurs nothing, the glass of an inactive window and its grey accents.

The crate builds on `framebind-core` (with its `glass` feature) and `framebind-widgets`.

## Repository-only tests

The package leaves out the tests that need the widget gallery or the repository's public-API
record. They run in the Framebind repository.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
