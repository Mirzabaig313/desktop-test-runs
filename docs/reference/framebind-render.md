# `framebind-render` reference

`framebind-render` is the lowest crate of the framework. It holds the **scene** (the display list of one frame, in physical pixels), the GPU **instance** types the scene turns into, the **backend** interface a renderer implements, and the Vulkan 1.1 backend that draws into an Android window. It depends on no other workspace crate.

Most app and widget code never touches this crate: `framebind-core` paints the element tree into a `Scene`, and the Android host (`framebind-android`) owns the backend. Read this file if you write a host, a renderer, a test that inspects a scene, or a `framebind-core` canvas painter and want to know what happens to what you draw.

Terms used below:

| Term | Meaning |
| --- | --- |
| physical px | Device pixels. Everything in this crate is in physical px; dp exist only above it. |
| primitive | One thing pushed into a scene: a quad, shadow, picture, line, glyph or color glyph. |
| kind | The six primitive types, as the enum [`Kind`](#kind). |
| layer | A run of the scene inside which every shadow draws first, then every quad, picture, line, glyph, color glyph. |
| batch | A contiguous run of instances of one kind in one layer: one instanced draw call. |
| instance | The `#[repr(C)]` GPU form of a primitive, colours linear premultiplied. |
| straight sRGB | Ordinary 8-bit sRGB colour, not premultiplied: what every API colour (`Rgba`) is. |
| grey atlas, color atlas | The two glyph textures: R8 coverage, and RGBA8 sRGB for emoji. |
| upload stream | The sequence of `TextureUpload` steps for one atlas, or for the picture slots. |
| ring | The host-visible instance buffer, split into one slice per frame in flight. |

Public modules: `backend`, `color`, `cost`, `geometry`, `instances`, `renderer_config`, `report`, `scene`, `testing` (with `testing::reference`, on Apple targets only `testing::metal`, and on Windows only `testing::d3d`), `vulkan`, and on Windows only `d3d` ([Direct3D 11 backend](#direct3d-11-backend)). The modules `shaders`, `pack` and `vulkan::select` are private (the embedded SPIR-V, the instance ring's bookkeeping, and the surface and device choices); [`architecture.md`](../architecture.md#the-vulkan-backends-private-helpers) describes them for readers of the internals. The module `metal`, compiled for Apple targets only, is private as well; only the test handle `testing::metal` reaches it ([Metal backend](#metal-backend)). `instances` adds methods to `Scene`; they are listed under [Scene to instances](#scene-to-instances). The crate warns on missing docs (`#![warn(missing_docs)]`).

## Contents

1. [Geometry and colour](#geometry-and-colour): `Rect`, `Size`, `Rgba`, `to_linear_premul`
2. [Scene](#scene): primitives, push calls, clips, layers, batches
3. [Instances](#instances): instance types, `instance_counts()` order
4. [Cost model](#cost-model): `Scene::cost`, `FrameCost`, `ClassCost`
5. [Frame report](#frame-report): `FrameReport`, the latest numbers about frames
6. [Reference renderer](#reference-renderer): `testing::reference`, a CPU render of a scene for tests and tools
7. [Backend interface](#backend-interface): `Backend`, `FramePacket`, `TextureUpload`, errors, warnings
8. [Vulkan backend](#vulkan-backend): `VulkanBackend`, its constructor `VulkanBackend::new`, the port `PlatformSurface` and `RegionOrigin`, warning kinds
9. [Metal backend](#metal-backend): the private, Apple-only module that draws off-screen for tests, and its public test handle `testing::metal`
10. [Direct3D 11 backend](#direct3d-11-backend): `D3dBackend` and `D3dDevice` (Windows only), the shaders' HLSL and bytecode, and the test handle `testing::d3d`
11. [What a host must provide](#what-a-host-must-provide)

## Geometry and colour

### `Rect`

```rust
#[derive(Clone, Copy, Debug, PartialEq)] pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
```

An axis-aligned rectangle in physical px. `x`, `y` is the top-left corner.

| Field | Type | Meaning |
| --- | --- | --- |
| `x` | `f32` | Left edge |
| `y` | `f32` | Top edge |
| `w` | `f32` | Width. A primitive with a negative width is drawn leftwards (the scene orders the edges); a clip with a negative width is empty. |
| `h` | `f32` | Height, same rule as `w` |

### `Size`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Size { pub w: u32, pub h: u32 }
```

A surface size in physical px (`w` wide, `h` high). Passed to `VulkanBackend::new` and `Backend::resize`.

### `Rgba`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub struct Rgba(pub u8, pub u8, pub u8, pub u8);
```

A straight (not premultiplied) sRGB colour, 8 bits per channel, in R, G, B, A order. Alpha 0 is transparent, 255 opaque. Every colour in the public API is an `Rgba`; conversion to the GPU form happens in this crate.

### `to_linear_premul`

```rust
pub fn to_linear_premul(c: Rgba) -> [f32; 4]
```

Converts a straight sRGB colour to linear RGB premultiplied by alpha, as `[r, g, b, a]` with each value in 0.0 to 1.0. It uses the exact sRGB transfer curve (linear below 0.04045, power 2.4 above); alpha is not curved. The instance iterators use it for every colour, and the swapchain is an sRGB format, so the hardware encodes the linear result back to sRGB.

| Input | Output |
| --- | --- |
| `Rgba(255, 255, 255, 255)` | `[1.0, 1.0, 1.0, 1.0]` |
| `Rgba(255, 0, 0, 0)` | `[0.0, 0.0, 0.0, 0.0]` |
| `Rgba(188, 188, 188, 255)` | about `[0.503, 0.503, 0.503, 1.0]` |
| `Rgba(255, 255, 255, 128)` | each channel `128.0 / 255.0` |

## Scene

```rust
#[derive(Default)] pub struct Scene { /* private */ }
```

The display list of one frame, in physical px. Create one with `Scene::default()`; there is no `new`. Its fields are private.

Rules:

- **Draw order.** Layers draw in order. Inside a layer every shadow draws first, then every quad, then every line, then every glyph, then every color glyph (the order of [`Kind`](#kind)).
- **Painter's order is kept.** A primitive that would draw under an earlier, overlapping primitive of a later kind in the current layer starts a new layer. Anything else joins the current layer, so a list of cards stays a few batches however long it is. The test is constant-time per push (only the union of each kind's extents is kept), so it may split a layer needlessly but never reorders overlapping primitives.
- **Clips** are axis-aligned rectangles with hard edges. Rounded clips are not supported: a rounded container clips its children to its bounding box.
- **Culling.** A primitive wholly outside the current clip, of zero size, or with a NaN edge is dropped on push and never uploaded.
- **The clear colour.** After `set_clear_color(color)`, a quad that cannot change a pixel is dropped on push too: filled with exactly `color`, pushed under no darken (`set_darken` above 0 keeps it), opaque, with no border that shows (width 0, or a transparent colour at a finite width), no NaN radius, and whose clipped extent meets nothing pushed since the last `clear` (one bounding box of every primitive accepted, of every kind and layer, a shadow by its blurred extent). A dropped quad starts no layer and covers nothing for later quads. The decision follows paint order, so a background drawn over earlier content is kept. A scene never told a colour drops nothing for it, and `clear` forgets it. Whoever draws the scene clears the surface to exactly that colour (`FramePacket::clear`); `framebind-core` tells the scene the same colour it returns as `FrameOutput::clear`.
- **No cap on count** except `u32::MAX` instances per kind (a push past it panics with "scene exceeds u32::MAX instances"). The backend's ring holds far fewer; see [`WARN_RING_OVERFLOW`](#warning-kinds).
- **Reuse.** `clear` keeps every allocation. The backend hands drawn scenes back through `VulkanBackend::take_spare_scene` so a steady frame allocates nothing.

### Primitive structs

`Quad`, `Shadow`, `Glyph` and `ColorGlyph` have no derives (not `Clone`, `Copy` or `Debug`); `Line` is `Clone, Copy, Debug, PartialEq`. Build them with all fields listed.

#### `Quad`

```rust
pub struct Quad {
    pub bounds: Rect,
    pub radii: [f32; 4],
    pub fill: Rgba,
    pub border_width: f32,
    pub border: Rgba,
}
```

A filled rounded rectangle with an optional border, antialiased.

| Field | Type | Meaning |
| --- | --- | --- |
| `bounds` | `Rect` | The outer edge, physical px |
| `radii` | `[f32; 4]` | Corner radii in px: top-left, top-right, bottom-right, bottom-left. The shader clamps each to half the shorter side. |
| `fill` | `Rgba` | Inside colour |
| `border_width` | `f32` | Border thickness in px, drawn inside `bounds`. 0 draws no border and no fringe. |
| `border` | `Rgba` | Border colour |

#### `Shadow`

```rust
pub struct Shadow {
    pub bounds: Rect,
    pub radius: f32,
    pub blur: f32,
    pub color: Rgba,
}
```

A Gaussian-blurred rounded rectangle (after Evan Wallace's fast rounded-rectangle shadows).

| Field | Type | Meaning |
| --- | --- | --- |
| `bounds` | `Rect` | The unblurred rectangle, px. The shader's quad reaches `shadow_spread(blur)` past it on every side; `Scene::push_shadow` stores a clip that stops the drawn area sooner where the colour's alpha makes the tail invisible. |
| `radius` | `f32` | One corner radius for all four corners, px; clamped to half the shorter side |
| `blur` | `f32` | Gaussian sigma in px. 0 draws a hard edge. |
| `color` | `Rgba` | Colour at full coverage |

To offset a shadow (a drop shadow), move `bounds`; there is no offset field.

The shadow shader (`shadow.wgsl` and its position, clamped and depth variants, and the reference renderer's replica) shades each pixel in one of two ways. A pixel farther than `radius + 3 * blur` from the rounded corners along an edge, in either direction, is on a straight edge: there the blurred rounded rectangle equals the blurred plain rectangle, up to the Gaussian's 0.3% beyond 3 sigma, and the shader gives the product of two exact blurs, one per axis (two `erf` evaluations of a pair each, no `exp`, no `sqrt`). A pixel in a corner zone keeps the older form: an exact blur along x and a four-sample integral of the Gaussian along y. The branch has no `discard`, so the clamped variants keep their fragment stage free of one. A shadow with a negative radius (a rectangle of negative size) always takes the four samples. The two forms differ by at most 1.07% of the coverage (about one level of 255 at an alpha of 90). The cost model counts a shadow's area as one class and does not tell the two forms apart.

#### `shadow_spread`

```rust
pub fn shadow_spread(blur: f32) -> f32
```

How far a shadow's blur reaches past its bounds: `3.0 * blur`, since the shader draws out to 3 sigma (beyond it the Gaussian is under 0.3%). Unit-free: px in, px out, or dp in, dp out for a caller culling in dp. A negative `blur` counts as 0.

#### `Glyph`

```rust
pub struct Glyph {
    pub bounds: Rect,
    pub uv: Rect,
    pub color: Rgba,
}
```

One glyph from the grey atlas, tinted with `color`.

| Field | Type | Meaning |
| --- | --- | --- |
| `bounds` | `Rect` | Where on screen, px |
| `uv` | `Rect` | Source rectangle in grey-atlas pixels (not normalised) |
| `color` | `Rgba` | Text colour; the atlas texel is coverage |

#### `ColorGlyph`

```rust
pub struct ColorGlyph {
    pub bounds: Rect,
    pub uv: Rect,
    pub opacity: u8,
}
```

A glyph drawn with its own colours (an emoji) from the color atlas. The text colour does not tint it; only its alpha applies, as `opacity`.

| Field | Type | Meaning |
| --- | --- | --- |
| `bounds` | `Rect` | Where on screen, px |
| `uv` | `Rect` | Source rectangle in color-atlas pixels |
| `opacity` | `u8` | 0 transparent, 255 opaque |

#### `Picture`

```rust
pub struct Picture {
    pub bounds: Rect,
    pub uv: Rect,
    pub radii: [f32; 4],
    pub opacity: u8,
    pub texture: TextureSlot,
    pub generation: u32,
    pub opaque: bool,
    pub secret: bool,
}
```

A picture: the texels of `uv` in the picture slot `texture` (see [`TextureSlot`](#textureslot)), drawn across `bounds` with rounded corners and faded by `opacity`. It is in `scene/picture.rs`, exported as `scene::Picture`. The Vulkan backend draws them, from a texture of its own for each slot ([Pictures on Vulkan](#pictures-on-vulkan)); the Metal backend does too ([Pictures on Metal](#pictures-on-metal)). The reference renderer draws them as well, from the picture slots of its `ReferenceAtlases`, in the colour form the [reference](#reference-renderer) states.

| Field | Type | Meaning |
| --- | --- | --- |
| `bounds` | `Rect` | Where on screen, px |
| `uv` | `Rect` | Source rectangle in the slot's texels: the fit's crop |
| `radii` | `[f32; 4]` | Corner radii, top-left, top-right, bottom-right, bottom-left, px |
| `opacity` | `u8` | 0 transparent, 255 opaque |
| `texture` | `TextureSlot` | The slot the pixels live in |
| `generation` | `u32` | How many times the slot's pixels have been uploaded: a new value tells partial redraw the picture changed though nothing else of it did |
| `opaque` | `bool` | The slot's picture has no alpha: every texel is opaque |
| `secret` | `bool` | The picture is a secret: a glass surface that would show it is drawn as its fallback, also where `Glass::fallback_only` does not say so. It changes no pixel of the picture itself. `framebind-core` sets it for a picture the app marked with `BuildCx::mark_secret`, itself, a box it lies in or its canvas |

#### `Glass`

```rust
pub struct Glass {
    pub bounds: Rect,
    pub radii: [f32; 4],
    pub fallback: Rgba,
    pub border_width: f32,
    pub border: Rgba,
    pub blur_px: f32,
    pub sharp_px: f32,
    pub tone: [f32; 4],
    pub mix: [f32; 2],
    pub lens: GlassLens,
    pub rim: GlassRim,
    pub fallback_only: bool,
    pub opacity: f32,
}
```

A glass surface, the model fitted to Apple's glass: what was drawn before it under `bounds`, read through the lens (`lens`: the rim shows what lies further in, mirrored), blurred, mixed with the sharp read, toned by a curve on its luma, with the rim of light and the border on top. The model works on sRGB-encoded values. It is in `scene/glass.rs`, exported as `scene::Glass` with `GlassLens` (`band_px`, B, `curve_px`, L, and `blur_share`) and `GlassRim` (`line` and `glow`, each a level and what a dark backdrop adds, in steps of 1/255; `line_px`, `glow_px`, `side_power`, `floor`). Both renderers draw it as glass in a build with the `glass` feature ([on Metal](#the-glass-pass-on-metal), [on Vulkan](#the-glass-pass-on-vulkan)), and `testing::reference::render_glass` does. A build without the feature, `testing::reference::render`, and a renderer with a surface that is `fallback_only` or past one of the pass's bounds draw it as a quad of its `fallback` fill and its border, over its bounds and radii, under its clip and darken, in its place in the draw order. The packer writes that quad into the ring's glass array for every surface, whole under the opaque path too, and the cost model counts it as a quad and prices the pass apart, in `FrameCost::glass` ([Cost model](#cost-model)).

| Field | Type | Meaning |
| --- | --- | --- |
| `bounds` | `Rect` | Where on screen, px |
| `radii` | `[f32; 4]` | Corner radii, top-left, top-right, bottom-right, bottom-left, px |
| `fallback` | `Rgba` | The opaque fill drawn in place of the glass where the pass does not run |
| `border_width`, `border` | `f32`, `Rgba` | The border's width in from the edge (0 draws none) and colour |
| `blur_px` | `f32` | The sigma of the blurred read, px: a place on the blur ladder ([below](#the-glass-pass-on-metal)), whose widest rung stands for 170.33 px |
| `sharp_px` | `f32` | The sigma of the sharp read, px, read from the same ladder: up to 2 px it is the half-size backdrop as it is, and there is no sharper read |
| `tone` | `[f32; 4]` | The tone curve on the mixed backdrop's encoded colour C and its Rec. 709 luma Y: `q0 + q1 Y + q2 Y^2 + s (C - Y)`; the scene's darken multiplies q0 |
| `mix` | `[f32; 2]` | a_dark and a_light: how much of the sharp read shows where it is darker or lighter than the blur, on encoded values |
| `lens` | `GlassLens` | The lens: the sample moves `band_px * (1 - d / curve_px)^2` px inward, `d` px in from the edge, so the rim shows a mirrored copy of what lies further in; the shader holds the bend to the middle of the surface. The band is at most half the shorter side, and 0 where the curve is 0. `blur_share` (0.0 to 1.0) is the part of that move the blurred read makes; the sharp one makes all of it |
| `rim` | `GlassRim` | The rim: `side * ((line[0] + line[1] dark) e^(-d / line_px) + (glow[0] + glow[1] dark) e^(-d / glow_px)) / 255` added to the toned colour, `d` px in, where `dark` is 1 less the toned colour's mean (held to 0..1) and `side` is `floor + (1 - floor) |n_y|^side_power` of the normal's vertical part; the scene's darken multiplies it. A term of width 0 has levels of 0 |
| `fallback_only` | `bool` | Draw the fallback fill only, with no backdrop |
| `opacity` | `f32` | How much of the finished glass is drawn over what lies under it, 0.0 to 1.0: the blur, the tone and the light fade as one and the sharp content shows through by the rest. The fallback fades by it too; 0 draws nothing |

The limits, all in `scene/glass.rs`: `MAX_GLASS_BLUR_PX` (256, for both reads' sigmas), `MAX_GLASS_BAND_PX` (256, for the lens's band and curve, the rim's line and glow widths, and the border's width) and `MAX_GLASS_TONE` (4: q0, q1 and q2 within -4 to 4, s within 0 to 4); each rim level lies within 0 to 255, the side power within 0 to 16, and the mix, the floor and `blur_share` within 0 to 1. `Scene::push_glass` ([Push calls](#push-calls)) clamps to them.

#### `Line`

```rust
#[derive(Clone, Copy, Debug, PartialEq)] pub struct Line {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub width: f32,
    pub color: Rgba,
}
```

A straight segment with round caps, in physical px. The shader draws every pixel within `width / 2` of the segment (a capsule), antialiased over 1 px. A zero-length line is a dot of diameter `width`. A line thinner than 1 px is drawn 1 px wide and proportionally fainter (colour scaled by `width`), so it does not shimmer as it moves across pixel centres.

| Field | Type | Meaning |
| --- | --- | --- |
| `from` | `[f32; 2]` | Start point `[x, y]` |
| `to` | `[f32; 2]` | End point `[x, y]` |
| `width` | `f32` | Stroke width in px; clamped to `MAX_LINE_WIDTH_PX` |
| `color` | `Rgba` | Stroke colour |

#### `MAX_LINE_WIDTH_PX`

```rust
pub const MAX_LINE_WIDTH_PX: f32 = 4096.0;
```

The widest line `Scene::push_line` draws, in physical px; wider ones are narrowed to it.

#### `NO_CLIP`

```rust
pub const NO_CLIP: Rect = Rect { x: -1e9, y: -1e9, w: 2e9, h: 2e9 };
```

The clip when none is pushed. It is far larger than any surface, so the shaders need no separate "unclipped" case. `Scene::clip` returns it when the clip stack is empty.

### Push calls

| Method | Signature | Behaviour |
| --- | --- | --- |
| `Scene::push_quad` | `pub fn push_quad(&mut self, q: Quad)` | Adds a quad under the current clip. Dropped if its bounds are empty, NaN or outside the clip, if a radius or its border width is NaN, or, while the darken is 0, if it is in the clear colour over nothing (see Rules). |
| `Scene::set_clear_color` | `pub fn set_clear_color(&mut self, color: Rgba)` | Tells the scene the colour the surface is cleared to, for the quads pushed after it (see Rules). `clear` forgets it. |
| `Scene::set_darken` | `pub fn set_darken(&mut self, darken: f32)` | Darkens every primitive pushed after it as a layer of black of alpha `darken` would, until the next call or `clear`: the instance conversion multiplies the premultiplied linear red, green and blue by `1 - darken`. The value is taken in steps of 1/255 (`round(darken * 255)`); NaN and values below 0 are 0, values above 1 are 1. The alpha is left as it is, and a colour glyph carries the factor to its shader (`ColorGlyphInstance::color_factor`, see Instances). A scene that is never told darkens nothing, and neither does 0. Each primitive keeps the value it was pushed under. A quad in the clear colour is kept while it is above 0 (see Rules). It equals a black quad over the primitives where each pixel is painted by them from an opaque base; at a translucent edge or shadow the two differ by up to one level for each translucent layer on the pixel. Its twin in `framebind-core` is `Visual::darken`, which the paint walk sets per element. |
| `Scene::push_shadow` | `pub fn push_shadow(&mut self, s: Shadow)` | Adds a shadow. Culling and layer placement use `bounds` grown by the shadow's reach: `shadow_spread(blur)` (3 sigma), or less where the colour's alpha times the Gaussian's tail (the shader's `erf`) falls under 1/512, about 2.34 sigma for an alpha of 0.2 and 2.74 for 0.6, plus 1 px. The clip the shadow is stored with is cut to that reach, so the pixels past it are not shaded; a pixel there changes by under half a level whatever the backdrop is. A negative blur draws a hard edge, as 0 does; a NaN blur or radius is dropped. |
| `Scene::push_picture` | `pub fn push_picture(&mut self, p: Picture)` | Adds a picture under the current clip, after the quads of its layer, so a card's background draws under its cover picture. Dropped when a value of its bounds, `uv` or radii is not finite, when `uv` has a width or height of 0 or less, when its slot is at or past `MAX_PICTURE_TEXTURES`, or when it is empty or outside the clip. |
| `Scene::push_glass` | `pub fn push_glass(&mut self, g: Glass)` | Adds a glass surface under the current clip, after the shadows of its layer and before its other kinds, so its own shadow, pushed before it, draws under it, and its content, pushed after it, over it. It starts a new layer unless the current layer holds only shadows and glass, and is placed by its reach: what is left of it inside the clip, with what those pixels read through the lens further inside the bounds, grown by its blur's reach (the half-size texel's footprint, the blur's taps and the composite's read), so a shadow pushed later inside that reach starts a new layer; the shadows of its own layer draw under it and are not in its backdrop. When it starts a new layer, that layer takes the shadows pushed since the last primitive of another kind (its own, as a rule: an outline and a shadow), or else the current layer's last one, as long as nothing of a later kind in the current layer meets them (a shadow that starts a layer takes the shadows pushed right before it in the same way), so they too draw under the glass and out of its backdrop; they overlap nothing they move past, so no pixel changes. A fallback-only surface reaches its bounds. Dropped when a value of its bounds or radii is not finite, when any of its numbers is NaN, when its opacity is 0 or less, or when it is empty or outside the clip. A negative blur, lens or width is 0; the blur is at most `MAX_GLASS_BLUR_PX`, each width at most `MAX_GLASS_BAND_PX`, the tone within `MAX_GLASS_TONE`, each rim level within `0..=255`, the side power within `0..=16`, each mix, floor and opacity within `0..=1`. |
| `Glass::is_drawable` | `pub fn is_drawable(&self) -> bool` | Whether `push_glass` keeps the surface where the clip shows it: finite bounds and radii, no NaN in any number, an opacity above 0. `framebind-core` asks it before it pushes the shadow and the outline of a surface, which would be seen whole with no surface over them. |
| `Scene::glass_reach` | `pub fn glass_reach(&self, g: &Glass) -> Option<Rect>` | The rectangle, in px, whose content can show through `g` if it were pushed now: its part inside the current clip, with what that part reads through the lens further inside the bounds (some of it can lie outside the clip), grown by the reach of its two reads (two and a half sigmas of the wider one at most; a read its `mix` shows nowhere counts nothing), from the same checked values and visible part as `push_glass`. `fallback_only` is not read. `None` when `push_glass` would drop `g`. `framebind-core` asks it before it decides `fallback_only` for a surface over a secret. |
| `Scene::push_line` | `pub fn push_line(&mut self, l: Line)` | See below. |
| `Scene::push_glyph` | `pub fn push_glyph(&mut self, g: Glyph)` | Adds a grey glyph. |
| `Scene::push_color_glyph` | `pub fn push_color_glyph(&mut self, g: ColorGlyph)` | Adds a color glyph. Color glyphs keep painter's order with grey glyphs too: a grey glyph pushed over an earlier color glyph of the layer starts a new layer. |

#### `Scene::push_line`

```rust
pub fn push_line(&mut self, l: Line)
```

Rules, from the code:

- **Dropped** when an endpoint or the width is not finite, the width is 0 or less, or the colour's alpha is 0.
- The width is clamped to `MAX_LINE_WIDTH_PX` (4,096 px).
- The segment is **cut** to the current clip, and to ±65,536 px on both axes, each grown by the drawn half-width plus a 1 px feather pad. Every pixel inside the clip is covered exactly as by the whole segment. An endpoint inside that box is kept bit for bit, round cap and all; a segment wholly outside it is dropped. This keeps endpoints near the screen, where an `f32` is precise, however long the line is; the cut point is within about 0.004 px of the true line.
- Lines draw over quads and pictures and under text in the same layer.

Example, adapted from the `framebind-core` canvas painter (`crates/framebind-core/src/canvas/mod.rs`), which converts dp to px before pushing:

```rust
use framebind_render::color::Rgba;
use framebind_render::scene::{Line, Scene};

let mut scene = Scene::default();
scene.push_line(Line {
    from: [10.0, 20.0],
    to: [200.0, 20.0],
    width: 2.0,
    color: Rgba(0, 0, 0, 255),
});
```

### Clips

| Method | Signature | Behaviour |
| --- | --- | --- |
| `Scene::push_clip` | `pub fn push_clip(&mut self, rect: Rect)` | Clips everything pushed until the matching `pop_clip` to `rect` (px), intersected with the current clip. Disjoint rectangles give an empty clip, so everything pushed under it is dropped. |
| `Scene::pop_clip` | `pub fn pop_clip(&mut self)` | Restores the clip from before the last `push_clip`. A no-op when no clip is pushed. |
| `Scene::clip` | `pub fn clip(&self) -> Rect` | The clip the next primitive gets: `NO_CLIP` when none is pushed. |

Each instance carries its clip rectangle; the fragment shaders discard pixels outside it.

### Layers, state and batches

| Method | Signature | Behaviour |
| --- | --- | --- |
| `Scene::new_layer` | `pub fn new_layer(&mut self)` | Starts a new layer that draws above everything pushed so far. Push calls start layers by themselves when painter's order needs it; call this only to force one. |
| `Scene::clear` | `pub fn clear(&mut self)` | Empties the scene for the next frame (primitives, layers, clip stack), keeping every allocation. |
| `Scene::wipe` | `pub fn wipe(&mut self)` | Overwrites every list (each kind's primitives, the layers, the clips) with zeroed entries up to its capacity, so slots of earlier frames past its length are overwritten too, then empties it as `clear` does. Allocates nothing; the zeros are followed by `zeroize::optimization_barrier`, so they stay even when the scene is dropped right after. Afterwards the scene is a new one with its memory: no clip, no layer, no clear colour, no darken, nothing counted as painted. For a scene that showed what the app wants gone (the screen it left, the one before a lock). Each entry's darken byte is overwritten with the rest. Padding bytes inside an entry (the bytes after the darken byte, and three more in each colour glyph) are not promised to be overwritten. |
| `Scene::mark` | `pub fn mark(&self) -> SceneMark` | Notes where the scene stands: how many primitives and layers it has and what they cover. A `SceneMark` is `Copy` and holds no primitive. Allocates nothing. |
| `Scene::rewind` | `pub fn rewind(&mut self, mark: SceneMark)` | Takes back every primitive pushed and every layer started since `mark`, which the same scene gave since its last `clear`; what is pushed next is placed as if they had never been. The clip, the darken and the clear colour stay. Allocates nothing; the bytes taken back stay in the lists' room until `wipe`, as after `clear`. A mark that is not of what the scene holds (another scene's, one from before the last `clear`, or one made after a mark that was gone back to) takes nothing back, and panics in a debug build. The text painter leaves out a line that waits for its glyphs with it. |
| `Scene::is_empty` | `pub fn is_empty(&self) -> bool` | True when no primitive of any kind is held. |
| `Scene::batches` | `pub fn batches(&self) -> Vec<Batch>` | The scene's batches in draw order, in a new `Vec`. For tests and tools. |
| `Scene::batches_into` | `pub fn batches_into(&self, out: &mut Vec<Batch>)` | The same, written into `out` (emptied first). The renderer passes the same `Vec` every frame, so a steady frame allocates nothing for its batches. |

Empty runs produce no batch: a scene with nothing in it has no batches.

#### `Batch`

```rust
#[derive(Clone, Debug, PartialEq, Eq)] pub struct Batch { pub kind: Kind, pub range: Range<u32> }
```

A contiguous run of instances of one kind.

| Field | Type | Meaning |
| --- | --- | --- |
| `kind` | `Kind` | Which pipeline draws it |
| `range` | `std::ops::Range<u32>` | Indices into the matching vector of `testing::InstanceData` (or the matching instance iterator), in push order |

#### `Kind`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)] #[non_exhaustive] pub enum Kind { Shadow, Glass, Quad, Picture, Line, Glyph, ColorGlyph }
```

The primitive kinds, in the order a layer draws them. Glass draws right after shadows: a glass surface is a background its content sits on, and its own shadow draws under it. Pictures draw over quads (a card's cover over its background), lines over pictures (a chart over its card) and under text. Color glyphs draw in the text slot right after grey glyphs; they are a kind of their own because they use another pipeline. `Ord` follows this order. `#[non_exhaustive]`: a `match` on it outside `framebind-render` needs a wildcard arm.

| Variant | Primitive | Drawn |
| --- | --- | --- |
| `Kind::Shadow` | `Shadow` | First in a layer |
| `Kind::Glass` | `Glass` | Second |
| `Kind::Quad` | `Quad` | Third |
| `Kind::Picture` | `Picture` | Fourth |
| `Kind::Line` | `Line` | Fifth |
| `Kind::Glyph` | `Glyph` | Sixth |
| `Kind::ColorGlyph` | `ColorGlyph` | Last |

```rust
pub const fn index(self) -> usize
```

The position of the kind's entry in the arrays `Scene::instance_counts` and `Scene::instance_capacities` return, in `Kind`'s order, from 0 for `Kind::Shadow` to 6 for `Kind::ColorGlyph`. A new kind can move the kinds after it, so index the counts with `counts[Kind::Glyph.index()]`, not with a number.

#### `INSTANCE_KINDS`

```rust
pub const INSTANCE_KINDS: usize = 7;
```

The number of primitive kinds the scene batches: one per `Kind`, so one instance array each. It is the length of the arrays [`Scene::instance_counts` and `Scene::instance_capacities`](#scene-to-instances) return, whose entries follow `Kind`'s order: shadows, glass, quads, pictures, lines, glyphs, colour glyphs.

Example of layering, from the crate's tests: two quads, an explicit layer, a shadow and a quad give three batches, and the second layer's shadow draws over the first layer's quads.

```rust
let mut s = Scene::default();
s.push_quad(quad());
s.push_quad(quad());
s.new_layer();
s.push_shadow(shadow());
s.push_quad(quad());
assert_eq!(s.batches(), [
    Batch { kind: Kind::Quad, range: 0..2 },
    Batch { kind: Kind::Shadow, range: 0..1 },
    Batch { kind: Kind::Quad, range: 2..3 },
]);
```

## Instances

The `instances` module holds the GPU form of each primitive. Each struct is `#[repr(C)]`, `bytemuck::Pod` and `Zeroable`, `Clone`, `Copy`, `Debug`. Field order is the shader's `@location` order, except in the colour glyph's depth variant: its paint-order number (byte 52) is location 5, after the darken factor (byte 56) at location 4. All positions are physical px; every `clip` is `[x, y, w, h]` in px; every colour is linear premultiplied (see `to_linear_premul`), its red, green and blue multiplied by `1 - darken` when the scene was told a darken (`Scene::set_darken`; the alpha is not). A colour glyph has no colour of its own to multiply, so its instance carries the factor in four crate-private bytes at offset 56, 1.0 when nothing is darkened, and its shaders multiply by it. Four of them also hold a private padding field that rounds the stride to a multiple of 16 bytes; it is always zero. Outside this crate an instance cannot be built by literal: read them from `Scene`'s `*_instances` methods.

#### `QuadInstance` (96 bytes)

| Field | Type | From `Quad` |
| --- | --- | --- |
| `bounds` | `[f32; 4]` | `bounds` as `[x, y, w, h]` |
| `radii` | `[f32; 4]` | `radii` |
| `fill` | `[f32; 4]` | `fill`, linear premultiplied, darkened |
| `border` | `[f32; 4]` | `border`, linear premultiplied, darkened |
| `clip` | `[f32; 4]` | The clip it was pushed under |
| `border_width` | `f32` | `border_width` |

#### `ShadowInstance` (64 bytes)

| Field | Type | From `Shadow` |
| --- | --- | --- |
| `bounds` | `[f32; 4]` | `bounds` |
| `color` | `[f32; 4]` | `color`, linear premultiplied, darkened |
| `clip` | `[f32; 4]` | Clip |
| `radius` | `f32` | `radius` |
| `blur` | `f32` | `blur` (sigma, px) |

#### `LineInstance` (64 bytes)

The segment from `points.xy` to `points.zw`, drawn as a capsule of radius `half_width`.

| Field | Type | From `Line` |
| --- | --- | --- |
| `points` | `[f32; 4]` | `[from.x, from.y, to.x, to.y]` after cutting to the clip |
| `color` | `[f32; 4]` | `color`, linear premultiplied, darkened, scaled by `width` when `width < 1` |
| `clip` | `[f32; 4]` | Clip |
| `half_width` | `f32` | `max(width, 1.0) / 2` |

#### `GlyphInstance` (64 bytes)

| Field | Type | From `Glyph` |
| --- | --- | --- |
| `bounds` | `[f32; 4]` | `bounds` |
| `uv` | `[f32; 4]` | `uv` in grey-atlas px |
| `color` | `[f32; 4]` | `color`, linear premultiplied, darkened |
| `clip` | `[f32; 4]` | Clip |

The `Debug` output of this struct and of `ColorGlyphInstance` leaves out `bounds` and `uv`: a glyph's size and its place in the atlas can tell which letter was drawn. A test that compares glyphs compares the fields.

#### `ColorGlyphInstance` (64 bytes)

| Field | Type | From `ColorGlyph` |
| --- | --- | --- |
| `bounds` | `[f32; 4]` | `bounds` |
| `uv` | `[f32; 4]` | `uv` in color-atlas px |
| `clip` | `[f32; 4]` | Clip |
| `opacity` | `f32` | `opacity / 255`, 0.0 to 1.0 |

Two crate-private fields follow `opacity` and have no public name: the paint-order number (byte 52, 0 in the scene's instances; the packer stamps it on the opaque path's frames) and `color_factor` (byte 56), the factor `1 - darken` of the scene's darken at the push, in steps of 1/255 and 1.0 when nothing is darkened. A colour glyph has no colour of its own to multiply, so its shaders (`color_glyph`, `color_glyph_position`, `color_glyph_clamped`, `color_glyph_depth`) multiply the atlas colour's red, green and blue, after the sRGB decode, by `color_factor` and leave the alpha: `vec4(texel.rgb * texel.a * color_factor, texel.a) * opacity`. Its vertex attributes are `bounds`, `uv`, `clip`, `opacity` and `color_factor` (locations 0 to 4); the depth variant adds `sequence` as location 5. Since `color_factor` has no public name, a backend outside this crate that draws `Scene::color_glyph_instances()` cannot read it, and would draw a darkened page's colour glyphs undarkened: this crate's Vulkan backend and reference renderer are the only readers.

#### `PictureInstance` (80 bytes)

| Field | Type | From `Picture` |
| --- | --- | --- |
| `bounds` | `[f32; 4]` | `bounds` |
| `uv` | `[f32; 4]` | `uv` in the slot's texels |
| `radii` | `[f32; 4]` | `radii` |
| `clip` | `[f32; 4]` | Clip |
| `opacity` | `f32` | `opacity / 255`, 0.0 to 1.0 |

Three crate-private fields follow `opacity`: the paint-order number (byte 68), `color_factor` (byte 72), the darken factor as in `ColorGlyphInstance`, and `generation` (byte 76, the last word), the picture's `generation`. The picture shaders (`picture.wgsl`, `picture_position.wgsl`, `picture_clamped.wgsl` and pass B's `picture_depth.wgsl`, each in form U and in form S) read it, and the Vulkan backend draws them (Metal draws `picture_position.wgsl` in form U alone); the picture's layout names `bounds`, `uv`, `radii`, `clip`, `opacity` and `color_factor` as its attributes (locations 0 to 5), and no attribute reads the number or the generation.

#### `GlassInstance` (208 bytes)

| Field | Type | Byte | From `Glass` |
| --- | --- | --- | --- |
| `bounds` | `[f32; 4]` | 0 | `bounds` |
| `radii` | `[f32; 4]` | 16 | `radii` |
| `border` | `[f32; 4]` | 32 | The border colour, linear premultiplied and darkened |
| `clip` | `[f32; 4]` | 48 | Clip |
| `tone` | `[f32; 4]` | 64 | `tone`: q0, q1, q2, s; not darkened (the darken factor multiplies q0 in the shader) |
| `lens_rim` | `[f32; 4]` | 80 | B and L after the clamps, then `rim.line_px` and `rim.glow_px` |
| `rim_c` | `[f32; 4]` | 96 | `rim.line[0]`, `rim.glow[0]`, `rim.line[1]`, `rim.glow[1]`: c_line, c_glow, c_line_dark, c_glow_dark |
| `rim_mix` | `[f32; 4]` | 112 | `rim.side_power`, `rim.floor`, then `mix`: a_dark, a_light |
| `border_width` | `f32` | 144 | The same |
| `opacity` | `f32` | 156 | `opacity`: the shader multiplies the finished premultiplied colour and its coverage by it. The instance's colours do not hold it |
| `fallback` | `[f32; 4]` | 172 | The fallback fill, linear premultiplied and darkened; no shader reads it |

Crate-private fields: the place of the surface's backdrop in the backdrop target (byte 128), the darken factor the tone's q0 and the rim are multiplied by (byte 148), the half-size texel of the surface at the place's corner (byte 152, x in the low 16 bits), the sharp and the blurred read's places on the blur ladder (bytes 160 and 164), the part of the lens's bend the blurred read takes (byte 168), the paint-order number (byte 188), the flags (byte 192; bit 0 for a fallback-only surface) and 12 bytes of padding at the end. The glass plan writes the place and its texel of a surface it gives a backdrop; they are 0 in every other. The glass layout has 16 attributes (locations 0 to 15, the 16 every Vulkan device takes): nine vectors, the border's width, the darken factor, the corner, the opacity, the two places on the ladder and the bend's part; no attribute reads the fallback, the number or the flags. Metal's glass pipeline reads it, from an array of its own in the ring. A surface drawn as its fallback quad reads none of it; that quad is also what partial redraw hashes for it, so there a change of the tone, the blur or the lens alone is no damage.

#### `testing::InstanceData`

```rust
pub struct InstanceData {
    pub shadows: Vec<ShadowInstance>,
    pub glass: Vec<GlassInstance>,
    pub quads: Vec<QuadInstance>,
    pub pictures: Vec<PictureInstance>,
    pub lines: Vec<LineInstance>,
    pub glyphs: Vec<GlyphInstance>,
    pub color_glyphs: Vec<ColorGlyphInstance>,
}
```

Every instance array of a scene, collected; colours linear premultiplied. Returned by `testing::instances`, in the module `framebind_render::testing` (a test reads a scene there; no non-test code calls it, rule 93 of `AGENTS.md`, [D-API-18](../decisions.md#d-api-18)). A `Batch::range` indexes the vector of its kind.

```rust
pub fn instances(scene: &Scene) -> InstanceData
```

`testing::instances` collects the seven instance arrays of `scene`, one `Vec` each; it allocates. `framebind_core::testing` re-exports it and `InstanceData`, so a crate above core needs no dependency on `framebind-render` to read a scene.

| Field | Type |
| --- | --- |
| `shadows` | `Vec<ShadowInstance>` |
| `glass` | `Vec<GlassInstance>` |
| `quads` | `Vec<QuadInstance>` |
| `pictures` | `Vec<PictureInstance>` |
| `lines` | `Vec<LineInstance>` |
| `glyphs` | `Vec<GlyphInstance>` |
| `color_glyphs` | `Vec<ColorGlyphInstance>` |

### Scene to instances

These `Scene` methods live in `instances/mod.rs`. The iterators convert one primitive at a time, so the renderer writes each instance straight into GPU memory without building arrays first.

| Method | Signature | Behaviour |
| --- | --- | --- |
| `Scene::instance_counts` | `pub fn instance_counts(&self) -> [usize; INSTANCE_KINDS]` | How many instances of each array the scene holds, in **ring order: shadows, glass, quads, pictures, lines, glyphs, color glyphs**. |
| `Scene::instance_capacities` | `pub fn instance_capacities(&self) -> [usize; INSTANCE_KINDS]` | How many of each the scene has room for without allocating, same order. A cleared scene keeps it. |
| `Scene::shadow_instances` | `pub fn shadow_instances(&self) -> impl ExactSizeIterator<Item = ShadowInstance> + '_` | Shadows in push order |
| `Scene::glass_instances` | `pub fn glass_instances(&self) -> impl ExactSizeIterator<Item = GlassInstance> + '_` | Glass surfaces in push order |
| `Scene::quad_instances` | `pub fn quad_instances(&self) -> impl ExactSizeIterator<Item = QuadInstance> + '_` | Quads in push order |
| `Scene::picture_instances` | `pub fn picture_instances(&self) -> impl ExactSizeIterator<Item = PictureInstance> + '_` | Pictures in push order |
| `Scene::line_instances` | `pub fn line_instances(&self) -> impl ExactSizeIterator<Item = LineInstance> + '_` | Lines in push order; thinner than 1 px come out 1 px wide and fainter |
| `Scene::glyph_instances` | `pub fn glyph_instances(&self) -> impl ExactSizeIterator<Item = GlyphInstance> + '_` | Grey glyphs in push order |
| `Scene::color_glyph_instances` | `pub fn color_glyph_instances(&self) -> impl ExactSizeIterator<Item = ColorGlyphInstance> + '_` | Color glyphs in push order |

The order of `instance_counts()` (`[shadows, glass, quads, pictures, lines, glyphs, color glyphs]`) is the same as `Kind`'s draw order and the order the Vulkan backend packs the arrays into its instance ring (where the glass array holds each surface's fallback quad). Index it with `Kind::index`:

```rust
assert_eq!(scene.instance_counts()[Kind::Quad.index()], 1); // one quad
```

## Cost model

The `cost` module reads what a scene costs the GPU as area per shader class. `Scene::cost` is the arithmetic of the gallery's List-frame meter, for every kind of primitive; the meter reads it.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `Scene::cost` | `pub fn cost(&self, surface: Size) -> FrameCost` | Walks the scene in batch order and returns its cost on a surface of `surface` physical pixels with every renderer stage off. It allocates nothing, so a host can read it every frame. |
| `Scene::cost_for` | `pub fn cost_for(&self, surface: Size, config: &RendererConfig) -> FrameCost` | The cost of the scene as the renderer draws it under `config`. With `RendererStage::ClampedClip` on and `RendererStage::PositionCoordinates` on too (both are on by default; the backend ignores stage 1 without 0b), see [Cost under stage 1](#cost-under-stage-1). With either stage off it is `Scene::cost`. With `RendererStage::OpaquePath` on as well (it is by default, so a new config is priced as stage 2 with depth, and a config with stage 2 opted out as stage 1), see [Cost under stage 2](#cost-under-stage-2). It allocates nothing, but under stage 2 its hidden-area search takes time for each pair of a primitive and a later quad whose bounds meet, so it is for tests and tools and not for every frame of a host. |
| `FrameCost::overdraw` | `pub fn overdraw(&self) -> f64` | The area every class shades, summed, over `surface_px`: 1.0 is each pixel shaded once on average. The clear and the area outside clips are not counted. 0.0 for an empty scene and for a surface with no area. |
| `FrameCost::new`, `ClassCost::new` | `pub const fn new() -> Self`, `pub const fn new(instances: usize, area_px: f64) -> Self` | An empty cost, and one class. Both structs are `#[non_exhaustive]`, so a value outside the crate is made with these (or `Default`) and its public fields are set. |

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq)] #[non_exhaustive]
pub struct ClassCost { pub instances: usize, pub area_px: f64 }
```

`FrameCost` is `Clone`, `Copy`, `Debug`, `Default`, `PartialEq` and `#[non_exhaustive]`, and `framebind_core` re-exports it and `ClassCost`. Areas are square physical pixels. Every instance the frame draws is in exactly one of eight shaded classes:

| Field | Class | Counts |
| --- | --- | --- |
| `opaque_flat` | Opaque interiors drawn without blending | Under stage 2, each interior's whole pixels; 0 from `Scene::cost` and with the stage off |
| `blended_plain` | Quads with no radius and no visible border, opaque or not | The quad's rectangle inside its clip and the surface |
| `rounded` | Quads with a radius, or a border of non-zero width and non-transparent colour | The same |
| `shadow` | Shadows | The blurred extent (`shadow_spread`) inside the clip and the surface; the clip of a faint shadow ends at its reach (`Scene::push_shadow`) |
| `glyph`, `color_glyph` | Grey and colour glyphs | The whole glyph rectangle, not the covered texels |
| `line` | Lines | The shader's rotated rectangle (half width plus the feather pad, along the segment), clipped exactly |
| `picture` | Pictures | The picture's rectangle inside its clip and the surface. No calibration scene measures it: the gallery's model prices it with the rounded quad's weight |

The other fields: `outside_clip` (rasterised on the surface but outside the instance's clip, so discarded; its `instances` are those with any such area), `hidden` (the area of fragments that a later interior covers and the depth test rejects before they are shaded; stage 2 with depth only; see [Cost under stage 2](#cost-under-stage-2); it is in no shaded class and not in `overdraw`), `surface_px`, `instances`, `instance_bytes` (the bytes of instance data the frame writes: `pack_instances`' without stage 2, the cut frame's with it), `batches`, `draws` (one per batch; one more for each change of slot among the pictures of a batch; under stage 1 one more for each change of route among the lines of a batch; under stage 2 the quads are drawn by run, see [Cost under stage 2](#cost-under-stage-2)) and `clip_runs` (runs of instances under one clip in a batch; a run ends where the clip, intersected with the surface, changes, and every batch starts one).

`glass` (`GlassCost`, `#[non_exhaustive]`, made with `GlassCost::new()`) is the glass pass's model for the scene's glass surfaces, outside every count above, which hold each surface as the fallback quad, as a backend that does not run the pass draws it (a report of a renderer that runs it counts a surface it drew as glass as one instance of no class): `surfaces` (the glass surfaces but the fallback-only ones; in such a report, those drawn as glass), `backdrop_instances` (the instances drawn before each surface's layer whose extent inside their clip meets its reach, an earlier glass surface counted as its fallback and a picture whether or not its texture is there, summed), `backdrop_area_px` (each reach on the surface at half size, a quarter of its area; the backdrop's draws cover four times as much, at the surface's size), `blur_area_px` (the area each pass of each blur writes, each level a quarter of the one above it: down to the level of the highest rung the surface reads, and up to each rung it reads), `composite_area_px` (each surface's bounds inside its clip and the surface) and `reused` (the surfaces whose backdrop was the last frame's and was not blurred again, from such a report; 0 from `Scene::cost`, which sees one scene).

The limits are the meter's. Areas are continuous, not counts of the fragments the rasteriser makes. Helper lanes (the 2 by 2 quads a GPU shades at edges), edge rasterisation and the GPU's own culling are not modelled. A primitive counts where it is rasterised and shaded, whatever it writes there: a quad of negative size counts its area drawn leftwards or upwards, though its shader writes zero alpha there. A NaN edge counts nothing; an infinite size counts its clip. The classes have no weights in the API: weights are calibrated on a phone and stay in the lab ([D-PERF-08](../decisions.md#d-perf-08)).

### Cost under stage 1

Under the clamped pipelines (`RendererStage::ClampedClip`, which needs `PositionCoordinates`) `Scene::cost_for` changes three things and nothing else; instances, bytes, batches and clip runs are the same under every config:

- A quad, shadow, glyph or colour glyph is cut to its clip snapped to whole pixels (the pixels the clip test keeps) before it is rasterised. It counts its area inside the snapped clip, in its class, and none of it is `outside_clip`. The snapped clip can hold up to half a pixel more than the clip's own area on each edge, so a class's area can be larger than under `Scene::cost` while the total rasterised (the classes plus `outside_clip`) is not.
- A line whose rotated quad lies inside its snapped clip draws with the clamped line shader and no clip test: it counts its whole quad on the surface and has no `outside_clip` area. A line that crosses its clip keeps the clip test, its clipped area and its `outside_clip` area, as under `Scene::cost`.
- A batch of lines draws as one draw per run of lines of one route, in the order they were pushed, so `draws` is higher by one for each change of route. A batch whose lines all route one way is one draw.

The model sees no ring, so `cost_for` counts every line, as `cost` counts every instance and ignores what the ring drops. `cost_for` prices what the config asks for: the backend draws the clamped set only when stage 1 and stage 0b are on and the device made both stage 0b's pipelines and the clamped set, and otherwise draws as `Scene::cost` prices. `FrameReport::cost` follows the routing the backend draws with: `VulkanBackend::frame_report` prices the clamped set only while it draws, and counts the line runs of the lines the ring keeps.

### Cost under stage 2

With `RendererStage::OpaquePath` on (it is by default), and stage 1 and stage 0b on too (the backend ignores the stage without them), `Scene::cost_for` prices the frame the packer cuts (`pack_split`):

- An opaque quad with an interior (the rule is in `pack/opaque/mod.rs`: alpha 255, whole pixels clear of the border and corners, at least 256 pixels) is its interior and up to four strips. The interior is one instance of the opaque pipeline, counted in `opaque_flat` over its whole pixels, with the size of an `OpaqueInstance` in `instance_bytes`. Each strip is a quad instance in the quad's own class (`blended_plain` or `rounded`), over the part of the quad inside the strip, so the quad's area is the same in total and `instances` counts each strip. A quad with no interior is priced whole, as under stage 1.
- With depth, the area of every other instance (a strip, a whole quad, a shadow, a line, a glyph) that lies under the interior of a later primitive is `hidden`: it is taken out of its class, because the depth test rejects the fragment before it is shaded. A later primitive is one drawn after it in the scene's draw order (a quad's later primitives are the quads after it in the quad array). Where several later interiors cover the instance, the area is under their union, so a fragment is counted once for each primitive under an interior, never twice for one. An interior hidden under a nearer interior stays in `opaque_flat`: `hidden` is the area the reference's `OpaqueRendered::hidden_under_interiors` counts in fragments, and that count is pass B only. The two are equal on whole-pixel rectangles (`hidden_area_matches_the_interior_count`, within 1 px²). The hidden area of a rectangle with an edge between pixels is the count of the pixels whose centres it holds, as the reference draws it (`hidden_area_counts_pixel_centres_at_fractional_edges`), so on the scene set the model is within 0.2% of the reference (`hidden_area_tracks_the_reference`; the largest difference measured is 0.000%). A line's rotated quad is still priced by its continuous area. The class areas stay continuous, so a small primitive's class can fall by a fraction of a pixel more than it holds; it is not clamped. `hidden.instances` counts the instances with any such area.
- Depth is assumed unless the config forces runs (`RendererConfig::with_depth(false)`, honoured only when the config allows the lab override) or the frame needs more paint-order numbers than depth holds (`MAX_DEPTH_SEQUENCE`). In runs `hidden` is 0 and every class keeps the area it is drawn over. A config that leaves the choice to the device is priced with depth.
- `draws` counts the draws the draw plan makes. The quads are drawn by run, not by batch: the cost walk feeds the packer's own run rule (`RunBuilder`), so a run ends where the packer ends it (another kind of instance, and in runs an interior over an earlier piece or a full piece list), and a run that reaches into the next quad batch is one draw. Each run with strips or whole quads is one draw. With depth the interiors are one more draw (pass A, when there are any). In runs each run with an interior is one more draw. Other batches are one draw each, as before. `the_cost_model_draws_what_the_plan_draws` in the draw plan's tests holds the count equal to the plan's `Step::Draw` steps.

The model sees no ring: a cut frame that does not fit its slice of the ring is packed unsplit by the backend and priced here as cut. `FrameReport::cost` and `VulkanBackend::frame_report` price stage 1's routing and not stage 2: `opaque_flat` and `hidden` read 0 in the report, and `instances`, `instance_bytes` and `draws` are the uncut frame's.

A test in a crate that depends on `framebind-render` asserts a budget on the scene `App::frame` returns:

```rust
// `Size` is `framebind_render::geometry::Size`; `framebind-core` does not re-export it, so a crate
// with no edge to `framebind-render` cannot make the argument.
let cost = frame.scene.cost(Size { w: 1080, h: 2400 });
assert!(cost.overdraw() < 1.0, "{cost:?}");
assert_eq!(cost.shadow.instances, 0);
```

## Frame report

`framebind_render::report::FrameReport` holds the latest numbers the threads have about frames, as numbers only: nothing in it holds text, a payload or a pixel. The numbers do not all describe one frame; the table says which moment each is from. It is `#[non_exhaustive]`, `Copy`, `Default` and `PartialEq`; outside this crate a value is made with `FrameReport::new()` and its fields are set. `framebind-core` re-exports it, and `Env::frame_report` holds the latest one ([`framebind-core.md`](framebind-core.md)).

| Field | Type | Meaning |
| --- | --- | --- |
| `ui_ns` | `u64` | CPU time the UI thread took to build a frame, in ns: the frame before the one being built when the host reads the report, in the app's signal and in the log line alike. 0 as a backend makes the report; the host measures it and sets it. |
| `render_ns` | `u64` | CPU time the render thread spent recording and submitting the last draw, in ns. A draw that was skipped leaves the earlier draw's time. With `identity=partial` on it includes recording the check's full redraw (and the rotation pass), so numbers taken with it on are higher. |
| `gpu_ns` | `Option<u64>` | [`VulkanBackend::last_gpu_ns`](#other-methods) on Vulkan; on Metal the command buffer's `GPUEndTime` less its `GPUStartTime` ([`MetalBackend`](#metalbackend)): the GPU time of a frame drawn two (Vulkan) or two to three (Metal) draws before the latest. `None` when the device gives none and before the first result. |
| `replay_median_ns` | `Option<u64>` | Only in a build with the crate's feature `lab`. The lab's [replay mode](#replay-mode-lab): the median time of one replay pass, in ns, over the last 20 lab frames. `None` when replay is off, and until 20 lab frames have been measured. |
| `damage_pixels` | `Option<u64>` | Only in a build with the crate's feature `lab`. With [`RendererStage::PartialRedraw`](#renderer-stages) on: the pixels the last frame the app drew redrew, which is the area of that frame's render pass (the whole surface for a full redraw, the bounding box of the changed region otherwise, 0 for a frame that kept the image as it was). It is the pixels the pass covers, not the pixels that differ. `None` when the stage is off, and also when it is on but the path could not start (`PartialRedrawUnavailable`); 0 before the first frame. The retention check's own frames do not change it. |
| `hidden_pixels` | `Option<u64>` | With the opaque path on and the device drawing with depth: the area pass B drew and the depth test rejected, from one occlusion query around pass B of a depth frame sampled once a second. The area is what the cost model prices for pass B before the test (every class but the interiors, which pass A draws), so it is an estimate: a continuous area, counted for every instance of the scene, so an instance the ring dropped is in it. The number is that area less the samples that passed, and 0 when more passed than the area holds. The area is continuous and the passed count counts samples, so the edges of each primitive of pass B move the difference in either direction, by at most half a pixel for each pixel of edge; the clamp at 0 removes the negative errors and keeps the positive ones, so the number errs upward. With `occlusionQueryPrecise` on the device (the backend enables it with the frame report on, where the device lists it; the host logs `occlusion_precise=1\|0` on the `vulkan=` line) the passed count is exact. Without it the query tells zero from non-zero: the number is the whole area when no sample passed and `None` when one did, since no number is known then. The number is that of the last sampled depth frame whose result was read; like `gpu_ns` it belongs to a frame drawn two draws before the latest, and a result that is not ready leaves the earlier number while it is young. It is at most two sampling intervals (2 s) old, and in steady depth drawing about one interval plus the read lag. It is `None` after a sampling second in which no depth frame of the app was drawn (a runs frame, or an unsplit frame past the ring), and when it is two seconds old. `None` until the first sample is read, with the frame report off, the opaque path off, in runs mode and when the device lost its depth mode. Only the app's own depth frames are sampled (the lab's draws and the retention check's frames carry no query). |
| `glass_gpu_ns` | `Option<u64>` | In a build with the `glass` feature: the GPU time of the glass pass's command buffer (the backdrops and their blurs, not the surfaces in the main pass), of the last frame that had one. On Metal only of a frame that carried no upload, an atlas's or a picture's, which runs in the same buffer; Vulkan's timestamps leave the uploads out. `None` before one was read and with the feature off. |
| `cost` | `FrameCost` | The cost of the backend's kept scene on the swapchain's extent, as the backend draws it: the clamped routing while that set draws, with the line runs of the lines the ring keeps ([Cost under stage 1](#cost-under-stage-1)), and `Scene::cost` otherwise. The kept scene is the last one handed to the backend, so after a skipped frame it is a scene that was not drawn. The backend prices stage 1 only: with the opaque path on, `opaque_flat` and `hidden` read 0, and `instances`, `instance_bytes` and `draws` are the uncut frame's. |

`FrameReport::new()` is a report of nothing (every number 0, no GPU time, no replay median, no damage, no hidden pixels). `Display` prints one line of `key=value` numbers in a fixed order: `ui_ns`, `render_ns`, `gpu_ns` (`--` when `None`), `replay_median_ns` (`--` when `None`), `damage_pixels` (`--` when `None`), `hidden_pixels` (`--` when `None`), `instances`, `batches`, `draws`, `clip_runs`, `instance_bytes`, `surface_px`, `overdraw`, then `<class>_instances` and `<class>_area_px` for `opaque_flat`, `blended_plain`, `rounded`, `shadow`, `glyph`, `color_glyph`, `line`, `outside_clip` and `hidden`, and last the glass pass's `glass_surfaces`, `glass_backdrop_instances`, `glass_backdrop_area_px`, `glass_blur_area_px`, `glass_composite_area_px` and `glass_reused` (`FrameCost::glass`), then `glass_gpu_ns` (`--` when `None`). A number that is not finite prints as `--`. The host logs it as `report <line>` after each `frames=` line.

The backend makes its part only when the config asked for it (`RendererConfig::with_frame_report`): [`VulkanBackend::frame_report`](#other-methods) returns `None` otherwise, and the scene is not walked. The Android host copies it into the app once a second at most, on a frame drawn anyway and while the app shows statistics ([`framebind-core.md`](framebind-core.md): `App::set_frame_report`).

## Reference renderer

`framebind_render::testing::reference` draws a [`Scene`](#scene) on the CPU into an RGBA8 sRGB image, step for step as the GPU does (the module doc has the table of what is exact and what is not), so a test can compare two routings of one scene byte for byte and keep a hash of an image as a golden. It is a module of tests and tools, in `testing` as `testing::instances` is: it needs no cargo feature and compiles in every build of the crate. The linker drops it from an app's release library when nothing calls it ([D-TEST-12](../decisions.md#d-test-12) has the measurement).

| Item | Signature | Behaviour |
| --- | --- | --- |
| `render` | `pub fn render(scene: &Scene, clear: Rgba, surface: Size, atlases: &ReferenceAtlases) -> Rendered` | The scene over a surface of `surface` px cleared to `clear`: batch by batch in draw order, each instance one blended write per covered pixel, 8-bit sRGB written per draw. Every kind is drawn; a line writes the pixels whose centre is inside its rotated quad. Allocates the image, a 4-byte counter per pixel for the hidden count, and the scene's instance arrays. |
| `render_glass` (with the `glass` feature) | `pub fn render_glass(scene: &Scene, clear: Rgba, surface: Size, atlases: &ReferenceAtlases) -> Image` | `render`'s image with the glass pass run: each surface the glass plan gives a backdrop is drawn as glass, every other one as its fallback quad. For a scene with no glass it is `render`'s image. |
| `GlassFrames` (with the `glass` feature) | `GlassFrames::new()`, `GlassFrames::plan(&mut self, scene: &Scene, clear: Rgba, surface: Size, atlas_uploaded: bool) -> GlassFrame` | The glass plans of frames that follow one another, with the backdrop keys kept between them as a backend keeps them; it draws nothing. `GlassFrame` (`#[non_exhaustive]`) holds `layers`, `reused_layers` (the ones a backend does not draw and blur again), `glass_surfaces` and `fallback_surfaces`. |
| `render_clamped` | `pub fn render_clamped(scene: &Scene, clear: Rgba, surface: Size, atlases: &ReferenceAtlases) -> Rendered` | `render` with the clamped routing of `RendererStage::ClampedClip`: a quad, shadow, glyph or colour glyph is cut to its clip snapped to whole pixels and no pixel of it is tested against the clip; a line that lies inside its clip draws with no test and one that crosses it keeps the test. The image equals `render`'s byte for byte; `every_scene_clamps_byte_equal_to_coordinates` and the reference's tests hold this. Same allocations as `render`. |
| `render_ordered` | `pub fn render_ordered(scene: &Scene, clear: Rgba, surface: Size, atlases: &ReferenceAtlases, ordering: OpaqueOrdering) -> OpaqueRendered` | The scene as the opaque path of `RendererStage::OpaquePath` draws it: the packer's own output (each opaque quad cut into an interior and strips, each primitive numbered in paint order), drawn with depth or in runs. The image equals `render_clamped`'s byte for byte, which the gallery's scene-set tests and the reference's fuzz test hold. It checks the packer's numbers, runs and interiors against the scene and panics on a difference, and panics for `OpaqueOrdering::Depth` on a frame that needs more paint-order numbers than `MAX_DEPTH_SEQUENCE` (32,767). Allocates the image, the packed frame, a 2-byte-per-pixel depth attachment under depth, and the scene's instance arrays. |
| `OpaqueOrdering` | `#[non_exhaustive] pub enum OpaqueOrdering { Depth, Runs }` | How the opaque path keeps paint order: pass A draws the interiors nearest first with a depth test and write and pass B the rest in order with the test and no write, or each run draws its interiors and then its strips and whole quads, with no depth. |
| `OpaqueRendered` | `#[non_exhaustive] pub struct OpaqueRendered { pub image: Image, pub hidden_under_interiors: u64, pub pass_b_passed: u64 }` | What `render_ordered` returns. `hidden_under_interiors` counts the pass B fragments the depth test rejects because an interior of a later paint-order number covers their pixel (fragments, not pixels: three primitives under one interior pixel count 3), at most `Rendered::hidden_writes`; `pass_b_passed` counts those that pass, what a precise occlusion query around pass B returns. Both are 0 in runs. |
| `Rendered` | `#[non_exhaustive] pub struct Rendered { pub image: Image, pub hidden_writes: u64 }` | What `render` returns. `hidden_writes` counts the pixel writes that a later quad covers whole (the "hidden" class of the cost model). Only a quad (plain or rounded) hides what is under it, and only where its colour has alpha of at least 1, so an antialiased edge pixel, a translucent fill and an alpha of 254 of 255 hide nothing. A glyph texel, a colour glyph texel, a line and a shadow hide nothing even at alpha 1, but their writes can be hidden. The clear is not a write. A quad of alpha 1 hides every write before it at that pixel, whatever their kind and alpha. The count is an upper bound of what an opaque path that takes only large interiors removes. |
| `Image` | `#[non_exhaustive] pub struct Image { pub width: u32, pub height: u32, pub pixels: Vec<u8> }` | The result: 4 bytes a pixel (R, G, B, A), rows top to bottom, no padding. `Image::pixel(x, y) -> [u8; 4]` panics outside the image. Read, not built. |
| `fnv1a_64` | `pub fn fnv1a_64(bytes: &[u8]) -> u64` | The FNV-1a 64-bit hash, the form a golden is kept in (the hash of an image's `pixels`). |
| `ReferenceAtlases` | `pub struct ReferenceAtlases` | The two glyph atlases and the picture slots on the CPU. `new()` has no texture, and a glyph from an atlas with no texture draws nothing, as the backend skips such a batch; a picture of a slot with no texture draws nothing. `apply(&[TextureUpload])` takes one frame's uploads and applies them as the backend does (for each atlas the last valid resize, a clear, the regions that fit, in order; the picture steps in order, each checked by the picture plan, a create's pixels copied once into its slot's texture); feed every frame's uploads from the first, in order. The texels are wiped on drop, on a resize and on a slot's release. `Default` is `new()`. |
| `compare_rgba` | `pub fn compare_rgba(a: &[u8], b: &[u8], width: u32) -> ImageDifference` | Compares two images of 4 bytes a pixel byte for byte. Panics when the lengths differ. |
| `ImageDifference` | `#[non_exhaustive] pub struct ImageDifference { pub differing_pixels: u64, pub max_channel_delta: u8, pub first_differing_px: Option<(u32, u32)> }` | Pixels where any channel differs, the largest difference of one channel, and the first differing pixel in row order as `(x, y)`. Numbers only: it holds no pixel. |
| `SimulatedSwapchain` | `pub struct SimulatedSwapchain` | Two to five images drawn in rotation on the reference, for frame sequences. `new(image_count, surface)` panics for a count outside 2 to 5. `draw(&Scene, clear: Rgba, uploads: &[TextureUpload]) -> SimulatedFrame` hashes the scene, takes the region the next image must redraw (the union of the damage of every frame since the image was last drawn) and draws it. Full damage clears the whole surface and draws every instance. A region keeps the image's pixels, sets the region's rectangles to the clear colour and draws every instance with the writes outside the rectangles dropped. The uploads go to the swapchain's own atlases and picture slots; a frame with a glyph atlas upload is full damage, and a picture upload damages only the pictures of its slot. Images begin as bytes no scene draws. Each draw also renders the scene in full once, to compare with. It shows that the damage covered every pixel that changed in the sequences played; it does not model whether a device keeps an image's content between frames. |
| `SimulatedFrame` | `#[non_exhaustive] pub struct SimulatedFrame { pub image: usize, pub region: Option<[u32; 4]>, pub difference: ImageDifference }` | One frame of a `SimulatedSwapchain`: the image index it was drawn into; `region`, `None` for a full redraw or the box that holds the redrawn rectangles as `[x, y, w, h]` in px (all zero when nothing changed); and how the image differs from a full redraw (`differing_pixels` is 0 when the damage was right). Read, not built. |

What it proves: two renderings of one scene through two routings give the same bytes when the routing changes no pixel, because both arms run the same maths here. What it does not prove: what a GPU computes. The GPU's interpolation, sub-pixel snapping and the precision a tile keeps between draws are not modelled; only a readback from the device shows those. A `Scene` is drawn as the scene holds it, so a test that wants the clear-colour rule off builds the scene without telling it the colour.

Pictures draw from the picture slots of `ReferenceAtlases`, each a CPU texture of the premultiplied, sRGB-encoded texels its create carried. The fragment maths, which the picture shaders copy: the clip test; the rounded coverage of a quad's fill (the distance field of `rounded_rect.wgsl` through a one-pixel ramp); the texel position carried from `bounds` into `uv` and held inside `uv` inset by half a texel (by half a side under one texel), normalised by the texture's size; the nearest texel when the picture's size equals its source rectangle's, else the bilinear blend; then the colour form. Form U, the default (an `R8G8B8A8_UNORM` texture), filters the encoded bytes and divides by alpha, decodes with the sRGB formula and multiplies by alpha again, so a transparent edge does not darken; form S (`R8G8B8A8_SRGB`) decodes each texel before the filter and decodes nothing after, which reads a texel of partial alpha darker. The result is multiplied on red, green and blue by the darken factor, then on all four by the opacity and the coverage. The reference draws form U; only the crate's own tests draw form S. The picture emulated in an atlas (one texture, a one-texel gutter round each region, `uv` offset to the region) draws within one level of the same picture from a texture of its own, for a source rectangle inside the picture with sides of at least one texel. A side under one texel, drawn scaled, is sampled at its middle and the bilinear read takes the texel next to it: inside the picture a neighbour of the source rectangle, at its edge the gutter in an atlas and the edge texel from a texture of its own. `render_ordered` draws pictures from the ring, each at the paint-order number the packer wrote into it; the packer ends a run at a picture, so it equals `render_clamped` where pictures alone lie between two quad batches too.

## Backend interface

The `backend` module is the renderer interface the app's render thread talks to. It is platform- and API-neutral.

### `Backend`

```rust
pub trait Backend {
    fn resize(&mut self, size: Size) -> Result<(), RenderError>;
    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError>;
    fn purge(&mut self, purge: Purge) -> Result<(), RenderError>;
}
```

| Method | Behaviour (as `VulkanBackend` implements it) |
| --- | --- |
| `Backend::resize` | Records the new surface size in physical px and recreates the swapchain for it (waiting for the GPU to go idle first). A surface with no area leaves the backend with no swapchain until the next resize. |
| `Backend::draw` | Queues the packet's uploads, draws the scene, presents, and keeps the scene for `redraw`. Uploads of a skipped frame are kept and recorded with a later frame. Returns the CPU time spent. |
| `Backend::draw_at` | `draw` with a wanted present time in nanoseconds on the monotonic clock (`None` for none). Provided: the default calls `draw`. `VulkanBackend` sends the time through `VK_GOOGLE_display_timing` when the device was made with it (`RendererStage::PresentTiming`), and after a timed present sends Android's automatic time with the next untimed one, so the window does not keep the old time (D-PERF-11). |
| `Backend::purge` | Wipes what earlier frames left in the backend's memory, as one call, never as part of a frame (D-SEC-11). In order: forgets partial redraw's damage state, so that no present below keeps pixels an image held before the purge (nothing with the path off); queues `purge.uploads`; draws the kept last scene again as full frames, `min(presents, image count - 1, MAX_PURGE_PRESENTS)` times (once when uploads wait and `presents` is 0), the first frame carrying the uploads; waits for the GPU to go idle; wipes the instance ring whole and every staging slot's last upload; frees the released picture textures and the images of the glass pass, each cleared first; wipes and drops the spare scene, and the kept last scene unless `keep_last`; forgets the damage state again. No kept scene or no swapchain: nothing is drawn and the uploads stay queued for the next draw. Queuing an atlas clear drops and wipes every region queued before it; when the purge draws no frame (no kept scene, no swapchain, or a skipped first frame), the regions queued after the last clear of their atlas, and every region of an atlas with no clear queued, stay in the CPU queue with their glyph bytes until the next draw records them or the drop wipes them. They are not wiped there: the CPU atlas counts them as uploaded, and the next frame samples them. A present error, or a frame that does not reach the screen, ends the presents; the wipes still run. When the idle wait fails, the ring, staging and the textures are left (the GPU may still read them); when one of the clears fails, the clears after it are left. The error is returned, as a present error is; a backend that returns `Device` or `SurfaceLost` is dropped by the host, and its drop wipes them whole. |

`Backend::purge` is a required method: a backend that leaves it out does not compile (D-SEC-11). The one GPU backend is the Vulkan one, which implements it as above. A backend that keeps no scene, instance or upload after a frame (the Android host's test backends) drops `purge` (its region bytes are wiped as they drop), returns `Ok(())`, and says so in a comment.

`framebind-android` has its own test backend that implements this trait; any renderer can.

### `RenderBackend`

`RenderBackend: Backend + Send` is a [`Backend`](#backend) the render thread can own, plus what the thread needs beside drawing: non-fatal warnings, the spare scene, the redraw of a stale frame, the presented-frame count and the lab's report and log lines. It lives in `framebind_render::backend`; `framebind-host` names it by that path and keeps no re-export.

```rust
pub trait RenderBackend: Backend + Send {
    fn take_warnings(&mut self) -> Vec<Warning>;
    fn flush_warnings(&mut self) -> Vec<Warning> { Vec::new() }
    fn take_spare_scene(&mut self) -> Option<Scene> { None }
    fn stale(&self) -> bool;
    fn redraw(&mut self) -> Result<FrameStats, RenderError>;
    fn presented_frames(&self) -> u64;
    fn frame_report(&self) -> Option<FrameReport> { None }
    fn take_replay_line(&mut self) -> Option<String> { None }
    fn take_identity_line(&mut self) -> Option<String> { None }
    fn take_retention_line(&mut self) -> Option<String> { None }
}
```

| Method | Behaviour |
| --- | --- |
| `take_warnings` | The warnings due for a report since the last call, with how often each happened since its previous report. |
| `flush_warnings` | Every warning count not yet reported, due or not; called once, before the backend is dropped. Default: none. |
| `take_spare_scene` | A scene the backend no longer needs, emptied, for the UI thread. Default: `None`. |
| `stale` | The last frame may not match the surface (it went to a swapchain of another size). Required. |
| `redraw` | Draws the last frame again into a swapchain recreated for the surface. Required. |
| `presented_frames` | How many frames the backend has presented, draws and redraws alike; a skipped or failed frame does not count. Required. |
| `deadline` | The backend's `BackendDeadline`, shared with the UI thread: `end_by` sets the time its waits end by, and `time_left` cuts a wait to it. `None` by default; `MetalBackend` has one. |
| `frame_report` | The backend's part of the [frame report](#frame-report), or `None` when the app did not ask for one. Default: `None`. |
| `take_replay_line`, `take_identity_line`, `take_retention_line` | A line of the lab's replay numbers, readback check or retention check that is due, once, for the render thread to log: fixed keys and numbers only (rule 7). Default: `None`. |

Implementers: `VulkanBackend` (`vulkan/render_backend.rs`, each method forwards to the inherent method of the same name; not built for iOS targets, like `vulkan`), `framebind-host`'s `FakeBackend` and the render thread's test backends. The Metal renderer implements neither `Backend` nor `RenderBackend`.

### `Purge`

```rust
#[derive(Default)]
pub struct Purge {
    pub uploads: Vec<TextureUpload>,
    pub presents: u32,
    pub keep_last: bool,
}
```

What a `Backend::purge` does; a field bag, built with `..Default::default()`. Its `Debug` prints the number of uploads, never their bytes.

| Field | Type | Meaning |
| --- | --- | --- |
| `uploads` | `Vec<TextureUpload>` | Uploads not drawn so far: the atlas clear a wipe queued, and any glyph uploads after it. Applied with the purge's first frame, or with the next draw when the purge draws none. |
| `presents` | `u32` | How many times to draw and present the kept last scene again. Capped at the swapchain's image count minus one and at `MAX_PURGE_PRESENTS`. |
| `keep_last` | `bool` | Keep the last scene for a later redraw (the lock screen after a lock); otherwise it is wiped too. |

### `FramePacket`

```rust
pub struct FramePacket {   // #[non_exhaustive]
    pub scene: Scene,
    pub uploads: Vec<TextureUpload>,
    pub clear: Rgba,
}
pub const fn new(scene: Scene, uploads: Vec<TextureUpload>, clear: Rgba) -> FramePacket
```

Everything the backend needs to draw one frame.

| Field | Type | Meaning |
| --- | --- | --- |
| `scene` | `Scene` | The display list. Moved into the backend, which keeps it and later hands it back through `take_spare_scene`. |
| `uploads` | `Vec<TextureUpload>` | Atlas and picture steps since the last packet, both atlases and the picture slots in one list. Usually empty. |
| `clear` | `Rgba` | Straight sRGB background colour |

### `FrameStats`

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)] pub struct FrameStats { pub record_and_submit_us: u32 }
```

| Field | Type | Meaning |
| --- | --- | --- |
| `record_and_submit_us` | `u32` | CPU time spent uploading, recording and submitting the frame, in microseconds. 0 (the `Default`) when nothing was drawn. |

### `Atlas`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)] #[non_exhaustive] pub enum Atlas { Grey, Color }
```

The two glyph atlas textures. Both are square. `#[non_exhaustive]`: a `match` on it outside `framebind-render` needs a wildcard arm.

| Variant | Texture | Data |
| --- | --- | --- |
| `Atlas::Grey` | R8 | Coverage for ordinary glyphs, tinted with the text colour. 1 byte per texel. |
| `Atlas::Color` | `R8G8B8A8_SRGB` | Colour glyphs (emoji): straight, not premultiplied, sRGB, 4 bytes per texel in R, G, B, A order. Sampling returns linear colour and the shader premultiplies it. Created on its first upload. |

```rust
pub fn bytes_per_texel(self) -> usize
```

`Atlas::bytes_per_texel` returns 1 for `Grey`, 4 for `Color`: the bytes per texel in `TextureUpload` region data.

### `TextureUpload`

```rust
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum TextureUpload {
    Resize(u32),
    Region { x: u32, y: u32, w: u32, h: u32, data: Vec<u8> },
    ColorResize(u32),
    ColorRegion { x: u32, y: u32, w: u32, h: u32, data: Vec<u8> },
    Clear,
    ColorClear,
    Picture(PictureUpload),
}
```

One step of an upload stream: a glyph atlas's step, each atlas with its own stream told apart by `TextureUpload::atlas`, or a picture slot's step (`Picture`, see [`PictureUpload`](#pictureupload)). The grey atlas keeps the variant names it had before the color atlas existed. It is not `Clone`, so no copy of glyph or picture pixels is made by accident. Its `Debug` is written by hand: a region prints its place, size and byte count (`Region { x: 1, y: 2, w: 3, h: 2, data_len: 6 }`), never its bytes, which are glyph pixels (rule 7), and a picture step prints as `PictureUpload` does. A region's bytes are wiped when the step drops. `#[non_exhaustive]`: a `match` on it outside `framebind-render` needs a wildcard arm.

| Variant | Atlas | Meaning |
| --- | --- | --- |
| `TextureUpload::Resize(side)` | Grey | (Re)create the square grey atlas with side `side` px. The backend sets every texel of the new texture to zero |
| `TextureUpload::Region { x, y, w, h, data }` | Grey | Tightly packed R8 rows of width `w`; `data.len() == w * h` |
| `TextureUpload::ColorResize(side)` | Color | (Re)create the square color atlas, every texel set to zero by the backend as for `Resize` |
| `TextureUpload::ColorRegion { x, y, w, h, data }` | Color | Tightly packed RGBA rows of width `w`; `data.len() == w * h * 4` |
| `TextureUpload::Clear` | Grey | Every texel becomes zero, without a full region's bytes, so wiping a large atlas allocates nothing |
| `TextureUpload::ColorClear` | Color | Same for the color atlas |
| `TextureUpload::Picture(step)` | None | A picture slot's step. The Vulkan backend applies the steps its picture plan keeps ([Pictures on Vulkan](#pictures-on-vulkan)), and so does Metal ([Pictures on Metal](#pictures-on-metal)). The reference renderer's `ReferenceAtlases::apply` applies the steps the picture plan keeps |

Stream rules, as the Vulkan backend enforces them:

- A stream starts with a resize, and a resize makes a new texture whose every texel is zero. A backend of your own must zero it, as graphics APIs hand out memory with what was in it: the stream then sends only what is not zero (a new atlas its glyphs, a grown one its old, smaller square). A backend that does not shows old memory in place of empty texels.
- A region may overlap one before it in the same frame, and the later one wins. No copy command holds two regions that overlap, which Vulkan does not allow (`VUID-vkCmdCopyBufferToImage-pRegions-12483`): the later one goes in a further command, after a barrier.
- A resize with side 0 or larger than the device's `maxImageDimension2D` is ignored and reported as the warning `AtlasResizeInvalid`.
- A region or clear before the stream's first resize is ignored (`AtlasRegionBeforeResize`).
- A region with zero width or height, outside the atlas, or whose `data` length is not `w * h * bytes_per_texel` is ignored (`AtlasRegionInvalid`).
- Steps before the last valid resize, and regions before the last clear, are dropped unrecorded, so the queue stays bounded while frames are skipped. Picture steps in the same queue are kept, in order.

**Security.** A region's bytes are zeroed (`zeroize`) when the `TextureUpload` is dropped, however it goes: recorded, superseded in the queue, or dropped with the backend. Which glyphs were drawn can tell what text was shown, so `Debug` prints a region's width, height and byte count, and neither its bytes nor its place (`x`, `y`). Do not copy `data` out where it would outlive the step.

Constructors that pick the variant by atlas:

| Method | Signature | Returns |
| --- | --- | --- |
| `TextureUpload::resize` | `pub fn resize(atlas: Atlas, side: u32) -> Self` | `Resize` or `ColorResize` |
| `TextureUpload::region` | `pub fn region(atlas: Atlas, x: u32, y: u32, w: u32, h: u32, data: Vec<u8>) -> Self` | `Region` or `ColorRegion` |
| `TextureUpload::clear` | `pub fn clear(atlas: Atlas) -> Self` | `Clear` or `ColorClear` |
| `TextureUpload::atlas` | `pub fn atlas(&self) -> Option<Atlas>` | The glyph atlas this step applies to, or `None` for a picture step |

```rust
let steps = [
    TextureUpload::resize(Atlas::Grey, 64),
    TextureUpload::region(Atlas::Grey, 0, 0, 2, 3, vec![200; 6]),
    TextureUpload::clear(Atlas::Color),
];
assert_eq!(steps[2].atlas(), Some(Atlas::Color));
```

`framebind-text`'s atlas produces the atlas steps; a host only moves them from the text system into the `FramePacket`.

### `PictureUpload`

```rust
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureUpload {
    Create { slot: TextureSlot, width: u32, height: u32, opaque: bool, pixels: Vec<u8> },
    Release { slot: TextureSlot },
}
```

One step of a picture slot's life, carried in `TextureUpload::Picture`. It is not `Clone`. Its `Debug` is written by hand and prints the slot and sizes, a create's pixels as their byte count (`Create { slot: 3, width: 1, height: 2, opaque: true, pixels_len: 8 }`), never the pixels: a picture is the user's content (rule 7). A create's pixels are wiped when the step drops, however it goes: recorded, refused, cancelled, or dropped with the backend. `#[non_exhaustive]`: a `match` on it outside `framebind-render` needs a wildcard arm.

| Variant | Meaning |
| --- | --- |
| `Create { slot, width, height, opaque, pixels }` | Gives `slot`, which holds no picture, the picture `pixels`: tightly packed rows of premultiplied, sRGB-encoded RGBA, 4 bytes a texel in R, G, B, A order, `width × height × 4` bytes. `opaque`: the picture has no alpha. |
| `Release { slot }` | Frees `slot`'s picture. |

The crate's picture plan (`picture_plan`, private) checks every picture step in order when it is queued, against the slots as the steps before it leave them. The Vulkan and the Metal backend call it as they queue each frame's uploads, and the reference for each frame's list. Its rules:

- A create into a slot that does not exist or holds a picture, with a side of 0 or past `MAX_PICTURE_SIDE_PX`, or with pixels of another length than `width × height × 4`, is dropped, its pixels wiped, with the warning `PictureUploadInvalid`; its slot, when it exists, is marked failed.
- A create that would take the bytes waiting to be drawn (each create's buffer counted whole, by its capacity) past `MAX_PENDING_PICTURE_BYTES` is dropped, its pixels wiped, with the warning `PicturePendingFull`, and its slot marked failed. The waiting bytes are the creates of frames skipped since the last drawn one and of packets replaced before they were drawn. A replaced packet's creates count once the render thread takes the packet; before that, a create the host took whose picture the image cache then released stays in the render thread's inbox with no byte bound. The bound caps one create at 8,388,608 texels (32 MiB of RGBA), so a 4,096 by 4,096 create is always refused; the framework's image cache keeps a decoded picture within `MAX_DECODED_IMAGE_BYTES` (16 MiB).
- A release of a slot that does not exist or holds no picture is dropped, with the warning `PictureUploadInvalid`.
- A release that follows a create of the same slot still waiting to be drawn cancels both, and the create's pixels are wiped; a release then a create of one slot replaces its picture.
- The atlases' steps pass unchecked.

### `TextureSlot`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)] pub struct TextureSlot(/* private */);
```

One of the renderer's picture slots: where the pixels of one picture live, as a texture of its own or a region of an atlas, as the backend chooses. `TextureSlot::new(index)` makes one and `index()` returns its index. An index at or past `MAX_PICTURE_TEXTURES` names no slot: `Scene::push_picture` drops a picture of it and the picture plan refuses its steps.

### `SlotSet`

```rust
#[derive(Clone, Copy, Default, PartialEq, Eq)] pub struct SlotSet(/* private */);
```

A set of picture slots, one bit for each of the `MAX_PICTURE_TEXTURES`: no heap, and `Copy`. Its `Debug` prints the indices (`{0, 127}`).

| Method | Signature | Behaviour |
| --- | --- | --- |
| `SlotSet::new` | `pub const fn new() -> Self` | The set with no slot |
| `SlotSet::insert` | `pub fn insert(&mut self, slot: TextureSlot) -> bool` | Adds `slot`; false when it was in the set or names no slot, which leaves the set as it was |
| `SlotSet::remove` | `pub fn remove(&mut self, slot: TextureSlot) -> bool` | Takes `slot` out; false when it was not in the set |
| `SlotSet::contains` | `pub fn contains(self, slot: TextureSlot) -> bool` | Whether `slot` is in the set |
| `SlotSet::is_empty` | `pub fn is_empty(self) -> bool` | Whether the set holds no slot |
| `SlotSet::iter` | `pub fn iter(self) -> impl Iterator<Item = TextureSlot>` | The slots, lowest index first |

### Picture limits

| Constant | Value | Bound of |
| --- | --- | --- |
| `MAX_PICTURE_TEXTURES` | `u32`, 128 | Picture slots; a `SlotSet` has one bit for each |
| `MAX_PICTURE_SIDE_PX` | `u32`, 4,096 | A create's side, px |
| `MAX_PENDING_PICTURE_BYTES` | `usize`, 32 MiB | The bytes of creates waiting to be drawn, each buffer by its capacity |

### `RenderError`

```rust
#[derive(Debug)]
#[non_exhaustive]
pub enum RenderError {
    Unsupported(&'static str),
    SurfaceLost,
    OutOfDate,
    Device(i32),
}
```

Implements `Display` and `std::error::Error`. It is `#[non_exhaustive]`: a `match` outside `framebind-render` needs a wildcard arm.

| Variant | Meaning | What the Android host does |
| --- | --- | --- |
| `RenderError::Unsupported(what)` | The device or driver lacks something needed. `what` is one of: `"vulkan loader"`, `"surface extension"`, `"vulkan 1.1"`, `"no vulkan 1.1 device that can present"`, `"host-visible coherent memory"`, `"memory mapping"`, `"atlas memory"`, `"srgb swapchain format"` | Stops drawing with this backend |
| `RenderError::SurfaceLost` | The window surface is gone. Drop the backend and wait for a new surface. A null window never reaches the backend: Android's surface holds its window as a `NonNull`, and the host makes it only from the window ndk returns, which is `None` for a null `Surface` or `ANativeWindow`. | Stops; waits for the next surface |
| `RenderError::OutOfDate` | The swapchain could not be recreated for the current surface | Retries with the next packet or resize; the backend recreates the swapchain itself |
| `RenderError::Device(code)` | Any other failure, as the backend's own error code: the raw `VkResult` value for the Vulkan backend (for example `-4` for `VK_ERROR_DEVICE_LOST`), an `NSError` code or one of the Metal backend's fixed codes for the Metal one (see [Errors](#errors)) | Stops drawing with this backend |

`Display` prints `unsupported: <what>`, `surface lost`, `swapchain out of date` or `device error <code>` (it printed `vulkan error <code>` before the Metal layer backend; Android logs the `Debug` form, so no log line changed).

### `Warning`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)] #[non_exhaustive]
pub struct Warning { pub kind: &'static str, pub count: u32 }
pub const fn new(kind: &'static str, count: u32) -> Warning
```

A non-fatal condition and how often it happened since it was last reported.

| Field | Type | Meaning |
| --- | --- | --- |
| `kind` | `&'static str` | The condition's name, for example `"RingOverflow"` ([list](#warning-kinds)) |
| `count` | `u32` | Occurrences since the previous report of this kind (saturating) |

A kind is reported when first seen, then at most once per 600 frames (about 10 s at 60 fps), with the count of every occurrence in between. A renderer stuck in a condition neither floods the log nor goes silent.

## Vulkan backend

`vulkan` is the Vulkan 1.1 implementation of `Backend`: one render pass, five instanced pipelines, a per-frame instance ring buffer, the R8 glyph atlas and the RGBA8 color atlas (made on its first upload), with two frames in flight. It uses `ash`.

Fixed choices (private constants, listed so you know the limits):

| Property | Value |
| --- | --- |
| Frames in flight | 2 |
| Instance ring | 4 MiB of host-visible memory, 2 MiB per frame |
| Present mode | FIFO (vsync) |
| Swapchain format | `R8G8B8A8_SRGB`, else `B8G8R8A8_SRGB`, colour space `SRGB_NONLINEAR` |
| Swapchain images | The surface's minimum, at least 2 |
| Pre-transform | `IDENTITY` when supported (the compositor rotates); no pre-rotation |
| Vulkan version | At least 1.1; asks for up to 1.4 (`NEWEST_API_VERSION`) |
| Physical device | Among the devices that present to the surface with Vulkan 1.1 or newer and `VK_KHR_swapchain`: by type (integrated, discrete, virtual, other, CPU), then the newest version asked for (so two devices past 1.4 tie), then the first the driver lists. A CPU device such as Mesa's `lavapipe` is used only when no other device can present. A phone with one device gets that device |
| Device extensions | `VK_KHR_swapchain`; `VK_EXT_swapchain_maintenance1` (with its feature `swapchainMaintenance1`) when the device lists it, the feature reads true and the instance has both maintenance extensions below enabled (present fences); `VK_KHR_incremental_present` when the device lists it and the backend asks for it (a choice of its own, for a lab check: the config asked for it with `with_incremental_present(true)`, the lab override is allowed and `RendererStage::PartialRedraw` is on; the stage alone does not turn it on, because whether the compositor reads the rectangles in the image's own space after a rotation is not confirmed on a device); `VK_GOOGLE_display_timing` when the device lists it and `RendererStage::PresentTiming` is on (D-PERF-11) |
| Instance extensions | `VK_KHR_surface` and the surface's own ([`PlatformSurface::instance_extensions`](#platformsurface); `VK_KHR_android_surface` on Android), each enabled once; `VK_KHR_get_surface_capabilities2` and `VK_EXT_surface_maintenance1` only when the instance lists both and a physical device gives present fences (the instance is made with them as a probe, and again without them when no device qualifies) |
| Present region | With `VK_KHR_incremental_present` enabled, a present chains a `VkPresentRegionsKHR` listing the rectangles this frame changed (at most 8, each cut to the image, in the image's own pixels, layer 0, with `y` measured from the corner the surface names, [`PlatformSurface::region_origin`](#platformsurface): the top edge by default, the bottom edge on Android, because the platform loader reads a bottom-left origin). Full damage (a frame whose change passes 50% of the surface is full damage), an unchanged frame, a frame with no damage record, a swapchain whose pre-transform is not `IDENTITY`, and a present whose swapchain's last present or this frame's acquire returned `SUBOPTIMAL` (the documented Android sign of a rotated window, not confirmed on a device) pass no region. The specification words the rectangles as relative to the surface's `currentTransform`; whether the compositor expects the image's own upright coordinates while the phone is rotated is not confirmed on a device |
| GPU timestamps | Two per frame (`MAX_TIMESTAMP_QUERIES` = 4 in all) when the backend is told to measure and the draw queue family has valid timestamp bits and the device's tick period is positive; `VulkanBackend::new` asks for them when the config wants the frame report, and makes no pool and records no extra command otherwise |

With 2 MiB per frame, a frame holds at most 21,845 quads (96 bytes each) or 32,768 of a 64-byte kind, shared across all kinds. Instances past that are dropped from the end of each array, filling arrays in ring order, and `RingOverflow` is reported.

### `VulkanBackend`

```rust
pub struct VulkanBackend { /* private */ }
```

Implements `Backend` and is `Send`, so it can be created on one thread and moved to the render thread. Dropping it wipes the scenes it keeps, waits for the GPU to go idle, clears both glyph atlas images to zero on the GPU and waits again (skipped when the first wait fails), and destroys every Vulkan object; the instance ring and staging buffers are wiped whole as they are destroyed. An atlas replaced by an upload stream's resize is cleared the same way before it is freed. That clear fails closed: when it fails, the frame fails with `RenderError::Device`, the frame loop is poisoned and the host drops the backend, so a passing failure of a clear that serves only security ends rendering until the host builds a new backend; the old atlas stays in its slot until the drop clears and frees it.

#### `VulkanBackend::new`

```rust
pub unsafe fn new(
    surface: &dyn PlatformSurface,
    size: Size,
    config: &RendererConfig,
) -> Result<Self, RenderError>
```

Creates the backend for the window of `surface`: loads Vulkan, creates an instance with `VK_KHR_surface` and the surface's extensions, has the surface make its Vulkan surface ([`PlatformSurface::create`](#platformsurface)), picks a device that can present to it, builds the pipelines and the first swapchain at `size` (physical px). It copies the surface's [`region_origin`](#platformsurface) and keeps nothing else of the surface, so `VulkanBackend` stays `Send` whatever the host's surface type. It is compiled on every target that builds the Vulkan backend (every target but iOS); the Apple twin is `MetalBackend::new(layer, size, config)`.

Safety contract, copied from the source:

> # Safety
> The window of `surface` stays alive until the returned backend is dropped.

Failures return a [`RenderError`](#rendererror).

It builds the backend with what the app asked of the renderer (see [Renderer config](#renderer-config)): `config.wants_frame_report()` turns the GPU timestamps on, and `RendererStage::PositionCoordinates` on (by default) makes the position pipelines and draws the four kinds that have a variant with them. If the device cannot make those pipelines, the backend keeps today's, counts one `PositionPipelinesFailed` warning and the surface still starts. `RendererStage::ClampedClip` on (by default) with `PositionCoordinates` on makes the clamped pipelines and draws the same four kinds, and the lines that lie inside their clip, with them; if the device cannot make them, or the position pipelines had failed, the backend keeps the pipelines it had and counts one `ClampedPipelinesFailed` warning. With `PositionCoordinates` opted out the stage is ignored and the backend draws as with the stage off; it counts one `RendererStageNeeds` warning only when the app chose the stage `On`, and at its default the stage follows stage 0b out without a warning. `RendererStage::OpaquePath` on (by default) with `ClampedClip` and `PositionCoordinates` on, and the clamped pipelines in use, makes the flat opaque pipeline, chooses the depth mode (depth where the device has a lazily allocated memory type and D16 as a depth attachment, runs elsewhere, with no warning) and numbers the instances in paint order (see [Renderer stages](#renderer-stages)); with `ClampedClip` or `PositionCoordinates` opted out it does none of that and counts one `RendererStageNeeds` warning, at its default and chosen `On` alike (the maintainer, 2026-11-30: stage 2 always warns, where stage 1 follows an opt-out of stage 0b without a warning). `with_incremental_present(true)` with the lab override allowed and `RendererStage::PartialRedraw` on asks for `VK_KHR_incremental_present`, and a present chains the frame's rectangles when the device lists the extension; with the stage not on it asks for nothing and counts one `RendererStageNeeds` warning. A config that allows the lab override and asks for replay passes makes the lab's replay mode ([Replay mode](#replay-mode-lab)), and one that asks for a readback check makes the lab's [readback check](#readback-check-lab).

`RendererConfig::new()` makes no choice: every stage follows its state.

#### `PlatformSurface`

```rust
pub unsafe trait PlatformSurface {
    fn instance_extensions(&self) -> &'static [&'static CStr];
    fn region_origin(&self) -> RegionOrigin { RegionOrigin::TopLeft }
    unsafe fn create(&self, entry: &ash::Entry, instance: &ash::Instance)
        -> Result<vk::SurfaceKHR, vk::Result>;
}
```

The port a host implements to give the backend its window, once for each window kind it draws into. Android's is `AndroidSurface` in `framebind-android` (`VK_KHR_android_surface`, `RegionOrigin::BottomLeft`); a desktop host adds its own for a Win32, Xlib, XCB or Wayland window. `ash` is re-exported as `framebind_render::vulkan::ash`, so a host names its types through that path and declares no `ash` of its own; an `ash` upgrade is therefore a breaking change of `framebind-render`.

| Item | Meaning |
| --- | --- |
| `instance_extensions` | The platform's surface extensions. The backend adds `VK_KHR_surface` itself and enables a name once even when it is listed twice. |
| `region_origin` | The corner the platform reads a present region's `y` from ([`RegionOrigin`](#regionorigin)); `TopLeft` unless the surface says otherwise. |
| `create` | Makes the window's Vulkan surface from `instance`. Its `# Safety`: `instance` was made from `entry` with every name of `instance_extensions` enabled. |

The trait's own `# Safety`, the implementer's duty: `create` returns a surface made from the instance it is given, for a window that stays alive until the backend made with this surface is dropped.

#### `RegionOrigin`

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RegionOrigin { #[default] TopLeft, BottomLeft }
```

Which corner of the image a present region's `y` is measured from: `TopLeft` (downward from the top edge, the space the renderer draws in; the default) or `BottomLeft` (upward from the bottom edge).

The Android host's call (`crates/framebind-android/src/lib.rs`):

```rust
// SAFETY: `AndroidSurface::new`'s duty: the `SurfaceSlot` keeps `window` (its reference)
// until the backend drawing into it has been dropped (`SurfaceSlot::release` detaches
// the host first), and this surface makes that one backend only. ndk's `ptr()` is a
// `NonNull`: `native_window` returns no window for a null `Surface`, and ndk returns
// none for a null `ANativeWindow`.
let surface = unsafe { AndroidSurface::new(window.0.ptr().cast()) };
// SAFETY: `VulkanBackend::new`'s duty: the surface's window is `window`, kept alive as
// above until the backend is dropped.
match unsafe { VulkanBackend::new(&surface, size, config) } {
    Ok(backend) => {
        let gpu = frame_stats_switch().then(|| {
            (backend.device_name(), backend.driver_version(), backend.uses_depth())
        });
        logcat::info(&vulkan_log_line(backend.vulkan_version(), gpu));
        Ok(Box::new(backend))
    }
    Err(e) => {
        // A fixed word, never the device's code.
        logcat::error(&format!(
            "render_error={}",
            framebind_host::render_thread::error_kind(&e)
        ));
        Err(e)
    }
}
```

#### Other methods

| Method | Signature | Behaviour |
| --- | --- | --- |
| `VulkanBackend::vulkan_version` | `pub fn vulkan_version(&self) -> (u32, u32)` | The Vulkan version in use as `(major, minor)`: the newest the phone and this backend both support, never below 1.1. |
| `VulkanBackend::is_cpu_device` | `pub fn is_cpu_device(&self) -> bool` | Whether the device in use is a CPU that draws in software (Mesa's lavapipe), which the backend takes only when no other device can present to the surface. The Linux host logs it as ` cpu=1` on its `vulkan=` line. |
| `VulkanBackend::take_warnings` | `pub fn take_warnings(&mut self) -> Vec<Warning>` | Warnings due for a report since the last call, one per kind. Call after every draw. Returns an empty `Vec` (no allocation) when none are due. |
| `VulkanBackend::flush_warnings` | `pub fn flush_warnings(&mut self) -> Vec<Warning>` | Every count not reported so far, due or not. Call just before dropping the backend so no occurrence is lost. |
| `VulkanBackend::take_spare_scene` | `pub fn take_spare_scene(&mut self) -> Option<Scene>` | The scene drawn before the last one, emptied but with its memory, once the backend no longer needs it. Give it back to the thread that builds scenes to spare both threads the allocations. The backend keeps only the newest scene (for `redraw`); a spare nobody takes is freed at the next draw. |
| `VulkanBackend::stale` | `pub fn stale(&self) -> bool` | True when the last frame may not be on screen as drawn: it was skipped (fence or image did not come within `WAIT_TIMEOUT_NS`), or it went to a swapchain that does not match the surface. False before the first draw. |
| `VulkanBackend::redraw` | `pub fn redraw(&mut self) -> Result<FrameStats, RenderError>` | Draws the last scene again, recreating the swapchain first when a recreate is pending or the size differs. Does nothing while the surface still has the swapchain's size, unless the last frame was skipped. Returns `FrameStats::default()` before the first draw. |
| `VulkanBackend::device_name` | `pub fn device_name(&self) -> &str` | The GPU's name as the driver reports it, made safe for a log line: printable ASCII kept, a space written `_`, `=` and any other byte `?` (the log line is `key=value`), ended at the first NUL and cut at 64 bytes. A hardware name, not user data. |
| `VulkanBackend::driver_version` | `pub fn driver_version(&self) -> u32` | The driver's version, `VkPhysicalDeviceProperties::driverVersion`, as the driver reports it; its encoding is the vendor's own, so the host logs it as hex. |
| `VulkanBackend::uses_depth` | `pub fn uses_depth(&self) -> bool` | Whether the opaque path keeps paint order by depth on this device: the path is on, the device has D16 as a depth attachment and a lazily allocated memory type for a transient D16 image, and the depth pass, its pipelines and the swapchain's depth images were made. `false` unless the path is on and started (it is on by default, with stages 0b and 1, which are on by default too; `opaque=0` in the lab property or `StageChoice::Off` in the config opts out) and the device has depth: a device without depth draws the path in runs. The host logs it as `depth=1|0` on the `vulkan=` line while the frame statistics are logged. |
| `VulkanBackend::occlusion_precise` | `pub fn occlusion_precise(&self) -> bool` | Whether the device was made with `occlusionQueryPrecise` enabled: the frame report is on (`RendererConfig::wants_frame_report`) and the device lists the feature. The backend enables no other device feature, and with the report off it enables none. Only then is `FrameReport::hidden_pixels` an exact count. The host logs it as `occlusion_precise=1\|0` on the `vulkan=` line, beside `depth=`, while the frame statistics are logged. |
| `VulkanBackend::last_gpu_ns` | `pub fn last_gpu_ns(&self) -> Option<u64>` | The GPU time of the frame whose timestamps were read last, in nanoseconds: the span from the start of the frame's command buffer (before its uploads, which are in the span unless the frame draws a glass backdrop: they then run in the buffer before it) to the end of its render pass. Each frame's result is read when its slot is recorded again, after the slot's fence wait, so it is the frame drawn `FRAMES_IN_FLIGHT` (2) draws earlier. `None` when the backend does not measure (`VulkanBackend::new` asks for it with `RendererConfig::with_frame_report(true)`), the device cannot give times, the pool could not be made (warning `TimestampPoolFailed`), or before the first result is read. A slot that was not recorded and a result that is not ready give no number, never 0, and the last number stays. Written outside the render pass only, with no timestamp per draw. The span starts when the command buffer starts, not when the render pass does, and the submit makes the buffer wait for the swapchain image only at the colour attachment output stage, so time the GPU spends waiting for the image can fall inside the number. |
| `VulkanBackend::frame_report` | `pub fn frame_report(&self) -> Option<FrameReport>` | The backend's part of the [frame report](#frame-report), or `None` unless the config asked for it (`RendererConfig::wants_frame_report`): then it is one branch and the scene is not walked. `render_ns` is the last submitted frame's CPU time, `gpu_ns` is `last_gpu_ns`, and `cost` is `Scene::cost` of the kept scene on the swapchain's extent (an O(instances) walk that allocates nothing). After a skipped frame the cost is of a scene that was not drawn, while `render_ns` and `gpu_ns` stay as they were. `replay_median_ns` is the [replay mode's](#replay-mode-lab) median, or `None`. `ui_ns` is 0: the host sets it. |
| `VulkanBackend::take_identity_line` | `pub fn take_identity_line(&mut self) -> Option<String>` | The readback check's line that is due, once: `identity stage=<name> differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0\|1>` (for `identity=partial`: `identity stage=partial differing=<n> pixels=<n> pass=<0\|1>`), from the latest check frame. A redraw is a check frame too, so a verdict not yet taken is replaced by the next frame's, except that a failing one is kept over a passing one. Fixed keys and numbers only: never a pixel, a hash or a position. The text is the only allocation of this call. `None` when the check is off or no line is due. The host logs it, once for each wake of its render thread. |
| `VulkanBackend::take_retention_line` | `pub fn take_retention_line(&mut self) -> Option<String>` | The retention check's line that is due, once: `retention images=<n> usage=<flags> kept=<0\|1\|unknown> differing=<n>` for `retain=1`, `retention look images=<n> usage=<flags> frames=<n>` for `retain=look`; one for each swapchain the check ran on. Fixed keys and numbers only: never a pixel. The text is the only allocation of this call. `None` when the check is off or no line is due. The host logs it, once for each wake of its render thread. |
| `VulkanBackend::take_replay_line` | `pub fn take_replay_line(&mut self) -> Option<String>` | The replay line that is due, once: `replay passes=<R> frames=20 median_ns=<n> p10_ns=<n> p90_ns=<n> surface_px=<n>`, made when the window of the last 20 lab frames is full and again after every 20 frames. Fixed keys and numbers only; the text is the only allocation of this call, and a lab frame itself allocates nothing on the Rust heap after the first, which looks up the image's memory type. `None` when replay is off or no line is due. The host logs it. |
| `VulkanBackend::presented_frames` | `pub fn presented_frames(&self) -> u64` | How many frames this backend has presented, draws and redraws alike. A skipped frame, a failed one, and one whose present found the swapchain out of date do not count. Tells the host when a frame it handed over is on screen. |

Why `stale` and `redraw` exist: on rotation Android reports the new size a moment late, so the frame drawn right after a resize can be stretched by the compositor. An app that draws only on change sends no further frame, so the host checks `stale()` after a draw and calls `redraw()` (the Android host retries a bounded number of times).

#### `WAIT_TIMEOUT_NS`

```rust
pub const WAIT_TIMEOUT_NS: u64 = 1_000_000_000;
```

Upper bound, in nanoseconds (1 s), for the fence wait and the image acquire. A wait that times out skips the frame (it is not an error) and reports `FenceTimeout` or `AcquireTimeout`. The bound lets the render thread get back to its loop so the host's stop (called from the Android UI thread in `surfaceDestroyed`) returns well within the ANR limit in the common case. It is not a hard bound: some drivers ignore finite acquire timeouts (seen on Android 11, API 30 to 31), and the idle waits in swapchain recreation, `Drop`, `Backend::purge` and the clear of an atlas before it is freed have no timeout, so a hung GPU can still block.

#### `MAX_PURGE_PRESENTS`

```rust
pub const MAX_PURGE_PRESENTS: u32 = 2;
```

The most times `Backend::purge` presents the kept last scene again, whatever `Purge::presents` asks. It is also capped at the swapchain's image count minus one: the image on screen already shows that frame. At the bound no more presents are made, and the remaining swapchain images keep what they last showed. The presents are best effort: which image the presentation engine hands back is its choice, and the app cannot clear swapchain images itself.

It is defined in `framebind_render::backend` and re-exported at `framebind_render::vulkan`, so both paths name the same constant.

#### `FAILED_FRAME_FOUND_BY`

```rust
pub const FAILED_FRAME_FOUND_BY: u32 = FRAMES_IN_FLIGHT + 1; // 3
```

The number of the frame, counted from a frame whose GPU work the system refuses, by whose draw a backend has found that out and answers `SurfaceLost`: it looks at a frame's result only when it needs that frame's slot again. The host repaints this many frames after a return from the background (D-IOS-24). It is defined in `framebind_render::backend`.

#### Warning kinds

The four named constants are defined in `framebind_render::backend` and re-exported at `framebind_render::vulkan`, so both paths name the same constant.

| Constant | Value | Reported when |
| --- | --- | --- |
| `WARN_RING_OVERFLOW` | `"RingOverflow"` | A scene has more instances than a frame's ring slice; the excess is not drawn |
| `WARN_FENCE_TIMEOUT` | `"FenceTimeout"` | A frame was skipped because its fence did not signal within `WAIT_TIMEOUT_NS` |
| `WARN_ACQUIRE_TIMEOUT` | `"AcquireTimeout"` | A frame was skipped because no swapchain image became available within `WAIT_TIMEOUT_NS` |
| `WARN_EXTENT_MISMATCH` | `"ExtentMismatch"` | A swapchain was created with an extent other than the size passed to `VulkanBackend::new` or `resize` (the surface's extent wins) |
| (no public constant) | `"AtlasRegionBeforeResize"`, `"AtlasRegionInvalid"`, `"AtlasResizeInvalid"` | A bad atlas upload step was ignored; see [`TextureUpload`](#textureupload) |
| (no public constant) | `"OcclusionPoolFailed"` | The frame report is on, the device draws with depth and it could not make the occlusion query pool; the backend draws without it and `FrameReport::hidden_pixels` stays `None` |
| (no public constant) | `"TimestampPoolFailed"` | The backend was told to measure GPU time and the device could not make the timestamp pool; it draws without timing and `last_gpu_ns` stays `None` |
| (no public constant) | `"ReplayUnavailable"` | The config asked for replay mode and the device gives no GPU time, or the lab's objects could not be made; there is no replay |
| (no public constant) | `"ReplayFailed"` | A replay frame failed (an object could not be made, the surface is larger than `MAX_REPLAY_TARGET_BYTES`, a record, submit or wait failed); the lab, and so replay and the readback check, is off from then on, and the user's frame was drawn |
| (no public constant) | `"IdentityUnavailable"` | The config asked for the readback check and the position pipelines (for `coordinates` and `clamp`), the clamped pipelines (for `clamp`) or the lab's objects could not be made, or `partial` was asked for with partial redraw off, or the swapchain could not be made again for it, or has more images than the rotation holds (`MAX_ROTATION_IMAGES`, 8), or `opaque` was asked for without the opaque path started (`RendererStage::OpaquePath` with its stage 1 and its flat pipeline); there is no check. Also counted once for the life of the lab when the opaque check cannot compare a mode on a frame: depth cannot order the frame (it is past `MAX_DEPTH_SEQUENCE`), or the mode's packing does not fit the free bytes of the frame's ring slice, or is not the packing the mode means; that mode gets no verdict and no line. Also counted once, for the first depth frame (the opaque path in depth mode) drawn while a readback check is live, which never draws one (it compares two colour-only pipeline sets that have no depth variants), so depth frames are not checked by it. The partial check draws depth frames. Replay, if asked for, still starts when the pipelines fail, but not when the lab cannot be made. With replay also asked for on a device that gives no GPU time, the lab is made for the check alone (it needs no timestamps) and only `ReplayUnavailable` is counted |
| (no public constant) | `"IdentityFailed"` | A check frame failed (an object could not be made, the surface is larger than `MAX_REPLAY_TARGET_BYTES`, a record, submit or wait failed, or the two buffers could not be compared); the lab, and so the check and replay, is off from then on, and the user's frame was drawn |
| (no public constant) | `"PresentFencesEmpty"` | The device has present fences (`VK_EXT_swapchain_maintenance1`) and a present of a swapchain went without one, because the pool of `MAX_PRESENT_FENCES` was empty or the swapchain's oldest fence did not signal in time; counted once for that swapchain, which is replaced on the device wait. Also counted once when the pool could not be made at all: no present carries a fence |
| (no public constant) | `"RetiredSwapchainLeak"` | A replaced swapchain was leaked, not destroyed, because a fence of its presents did not signal within `WAIT_TIMEOUT_NS`; the backend's drop then leaks the device too |
| (no public constant) | `"AcquiredImageReleaseFailed"` | The semaphore of the acquire of a frame whose submit failed could not be consumed, its image could not be put back, or there was no swapchain to put it back to; the frame loop is poisoned and the host drops the backend |
| (no public constant) | `"RetentionUnavailable"` | The config asked for the retention check and its render pass (for `retain=look`) could not be made, or the swapchain could not be made again with the usage the byte check needs, or `retain=look` was asked for beside a live `identity=partial` check (which makes the swapchain with `TRANSFER_SRC`); there is no check. |
| (no public constant) | `"PartialRedrawUnavailable"` | Partial redraw was chosen (`RendererStage::PartialRedraw` on, with the lab override allowed) and its render pass (the one that loads) could not be made; every frame is drawn in full. |
| (no public constant) | `"DamageHistoryShort"` | With partial redraw chosen, a swapchain has more images than the damage history reaches back (`MAX_DAMAGE_FRAMES`, 8): every frame on it is drawn in full. Noted once for each swapchain (the warning log reports a kind at most once in 600 frames). |
| (no public constant) | `"IdentityRotation"` | `identity=partial` on a swapchain whose surface does not allow `TRANSFER_SRC`: the check reads the backend's own offscreen rotation, which proves LOAD, scissor and history but not that the device keeps its images between frames (retention not proved). Noted once for each swapchain. |
| (no public constant) | `"DepthSequenceFull"` | With the opaque path's sequence numbers on, a frame's highest paint-order number passed `MAX_DEPTH_SEQUENCE` (32,767), so the frame is packed without numbers (`frame_ordering` answers `Runs`). The backend counts it once a frame, when the frame wanted numbers (a depth frame, or an unsplit numbered frame) and they do not fit: a split frame past the limit is drawn in runs in the colour-only pass, an unsplit one is packed plain. A split frame on a device with no depth wants no numbers and counts nothing; with the path off no frame is numbered, so it is not reported. |
| (no public constant) | `"OpaqueSplitSkipped"` | With the opaque path's split on, a frame cut into interiors and strips did not fit its slice of the instance ring, so `pack_split` packed it unsplit, as a frame with the split off is packed (it keeps every quad whole and never an interior without its strips), and the frame is drawn in the colour-only pass. Once for each such frame; the backend counts it when `pack_split` packs a frame unsplit. |
| (no public constant) | `"PictureUploadInvalid"`, `"PicturePendingFull"` | The picture plan refused a picture step; see [`PictureUpload`](#pictureupload) |
| (no public constant) | `"PictureCreateFailed"` | The device could not give a picture create its texture (on Vulkan its image, memory or view): the slot holds no texture and is marked failed ([Pictures on Vulkan](#pictures-on-vulkan), [Pictures on Metal](#pictures-on-metal)) |
| (no public constant) | `"PictureMissing"` | A frame drew a picture whose slot holds no texture: nothing is drawn for it and its slot is marked failed; counted once a frame |
| (no public constant) | `"PositionPipelinesFailed"` | `RendererStage::PositionCoordinates` is on (it is by default) and the device could not make its pipelines; the backend draws with today's and the surface starts |
| (no public constant) | `"RendererStageNeeds"` | The config chose `RendererStage::ClampedClip` `On` (`StageChoice::On`, or `clamp=1`) with `PositionCoordinates` opted out, and the stage is ignored: the clamped pipelines derive their coordinates from the position. Stage 1 at its default under that opt-out is off with no warning. Also counted when `RendererStage::OpaquePath` is on, at its default or chosen `On` (`StageChoice::On`, or `opaque=1`), with `ClampedClip` opted out, or with `PositionCoordinates` opted out (which turns stage 1 off in effect): the strips are clamped quads, so the stage is not used (the maintainer, 2026-11-30: stage 2 always warns). Opting out of stage 2 too counts nothing for it. Also counted once when the config asked for incremental present (`with_incremental_present(true)`, or `present=1`) with the lab override allowed and `RendererStage::PartialRedraw` not on: the present's rectangles need the stage, so incremental present is not used. The backend draws as with that stage, or incremental present, off and counts one warning for each start |
| (no public constant) | `"ClampedPipelinesFailed"` | `RendererStage::ClampedClip` and `PositionCoordinates` are on (both are by default) and the device could not make the clamped pipelines, or the position pipelines had failed. The backend keeps drawing with the pipelines it had (today's or the position ones) and counts one warning for each start |
| (no public constant) | `"OpaquePipelineFailed"` | The opaque path was on and the device could not make its flat pipeline (`opaque_runs`). The packer then numbers nothing. |
| (no public constant) | `"DepthModeFailed"` | The opaque path was on and the device could not give its depth mode: the probe image, the depth pass, a depth pipeline or a swapchain's depth images failed. The backend keeps the mode it had, runs, and draws no frame with depth. A device that reports no D16 attachment or no lazily allocated memory type for a transient D16 image draws in runs with no warning. It is counted once when the lab asked for depth (`depth=1`, `RendererConfig::with_depth(true)`) and the device has none (no D16 attachment or no lazily allocated memory type for a transient D16 image): the key is ignored and the mode is runs. |

### Pictures on Vulkan

`vulkan/pictures/` holds the picture slots: one texture of its own for each slot, in a table of `MAX_PICTURE_TEXTURES` entries made once. A texture is an image of the picture's size (`R8G8B8A8_UNORM`, or `R8G8B8A8_SRGB` under `RendererStage::PictureSrgbTexture`), its device-local memory, its view and a descriptor set of its own of the glyph atlases' layout (the texture at binding 0, the nearest and linear samplers at 1 and 2). The picture pipelines (one for each pipeline set and one for pass B) are made with their sets, with the glyph pipeline layout, so a set that exists always has its picture pipeline.

- **Queue.** Each frame's uploads, and a purge's, go through the picture plan first (its warnings counted), then the atlases' steps are trimmed as before.
- **Create.** The pixels follow the colour atlas's bytes in the frame's staging buffer, each at a multiple of 4, and the staging slot counts them as written, so D-SEC-08's wipe at the slot's next use covers them. The create takes a free set, makes the image, writes the set and records, before the frame's render pass, the copy from staging and a barrier to shader reads. A create the device refuses (image, memory or view) counts `PictureCreateFailed`, marks its slot failed, puts the set back and takes the slot out of the plan, since the image cache takes a failed slot back with no release.
- **Draw.** A picture batch binds the picture pipeline, and before each run of one slot a texture step binds the slot's set and pushes the viewport and the texture's width and height (`atlas_size`). A picture of a slot with no texture draws nothing. When the slot was never created, or its create failed, the app's frame counts one `PictureMissing` and marks the slot failed (a lab pass counts nothing); a slot a release freed, with no create since, is no failure and counts nothing, so the purge's present of the kept scene after the releases warns nothing. The failed slots leave in `FrameStats::failed_pictures` of the next draw or redraw that succeeds.
- **Release.** The texture is cleared to zero in the frame's command buffer, after every earlier read of it (the barrier waits for the fragment stage of earlier commands, an earlier frame still in flight included), then waits with its set in a deferred list of `MAX_DEFERRED_PICTURES` (128) entries, made once, until the fence of the frame that recorded the clear has signalled; then the texture is destroyed and its set freed. A set travels with its texture, so a create never rewrites a set a pending command buffer bound: the pool holds `PICTURE_DESCRIPTOR_SETS` (256), one for each slot and one for each deferred entry. With two frames in flight a slot can wait twice (released and created in one frame, released again in the next), so a release that finds the list full first waits for the fence of the oldest entry's frame and destroys that frame's entries.
- **Purge.** After the purge's idle wait succeeds, its picture step (`PurgeOps::free_released_pictures`, after the ring and staging wipe) clears, in one submission of its own that it waits for, every deferred texture and the slots whose release is still queued (no frame of the purge drew it, for example with no swapchain), then frees them all and takes those releases out of the queue. The deferred ones are cleared again because the frame that recorded their clear may not have been submitted (its present failed). A live slot the core did not release keeps its texture: a create made after the releases is the core's to keep. When that clear fails nothing is freed, the purge returns the error, and the textures stay until the drop's clear.
- **Drop.** After an idle wait that succeeded, every texture, live and deferred, is cleared with the glyph atlases and then destroyed; after a lost device the textures are destroyed without the clear (D-SEC-11). The pool goes with them.

### Renderer config

```rust
pub struct RendererConfig { /* private */ }   // #[non_exhaustive], Copy, Debug, PartialEq, Eq, Default
pub enum RendererStage { PositionCoordinates, ClampedClip, PartialRedraw, OpaquePath }  // #[non_exhaustive]
pub enum StageChoice { Default, On, Off }       // #[non_exhaustive]
pub enum IdentityCheck { Coordinates, SelfCheck, Clamp, Partial, Opaque }  // #[non_exhaustive]
pub enum RetentionCheck { Bytes, Look }            // #[non_exhaustive]
```

In `framebind_render::renderer_config`, and re-exported by `framebind_core` and `framebind_android`. What an app asks of the renderer. `RendererConfig::new()` (also `Default`; `const`) makes no choice and measures nothing: every stage follows its state, so stages 0b and 1 draw (they are in the Default state) and the stages in the Lab state stay off.

| Method | Behaviour |
| --- | --- |
| `RendererConfig::new()` | Every stage follows its state (on in the Default state, off in the Lab state), no frame report. |
| `with_stage(stage, choice)` | A copy with the choice for `stage` set; a later call for the same stage replaces the earlier. |
| `with_frame_report(bool)` | A copy that measures the frame report: the backend writes GPU timestamps ([`VulkanBackend::last_gpu_ns`](#other-methods)) where the device can give times, and makes a [`FrameReport`](#frame-report) of the frames it draws. |
| `with_lab_override(bool)` | Only in a build with the crate's feature `lab`. A copy that allows the lab property to change the config. Off by default; an app that ships to users leaves it off. |
| `with_replay_passes(u8)` | Only in a build with the crate's feature `lab`. A copy that asks for the lab's [replay mode](#replay-mode-lab) with that many passes a frame. Honoured only with `with_lab_override(true)` and on a device that gives GPU time; 0, or a number above `MAX_REPLAY_PASSES` (64, public), is off. The lab property's `replay` key sets it. There is no reader: only the backend reads it. |
| `with_identity_check(IdentityCheck)` | Only in a build with the crate's feature `lab`. A copy that asks for the lab's [readback check](#readback-check-lab). Honoured only with `with_lab_override(true)`. The lab property's `identity` key sets it. There is no reader: only the backend reads it. Public because `framebind-android` sets it from the property; `IdentityCheck` is public for the same reason. |
| `with_retention_check(RetentionCheck)` | Only in a build with the crate's feature `lab`. A copy that asks for the lab's [retention check](#retention-check-lab). Honoured only with `with_lab_override(true)`. The lab property's `retain` key sets it. There is no reader: only the backend reads it. Public because `framebind-android` sets it from the property. |
| `with_glass_drawn_again(bool)` | Only in a build with the crate's feature `lab`. A copy that asks for every glass backdrop to be drawn and blurred again in every frame, and for the replay passes to run after the frame, where they draw its glass ([replay mode](#replay-mode-lab)). Honoured only with `with_lab_override(true)`, and by the Vulkan backend only. A surface over a secret stays its solid fallback, and the glass pass keeps its budget. The lab property's `glass=again` sets it. There is no reader: only the backend reads it. |
| `with_depth(bool)` | Only in a build with the crate's feature `lab`. A copy with the opaque path's depth choice: `false` forces runs on a device that has depth, `true` asks for depth. Honoured only with `with_lab_override(true)`, and only with `RendererStage::OpaquePath` in use. A device without depth ignores `true`, and the backend counts one `DepthModeFailed` warning. Without a call the device decides and counts nothing. The lab property's `depth` key sets it. There is no reader: only the backend reads it. Public because `framebind-android` sets it from the property. |
| `with_incremental_present(bool)` | Only in a build with the crate's feature `lab`. A copy that asks for incremental present (`VK_KHR_incremental_present`), for a lab check of the damage the compositor receives. Honoured only with `with_lab_override(true)`, with `RendererStage::PartialRedraw` on, and on a device that lists the extension; otherwise a present chains no region, as without a call. With the lab override and `true` but the stage not on, the backend counts one `RendererStageNeeds` warning. A device that does not list the extension counts nothing. The lab property's `present` key sets it. There is no reader: only the backend reads it. Public because `framebind-android` sets it from the property. |
| `with_backend_preference(BackendPreference)` | A copy with the backend the app would rather draw with, on a platform that has more than one: Windows (Direct3D 11 and Vulkan). A later call replaces it; it changes no stage. Every other platform has one backend and ignores it. |
| `backend_preference()` | The recorded preference; `BackendPreference::Default` for a new config. |
| `stage_choice(stage)` | The recorded `StageChoice`, before it is read against the stage's state. |
| `is_stage_on(stage)` | The choice read against the stage's state: `Default` is on only for a stage that is on by default. |
| `wants_frame_report()`, `allows_lab_override()` | The two flags; `allows_lab_override` only in a build with the feature `lab`. |

`BackendPreference` (`#[non_exhaustive]`): `Default`, the platform's order (on Windows hardware Direct3D 11, then Vulkan, then WARP); `Direct3D`, that order whatever the platform's is; `Vulkan`, Vulkan, then hardware Direct3D 11, then WARP. The Windows host tries the backends in that order ([`host-contract.md`](../host-contract.md), Windows, rendering); with the lab override the lab property's `backend` key names the one backend a run draws with. Direct3D 11 is the [Direct3D 11 backend](#direct3d-11-backend); a build with no Direct3D bytecode answers `Unsupported` for it, and the host goes on to Vulkan.

An Android app passes the config with `AppConfig::with_renderer` ([`framebind-android`](framebind-android.md)); the host hands it to `VulkanBackend::new` each time a surface is created.

#### Replay mode (lab)

For the lab only (the crate's feature `lab`): GPU time with the GPU kept busy, so the clock stays high and time tracks work. With replay on, each frame draws its scene R more times into an offscreen image of the surface's size and the swapchain's format, each pass cleared first and timed with two GPU timestamps; then the frame the user sees is drawn as before. It runs only with `with_lab_override(true)` and `replay=<R>` in the lab property (`debug.framebind.renderer`, R from 1 to `MAX_REPLAY_PASSES`, 64) or `with_replay_passes(R)`, and only where the device gives GPU time. A missing override, or a count of 0 or above 64, is silent: `BackendChoices` gives 0 passes and replay is off. When replay is asked for and the device gives no GPU time, or the lab's objects cannot be made, the backend counts one `ReplayUnavailable` warning. With replay off nothing is made and a frame records what it did before. With the opaque path in depth mode the lab has a second pass, the swapchain's colour-plus-depth pass with the lab pass's final layout, and a lab frame that draws a depth frame has a D16 image of its own (memory from the lazily allocated type only, not stored) beside its colour image, so replay draws depth frames too; in runs mode there are no depth frames, and the lab has no depth pass and no depth image.

- The median of a frame's R pass times is one number; the last 20 frames' numbers form a window. Once it is full, `FrameReport::replay_median_ns` holds the window's median (the mean of the two middle values for an even count, a half rounded up), and `VulkanBackend::take_replay_line` gives, once for every 20 lab frames, `replay passes=<R> frames=20 median_ns=<n> p10_ns=<n> p90_ns=<n> surface_px=<n>` (the 10th and 90th percentiles by nearest rank). The Android render thread logs it. Fixed keys and numbers only.
- The offscreen image exists only inside one draw. It is cleared to zero, the draw waits for it, and then it is freed, so freed memory holds no rendered frame, except after a lost device (the wait failed and nothing ran to the clear). When the wait fails and the device cannot be waited idle, the image and the lab are kept in the backend (`stranded_lab`), and its drop destroys them after its own idle wait. The image is at most 64 MiB (`MAX_REPLAY_TARGET_BYTES`); a larger surface counts one `ReplayFailed` warning. The pass uses the swapchain's render pass with another final layout, so every pipeline draws into it. A lab frame allocates nothing on the Rust heap after the first, which looks up the image's memory type.
- The passes use the frame's own instances and the atlases as the earlier frames left them: a glyph uploaded by the frame itself is not in them yet, and an atlas that holds no pixels is not sampled.
- **Glass.** The passes run before the frame, when its backdrops are not drawn yet, so a frame under replay draws every glass surface as its solid fallback. With `glass=again` (`with_glass_drawn_again(true)`) they run after the frame was submitted, from the backdrops it drew: the frame and the passes draw its glass, every backdrop is drawn again in every frame, and the line ends in ` glass_median_ns=<n> glass_p10_ns=<n> glass_p90_ns=<n>`, the GPU time of the glass pass alone (the page, the shrink and the blur) over the line's 20 frames. Each is `--` when one of those frames gave no time: in the first line, and once the pass has ended for the session. A pass with glass less a pass without it is the composite. `scripts/glass-weight.sh` works the glass weight of the cost model out of the two ([testing guide](../guides/testing.md), section 14).
- A failed lab frame counts one `ReplayFailed` warning and ends the lab, so replay and the readback check are both off; the user's frame is drawn. A replay line or a readback verdict that was due and not yet taken moves to the backend before the lab goes, and `take_replay_line` and `take_identity_line` still give it once.
- The Vulkan path ran on the Poco X8 Pro in the renderer's final round (2026-11-26 to 27; `benchmarks/results/android/2026-11-27-poco-round-sitting2.md`); the NDK clippy line compiles it, and the window, the statistics, the pass times, the line and the choices are tested on the host.

#### Readback check (lab)

For the lab only (the crate's feature `lab`): it shows on the device that two pipeline sets give the same pixels, or differ within an accepted bound. It runs only with `with_lab_override(true)` and `identity=coordinates`, `identity=self` or `identity=clamp` in the lab property (or `with_identity_check`); a missing override is silent. (`identity=partial` is a different check, with its own line: [Partial redraw check](#partial-redraw-check-lab).) On each frame drawn, the backend draws the frame's scene twice into an offscreen image of the surface's size, copies each result to a host-visible buffer, compares the two buffers on the render thread, and the render thread logs `identity stage=<name> differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0|1>` (`VulkanBackend::take_identity_line`) once for each of its wakes: the latest verdict, so a redraw in the same wake replaces a verdict not yet logged, except that a failing verdict is kept over a passing one. The line holds counts only: never a pixel, a hash or a position.

- `IdentityCheck::Coordinates` compares today's interpolated pipelines (set A) with stage 0b's position pipelines (set B). It passes when no channel of any pixel differs by more than 4 levels and at most 0.15% of the surface's pixels differ (`MAX_DEVICE_CHANNEL_DELTA` and `MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND`; at most 5,241 pixels at 1268 by 2756, at most 3,888 at 1080 by 2400). The bound was set from one device, the Poco X8 Pro (Mali-G720), on 2026-11-27 (D-RENDER-15); the reference renderer's own tests keep their bound of 1 level and 0.1%. If the position pipelines cannot be made, the check counts `IdentityUnavailable` and stays off.
- `IdentityCheck::SelfCheck` compares set A with itself, the harness's own check: it passes only when the two images are byte for byte equal. Set A is always today's pipelines, also while stage 0b is on.
- `IdentityCheck::Clamp` (`identity=clamp`) compares stage 0b's position pipelines with the clamped pipelines of `RendererStage::ClampedClip`, and passes only when the two images are byte for byte equal. The check makes the clamped pipelines at start, also when `ClampedClip` is opted out; if it cannot make them or the position pipelines, it counts one `IdentityUnavailable` warning and draws without the check.
- With the opaque path on, a runs frame draws its interiors flat in both sets, so these checks compare the sets on the strips and the other primitives; a strip's clip has integer edges, so the clip-tested and clamped quad shaders give it the same pixels. A depth frame is skipped, with or without a lab depth pass (`IdentityUnavailable`, once): both sets are colour-only pipeline sets with no depth variants, so neither can draw it. Stage 2 is on by default, so on a device with depth every app frame is a depth frame and these checks (`coordinates`, `self`, `clamp`) have nothing to compare: run them with the opaque path opted out (`opaque=0`).
- `IdentityCheck::Opaque` (`identity=opaque`) is the check of stage 2: stage 1's drawing of an app frame (the scene packed unsplit, the clamped set, the colour-only pass) against `RendererStage::OpaquePath`'s drawing of the same frame with depth (packed split and sequenced, pass A then pass B in the lab's depth pass) and in runs (packed split, not sequenced, the colour-only pass), each a byte for byte comparison (`check_passes`). It needs the opaque path started (stage 1 on, the flat pipeline made); without it the backend counts one `IdentityUnavailable` at start and makes no lab for it. It packs its own three frames, so it runs on every app frame of the lab's own kind, a depth frame included (the readback checks above skip a depth frame). The depth comparison needs the lab's depth pass and the depth pipelines, so it exists in depth mode only: in runs mode, or with `depth=0`, the check compares stage 1 with runs only. One line for each comparison names its ordering, `identity stage=opaque order=depth|runs differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0|1>` (counts only; the two lines of one wake are one log string with a line break between them; no script parses it). A mode whose packing is not the layout it means (depth on a frame past `MAX_DEPTH_SEQUENCE`, a split frame that did not fit and was packed unsplit, a frame that dropped instances) or does not fit gets no verdict, counts one `IdentityUnavailable` for the lab and is never printed as a pass. The three packings are written in the unused tail of the app frame's own ring slice (no new instance buffer): the check runs before the frame's command buffer is recorded and waits for its own fence, so no submission reads the tail then, and the frame's draws read only the arrays they packed; the packings go through the one packer with an ask of their own, with no damage tracker, and the tail is zeroed at the end of every check frame whose lab fence was waited on, or, when the lab ended with the GPU possibly still using it, right after the next successful wait on the slot's fence. Its image has a depth half in depth mode (D16, lazily allocated memory only, not stored) and one command buffer holds all draws; it reads back two buffers, or three with the depth comparison (at most four times `MAX_REPLAY_TARGET_BYTES` for a frame), which are wiped and freed with the image on every path, or kept in the lab and wiped by its destroy when the GPU may still use them.
- One check frame makes an image and two buffers of the surface's size, 41.9 MB on the Poco (3 times 13,978,432 bytes), and frees them before the draw returns. The buffers have `TRANSFER_DST` usage and are in `HOST_VISIBLE | HOST_CACHED` memory where the device has it (the host reads 14 MB from each, which uncached memory does slowly), else `HOST_VISIBLE | HOST_COHERENT`; a cached type that is not coherent is invalidated after the fence wait and flushed after the wipe. The image goes from `COLOR_ATTACHMENT_OPTIMAL`, where the lab pass leaves it, to `TRANSFER_SRC_OPTIMAL` by an explicit image barrier before each copy. The image is cleared to zero in the same command buffer after both copies; both buffers are wiped before they are freed. When the wait fails and the device cannot be waited idle, they are kept in the lab with the image and destroyed by the backend's drop. On the Rust heap a check frame allocates two `Vec`s (the memory-type lookup of each buffer), plus the image's lookup on the first lab frame or when its requirements change (the lab caches it), and, when the line is taken, its text.
- The check shares the replay mode's lab: a failed check frame counts `IdentityFailed` and ends it, so replay is off too. A lab for the check alone has no query pool and needs no GPU time.
- The Vulkan path ran on the Poco X8 Pro in the renderer's final round (2026-11-26 to 27; `benchmarks/results/android/2026-11-27-poco-round-sitting2.md`); the NDK clippy line compiles it, and the bound, the verdicts, the line, the choice of sets and the failure decisions are tested on the host.

#### Retention check (lab)

For the lab only (the crate's feature `lab`): it asks whether a swapchain image keeps its content from its present to its next acquire on this device, which partial redraw needs. It runs only with `with_lab_override(true)` and `retain=1` or `retain=look` in the lab property (or `with_retention_check`); without them nothing exists, and the swapchain has `COLOR_ATTACHMENT` usage only.

- One check runs on each swapchain, after the app's first draw or redraw on it. The backend draws the kept scene a few times in a row, the way a purge presents it; every frame is presented before the next image is acquired. The first frame is the marker (the app's frame replaced by an empty scene cleared to magenta, or green when the app's background is magenta), the next frames are fillers (an empty scene cleared to blue, or yellow when the marker is blue, never the marker's colour), and the check ends when the marker's image index is acquired again, or after `MAX_RETENTION_FRAMES` (8) frames with `kept=unknown`. The check's frames are never the app's scene, so a lost image that comes back holding one of them cannot read as the marker; the one residual case is garbage that is exactly the marker colour at every compared pixel. The byte check draws the app's scene once more when it ends.
- `RetentionCheck::Bytes` (`retain=1`) makes the swapchain with `TRANSFER_SRC` usage where the surface's `supportedUsageFlags` has it. The frame that acquires the marker's image copies it to one host buffer before it draws into it (the copy waits at the colour attachment output stage, where the submit waits for the acquire semaphore, and moves the image from `PRESENT_SRC_KHR` to `TRANSFER_SRC_OPTIMAL` and back). The buffer is read in place, compared with the marker colour, wiped and freed in the same draw. The line is `retention images=<n> usage=<flags> kept=<0|1|unknown> differing=<n>`; `usage` is the surface's `supportedUsageFlags` as a number, `differing` the pixels whose red, green or blue differs from the marker (0 when nothing was compared). Without `TRANSFER_SRC` in the surface's flags the check logs `kept=unknown` and draws nothing.
- `RetentionCheck::Look` (`retain=look`) keeps the swapchain the app has. It draws the marker, then frames that load each image (a barrier from `PRESENT_SRC_KHR` to `COLOR_ATTACHMENT_OPTIMAL` with colour read and write access, then a `LOAD` pass with a render area of one pixel and no draw; the pass has the swapchain pass's dependency, so it is compatible with the swapchain's framebuffers); an image never drawn so far gets a marker frame instead. Nothing is captured: the person at the phone looks once, and the marker colour stays on the screen when the images keep their content. The line is `retention look images=<n> usage=<flags> frames=<n>`, or, when it did not finish, `retention look images=<n> usage=<flags> frames=unknown reason=<word>`, where the word is `no_transfer_usage`, `bound_reached`, `frame_failed`, `copy_failed`, `image_unavailable` or `buffer_stranded`. The byte check's unknown keeps its own form, `kept=unknown differing=0`.
- The byte check runs on a swapchain with `TRANSFER_SRC`, which a driver may allocate differently from production; the look check runs on the production swapchain. Neither proves that a device keeps content under every condition (D-RENDER-20). With `identity=partial` live, `retain=look` is dropped and the backend counts one `RetentionUnavailable`: the partial check makes the swapchain with `TRANSFER_SRC` as well, so the look would not be on the production swapchain.
- A copy or a barrier that cannot be set up never fails the app's frame: the frame is drawn as an ordinary one and the check ends with `kept=unknown`. Any error from a frame of the check is returned from `draw` or `redraw` in place of the app frame's `Ok`, so the host sees it: a poisoned frame loop, an acquire still out of date after a new swapchain (`RenderError::OutOfDate`), or a swapchain that could not be made again. A frame that is only skipped is drawn again within `MAX_CHECK_DRAWS` (10, private).
- A new swapchain (a rotation, a return from the background) drops a check that is still running and arms a new one. One made while the check's frames are being drawn gives the new check a fresh `MAX_CHECK_DRAWS`, at most `MAX_CHECK_REARMS` (2, private) times. While a copy buffer is stranded (a wait failed with the device not idle) no check is made: each swapchain reads `kept=unknown`. The check runs only while a scene is kept. The lab's replay and readback passes run only for the app's own frames (the ones the app draws and the one the byte check draws after it), and skip the marker, the fillers, the copy frame and the held frames.
- The 8-frame bound holds for a swapchain of at most 8 images (twice the image count for at most 4). The Poco's `minImageCount` is not recorded, so whether 8 is enough there is not verified; the `images=` reading of the final phone round decides it.
- The Vulkan path ran on the Poco X8 Pro in the renderer's final round (2026-11-26; `benchmarks/results/android/2026-11-26-poco-round-sitting1.md`); the NDK clippy line compiles it, and the sequence, the bound, the verdicts, the line, the usage choice, the barrier plan, the key gating and the wipe are tested on the host.

#### Partial redraw check (lab)

For the lab only (the crate's feature `lab`): it asks whether a frame drawn by [`RendererStage::PartialRedraw`](#renderer-stages) (a region redrawn with a pass that loads, on an image that kept an earlier frame) equals the same frame drawn in full. It runs only with `with_lab_override(true)`, `partial=1` and `identity=partial` in the lab property (or `with_stage(PartialRedraw, On)` and `with_identity_check(IdentityCheck::Partial)`). Without the stage the backend counts one `IdentityUnavailable` warning and draws without the check, so a passing line always means that partial redraw drew the frame.

- With the opaque path in depth mode every app frame is a depth frame, and a depth frame takes the whole surface, so the frame the backend drew is already a full redraw and the comparison could not fail. The check never reads a depth frame: it skips it and counts one `IdentityUnavailable` (once). The opaque path is on by default, so on a device with depth the check compares nothing unless the run opts out of the opaque path (`opaque=0`) or forces runs (`depth=0`), whose frames keep their region.
- For each frame the app draws, the frame's own command buffer records, after the frame's pass: a copy of what the backend drew to a host buffer, the same scene drawn in full into the lab's offscreen image with the pipeline set the frame used, its copy to a second buffer, and the clear of the offscreen image to zero. The full redraw comes after the frame's uploads in the same command buffer, so it samples the atlas the frame sampled. Right after the submit the backend waits for the frame's fence, compares the two buffers, and logs `identity stage=partial differing=<n> pixels=<n> pass=<0|1>` (`VulkanBackend::take_identity_line`, with the rules of the [readback check](#readback-check-lab): the latest verdict for each wake, a failing one kept over a passing one). It passes only when the images are byte for byte equal. Counts only: never a pixel, a hash or a position. Both buffers are wiped and freed in the same call.
- **From the swapchain.** The swapchain is made with `TRANSFER_SRC` usage (lab only) where the surface's `supportedUsageFlags` has it, which is not the production swapchain, so `retain=look` is dropped in the same run. The frame's pass is then the lab's, which ends in `COLOR_ATTACHMENT_OPTIMAL` (the pass that loads has the same end), so the copy follows the pass through an ordinary barrier (`COLOR_ATTACHMENT_OPTIMAL` to `TRANSFER_SRC_OPTIMAL`), and a second barrier leaves the image in `PRESENT_SRC_KHR` for the present. This proves LOAD, scissor and history on the image the device hands back, which includes that the device keeps the image between frames on this swapchain: a lost image would make the redraw differ. The swapchain has `TRANSFER_SRC` usage, which a driver may allocate differently from the production swapchain (compression, for example), as for the retention check's byte mode, so this is not a proof for the production swapchain.
- **The fallback.** Where the surface does not allow `TRANSFER_SRC`, the backend keeps its own offscreen images, one for each swapchain image (at most `MAX_ROTATION_IMAGES`, 8; a swapchain with more ends the check with `IdentityUnavailable`), each the surface's size (about 14 MB on the Poco), lab only. Each frame is also drawn into the image of the acquired image's index with the same plan as the swapchain (LOAD and scissor, so each follows the history of its swapchain image), and that image is the one compared. While the depth mode is depth each rotation image also has a depth image of its own (lazily allocated memory only), a view and a second framebuffer, and a depth frame, which is full damage, is drawn into it with the lab's depth pass. A rotation image follows its swapchain image's history only through the frames the check draws into it, and any app frame the check failed to record moves that history without it. The check keeps one stale flag for each rotation image, set by such a frame, and the next armed frame on a stale image is a refresh: its rotation pass clears, nothing is compared or noted for the frame, and the flag is cleared once the frame's fence was waited on. A new swapchain's rotation has no stale image, because a new swapchain starts with full damage. This proves LOAD plus scissor plus history, **not retention**: nothing takes these images away between frames. The backend counts one `IdentityRotation` warning for each swapchain on this path, and a device read this way is recorded as "retention not proved". The rotation images are cleared to zero on the GPU before they are freed: when the swapchain is made again, when the lab ends, when the backend drops, and after a purge.
- A failed check frame (an object cannot be made, a wait fails, the buffers cannot be compared) counts `IdentityFailed` and ends the lab, as the readback check's does; the frame itself is drawn and presented. A frame whose pass was swapped for the lab's but whose copy could not be recorded is moved to `PRESENT_SRC_KHR` by a barrier of its own, joins no history (the next frame is full damage) and ends the check the same way, so no frame is presented in the lab pass's layout. Each check frame makes an offscreen image and two buffers of the surface's size (41.9 MB on the Poco), and frees them before the submit returns.
- The Vulkan path ran on the Poco X8 Pro in the renderer's final round (2026-11-26 to 27; `benchmarks/results/android/2026-11-27-poco-round-sitting2.md`); the NDK clippy line compiles it, and the choices, the source, the barrier plan, the rotation's plan, the stale flags and the refresh role, the verdict and the line are tested on the host.

### Renderer stages

A stage is a renderer change built behind a `StageChoice`, so a device can compare it with today's drawing. Each is in one state, and the state decides what `StageChoice::Default` means:

| State | `StageChoice::Default` means | `On` / `Off` | Record |
| --- | --- | --- | --- |
| Lab | off | `On` turns it on | the table row below, with the date |
| Default | on | `Off` opts out | `CHANGELOG.md` entry (a behaviour change; how to opt out); a decision |
| Settled | on | ignored; the variant is `#[deprecated]` with a note | `CHANGELOG.md` entry |
| Removed | on | the variant is gone (a pre-1.0 minor, D-API-12) | `CHANGELOG.md` entry: delete the `with_stage` call |

A choice exists only between two states that both keep every security property: the glyph and staging wipes, `FLAG_SECURE`, every bound of `docs/architecture.md` §14 and masking.

| Stage | State | Since | Lab key |
| --- | --- | --- | --- |
| `RendererStage::PositionCoordinates` (stage 0b) | Default | 2026-11-28 | `coordinates=0\|1` (`0` opts out) |
| `RendererStage::ClampedClip` (stage 1) | Default | 2026-11-29 | `clamp=0\|1` (`0` opts out) |
| `RendererStage::PartialRedraw` (stage 3) | Lab | 2026-11-26 | `partial=0\|1` |
| `RendererStage::OpaquePath` (stage 2) | Default | 2026-11-30 | `opaque=0\|1` (`0` opts out), `depth=0\|1` |
| `RendererStage::PresentTiming` (F7) | Default | 2026-12-08 | `timing=0\|1` (`0` opts out: no extension, no wanted present time) |
| `RendererStage::PictureSrgbTexture` (pictures' colour form S) | Lab | 2026-12-19 | `picture_srgb=0\|1` |

`RendererStage::ClampedClip` needs `PositionCoordinates`, which is on by default: with `PositionCoordinates` opted out (`StageChoice::Off`, or `coordinates=0`) the clamp is ignored. Stage 1 at its default follows stage 0b out: it is off and stage 1 counts nothing. Stage 2 (on by default) then counts one `RendererStageNeeds` warning, so an app that opts out of stage 0b alone counts one, and counts none only when it opts out of `RendererStage::OpaquePath` too. The backend counts one `RendererStageNeeds` warning only when the app chose stage 1 `On` (`StageChoice::On`, or `clamp=1`) beside the opt-out. Stage 1 moved from Lab to Default on 2026-11-29 (D-RENDER-17): a new config draws the quad, shadow, glyph and colour-glyph kinds with the clamped pipelines and the lines inside their clip with the clamped line shader, the pixels are byte for byte those of stage 0b (`identity=clamp`: 0 failing of 2,241 checks on the Poco X8 Pro), and `.with_stage(RendererStage::ClampedClip, StageChoice::Off)` keeps stage 0b's position pipelines with the fragment clip test. Stage 0b moved from Lab to Default on 2026-11-28 (D-RENDER-15): the position pipelines are what a new config draws with, at most 4 levels per channel on at most 0.15% of the pixels from the interpolated coordinates (measured on the Poco X8 Pro), and `.with_stage(RendererStage::PositionCoordinates, StageChoice::Off)` keeps today's interpolating pipelines.

`RendererStage::OpaquePath` needs stage 1, which needs stage 0b: the strips of a quad are clamped quads, drawn by the clamped quad shader. With `ClampedClip` opted out, or with `PositionCoordinates` opted out (which turns stage 1 off with it), the stage is not used and the backend counts one `RendererStageNeeds` warning for it, at its default and chosen `On` alike (the maintainer, 2026-11-30: stage 2 always warns, where stage 1 follows an opt-out of stage 0b without a warning): `coordinates=0` or `clamp=0` alone turns stage 2 off and counts one, `opaque=0` beside it counts none, `coordinates=0` counts one (stage 2; stage 1 at its default follows stage 0b out without a warning), and `opaque=1,clamp=1,coordinates=0` counts two (stage 1, which was chosen `On`, and stage 2); with both on but the clamped pipelines not in use (the device could not make them: `ClampedPipelinesFailed`), the stage is not used and nothing more is counted. It needs no lab override, as `ClampedClip` needs none: unlike partial redraw it relies on no property that a device has to be asked for, because depth is chosen from what the device reports (a D16 attachment and a lazily allocated memory type). The packer's numbering, its splitting and the backend's pipelines read one answer (`RendererConfig::opaque_path_plan`), so they are on together or not at all. With the stage on and in use the backend makes the flat pipeline, chooses the depth mode once and numbers the instances in paint order. The depth mode is chosen from what the device reports: depth where it has D16 as a depth attachment and a lazily allocated memory type for a transient D16 image (the depth images are transient and come from the lazily allocated type only; on the Poco X8 Pro the settled GPU memory was 80.5 MiB with depth, against 80.4 with every switch off and 80.5 with stage 1), runs everywhere else. In runs the packer splits each batch into runs that keep painter's order, so no hidden work is removed, and the backend counts nothing: a device without lazily allocated memory is not a failure. The lab's depth key is `depth=0|1` (`RendererConfig::with_depth`): `depth=0` forces runs on a device that has depth; `depth=1` asks for depth, and a device without it ignores the key and the backend counts one `DepthModeFailed` warning. Neither key does anything with the stage not in use, and both are read only with the lab override. `identity=opaque` is its readback check (see [Readback check](#readback-check-lab)). Stage 2 moved from Lab to Default on 2026-11-30 (D-RENDER-18): a new config draws the interior of each opaque quad with an opaque pipeline with depth where the device has depth and in runs elsewhere, and the edges as strips with the clamped quad shader; the pixels are byte for byte those of stage 1 (`identity=opaque`: 0 failing of 5,091 checks on the Poco X8 Pro, in both modes and both themes), and `.with_stage(RendererStage::OpaquePath, StageChoice::Off)` keeps the clamped pipelines drawing each quad whole.

`RendererStage::PartialRedraw` exists only in a build with the feature `lab`. It needs no other stage. It needs the lab override: the backend turns the path on only when the config allows the lab override (`with_lab_override(true)`) and the choice is `On` (the lab property's `partial=1`, or `with_stage`); `On` without the override is ignored, because the path draws over pixels the swapchain image kept from an earlier frame and whether a device keeps them is asked by the [retention check](#retention-check-lab), device by device (no production rule is built, so no device runs the path outside the lab). With the stage on, a frame redraws only the region that changed since its image was last drawn, with a render pass that loads, `FrameReport::damage_pixels` counts the pixels each frame redraws, and `identity=partial` checks the frame against a full redraw. `VK_KHR_incremental_present` stays off with the stage on: its enabling is a choice of its own, which only `with_incremental_present(true)` (the lab property's `present=1`) turns on, with the stage on, the lab override allowed and a device that lists the extension. It is a lab check of the damage the compositor receives (`dumpsys SurfaceFlinger`), not a production switch, because the rectangles' coordinates after a rotation are not confirmed on a device and a wrong region leaves stale pixels. A depth frame of the opaque path takes the whole surface (the region pass has no depth attachment), and stage 2 is on by default, so on a device with depth the stage redraws the whole surface every frame, while it still hashes the damage, unless the opaque path is opted out (`opaque=0`) or forced to runs (`depth=0`, whose frames keep their region). This is a cost of stage 2's default, recorded in D-RENDER-20; the chosen fix, not built yet, is that a frame that redraws only a region draws without depth, in runs.

`RendererStage::PictureSrgbTexture` exists only in a build with the feature `lab`. It needs no other stage. It needs the lab override, as partial redraw does: the Vulkan backend uses it only when the config allows the lab override and the choice is `On` (the lab property's `picture_srgb=1`, or `with_stage`); `On` without the override is ignored, so an app alone cannot turn it on. With it the backend makes every picture texture `R8G8B8A8_SRGB` and draws with the picture shaders of form S, which decode nothing, in place of `R8G8B8A8_UNORM` textures and the shaders of form U, which divide by alpha, decode and multiply again. The two draw the same opaque pixels; at partial alpha form S decodes premultiplied channels, so such a pixel reads darker (the reference's `form_s_differs_only_at_partial_alpha` counts them). The stage is one of the two colour forms a lab run measures against each other; one of them is then kept and the other removed. Metal has only form U and counts the stage chosen `On` as one `RendererStageNeeds` warning.

Stage 1's four shaders (`shadow_clamped.wgsl`, `quad_clamped.wgsl`, `glyph_clamped.wgsl`, `color_glyph_clamped.wgsl`) are compiled by `build.rs` beside the others. Each is its position variant's maths with two changes: the vertex stage clamps each corner of the quad to the clip snapped to whole pixels (`snap_clip`, which is `clip::snap_clip` in WGSL: the same order of operations, the `f32` sum for the right edge, the surface from the push constants; a clip that keeps no pixel collapses the quad), and the fragment stage has no `outside_clip` and no `discard`. They take the same instance inputs, push constants and descriptor sets as their twins. `snap_clip` is in `shaders/clamp.wgsl`, which `build.rs` prepends to these four shaders only, because naga writes an unused function of `common.wgsl` into the SPIR-V words of every shader; `rounded_rect.wgsl`, the distance field of the quads and of the glass surface, is a file of its own for the same reason. A fifth shader, `line_clamped.wgsl`, is `line.wgsl` with no clip test and no `clip` output; it takes the same instance inputs and push constants as `line.wgsl` and needs no `snap_clip`. A line is a turned rectangle, so it is routed and not clamped: a line whose quad (its segment's rectangle grown by the half-width plus the one-pixel feather pad) lies inside its clip snapped to whole pixels draws with `line_clamped`, and a line that crosses its clip keeps today's `line` pipeline and clip test. A side of the snapped clip on the surface's edge is open, because nothing past the surface is written, so a full-width divider under a full-width clip draws with `line_clamped`; the quad may reach past an open side by 16,384 px at most. A batch of lines draws as runs of one route each, in paint order, so a batch whose lines route one way is one draw, and the frame report counts the added draws, for the lines the ring keeps, in `FrameCost::draws` while the set draws. With the stage on and `PositionCoordinates` on, `VulkanBackend::new` makes the five pipelines and chooses them only when that succeeded and the position pipelines are in use. With the stage opted out, and no `identity=clamp` check, no clamped pipeline exists. The pixels equal stage 0b's: the reference renderer draws the clamped routing, lines included, and a test holds it equal to the clip test, and the lab's [readback check](#readback-check-lab) `identity=clamp` checks it on a device; it ran on the Poco X8 Pro on 2026-11-27 (`benchmarks/results/android/2026-11-27-poco-round-sitting2.md`) with 0 failing of 2,241 checks, in both themes.

Stage 0b's four shaders (`shadow_position.wgsl`, `quad_position.wgsl`, `glyph_position.wgsl`, `color_glyph_position.wgsl`) are compiled by `build.rs` beside today's. Each does what the shader of the same name does, but computes its coordinates in the fragment stage from `@builtin(position)` and flat values (a quad's or shadow's centre; a glyph's bounds and its source rectangle over the atlas side) where today's shaders interpolate them from the vertices. `line.wgsl` already computes from the position and has no variant. The glyph and colour-glyph shaders of the four sets also bind a second, linear sampler (binding 2 of the atlas set beside the nearest-texel sampler at 1) and pick it for a glyph whose quad size differs from its source rectangle's, which the vertex stage derives from the instance as a flat `scaled` output (`any(bounds.zw != uv.zw)`); the other shaders' SPIR-V words did not change. The variants take the same instance inputs, push constants and descriptor sets as their bases, so they use the same render pass and pipeline layouts. With the stage on, `VulkanBackend::new` calls the crate-private `VulkanBackend::use_position_pipelines`, the only place that chooses the variants: it makes the four pipelines, and chooses them only when that succeeded. With the stage opted out no extra pipeline exists and every frame is drawn with today's (interpolating) pipelines; the interpolating shaders stay for that choice and for the readback checks. The reference renderer draws the position routing by default and can draw the interpolated one for a test; the bound between them on the CPU model (at most one level in any channel on at most 0.1% of the pixels, `MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE` and `MAX_REFERENCE_CHANNEL_DELTA` in `identity/mod.rs`) is checked by the reference's tests, and the lab's [readback check](#readback-check-lab) checks the two routings on a device against its own, wider bound (at most 4 levels on at most 0.15% of the pixels), set from the Poco X8 Pro, which measured up to 4 levels on 0.132% of the pixels on 2026-11-27 (`benchmarks/results/android/2026-11-27-poco-round-sitting2.md`).

The glass pass's shaders are compiled too. In a build with the `glass` feature Metal draws with their MSL and Vulkan with their SPIR-V words (`src/shaders/glass.rs`). `blur_shrink.wgsl` makes the half-size backdrop from the page (each texel the mean of the two by two pixels it covers), and `blur_down.wgsl` and `blur_up.wgsl` are the blur's passes. All three read and write the encoded sRGB values, as Apple's glass blurs them, and hold every tap inside the surface's reach. `glass.wgsl` is the glass surface in the main pass: it reads the surface's place in its layer's half-size target (binding 0; `pc.atlas_size` is the target's size; binding 2 the linear sampler), the light blur (binding 3, of the same size) and the wide blurs (binding 4, a chain of mip levels, read with a sampler that mixes two levels), each read at its place on the ladder; the sharp read is moved in along the edge's normal in the lens band, by `B * (1 - depth / L)^2` at `depth` px in, held to the middle of the surface, and the blurred one by `blur_share` of that; it mixes the sharp read over the blurred one by a_dark and a_light, runs the tone curve on the mix's Rec. 709 luma, adds the rim, decodes the result to linear light and draws the border over it. The backdrop variants (`shaders/backdrop.rs`) are the main-pass shaders `shadow_position`, `quad_position`, `line`, `glyph_position` and `color_glyph_position` with `to_clip` and `surface_px` moved by the page's corner (the push block's `surface_origin`, which their fragment stages read too). Everything else is the main pass's, so the page holds the pixels the surface would show.

## Metal backend

`metal` (`src/metal.rs` and `src/metal/`) draws the scenes of the position-coordinate shader set on a Metal device. It is compiled for `cfg(target_vendor = "apple")` only, and `pub mod metal` holds one public item, `MetalBackend` ([below](#metalbackend); [D-RENDER-25](../decisions.md#d-render-25)), which implements `Backend` and `RenderBackend` and presents to a `CAMetalLayer`. The off-screen `Renderer` is private: only the crate's tests and the test handle `testing::metal` draw with it ([below](#the-test-handle-testingmetal); [D-RENDER-23](../decisions.md#d-render-23), design). It uses the `objc2`, `objc2-foundation`, `objc2-metal` and `objc2-quartz-core` crates, declared for Apple targets only. Android builds hold none of this code, and `scripts/check-target-deps.sh` checks that no `objc2` or `block2` crate reaches either Android target. The Vulkan backend is the other way round: `ash` and `pub mod vulkan` are declared for `cfg(not(target_os = "ios"))`, so no iOS build (Mac Catalyst, `aarch64-apple-ios-macabi`, has `target_os = "ios"` too) holds them, and the same script checks that no `ash` crate reaches `aarch64-apple-ios` or `aarch64-apple-ios-macabi`. macOS builds keep both backends.

It draws the five shaders `shadow_position`, `quad_position`, `line`, `glyph_position` and `color_glyph_position`, each in one pipeline with premultiplied "over" blending, built for the target's pixel format (`Pipelines::new` takes it: `RGBA8Unorm_sRGB` for the off-screen target, `BGRA8Unorm_sRGB` for a layer). The clamped set, the opaque path (passes A and B, depth), partial redraw and the stage switches are not drawn on Metal. With the crate's `glass` feature it also runs the glass pass ([below](#the-glass-pass-on-metal)).

| Part | File | What it does |
| --- | --- | --- |
| `Renderer<O>` | `metal/mod.rs` | A `RenderCore` and an `Output`, with the drop and its waits, written once for both outputs. `Renderer` is the off-screen one: `draw(scene, uploads, clear)` encodes and commits one frame; `read_image` waits for the last frame and returns its pixels once; with no unread frame it is `Unsupported("metal no unread frame")`. `MetalBackend` holds a `Renderer<LayerOutput>`. |
| `MetalBackend` | `metal/backend.rs` | The layer backend ([below](#metalbackend)), with `MAX_DRAWABLES`. |
| Layer output | `metal/layer.rs` | `LayerOutput`: `begin` takes the layer's next drawable, `finish` encodes `presentDrawable:`, `end_frame` lets the drawable go. |
| Device | `metal/device.rs` | `Gpu` (device, queue, event) and `SharedBuffer`, a shared-storage buffer that wipes every byte when dropped. |
| Pipelines | `metal/pipelines.rs` | The MSL text of each kind (`include_str!` from the build script's output), the run-time library compile, the five pipeline states and the picture one, and the two sampler states. |
| Layout | `metal/layout.rs` | `VertexFormat` to `MTLVertexFormat` (`F32x4` to `Float4`, `F32` to `Float`, `U16x4` to `UShort4`, `U32` to `UInt`; every format has one), and the vertex descriptor of an `InstanceLayout`. |
| Atlases and staging | `metal/atlas.rs`, `metal/staging.rs` | The grey (`R8Unorm`) and colour (`RGBA8Unorm_sRGB`) atlas textures in private storage, and the steps `plan_uploads` gives (a resize makes a new texture, a clear is a render pass, regions are blit from staging). |
| Encoding | `metal/encode.rs` | `PushBlock` and the walk over `plan_draws` (`FrameLayout::Plain`, `PipelineSet::Position`) that turns each `Bind` and `Draw` into encoder calls. |
| Loop | `metal/flow/mod.rs` | `MetalLoop`, the frame's decisions behind the `MetalOps` trait (slot, drawable, stale frame, redraw), and the purge's image count (`purge_image_count`) and committed check (`committed_since`), which `MetalBackend`'s `PurgeOps` calls and the fake tests call too. |
| Core | `metal/render_core.rs` | `RenderCore`: the device, one queue, one `MTLSharedEvent`, the pipelines, the atlases, the ring, one staging buffer per frame slot, the frame slots, the loop and the warnings; its `draw` and `redraw` encode a frame into the texture an `Output` gives it. |
| Output | `metal/output.rs`, `metal/target.rs` | The `Output` trait (`begin` gives the texture to draw into, with whether its size is the wanted one, or `None` for a late frame; `finish` encodes what follows the render pass; `end_frame` lets go of what `begin` took; `size`; `add_textures` and `drops_while_busy` for the drop) and `Offscreen`, which implements it with the off-screen texture and the readback buffer (`finish` encodes the copy). |
| Glass pass | `metal/glass/mod.rs` (`targets.rs`, `pipelines.rs`, `passes.rs`); `metal/no_glass.rs` in a build without the feature | `GlassPass`: the frame's glass plan, the keys of the kept backdrops, the targets, their pipelines, and the backdrop and blur passes ([below](#the-glass-pass-on-metal)). |
| Pictures | `metal/pictures.rs` | The picture slots ([below](#pictures-on-metal)). |
| What is let go | `metal/released.rs`, `metal/owed.rs` | The textures the renderer let go of, freed only once a clear of them completed without an error; and what a dropped renderer could not clear, held for the next one ([below](#pictures-on-metal), Release and Drop). |

The neutral pieces sit at the crate root, beside `pack/mod.rs` (`upload_plan/mod.rs`: `queue_uploads`, `plan_uploads`; `draw_plan/mod.rs`: `plan_draws`; `pipelines.rs`: the `*_LAYOUT` tables, whose attributes are `(VertexFormat, offset)` pairs (`vertex_format.rs`, with no graphics API in a name), and `PUSH_CONSTANT_BYTES`; `frame/mod.rs`: `RING_BYTES`, `FRAMES_IN_FLIGHT`; `warnings/mod.rs`: `WarningLog`; `staging/mod.rs`: `Staging` and `staging_size`, the one rule for the size of a staging buffer; `purge/mod.rs`: the purge's steps) and are `pub(crate)` items, so there is one copy of each. `Staging<B>` is generic over a `StagingBuffer` with no default type (Vulkan names `Staging<HostBuffer>`), and `metal/staging.rs` implements it for `SharedBuffer`. `vk_format` (`vulkan/pipelines/mod.rs`) maps a `VertexFormat` to the `vk::Format` the Vulkan pipelines use.

### The MSL step

`build.rs` writes `<name>.metal` for the five shaders and the glass pass's only when `CARGO_CFG_TARGET_VENDOR` is `apple` (the script runs on the host, so it reads the variable, not `cfg!`). The source is `common.wgsl` with one function replaced, then the shader's own file. The replaced function is `to_clip`: the MSL one negates the clip y, because Metal's clip space is y-up while the fragment position (`@builtin(position)`, origin top left) is the same in both APIs. `shaders/msl.rs` makes the text and panics unless the Vulkan `to_clip` occurs exactly once in `common.wgsl`, so an edit to that function fails the build instead of drawing upside down. No SPIR-V word changes. naga's `msl-out` writes MSL 2.4 (`lang_version: (2, 4)`), with `vertex_pulling_transform` off (the instance attributes arrive through `[[stage_in]]` and the vertex descriptor), `fake_missing_bindings` off (a binding without a slot fails the build) and no inline samplers. The build panics unless the entry points are named `vs_main` and `fs_main`. Metal compiles the text at run time with `MTLLanguageVersion::Version2_4` and strict math: `mathMode = Safe` where the system has it (macOS 15, iOS 18), and the deprecated `fastMathEnabled = false` below (`use_strict_math`, chosen with `objc2::available!`; the older branch is compiled and has not run on the Apple M4, whose macOS is newer); a compile error is `Device(code)` and its text is dropped, since it can quote the source.

### Slots

`shaders/slots.rs` is the one table; `build.rs` tells naga to use it and `metal/pipelines.rs` and `metal/encode.rs` read it, and `msl_slots_match_the_slot_table` checks the generated MSL against it.

| Resource | Stage | Metal slot | WGSL |
| --- | --- | --- | --- |
| Instance buffer (one step per instance, the layout's stride) | vertex | buffer 0, through the vertex descriptor | `@location(n)` |
| Push block, 48 bytes | vertex | buffer 1 (`setVertexBytes`) | `var<immediate> pc` |
| Atlas texture | fragment | texture 0 | `@group(0) @binding(0)` |
| Nearest sampler | fragment | sampler 0 | `@group(0) @binding(1)` |
| Linear sampler | fragment | sampler 1 | `@group(0) @binding(2)` |

The main pass's fragment stages read no push constant; the backdrop variants of the glass pass read the backdrop map, so their draws set the push block for the fragment stage too (buffer 1, `setFragmentBytes`), and the blur's fragment stages read their own 32 bytes there. The glass surface's backdrop is texture 0 with the linear sampler. The push block is `viewport` (two `f32`), `atlas_size` (the side of the atlas the pipeline samples in both lanes, 1.0 without one), `sequence_base`, three reserved words, the page's corner on the surface (`surface_origin`) and two reserved words (all 0 here), 48 bytes, checked equal to `PUSH_CONSTANT_BYTES` at compile time. Every bind sets all 48 bytes. A draw is `drawPrimitives(.triangleStrip, 0, 4, count, baseInstance: first)`: `baseInstance` offsets the per-instance attribute fetch on the Apple M4.

### A frame

`Renderer::new`, each `draw`, `read_image` and the drop run inside an autorelease pool, and the renderer's `gpu` and `pipelines` are dropped inside the drop's pool. Metal's own command-buffer completion thread autoreleases objects outside any pool; this code cannot wrap that thread (a known gap: with `OBJC_DEBUG_MISSING_POOLS=YES` the metal tests print 3,721 "autoreleased with no pool" lines, 6,631 before the pools were added, and 3,642 of them are the GPU driver's). `MetalLoop` queues the uploads (`queue_uploads`, with `MAX_TEXTURE_SIDE_PX`), waits for the slot's last event value (at most `WAIT_TIMEOUT_MS`), and on a timeout skips the frame with `FenceTimeout` and keeps the uploads. Otherwise the slot's staging buffer is wiped of its last upload's bytes and written with this frame's regions, the atlas steps are encoded, `pack_instances` writes the scene into the slot's half of the ring (a frame with drops counts `RingOverflow`), the render pass clears to `to_linear_premul(clear)` and draws, a blit copies the target to the readback buffer, and the command buffer signals the event's next value and is committed. After every wait the slot's kept command buffer is read: an error status is an error whether or not the event signalled.

### The glass pass on Metal

In a build with the `glass` feature (`framebind-core`'s `glass` turns it on) a frame with a glass surface runs the pass. The glass plan (`draw_plan/glass/mod.rs`) decides, once a frame, which surfaces are glass, in which layer and where in that layer's target; `GlassForm` carries the answer to the packer, the draw plan and the cost.

- **Two command buffers.** What lies under each surface is drawn again on the page, at the surface's own size, shrunk to half size into its layer's target and blurred there, in a command buffer of its own that is committed before the frame's. The main pass then draws each surface with the glass pipeline, which reads the target. The atlas uploads and the picture steps of such a frame are encoded in the first buffer, because the backdrops sample the atlases and the pictures. Each buffer signals the frame's value on an event of its own, and a slot is free when both are done.
- **A kept backdrop.** A layer whose key is the last frame's (what lies in its surfaces' reach, the reach itself to the pixel, the blurs they read, the clear colour, no atlas upload) is not drawn and not blurred; a frame whose layers are all kept has no second command buffer. So a spinner outside every reach, a tone that changes or text on the glass blurs nothing again, and a screen at rest draws no frame at all.
- **The blur ladder** (`glass/levels.rs`). Rung 0 is the half-size backdrop as it is. The passes go down from it, each level half the size of the one above, and each rung from 1 to 6 is one pass up from the level of its number, written at half size (rung 1, the light blur) or over the level above it. The rungs stand for Gaussians of 2, 5.228, 10.599, 21.268, 42.572, 85.161 and 170.33 px on the surface, and a read of any sigma between two of them mixes the two, by the share that gives its variance: so a length that a slider moves changes the picture in no step. A layer's passes write only the rungs its surfaces read.
- **The targets** are one for each glass layer (at most `MAX_GLASS_LAYERS`): a private `RGBA8Unorm` texture at half size, one with a mip level for each smaller level (a third of the first's memory), and, for a layer whose surfaces read it, one at half size for the light blur. The page is one texture for all layers, as wide as the widest surface with its reach and at most `MAX_PAGE_HEIGHT_PX` high; a taller surface is drawn in strips, side by side on it as far as they fit and otherwise one row a pass, and a page that needs no cut is as high as its surface. The sides go in steps of `TARGET_STEP_PX`. A pass over the page is constrained to the pixels it draws (`renderTargetWidth`, `renderTargetHeight`), so a small surface on a larger page clears and stores its own pixels alone. They hold encoded sRGB bytes, which the shrink, the blurs and the composite read as they are; the backdrop's draws write through an `RGBA8Unorm_sRGB` view, so they blend in linear light as the main pass does. They are made for the first frame that fills them. Nothing in them comes from what is drawn after the surface.
- **When they go.** Each is zeroed on the GPU before its last reference goes: when a larger one takes its place; when a frame is drawn more than `GLASS_TARGET_IDLE_NS` after the last one that filled it, or, for a light blur, that read it (no timer wakes for it, so a screen at rest keeps its targets until a purge; the page goes this way while the backdrops drawn on it stay); at every purge, before and after its presents (the purge is what lock and background run); when a surface may have turned to its fallback (`Glass::fallback_only`, which the paint walk sets over a secret: some surface is marked, and the number of surfaces or the marked places in the scene's list are not the last frame's, or else neither the marked surfaces nor the others have the bounds they had), in that same frame; and at the drop. They are freed only once the command buffer that zeroed them completed without an error, as the atlases are.
- **Pictures** lie in a backdrop as everything else does, on Vulkan too: drawn in the scene's order from their slots' own textures, with the main pass's corners, crop, opacity, darken and clip, whole also where the opaque path draws a part of the frame elsewhere. A picture whose slot holds no texture (not decoded so far, refused by the device, released) draws nothing on the screen and nothing in a backdrop, so what lies under it shows in both. The key holds each picture's instance, its slot and a number the renderer gives whatever a slot is filled with, so a decode that finishes, a slot that is freed and one that is filled again blur the backdrop again, whatever `Picture::generation` says; partial redraw goes by the generation. The backdrops of a layer hold at most `MAX_BACKDROP_PICTURES` (256) pictures, one counted once for each surface it meets: past it every surface of the layer draws its fallback, with `GlassBackdropFull`. A picture that is a secret is marked as any secret is, and the paint walk sets `Glass::fallback_only` over it. The plan checks again by `Picture::secret`: each surface whose backdrop would draw such a picture draws its fallback, and the targets that may show it go. A picture that is not marked is caught by neither.
- **Off or refused.** A surface past one of the plan's bounds draws its fallback quad, and the frame notes the bound's warning. So does, with no warning, a surface whose place is no longer on a side than half a texel of the smallest level it reads, which only a window of 32 px or less on a side makes. The whole pass has a switch (`GlassPass::set_on`, crate-private, on), with which every surface draws its fallback.
- **A failure to make the pass.** When Metal makes no glass pipeline or no layer target, the pass is off for the renderer's life: what it held is zeroed by that frame and let go, every surface draws its fallback quad from that frame on, and the warning `GlassPassFailed` is noted once. A frame whose ring dropped instances forgets every backdrop key after it is committed, so no later frame keeps a blur that lacks them.
- **A weak GPU, or a pass over its budget** (`glass/session/mod.rs`, the same code for every backend). `MetalBackend` draws glass on a GPU of the family `Apple6` or later (the A13), or of `Mac2` (every Apple silicon Mac, the Intel Macs with Metal 3, a virtual Mac); on any other every surface is its fallback from the first frame on, and `GlassGpuTooWeak` is noted. While it draws glass it reads the GPU time of each glass command buffer, with the frame report on or off: over `GLASS_BUDGET_NS` (2 ms) on `GLASS_BUDGET_FRAMES` (30) timed frames in a row that span at least `GLASS_BUDGET_SPAN` (500 ms), the frame about to be drawn turns the pass off, zeroes and lets go every target as for a secret, and draws every surface as its fallback; `GlassOverBudget` is noted. A frame that kept every backdrop has no such buffer, one that uploaded to an atlas has no time of its own, and a buffer that reports no time, or one under 1 µs, has none: each counts neither way. Only continuous drawing counts: a timed frame drawn more than `GLASS_RUN_GAP` (100 ms) after the one before starts the run again. Either end holds for the process: a new backend in the same session draws no glass and notes nothing, and the backend of another window turns its own pass off before its next frame. The off-screen `testing::metal::Renderer` has neither limit, so its pictures do not depend on the machine's speed.
- **The first frame with glass** makes the glass pipelines (ten MSL libraries, nine when it was measured) on the render thread: 2.5 to 3.2 ms for that whole frame on an Apple M4 in a release build, the pipelines alone 0.75 to 1.4 ms, with the system's shader cache warm (2026-12-22). A first compile with a cold cache was not measured.
- **The bound** is the scene set's: no channel of a frame with glass more than 4 levels from `render_glass` ([D-RENDER-24](../decisions.md#d-render-24)).

### The glass pass on Vulkan

In a build with the `glass` feature the Vulkan backend (`src/vulkan/glass/`) runs the same pass as Metal: one plan, one set of keys, one rule for the sizes of the images and the time they are kept, one budget, the same shaders. What differs:

- **One submission, two command buffers.** The backdrops and their blurs are recorded into a buffer of their own, after the frame's atlas uploads and picture steps, and submitted in one call before the frame's. The frame's buffer waits for the swapchain's image and the glass does not. A frame that draws no backdrop has no such buffer.
- **The images** are the ones Metal has: for each layer one at half size, one with a mip level for each smaller level and, where a surface reads it, one for the light blur; and one page for all layers. Each is `R8G8B8A8_UNORM`; the page is drawn through a view in `R8G8B8A8_SRGB` (`VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT`, with the two formats listed where the device takes the list). Between passes every image is in one layout, `SHADER_READ_ONLY_OPTIMAL`, and the render passes' own dependencies are the only barriers. No image is a transient one: each is sampled at other pixels than the one being drawn, which tile memory cannot give.
- **What a pass loads.** One that writes a level whole starts from an undefined layout with a clear. One over the page clears the tiles it draws on (`TILE_PX`). Only the second and later shrinks of a layer load, and those the tiles of their surface's place alone.
- **The opaque path.** The packer cuts opaque quads into pieces, which a backdrop cannot use, so the quads that the frame's backdrops draw are written to the ring once more, whole. In the depth pass a surface is tested at its own paint-order number, which each run of surfaces pushes. Glass is never opaque and hides nothing.
- **Partial redraw.** Damage that meets a surface's reach grows by that surface's own pixels, in the damage history, so that an image that missed the frame gets them too; the bound on a region is checked after the growth. A surface's reach is part of its damage hash. A frame away from every reach draws no backdrop.
- **When they go.** As on Metal, and freed only after the fence of the frame that zeroed them. A new image is zeroed before anything reads it. A purge zeroes and frees every image on an idle device in a step of its own, whose error it returns: the images then stay and the pass is off. The drop does the same after the atlases and the pictures; when that clear fails, other than by a lost device, it leaks them. "Zeroed" is what a read gives; a driver can leave the old bytes in memory ([D-SEC-11](../decisions.md#d-sec-11), "Cost").
- **What the device must have** (`support.rs`): `R8G8B8A8_UNORM` as an attachment that is sampled with a linear filter, blending in `R8G8B8A8_SRGB`, a page of `MIN_IMAGE_SIDE_PX` with both formats, six mip levels, framebuffers of that size, and GPU timestamps, without which no budget could hold (a device that gives them and then no pool to write them to notes `GlassPassFailed`). A device that lacks one draws every surface as its fallback, and `GlassGpuTooWeak` is noted once. There is no floor by the GPU's name: the budget decides.
- **Lab checks.** While a check runs that draws a frame before its backdrops are drawn (the replay, the readback checks, the opaque check, the retention check), every surface is its fallback. The partial check draws after them and keeps the glass.
- **The bound** is Metal's, 4 levels a channel, held by the crate's tests on Mesa's software device ([testing guide](../guides/testing.md), section 19). No phone's GPU has been compared.

### Errors

| Case | `RenderError` |
| --- | --- |
| No Metal device | `Unsupported("metal")` |
| A library does not compile, or a pipeline is not made | `Device(code)`, the `NSError` code, never its text |
| A buffer, texture, queue, event, sampler, command buffer, encoder or function Metal does not make; a surface side of 0 or above `MAX_TEXTURE_SIDE_PX` | `Device(METAL_ALLOCATION_FAILED)` (`i32::MIN`) |
| The readback's wait ends before the last frame | `Device(METAL_WAIT_TIMED_OUT)` (`i32::MIN + 1`) |
| A command buffer ends in the error status with no `NSError` | `Device(METAL_COMMAND_FAILED)` (`i32::MIN + 2`); with an `NSError`, its code |
| A step or pipeline the plain position frame never has | `Unsupported("metal step")` |
| `read_image` with no unread frame (none committed, the last one read already, or a later frame skipped) | `Unsupported("metal no unread frame")` |
| A slot's wait times out | no error: the frame is skipped with `FenceTimeout` |
| `MetalBackend::new` gets a null pointer, or an object that is not a `CAMetalLayer` | `SurfaceLost`, with nothing retained |
| A layer property reads back other than it was set | `Unsupported("metal layer")` |
| A command buffer ends with `MTLCommandBufferError::NotPermitted` (code 7: the system refuses GPU work to the app, as an iOS app in the background gets) | `SurfaceLost`; the loop is poisoned |
| `nextDrawable` returns nil | no error: the frame is skipped with `AcquireTimeout`, its uploads kept |

After an error from the wait, from `begin` or from encoding, `MetalLoop` returns the same error for every later frame and calls nothing. `Display` prints `device error <code>` for a `Device` error.

### `MetalBackend`

`framebind_render::metal::MetalBackend` ([D-RENDER-25](../decisions.md#d-render-25), design section 5.3) draws each frame into the next drawable of a `CAMetalLayer` and presents it. It implements `Backend` and `RenderBackend`, and is `Send`.

| Name | Behaviour |
| --- | --- |
| `pub unsafe fn new(layer: NonNull<c_void>, size: Size, config: &RendererConfig) -> Result<MetalBackend, RenderError>` | Checks the object is a `CAMetalLayer` (`SurfaceLost` if not), retains it for the backend's life, opens the default device, sets and reads back `device`, `pixelFormat` (`BGRA8Unorm_sRGB`), `framebufferOnly` (true), `maximumDrawableCount` (`MAX_DRAWABLES`, 2), `allowsNextDrawableTimeout` (true) and `presentsWithTransaction` (false), builds the six pipelines for BGRA and the ring. A side of `size` above 16,384 px is `Device(METAL_ALLOCATION_FAILED)`; a size without area is allowed and draws nothing until `resize` gives it one. **Safety:** `layer` points to a live object for the call, and the call runs on the thread that owns the layer (the main thread, for a layer in a view); after it returns the backend may move to the render thread. The caller keeps its own strong reference to the layer until the backend is dropped, so the backend's release of the layer is never the last one. The view sets the rest (`contentsScale`, `drawableSize`, `colorspace`, `isOpaque`) on the main thread, and `drawableSize` before it calls `resize`. |
| `pub fn gpu_family(&self) -> u32` | The highest `n` for which the device supports `MTLGPUFamily::Apple<n>` (1 to 10, as far as the bindings name a family), or 0 when it supports none: the number of the host's `metal=apple<n>` line. |
| `Backend::resize(size)` | Records the wanted size: a drawable of another size still draws and presents, and marks the frame stale. A side above 16,384 px is `Device(METAL_ALLOCATION_FAILED)` and the size is not recorded. |
| `Backend::draw(frame)` | One frame in one autorelease pool: the slot's wait (at most 1 s; late: skipped, `FenceTimeout`), `nextDrawable` (nil after the layer's 1 s timeout: skipped, `AcquireTimeout`), the staging, the atlas and picture steps, the render pass on the drawable's texture, `presentDrawable:`, the event signal, `commit`. A skipped frame keeps its uploads and stages nothing. A size without area skips before the wait, with no warning. The frame counts as presented when it is committed. The drawable is let go before the pool ends. |
| `Backend::purge(purge)` | The steps of `run_purge`: queue the uploads, present the kept scene `min(presents, MAX_DRAWABLES - 1, MAX_PURGE_PRESENTS)` times (once when 0 are asked, uploads wait and the size has an area), wait for every slot (at most 1 s each), clear and free the released picture textures only if the wait succeeded, wipe the ring and each staging slot's last upload only if that step succeeded too, wipe the spare scene and the last one unless `keep_last`. A late drawable ends the presents. |
| `RenderBackend::stale` / `redraw` | The last frame went to a drawable of another size than the wanted one, or was skipped while the size has an area. `redraw` draws the kept scene again, with no uploads, only when `stale()` is true; it clears a size mismatch once the drawable has the wanted size. |
| `RenderBackend::presented_frames` | The frames committed with a present. A skipped or failed frame does not count; one that fails on the GPU after its commit does. |
| `RenderBackend::deadline` | A wait for the GPU is cut to the time left, a drawable is asked for only while a whole second is left, and past the time no clear is committed (the textures wait in `owed.rs`). |
| `RenderBackend::frame_report` | `None` unless the config asked for the [frame report](#frame-report) (`with_frame_report(true)`), as for the Vulkan backend. Then: `render_ns` is the CPU time of the last committed draw to record and commit it, `gpu_ns` is the command buffer's `GPUEndTime` less its `GPUStartTime` (host-clock seconds, as ns), read once the buffer's status is `Completed` (no completion handler, no `waitUntilCompleted`): the buffer is taken where the next draw of the same slot waits for it, and one that is not yet `Completed` is kept and read at a later report. The value belongs to a draw two or three before the latest and is `None` until a buffer has been read; a buffer whose times read 0, or whose end is not after its start, leaves the number from the buffer before it. `glass_gpu_ns` is the same for the glass pass's command buffer, of the last frame that had one and no upload. `cost` is the kept scene priced as `Scene::cost` prices it on the layer's size (every fragment shader tests its pixel against the clip), with the surfaces the last frame drew as glass priced so. `ui_ns` is 0, the host sets it. With the report off no time is read from a buffer but the glass pass's, for its budget, and nothing is computed. |

A stage choice that asks for what Metal lacks (the position-coordinates shaders turned off, or the clamped clip, the opaque path, partial redraw or the pictures' colour form S turned on) is ignored and counted once per backend as one `RendererStageNeeds` warning, through `take_warnings`; a stage left at its default asks for nothing.

**Threads.** `unsafe impl Send for MetalBackend` carries a `// SAFETY:` comment: the backend is used from one thread at a time, and off the thread that built it calls only `nextDrawable`, encoding and the present. The bindings mark none of the Metal objects `Send`, and the core needs the impl as much as the layer does, so it sits on the backend. The backend's release of the layer is never the last one: the view owns the layer, and the shell destroys the host first. A windowless layer handed out drawables to another thread on macOS 27.0 (the layer tests); the SDK's `CAMetalLayer.h` has no thread note on `nextDrawable`.

**Wipes.** The drawables are the layer's memory, and `framebufferOnly` makes them render targets only: there is no CPU read and no CPU wipe. The purge's presents overwrite one of them (`MAX_DRAWABLES` minus one) with the kept, masked scene, which the drawable on screen shows. A drawable beyond that, and the pool the system frees with the layer, are not wiped by Framebind, as Vulkan's swapchain images are not. What macOS keeps of the window's picture outside the app is beyond the app's reach (not checked).

### Pictures on Metal

`metal/pictures.rs` holds the picture slots: one `RGBA8Unorm` texture of its own for each slot (private storage, form U: the shader decodes), in a table of `MAX_PICTURE_TEXTURES` entries made once. What a backend knows of its slots besides their textures (the plan, the slots that hold one, those a release emptied, those that failed) is `picture_plan`'s `PictureRecord`, which Vulkan uses too, and `picture_copies` places the creates' bytes in staging for both.

- **Queue.** Each frame's uploads, and a purge's, go through the picture plan first, then the atlases' steps are trimmed, as on Vulkan.
- **Create.** The pixels follow the colour atlas's bytes in the slot's staging buffer, and the slot's next use wipes them (D-SEC-08). The create makes the texture and copies the pixels in a blit before any render pass; the copy writes every texel. A texture Metal does not make counts `PictureCreateFailed` and marks its slot failed, and the frame goes on.
- **Draw.** One picture pipeline (`picture_position.wgsl`), bound with both samplers. Before each run of one slot the texture step binds the slot's texture and pushes the viewport and the texture's size. The missing slots are counted and marked as on Vulkan.
- **Failed slots** leave in `FrameStats::failed_pictures` of the next draw or redraw that succeeds; a purge's present leaves them for it. The app decodes each picture once more and shows it loading, then failed, so no element stays without its picture and without its placeholder.
- **Release.** `metal/released.rs` holds every texture the renderer let go of: a released picture, a replaced glyph atlas, a glass target. A render pass in the frame's command buffer clears it to zero, after every earlier read of it (Metal orders the uses of a tracked texture on one queue). It is freed once that command buffer's own status is `Completed`, at its frame slot's next wait; the slot's event alone does not count, since the status can be open after it and still turn to an error. A frame that let nothing go waits for the event alone. There is one list for each of the two frame slots, made with room for `MAX_PICTURE_TEXTURES`: a slot is released at most once in a frame's steps and a list is emptied before its frame slot is used again. At rest a released texture stays allocated, cleared, until its frame slot is used again or a purge runs, as on Vulkan.
- **Purge.** `PurgeOps::free_released_pictures`: the purge's wait has seen every frame completed, so what they cleared is freed; one command buffer then clears the textures that still wait for a clear and those whose release is still queued. Once it has completed they are freed and the releases leave the queue. A live slot the core did not release is kept. The glass pass's targets go the same way in the step after it (`PurgeOps::free_glass_images`), when a present drew new ones; those from before the presents went at the purge's start, and what that clear did not reach is cleared by the picture step. On an error of either step nothing more is freed, the purge returns it, and the drop clears the textures.
- **Drop.** One command buffer clears every texture: the atlases, the pictures held and released, the glass targets and the off-screen target. Unless it completes without an error, all of them go to `metal/owed.rs`, which holds them for the next renderer on the same device: that one's first frame, purge or drop clears them. The instance ring and the staging go there too when a frame has not ended; they are wiped by the CPU once it has. At most `MAX_OWED_TEXTURES` (512) textures wait; a renderer that would pass that leaks its own, and the end of the process leaks what still waits. The memory of a renderer that could not clear so stays in use while the app is in the background.
- **Memory.** A picture's texture takes its texels rounded up by Metal to its pages, and private textures may add compression data. A texture Metal does not make for want of memory fails its slot, but that guards one path only: an iPhone more often ends an app that uses too much memory than refuses it a texture.
- **Damage.** Metal draws every frame whole. A picture's upload blurs again the backdrops that hold a picture of its slot, and no other ("Pictures", [above](#the-glass-pass-on-metal)).

### The test handle `testing::metal`

`framebind_render::testing::metal` (`src/testing/metal/mod.rs`) is public on Apple targets only, with no Cargo feature, and holds five names ([D-RENDER-24](../decisions.md#d-render-24)). It is test support, as `testing::reference` is, and draws the position-coordinate shader set only, the routing of `testing::reference::render`. With the crate's `glass` feature it runs the glass pass, as `render_glass` does.

| Name | Behaviour |
| --- | --- |
| `Renderer` | One private field, the crate's own Metal renderer; no `Debug`. Keep one for a scene's frames: the text painter's uploads arrive a frame at a time. |
| `Renderer::new(surface: Size) -> Result<Option<Renderer>, RenderError>` | `Ok(Some(..))` with a Metal device. With no device: `Ok(None)` after one printed line when `FRAMEBIND_METAL_TESTS` is exactly `skip`, `Err(Unsupported("metal"))` otherwise. A surface side of 0 or above 16,384 px is `Device(i32::MIN)`, before Metal is asked. |
| `Renderer::draw(&mut self, scene: &Scene, uploads: Vec<TextureUpload>, clear: Rgba) -> Result<Image, RenderError>` | Draws, reads the frame back (each wait at most 1 s) and returns the image. A skipped frame is `Unsupported("metal no unread frame")`; a frame that noted a warning is `Unsupported(kind)` with the first warning's kind, but for the four warnings of a glass surface past one of the glass plan's bounds, which draws its fallback in the reference too. |
| `Renderer::frame_report(&self, scene: &Scene) -> FrameReport` | The renderer's [frame report](#frame-report) with the cost of `scene`, the last one drawn. Its GPU times are of a draw two or three before the latest. |
| `Renderer::forget_glass_backdrops(&mut self)` | Forgets every glass backdrop's key, so the next frame draws and blurs each backdrop again, as a frame whose backdrop changed does. `glass_gpu_time` uses it to time one frame with the backdrop drawn again and kept. Without the `glass` feature it does nothing. |

`draw` takes the frame's warnings on every call that reaches the readback, so a warning belongs to its own frame while the caller drops the renderer after an `Err`. A warning kind is reported the first time and then at most once per 600 frames on one renderer, so a caller drops the renderer after an `Err`. The `Device` codes: `-2147483648` (`i32::MIN`) a surface side of 0 or above 16,384 px, or a buffer, texture, queue, event, sampler, command buffer, encoder or function Metal did not make; `-2147483647` the readback wait ended first; `-2147483646` a command buffer that failed with no `NSError`; any other value the `NSError` code of a failed command buffer, or of a failed shader compile, which `new` returns. A failure the draw finds is returned by every later call; one the readback finds is not, so drop the renderer after any `Err`. A `Device` code prints as "device error {code}".

### Wipes

Glyph pixels and drawn frames sit in staging, the ring, the atlases, the target texture and the readback buffer. Staging wipes the bytes of its last upload before the slot's next write; the readback buffer is wiped after each read. `Renderer`'s drop is the only release, and it runs inside an autorelease pool. It waits (bounded) on every slot that keeps a command buffer; if the GPU is idle, it commits one command buffer that clears the target texture, both atlas textures, the picture textures and the glass pass's targets with render passes, waits until it has completed, then drops the buffers, which wipes each through `backend::wipe`, and then the textures. When the idle wait fails, the ring, the staging and every texture go to `metal/owed.rs`, since the GPU may still read them, and the off-screen target's readback buffer is leaked unwiped. When the GPU is idle but the clear does not complete without an error, it drops (wipes) the buffers and hands the textures to `metal/owed.rs`. A resized atlas texture becomes current after its command buffer is committed, so a frame that fails to encode leaves the old texture to be cleared by the drop.

### Limits and tests

`WAIT_TIMEOUT_MS` (1,000), `MAX_TEXTURE_SIDE_PX` (16,384), `MAX_DRAWABLES` (2), `GLASS_TARGET_IDLE_NS` (10 s) and `TARGET_STEP_PX` (128) have rows in [`architecture.md`](../architecture.md) section 14. The tests need a Metal device; [`guides/testing.md`](../guides/testing.md), section 16, covers the opt-out, the bound against the CPU reference and the release-only heap test.

The gallery's tests hold the Metal bound on the scene set through the `testing::metal` handle: `poco_frames_stay_within_the_metal_bound` draws the Poco X8 Pro frames in both themes in the default run, and the ignored `every_frame_stays_within_the_metal_bound` draws all 228 frames, each compared with `testing::reference::render_glass`, which is `render` for a scene with no glass (no pixel more than 4 levels apart in any channel, no exclusion; [D-RENDER-24](../decisions.md#d-render-24), [`guides/testing.md`](../guides/testing.md), section 16).

## Direct3D 11 backend

`d3d` (`src/d3d/`) draws the scenes of the position-coordinate shader set on a Direct3D 11 device, as the Metal backend does: the same shaders (naga's HLSL of the WGSL), instance layouts, ring, draw plan (`FrameLayout::Plain`, `PipelineSet::Position`), atlases, picture slots and warnings, with every glass surface as its fallback quad, as Vulkan draws one without the `glass` feature. `pub mod d3d` is compiled for `cfg(target_os = "windows")` and holds two public items, `D3dBackend` and `D3dDevice` ([below](#d3dbackend)); other targets compile its pure parts for their tests only. It uses the `windows` crate at the workspace's version with the features `Win32_Foundation`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common` and `Win32_System_Threading`, declared for Windows targets only; `scripts/check-target-deps.sh` checks that no `windows` crate but `windows-sys` and `windows-link` reaches a Linux target. Design: the desktop spec, sections 6.3, 6.4 and 6.7.

The clamped set, the opaque path, partial redraw, the pictures' colour form S, the glass pass and the stage switches are not drawn: a config that asks for one counts one `RendererStageNeeds` warning, as on Metal.

| Part | File | What it does |
| --- | --- | --- |
| `D3dBackend`, `D3dDevice` | `d3d/backend.rs` | The window backend ([below](#d3dbackend)); `Backend`, `RenderBackend` and the purge's `PurgeOps`. |
| Device | `d3d/device.rs` | `Gpu`: `D3D11CreateDevice` at feature level 11_1, 11_0, 10_1 or 10_0 with BGRA support, on the adapter `IDXGIFactory6::EnumAdapterByGpuPreference(0, MINIMUM_POWER)` gives (`IDXGIFactory1::EnumAdapters1(0)` before Windows 10 1803) for `Hardware`, on `D3D_DRIVER_TYPE_WARP` for `Warp`; whether the adapter draws on the CPU (`DXGI_ADAPTER_FLAG_SOFTWARE`). |
| Swap chain | `d3d/swapchain.rs` | Two `B8G8R8A8_UNORM` buffers (`CreateSwapChainForHwnd`, `DXGI_SWAP_EFFECT_FLIP_DISCARD`, `DXGI_SCALING_STRETCH`, alpha ignored), the frame latency waitable object at `SetMaximumFrameLatency(1)`, `MakeWindowAssociation(NO_WINDOW_CHANGES \| NO_ALT_ENTER)`, a `B8G8R8A8_UNORM_SRGB` view of buffer 0 made once for each size, `ResizeBuffers` with the view let go first, `Present(1, 0)`. |
| Ring | `d3d/ring.rs` | One dynamic vertex buffer of `RING_BYTES`: every frame maps it with `WRITE_NO_OVERWRITE`, so it keeps one memory, once the last frame that used its half is done (an event query for each half), and `pack_instances` writes the frame's half. |
| GPU waits | `d3d/gpu_wait.rs` | The event queries and the bounded wait for one (`LATENCY_WAIT_MS`), which the ring, the purge and the drop use; a removed device ends the wait with its `HRESULT`. |
| Pipelines | `d3d/pipelines.rs`, `d3d/shaders.rs`, `d3d/layout.rs` | For each kind but glass its vertex and pixel shader from the embedded bytecode and its input layout (semantic `LOC`, index the location, per instance, slot 0); the premultiplied "over" blend; a rasterizer state with no culling; the push block's 48-byte dynamic constant buffer at `b0`. |
| Push block | `d3d/push.rs` | `PushBlock`, `common.wgsl`'s push constants as the HLSL `cbuffer`; each bind writes it with `WRITE_DISCARD` unless the draws are bound with it already. |
| Atlases | `d3d/atlas.rs` | The grey (`R8_UNORM`) and colour (`R8G8B8A8_UNORM_SRGB`) textures and the steps `plan_uploads` gives: a resize makes a new texture and clears it, a clear clears, regions are written with `UpdateSubresource` from their own bytes. |
| Pictures | `d3d/pictures.rs` | One `R8G8B8A8_UNORM` texture for each slot (form U), made with its pixels ([below](#pictures-on-direct3d-11)). |
| Encoding | `d3d/frame.rs` | The states of the pass (the target cleared to `to_linear_premul(clear)`, the viewport, the strip topology, the blend and rasterizer states, `b0`) and the walk over `plan_draws`: a `Bind` sets the shaders, the input layout, the ring array (offset and stride) and the push block, and for a glyph kind the atlas at `t0`; a `Texture` step binds a picture at `t0` and pushes its size; a `Draw` is `DrawInstanced(4, count, 0, first)`. |
| Loop | `d3d/flow/mod.rs` | `D3dLoop` behind `D3dOps`: the ring half, the late wait (`AcquireTimeout`, uploads kept), the stale frame, the poison after an error, and the purge's image count (`BUFFER_COUNT`, 2) and presented check. |
| Core | `d3d/renderer.rs` | `Renderer<O: Output>`: the device, pipelines, ring, atlases, pictures, timing, warnings and an event query for the waits on the GPU, drawing into the target an `Output` gives it; the drop. |
| Output | `d3d/output.rs` | The `Output` trait (`wait`, `target`, `size`, `finish`) and `Offscreen`, the tests' target (`R8G8B8A8_UNORM_SRGB`) with its readback staging texture. |
| Timing | `d3d/report.rs` | Three sets of `TIMESTAMP_DISJOINT` and two `TIMESTAMP` queries, read two frames later with `DONOTFLUSH`. |

### The shaders

naga writes every WGSL sampler as a read from Direct3D 12's sampler heap and `var<immediate>` as `ConstantBuffer<T>`, neither of which Shader Model 4 or 5 has, so `shaders/hlsl.rs` composes the WGSL for Direct3D 11 first: the MSL step's source (its prelude's `to_clip` writes the y-up clip space Direct3D shares with Metal), with the push block as `@group(0) @binding(15) var<uniform> pc` (a `cbuffer` at `b0`) and each `textureSampleLevel` of the glyph and picture shaders replaced by `fetch_nearest` or `fetch_linear` of `shaders/texel_fetch.wgsl`, which read texels with `textureLoad` and follow the samplers the other backends bind (clamped to the edge; the linear one blends the four texels around `uv * size - 0.5` with weights in `f32`, as the CPU reference's `sample_atlas` does). The composition panics when a sampler is left. The six shaders are `shadow_position`, `quad_position`, `picture_position` (form U), `line`, `glyph_position` and `color_glyph_position`.

The HLSL (`shaders/d3d/<name>.hlsl`, both entry points) and FXC's bytecode (`<name>.vs.cso`, `<name>.ps.cso`, Shader Model 4.0, which feature level 10_0 and every level above run) are checked in with `shaders/d3d/manifest.txt`, which lists the SHA-256 of each file (the lines `sha256sum` prints). `scripts/build-desktop.sh shaders`, on Windows, writes all three ([Commands](../../AGENTS.md#commands)). `build.rs` embeds the bytecode for a Windows target (`d3d_bytecode.rs` in `OUT_DIR`), and no compiler ships in an app; a shader with no `.cso` is `None` there, and `D3dBackend::new` and the test handle answer `Unsupported("d3d shaders not compiled")`. The integration test `every_hlsl_source_matches_its_manifest_hash` (`tests/d3d_shaders/`) runs on any machine: each `.hlsl` is naga's output of its WGSL, and every file of the folder has the manifest's hash, so a shader edited without regenerating fails, as does HLSL written without compiling or bytecode replaced by hand. `the_instance_layouts_match_the_input_layouts` holds each kind's input elements to its `*_LAYOUT` table and to the `LOC` inputs the checked-in HLSL declares; `the_push_block_matches_the_constant_buffer` holds `PushBlock` to the `cbuffer`'s packing.

### `D3dBackend`

`framebind_render::d3d::D3dBackend` draws each frame into the back buffer of a window's swap chain and presents it. It implements `Backend` and `RenderBackend`, and is `Send` (the `windows` crate's Direct3D interfaces are, and the waitable object's handle carries its own `unsafe impl Send`).

| Name | Behaviour |
| --- | --- |
| `pub enum D3dDevice { Hardware, Warp }` (`#[non_exhaustive]`) | `Hardware`: the adapter DXGI ranks first for minimum power, usually a laptop's integrated GPU, and on a machine with no GPU driver the Basic Render Driver, which draws on the CPU. `Warp`: WARP, Direct3D 11 on the CPU, which every Windows has. |
| `pub unsafe fn new(hwnd: NonNull<c_void>, device: D3dDevice, size: Size, config: &RendererConfig) -> Result<D3dBackend, RenderError>` | Makes the device of `device`, the pipelines, the ring, the queries, then the swap chain for the window. It never makes the other kind of device when this one fails: the host's start order does (hardware Direct3D 11, Vulkan, WARP). A build with no bytecode is `Unsupported` before the swap chain takes the window; a call that fails is `Device` with its `HRESULT`; a side past the device's largest texture (16,384 px from feature level 11_0, 8,192 below) is `Device(E_INVALIDARG)`. A size without area is allowed and draws nothing until `resize` gives it one. **Safety:** `hwnd` is a live window of this process, and stays alive until the backend is dropped; the backend may move to another thread, which presents and resizes. |
| `pub fn is_software(&self) -> bool` | The device draws on the CPU: WARP, or `Hardware` on the Basic Render Driver. |
| `Backend::resize(size)` | `ResizeBuffers` to a size with an area that differs from the buffers'; a size without one is recorded and draws nothing. A side past the largest texture is `Device(E_INVALIDARG)`, not recorded. |
| `Backend::draw(frame)` | A wait for the frame that used the ring's half before, then on the waitable object (each at most `LATENCY_WAIT_MS`, 1 s; late: skipped, `AcquireTimeout`, uploads kept), the atlas and picture steps, the ring, the pass, the draws, `Present(1, 0)`. A failed call is `Device` with its `HRESULT`, `DXGI_ERROR_DEVICE_REMOVED` and `DXGI_ERROR_DEVICE_RESET` among them, and every later draw fails the same way, so the host drops the backend and makes a new one. |
| `Backend::purge(purge)` | The steps of `run_purge`: queue the uploads, present the kept scene at most `BUFFER_COUNT - 1` times (`MAX_PURGE_PRESENTS` caps it too), wait for the GPU (an event query, at most 1 s), clear and let go of the pictures whose release is still queued, zero the whole ring, wipe the scenes. |
| `RenderBackend::stale` / `redraw` | The last frame was skipped while the size has an area; `redraw` draws the kept scene again then. |
| `RenderBackend::presented_frames` | The frames presented. |
| `RenderBackend::frame_report` | `None` unless the config asked for it. `render_ns` is the last presented frame's CPU time to encode and present; `gpu_ns` the GPU time of a frame two or more before the latest, from its timestamp queries read without a wait, `None` before one was read or while the counter is disjoint; `cost` the kept scene priced with every fragment tested against its clip and glass as fallback quads. |

**Wipes.** A texture is cleared to zero (`ClearRenderTargetView`) before its last reference goes: a replaced atlas, a released picture, and at the drop every atlas, picture and the target. Direct3D frees a resource only after the GPU work queued before its release, so the clear runs before the memory is freed. Region and picture bytes go to Direct3D straight from the upload, which Direct3D copies before the call returns; the upload wipes them when it drops, and no staging buffer of ours holds them. The ring is zeroed whole by a purge and by the drop, each after a wait for the GPU: every map returns its one memory (`WRITE_DISCARD`, which may hand out another and leave the old one to the driver, is not used on it). A wait that is late or a removed device leaves the ring as it is. Direct3D's copies of uploaded texels are the driver's. The back buffers are the swap chain's: the purge's presents overwrite one with the masked scene, as Vulkan's and Metal's do.

### Pictures on Direct3D 11

- **Queue and draw** as on Metal: the picture plan, then the atlases' trim; one picture pipeline; before each run of one slot the texture step binds its texture and pushes its size.
- **Create.** The texture is made with the picture's pixels as its initial data, so no texel of old memory is drawn. A texture Direct3D does not make counts `PictureCreateFailed` and marks its slot failed; the frame goes on.
- **Release.** A clear of the texture is queued, then it is let go.
- **Purge.** The textures whose release is still queued are cleared and let go, and their releases leave the queue.
- **Drop.** Every texture is cleared and let go, then the context is cleared and flushed.

### The test handle `testing::d3d`

`framebind_render::testing::d3d` (`src/testing/d3d.rs`) is public on Windows only, with no Cargo feature: test support, as `testing::reference` is. It draws with every glass surface as its fallback quad, the routing of `testing::reference::render`.

| Name | Behaviour |
| --- | --- |
| `Renderer` | One private field, the crate's own off-screen Direct3D 11 renderer; no `Debug`. Keep one for a scene's frames. |
| `Renderer::new(surface: Size, device: D3dDevice) -> Result<Renderer, RenderError>` | A renderer on the GPU's adapter or on WARP. A side of 0 or past the largest texture is `Device(E_INVALIDARG)`; a build with no bytecode is `Unsupported("d3d shaders not compiled")`. |
| `Renderer::draw(&mut self, scene: &Scene, uploads: Vec<TextureUpload>, clear: Rgba) -> Result<Image, RenderError>` | Draws, copies the frame to the readback texture, maps it once the GPU is done (at most 1 s; past it `Device(0x887A0027)`, `DXGI_ERROR_WAIT_TIMEOUT`), returns the image and wipes the mapped rows. A frame that noted a warning is `Unsupported(kind)` with the first warning's kind. |

The gallery's ignored tests `warp_draws_the_scene_set_within_the_bound` and `every_frame_stays_within_the_d3d_bound` draw the whole scene set through it, on WARP and on the GPU's adapter, each frame compared with `testing::reference::render` (no pixel more than 4 levels apart in any channel). The crate's own device tests (`src/d3d/tests/device.rs`: WARP against the reference for every kind, the steady frame's heap, the removed device, a refused picture) run on Windows.

`LATENCY_WAIT_MS` (1,000), `BUFFER_COUNT` (2), `MAX_FRAME_LATENCY` (1), `MAX_INPUT_ELEMENTS` (16) and `QUERY_SETS` (3) have rows in [`architecture.md`](../architecture.md) section 14.

## What a host must provide

`VulkanBackend` draws; the host decides when and with what. The Android host in `crates/framebind-android/src/render_thread.rs` does all of the following.

1. **A window, as a [`PlatformSurface`](#platformsurface).** Android's is `AndroidSurface` over a live `ANativeWindow*`, with a reference held until the backend is dropped (the safety contract of `VulkanBackend::new`), and its size in physical px.
2. **A Vulkan 1.1 device** that can present to that window, with `VK_KHR_swapchain` and an sRGB swapchain format. Otherwise `VulkanBackend::new` returns `Unsupported`.
3. **One render thread.** The backend is `Send`, not `Sync`; create it, move it to one thread, and call it only there.
4. **`resize` on every size change**, before the next draw.
5. **A `FramePacket` per frame that changed**: a scene in physical px, the atlas upload steps from the text system (each atlas stream starting with a resize), and the clear colour. Nothing is drawn at rest unless the host asks.
6. **Error handling.** `OutOfDate`: keep going; the next draw or resize recreates the swapchain. `SurfaceLost`: drop the backend and wait for a new surface. `Unsupported` or `Device`: never draw with that backend again.
7. **Stale frames.** After each draw, while `stale()` is true, call `redraw()` (bounded; the Android host waits a moment between tries and stops when a newer packet arrives).
8. **Scene reuse.** After each draw, `take_spare_scene()` and give it to the thread that builds scenes, which `clear`s and refills it.
9. **Warnings.** `take_warnings()` after each frame and log them; `flush_warnings()` before dropping the backend.
10. **Teardown.** Drop the backend before releasing the window. `Drop` waits for the GPU to go idle.

Condensed from the Android render loop:

```rust
if let Some(size) = resize {
    result = backend.resize(size);
}
if let (Ok(()) | Err(RenderError::OutOfDate), Some(packet)) = (&result, packet) {
    result = backend.draw(packet).map(|_| ());
    hand_over_spare(shared, backend.as_mut(), shown_epoch); // take_spare_scene()
    while matches!(result, Ok(()) | Err(RenderError::OutOfDate))
        && backend.stale()
        && redraws < MAX_STALE_REDRAWS
    {
        result = backend.redraw().map(|_| ());
        redraws += 1;
    }
}
log_warnings(log, backend.take_warnings());
```

155 of 155 items in `docs/public-api/framebind-render.txt` covered (`testing::InstanceData` and `testing::instances` moved from `instances/mod.rs` and `Scene` on 2026-11-24)
