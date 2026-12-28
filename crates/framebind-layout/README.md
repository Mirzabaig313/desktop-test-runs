# framebind-layout

Flex layout for Framebind, a Rust GPU UI framework. It implements a subset of CSS flexbox in
logical pixels and resolves lengths in the order of the CSS Flexible Box Layout Level 1
specification.

- Rows can wrap their children onto further lines. `gap` also separates lines, and grow, shrink
  and justify work within each line.
- Columns never wrap.
- Not supported: `auto` margins, margin collapsing, `wrap-reverse` and a choice of
  `align-content`.

The crate has no dependencies. `framebind-core` uses it.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
