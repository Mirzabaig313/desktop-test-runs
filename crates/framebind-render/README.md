# framebind-render

The renderer of Framebind, a Rust GPU UI framework. It holds the `Scene` display list that a frame is
drawn from, the `Backend` trait that a renderer implements, and three backends: Vulkan, Metal on
Apple systems and Direct3D 11 on Windows.

An app uses this crate through `framebind-core` and a host crate such as `framebind-android`, and does
not usually depend on it directly.

## Units

A scene is in physical pixels with the origin at the top left. Colours are straight sRGB (`Rgba`),
converted to linear premultiplied when instances are built.

## Shaders

The shaders are WGSL files in `shaders/`. The build script translates them with `naga` into SPIR-V for
Vulkan and into Metal Shading Language. The Direct3D 11 shaders are compiled ahead of time: their
HLSL and bytecode are in `shaders/d3d/`, and a Windows build embeds the bytecode. No shader compiler
ships in an app.

## Features

- `glass`: draws glass surfaces with a blurred backdrop, on Vulkan and Metal. Without it they are drawn
  in a solid colour. The `glass` feature of `framebind-core` turns it on.
- `lab`: measurements and checks for Framebind's own development. An app leaves it off.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
