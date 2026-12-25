# framebind-widgets

The theme tokens and the basic widgets of Framebind, a Rust GPU UI framework: text, row, column,
card, button, spacer, divider, text fields, the scroll view, the virtual list and swipe rows, the
icon and icon button, the spinner and progress bar, the dialog and the snackbar, and the bundled
icons.

Widgets are built with chained methods and take theme roles, never raw values. Colours are
resolved inside bindings from the installed look, the app's dark setting, density and display
settings, so a theme or a look changes without a rebuild.

## Icons

The bundled icons come from [Lucide](https://lucide.dev) 1.73.0, under its own licence in
`assets/lucide/LICENSE`, which ships with this crate. `src/icons/mod.rs` is generated from the SVG
files in `assets/lucide/`.

The crate forbids `unsafe` code and builds on `framebind-core` only. A look package such as
`framebind-look-glass` builds on it.

## Licence

The code is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your
option. The Lucide icons keep their own licence (ISC, and MIT for those taken from Feather): an
app that ships the icons carries `assets/lucide/LICENSE`.
