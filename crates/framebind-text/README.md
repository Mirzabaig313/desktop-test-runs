# framebind-text

Text for Framebind, a Rust GPU UI framework: font loading, shaping, line breaking, rasterising
and the glyph atlas.

## What it holds

- Font loading and the fallback chain over the fonts a host finds on the system.
- Shaping with `harfrust`, line breaking with `unicode-linebreak` and wrapping.
- Rasterising of glyph outlines, of colour fonts (COLR, and the CBDT and sbix PNG strikes) and of
  icons.
- The glyph atlas. It wipes the pixels of evicted glyphs.
- The editing model for text fields.

The crate depends on `framebind-render` for the atlas and instance types. `framebind-core` uses
it, and an app reaches it through `framebind-core`.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
