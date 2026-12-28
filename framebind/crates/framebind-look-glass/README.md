# framebind-look-glass

The Glass look for Framebind, a Rust GPU UI framework: the colours, type scale and control sizes
of Apple's design language, as a theme.

```rust
use framebind_look_glass::GLASS;
use framebind_widgets::set_look;

set_look(GLASS);
```

The theme has the iPhone's values at `Density::Touch` and the Mac's at `Density::Compact`.
`src/tokens.rs` says which values are estimates.

The renderer draws glass surfaces on Metal and Vulkan. On Direct3D 11, and on a device that cannot
run the glass pass, they are opaque. They also follow Reduce Transparency, Increase Contrast, power
saving and the state of the window.

The published package leaves out the tests that need the widget gallery or the repository's record
of the public API.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
