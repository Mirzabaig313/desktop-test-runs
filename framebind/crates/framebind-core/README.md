# framebind-core

The core of Framebind, a Rust GPU UI framework: the reactive runtime and the element tree built on
it, with layout, paint, hit testing and input. A component function runs once. Later changes reach
only the effects that read the changed signal.

Most apps use it through `framebind-widgets`.

## What it holds

- Signals, memos, effects and the scopes that own them.
- The element tree, its layout and paint walks, gestures, animation and focus.
- The accessibility tree, built with AccessKit.
- The plugin channel (`framebind_core::plugin`) and the values other threads send to the UI
  thread (`ui_channel`, `spawn`).
- The image ports and their limits.

## Units

Layout, styles and text sizes are in logical pixels (dp). Paint multiplies them by the viewport
scale, and text also by the user's font scale. The scene and pointer events are in physical pixels.

## Features

- `glass`: turns on the glass pass in `framebind-render`. `framebind-look-glass` enables it.

The crate forbids `unsafe` code. It builds on `framebind-layout`, `framebind-text` and
`framebind-render`; `framebind-widgets` and the host crates build on it.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
