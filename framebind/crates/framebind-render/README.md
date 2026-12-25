# framebind-render

The renderer of Framebind, a Rust GPU UI framework. It holds the `Scene` display list a frame is
drawn from, its colours and geometry, the GPU instance types, the `Backend` trait a renderer
implements, the Vulkan backend and, on Apple targets, the Metal backend.

## Units

A scene is in physical pixels with the origin at the top left. Colours are straight sRGB
(`Rgba`), converted to linear premultiplied when instances are built.

## Shaders

The shaders are WGSL files in `shaders/`. The build script translates them with `naga` into
SPIR-V (Vulkan) and Metal Shading Language; it reads only that folder.

## Features

- `glass`: the glass pass's code (the Metal blur passes). `framebind-core`'s `glass` feature
  turns it on.

An app uses this crate through `framebind-core` and a host crate such as `framebind-android`,
and does not usually depend on it directly.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
