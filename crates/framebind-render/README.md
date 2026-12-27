# framebind-render

The renderer of Framebind, a Rust GPU UI framework. It holds the `Scene` display list a frame is
drawn from, its colours and geometry, the GPU instance types, the `Backend` trait a renderer
implements, the Vulkan backend, on Apple targets the Metal backend and on Windows the Direct3D 11
backend.

## Units

A scene is in physical pixels with the origin at the top left. Colours are straight sRGB
(`Rgba`), converted to linear premultiplied when instances are built.

## Shaders

The shaders are WGSL files in `shaders/`. The build script translates them with `naga` into
SPIR-V (Vulkan) and Metal Shading Language; it reads only that folder. The Direct3D 11 shaders are
`naga`'s HLSL of the same files, compiled ahead of time to bytecode, both kept in `shaders/d3d/`
with a manifest of their hashes; for a Windows target the build script embeds the bytecode, so no
shader compiler ships in an app.

## Features

- `glass`: the glass pass's code, on Metal and on Vulkan. `framebind-core`'s `glass` feature
  turns it on.

An app uses this crate through `framebind-core` and a host crate such as `framebind-android`,
and does not usually depend on it directly.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
