# framebind-widgets

The widgets of [Framebind](https://github.com/Framebind/Framebind), a Rust UI framework that draws
on the GPU, and the theme they draw with: text, layout, buttons, text fields, checkboxes, switches,
sliders, lists, grids, navigation, dialogs and icons.

Widgets are built with chained methods and take theme roles in place of raw values, so a new theme
or look repaints them without a rebuild. The crate's documentation has a first example.

## Icons

The bundled icons come from [Lucide](https://lucide.dev) 1.73.0, under the licence in
`assets/lucide/LICENSE`. `src/icons/mod.rs` is generated from the SVG files in `assets/lucide/`.

## Licence

The code is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your
option. The Lucide icons keep their own licence (ISC, and MIT for those taken from Feather): an
app that ships the icons carries `assets/lucide/LICENSE`.
