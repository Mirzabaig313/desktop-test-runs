# framebind-layout

Flex layout for Framebind, a Rust GPU UI framework. A flexbox subset in logical pixels that
follows the CSS Flexible Box Layout Level 1 length-resolution order: basis, hypothetical size,
then grow and shrink with min and max clamping.

## What it does and does not do

- Rows may wrap their children onto further lines. Lines are filled greedily, the `gap` also
  separates lines, and grow, shrink and justify apply per line.
- Columns never wrap.
- No `auto` margins, no margin collapsing, no `wrap-reverse` and no `align-content` choice.

The crate has no dependency on another Framebind crate. `framebind-core` uses it.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
