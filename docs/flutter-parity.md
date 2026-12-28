# Parity with Flutter: the full map

Date: 2026-11-15. Every status below was checked against the code (`docs/public-api/*.txt`, the crates) and the documents named in each row on this date. Flutter facts are from Flutter's own documentation, fetched the same day (section 7), or from general knowledge where a row says so.

This page is a planning map, not a pitch. The short architecture table and the measured comparison with Flutter and React Native are in [`framework.md`](framework.md) ("Compared with Flutter and React Native"); they are not repeated here.

**The four planning documents.** This map says what exists, row by row. [`parity-triage.md`](parity-triage.md) gives every Not planned row an owner (core, package, app, tooling, declined or deferred to desktop). [`parity-completion.md`](parity-completion.md) checks every Partial and Planned row and says what finishing it takes. [`roadmap.md`](roadmap.md) is the one ordered plan: every proposal of the other two is an item there, with the same ids. Corrections from the completion check (C1 to C10, and B1, B2, B5, B8) were applied to this map on 2026-11-15.

**Flutter is the reference for phones only** (Android and the iPhone; [D-SCOPE-13](decisions.md#d-scope-13)). Rows that are desktop-only are marked and deferred to a desktop parity map (section 1, "Desktop rows").

## 1. How to read this

### Status words

Each row has exactly one status:

| Status | Meaning |
| --- | --- |
| **Done** | In the code, with tests. Where a device check never ran, the row says so. |
| **Partial** | Some of it is in the code. The row says what is missing. |
| **Planned** | Named in the roadmap, a spec or the backlog. The row cites the document and item. "Planned" says nothing about when, unless the cited item does. |
| **Not planned** | Either decided against (the row cites the decision), or no document mentions it ("no document mentions it"). |
| **Not applicable** | A Flutter concept this design replaces. The row says with what. |

### Short names for the documents cited

| Short name | Document and place |
| --- | --- |
| R1 … R11 | Roadmap item n, `2026-11-13-components-plugins-future` |
| P3 | The second widget group, `2026-11-13-components-plugins-design` §5.4 (before milestone 3) |
| CD §5.3 | The first plugins, components design §5.3 |
| Spec §n | the first design |
| iOS §n | `2026-11-15-ios-host-design` (the design the iPhone's host was built from) |
| BL … | the backlog, the list of review findings: "BL 2.5 UI" (Milestone 2.5, "UI framework"), "BL 2.5 lock", "BL 2.5 host", "BL 2.5 net", "BL 2.5 input", "BL 2.5 clipboard", "BL P2" ("From P2"), "BL docs" ("From the documentation pass (2026-11-15)"), "BL OSS" ("Open-source preparation"), "BL 2d" ("Milestone 2d"), "BL M4" ("Milestone 4"), "BL after v1" (the last section) |
| D-… | An entry in [`decisions.md`](decisions.md) |
| M2.5, M1d, M3, M4 | Milestones of the overall spec §9 |

### Desktop rows

Decided by the maintainer on 2026-11-15 ([D-SCOPE-13](decisions.md#d-scope-13)): this map measures the phone platforms (Android and the iPhone) against Flutter. Desktop parity is measured against desktop frameworks, in [`desktop-parity.md`](desktop-parity.md) (roadmap R-DESK-5). Its references, as the maintainer named them: Qt for features, GPUI for measured performance, Flutter's desktop support, Electron, and .NET through WPF, Avalonia UI and WinUI 3; the aim on desktop is a batteries-included widget kit (a complete built-in widget set, since desktop apps expect one). macOS, then Windows and Linux, stay planned platforms (D-DESKTOP-01). Two markers sit beside a row's status:

| Marker | Meaning |
| --- | --- |
| **desktop: deferred to the desktop parity map** | The row is desktop-only or mainly for desktop. Its status is kept, but this map does not measure it, and the triage, the completion check and the roadmap's primitive counts leave it out. 11 rows. |
| **desktop part: deferred to the desktop parity map** | The row also serves phones or tablets. That part stays in scope here, and the row says which part; the desktop part goes to the desktop map. 7 rows. |

"Package" in the Flutter column means a package on pub.dev, not Flutter itself. "First-party package" means one in the `flutter/packages` repository. "Community package" means a package maintained outside the Flutter team. A row ending "(check against Flutter's docs)" was written from general knowledge, not from a page fetched for this document.

### Summary in one paragraph

Today this framework covers the core of what Flutter's widgets layer does for a phone app: a reactive state model, a flexbox layout, scrolling with Android's fling, a virtual list, text shaping with fallback and colour emoji, text editing with the keyboard, a screen stack with predictive back, springs and tweens, a gesture arena for one finger, an accessibility tree mapped to TalkBack, custom drawing with rectangles, lines and text, and a typed channel to Kotlin. Its widgets are listed in [`framework.md`](framework.md#features), with 53 icons, against Flutter's Material and Cupertino libraries. It has no gradients, arcs or paths, no rich text, no right-to-left layout, no localisation, no hot reload or developer tools and no package ecosystem; right-to-left and a hot-reload attempt are planned since 2026-11-16. This map counts phones only; the other platforms are in [`status.md`](status.md#platforms). Of the 399 capabilities listed below, 121 are Done, 97 Partial, 63 Planned, 108 Not planned and 10 Not applicable (section 2's table, 2026-12-27). So nearly a third of the listed surface exists in full (30%), more than half at least in part (55%), and with what is planned 70% is covered; 27% is not planned. Leaving out the 11 rows deferred to the desktop parity map, the 388 phone rows counted, on 2026-11-16, 102 Done, 81 Partial, 76 Planned, 119 Not planned and 10 Not applicable: 26% in full, 47% at least in part, 67% with what is planned. These are counts of rows, not of effort: one Done row such as text input is larger than many Not planned rows. (Before the corrections of 2026-11-15 the counts were 99, 85, 78, 127 and 10; after them, until the decisions of 2026-11-16, 102, 81, 78, 128 and 10.)

## 2. Summary by area

Counted by a script from section 3 on 2026-11-15, and again on 2026-11-16 after the maintainer's decisions. The last column counts rows marked "desktop: deferred to the desktop parity map"; they are included in the other columns.

| Area | Capabilities | Done | Partial | Planned | Not planned | Not applicable | Deferred to the desktop map |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Rendering and graphics | 32 | 6 | 7 | 12 | 7 | 0 | 0 |
| Layout | 24 | 8 | 10 | 1 | 4 | 1 | 0 |
| Scrolling and lists | 21 | 13 | 3 | 0 | 5 | 0 | 0 |
| Widgets: Material and Cupertino | 64 | 16 | 10 | 8 | 29 | 1 | 1 |
| Text | 32 | 16 | 7 | 3 | 6 | 0 | 0 |
| State and architecture | 14 | 5 | 5 | 0 | 1 | 3 | 1 |
| Navigation and routing | 13 | 3 | 3 | 2 | 5 | 0 | 0 |
| Animation | 14 | 3 | 6 | 2 | 3 | 0 | 0 |
| Gestures and input | 19 | 6 | 7 | 3 | 3 | 0 | 4 |
| Theming and adaptivity | 15 | 3 | 5 | 1 | 6 | 0 | 1 |
| Accessibility | 15 | 8 | 5 | 1 | 1 | 0 | 1 |
| Internationalisation | 8 | 1 | 0 | 3 | 4 | 0 | 0 |
| Platform integration | 35 | 5 | 7 | 13 | 9 | 1 | 0 |
| Storage, networking and data | 8 | 0 | 1 | 1 | 4 | 2 | 0 |
| Tooling and developer experience | 21 | 6 | 4 | 2 | 7 | 2 | 0 |
| Testing | 10 | 3 | 3 | 3 | 1 | 0 | 0 |
| Performance and footprint | 9 | 6 | 2 | 1 | 0 | 0 | 0 |
| Platforms and distribution | 18 | 2 | 7 | 3 | 6 | 0 | 3 |
| Security and privacy | 16 | 10 | 3 | 1 | 2 | 0 | 0 |
| Project and community | 11 | 1 | 2 | 3 | 5 | 0 | 0 |
| **Total** | **399** | **121** | **97** | **63** | **108** | **10** | **11** |

What changed on 2026-11-15, row by row: `SizedBox` and `ConstrainedBox` Partial to Done (B1, B2); Licence Planned to Done (B5); Logging Partial to Not planned, decided (B8); Platform adaptation Partial to Planned (C4); HTTP client Planned to Not planned, the app's work (C8); Gradients Not planned to Planned (spec §4.2 names them). The completion check's other borderline rows (B3 `GridView`, B4 implicit animations, B6 `Visibility`, B7 the host contract) were decided on 2026-11-16: all four are Partial, since Done means a ready-made, tested piece exists (D-SCOPE-19).

What changed on 2026-11-16, after the maintainer's decisions ([`roadmap.md`](roadmap.md) §8), recounted by a script: Not planned to Planned: Text direction and RTL layout, Right-to-left locales (D-LAYOUT-04), Text alignment, Nested navigators (D-SCOPE-20), Bundled fonts (D-TEXT-08), Hot reload, Hot restart (D-SCOPE-15), CI and coverage (D-TEST-08). Planned to Partial: `Visibility`, A host contract for new platforms (D-SCOPE-19). Planned to Not planned: Autofill, which is the framework's fields receiving autofill, now a proposed tier 3 item; the provider direction is a planned package with no Flutter row (D-PLUGIN-10). Totals moved from 102, 81, 78, 128 and 10 to 102, 83, 83, 121 and 10.

What changed on 2026-12-01: Reduce motion, in Animation and in Accessibility, Planned to Partial (`Env::reduce_motion` on Android; the dialog reads it). Partial 83 to 85, Planned 83 to 81.

What changed on 2026-12-06: Overlay (tapjacking) protection, in Security and privacy, Planned to Partial (part S task 13: obscured touches dropped, overlays hidden when the app holds `HIDE_OVERLAY_WINDOWS`). Partial 85 to 86, Planned 81 to 80. The summary paragraph in section 1 still carries the counts of 2026-11-16.

What changed on 2026-12-08: Theme data gains `Look` and `set_look`; the row stays Partial.

What changed on 2026-12-12: HTTP client, in Storage, networking and data, Not planned to Partial (the framework's HTTPS plugin, `framebind-plugin-https`, built for Android with tests; no iOS half; D-PLUGIN-18, D-PLUGIN-20). Partial 86 to 87, Not planned 121 to 120.

What changed on 2026-12-14: `Checkbox`, in Widgets, Planned to Done (`checkbox`, with the mixed state). Done 102 to 103, Planned 80 to 79.

What changed on 2026-12-14: `AspectRatio`, in Layout, Not planned to Done (`LayoutStyle.aspect_ratio` and `Flex::aspect_ratio`). Done 103 to 104, Not planned 120 to 119. `LayoutBuilder` and Responsive layout stay Partial: the width classes and the recipe are built, a layout builder widget is not.

What changed on 2026-12-14: Numeric ranges, in Accessibility, Planned to Partial (`Semantics::range` and `BuildCx::on_adjust`; no slider widget yet). Partial 87 to 88, Planned 79 to 78.

What changed on 2026-12-14: `Radio`, in Widgets, Planned to Done (`radio_group` and `radio`). Done 104 to 105, Planned 78 to 77.

What changed on 2026-12-15: Merge and exclude, in Accessibility, Partial to Done (`BuildCx::set_merge_semantics`; exclude is `Semantics::hidden`). Done 105 to 106, Partial 88 to 87.

What changed on 2026-12-15: `Slider`, in Widgets, Planned to Done (`slider`, one thumb, continuous or stepped). Done 106 to 107, Planned 77 to 76.

What changed on 2026-12-15: Switch animations, in Animation, Not planned to Done (`cross_fade` in `framebind-motion`). Done 107 to 108, Not planned 119 to 118. Implicit animations stay Partial, with `animated_show` added.

What changed on 2026-12-16: Animated layout, in Animation, gains `animated_size` in `framebind-motion`, the row's `AnimatedSize`; the row stays Partial, since a position and an alignment have no ready-made piece.

What changed on 2026-12-16: Inherited values, in State and architecture, Partial to Done (`provide` and `inherited`). Done 108 to 109, Partial 87 to 86.

What changed on 2026-12-17: `width_layout`, a builder by the window's width class, is built. `LayoutBuilder` and Responsive layout stay Partial: no builder follows the parent's size.

What changed on 2026-12-18: Per-widget themes, in Theming and adaptivity, Not planned to Partial (`theme_override`: one widget or a subtree under an adjusted theme; no theme per widget kind). Partial 86 to 87, Not planned 118 to 117.

What changed on 2026-12-21: Mixed scripts in one run, in Text, Planned to Done (each run is shaped with its own script). Done 109 to 110, Planned 76 to 75.

What changed on 2026-12-25: iOS, macOS, Windows, Linux, iOS screen reader (VoiceOver) and iOS side of plugins, Planned to Partial. Partial 87 to 93, Planned 75 to 69. Later that day: Autofill, in Text, Not planned to Partial (a hint per field, filled on Android; [D-SEC-24](decisions.md#d-sec-24)). Partial 93 to 94, Not planned 117 to 116. No other row was checked that day.

What changed on 2026-12-26: File picker and Connectivity, in Platform integration, Not planned to Partial (the plugins `framebind-plugin-file-picker` and `framebind-plugin-connectivity`). The table is counted again by a script from section 3. Partial 96 to 98, Not planned 112 to 110.

What changed on 2026-12-26: Scrolling and lists. Variable row heights and `RefreshIndicator`, Planned to Done; `ScrollController` and Scroll notifications, Partial to Done; Lazy grid and Sticky headers, Not planned to Done ([D-VIEW-17](decisions.md#d-view-17)). `GridView` stays Partial: `grid` takes a number of columns, not a cell width. The table was counted again by a script the same day. That also put the Widgets area right, whose line had fallen behind its rows (it read 14, 6, 12 and 31). Done 110 to 118, Partial 93 to 95, Planned 69 to 63, Not planned 117 to 113.

What changed on 2026-12-27: Project creation and Environment check, in Tooling and developer experience, Not planned to Done, and Build and run, Partial to Done (the `framebind` tool, [D-OSS-19](decisions.md#d-oss-19), [D-OSS-22](decisions.md#d-oss-22)). Done 118 to 121, Partial 98 to 97, Not planned 110 to 108.

## 3. The map

### Rendering and graphics

Flutter's `Canvas` (used through `CustomPaint` and `CustomPainter`) is compared with this framework's `Painter` (`BuildCx::canvas`). `Painter` has `size`, `fill_rect`, `stroke_rect` (both with four corner radii), `line`, `polyline`, `shadow`, `text`, `measure_text`, `icon` and `with_clip`. The renderer has five primitives: shadow, quad (rounded box with border), line, grey glyph, colour glyph.

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Custom painting (`CustomPaint`, `CustomPainter`) | A widget that hands a `Canvas` to a paint callback; `shouldRepaint` decides repaints | **Done** | `BuildCx::canvas`, `Painter`; the callback reads signals and repaints when they change | Primitive gaps in the rows below |
| Rectangles and rounded rectangles (`drawRect`, `drawRRect`) | Filled or stroked, any `Paint` | **Done** | `Painter::fill_rect`, `Painter::stroke_rect` with `[f32; 4]` radii | Solid colours only |
| Circles and ovals (`drawCircle`, `drawOval`) | Any size | **Partial** | A square with full radii is a circle | No ellipse; a non-square box with full radii is a stadium |
| Lines and polylines (`drawLine`, `drawPoints`) | Caps, joins, dashes through packages | **Partial** | `Painter::line`, `Painter::polyline` (round caps, at most `MAX_POLYLINE_POINTS` 4,096) | No cap or join choice, no dashes |
| Arcs (`drawArc`) | Arcs and pie slices | **Planned** | none (the spinner is drawn as dots) | BL P2 "arc or path primitive"; D-RENDER-10 |
| Paths (`Path`, `drawPath`) | Lines, Béziers, arcs, fill rules, path operations | **Planned** | none on the canvas; icons are SVG paths rasterised into the atlas | BL P2 "a general path, filled and stroked" |
| Gradients (`LinearGradient`, `RadialGradient`, `SweepGradient`) | As shaders on `Paint` and in `BoxDecoration` | **Planned** | none | Spec §4.2: "Planned, not built: gradient fills and blur regions (no plan or roadmap item yet)"; roadmap R-CORE-13 |
| Images on the canvas (`drawImage`, `drawImageRect`) | Draws decoded images | **Planned** | none | R1 "a texture primitive in `framebind-render`"; roadmap R-CORE-12, tier 1 since 2026-11-16 (D-SCOPE-20) |
| Image filters and blur (`ImageFilter.blur`, `BackdropFilter`) | Gaussian blur of a layer or of what is behind | **Planned** | none (shadows are blurred shapes, not filters) | Spec §4.2: "Planned, not built: gradient fills and blur regions (no plan or roadmap item yet)"; no milestone; roadmap R-CORE-27 |
| Blend modes (`BlendMode`) | 29 Porter-Duff and separable modes | **Not planned** | Source-over only | No document mentions it |
| Colour filters (`ColorFilter`, `ColorFiltered`) | Matrix and mode filters on a subtree | **Not planned** | `Visual::darken` only: a darken toward black on a subtree, red, green and blue times one factor (2026-12-05) | No matrix or mode filter is planned |
| Custom fragment shaders (`FragmentProgram`) | GLSL shaders compiled at build time, used as a `Paint` shader | **Not planned** | Five built-in WGSL shaders only (D-RENDER-02); no app shaders | No document mentions app shaders |
| Clips (`clipRect`, `clipRRect`, `clipPath`, `ClipRRect`) | Rect, rounded and path clips, anti-aliased | **Partial** | `Painter::with_clip`, `Visual::clip`: axis-aligned, hard-edged | A rounded container clips to its bounding box (architecture §7); no path clip |
| Translation (`Transform.translate`, `canvas.translate`) | Any offset | **Done** | `BuildCx::bind_transform`, `Transform::translate` | |
| Scale and rotation (`Transform.scale`, `Transform.rotate`, `Matrix4`) | Full 4×4 transforms | **Planned** | none: `Transform` has `dx` and `dy` only | BL docs lists "`Transform` translates only" as a known limit that "needs a decision or is feature work"; roadmap R-CORE-13; no milestone |
| Opacity (`Opacity`, `saveLayer` with alpha) | Group opacity through an offscreen layer | **Partial** | `Visual::opacity`, multiplied into each colour | No offscreen layer: overlapping children show through each other |
| Layers and repaint isolation (`RepaintBoundary`, `saveLayer`) | Cached layers, repaint of one subtree | **Not planned** | `Scene` layers split by overlap for draw order only (D-RENDER-04) | No document mentions cached layers |
| Text on a canvas (`TextPainter.paint`) | Paints laid-out text | **Done** | `Painter::text`, `Painter::measure_text` (at most 256 texts per paint) | |
| Box shadows (`BoxShadow`, `PhysicalModel`, elevation) | Several shadows, spread, elevation model | **Done** | `Visual::shadow`, `ShadowStyle` (blur, `dy`, colour), `Painter::shadow`, `Theme::levels` | One shadow per element; no spread or x offset |
| Borders (`Border`, `BorderSide`, `ShapeBorder`) | Per-side borders, custom shapes | **Partial** | `Visual::border` (one width and colour), radii per corner | No per-side borders, no custom shapes |
| Box decoration (`BoxDecoration`, `DecoratedBox`, `Container.decoration`) | Colour, gradient, image, border, radius, shadows, shape | **Partial** | `Visual` (background, border, radii, shadow) | No gradient, no image |
| Anti-aliasing (`Paint.isAntiAlias`) | On by default | **Done** | Signed-distance shapes; lines with a 1 px feather (D-RENDER-03) | |
| Vector graphics (`flutter_svg` package; first-party `vector_graphics`) | Not in the framework; packages render SVG | **Partial** | Icons from SVG path data, rasterised once per size (`IconData`, D-RENDER-09); `bun scripts/gen-icons.ts` compiles them in; `illustration` stacks up to 8 of them, each in its own theme colour, into one picture of several colours, at any size (2026-12-17) | No SVG at run time; each layer is strokes and fills of one colour; no gradient |
| Image widget (`Image`, `Image.asset`, `Image.file`, `Image.network`, `Image.memory`) | Shows images from assets, files, memory and the network | **Planned** | none | R1 `image(...)` widget; roadmap R-CORE-12, tier 1 (D-SCOPE-20) |
| Image formats (`dart:ui` codecs) | JPEG, PNG, GIF, animated GIF and WebP, WebP, BMP, WBMP | **Planned** | none | The platform's own decoders by default, through the host, so the formats are those Android and iOS decode (D-RENDER-11); decoding in Rust is an experiment inside roadmap R-CORE-12 |
| Image cache (`ImageCache`) | Decoded-image cache with a size limit | **Planned** | none | R1 "a picture cache with a memory budget and eviction"; roadmap R-CORE-12, tier 1 |
| Network images and their cache (`Image.network`; `cached_network_image` package) | Loads over HTTP; disk cache through a package | **Planned** | none | R1 "network images go through a plugin"; no disk cache named |
| Resolution-aware images (`AssetImage` 1.0x, 2.0x, 3.0x) | Picks the variant nearest the pixel ratio | **Not planned** | none | No decision; proposed for R-CORE-12's spec (density variants by `Env.scale`), now in tier 1 |
| Animated images (GIF, animated WebP) | Played by `Image` | **Not planned** | none | No document mentions it |
| Video (`video_player`, first-party package) | Platform player shown in a texture | **Planned** | none | R4 "embedded native views (... video)" |
| Platform views (`AndroidView`, `UiKitView`) | Native views inside the Flutter scene | **Planned** | none; a plugin may open a full-screen activity | R4; the method is an open decision ([`decisions.md`](decisions.md), "Open decisions") |
| External textures (`Texture` widget) | Shows a GPU texture a plugin fills | **Not planned** | none | R4 lists "rendering it into a texture" as one option for native views only |

### Layout

The model is a CSS flexbox subset in dp (`LayoutStyle`); Flutter passes box constraints down and sizes up.

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| `Row`, `Column` | Linear layout | **Done** | `row`, `column` (`Flex`), `LayoutStyle.direction` | |
| `Flex`, `Expanded`, `Flexible`, `Spacer` | Flex factors, fit, free space | **Done** | `LayoutStyle.grow`, `shrink`, `basis`; `Flex::grow`; `spacer` | |
| Main and cross alignment (`MainAxisAlignment`, `CrossAxisAlignment`) | start, end, center, space-between/around/evenly; stretch, baseline | **Partial** | `Justify` (six values), `Align` (`Start`, `Center`, `End`, `Stretch`), `align_self` | No baseline (row below) |
| `Wrap` | Runs in either direction, run alignment | **Partial** | `FlexWrap::Wrap` on rows | Column wrap: BL P2 "Column wrap is not implemented"; no `align-content` or `wrap-reverse` |
| `Stack`, `Positioned` | Overlapping children, pinned edges | **Done** | `Position::Absolute` with `inset`; paint order is tree order plus `BuildCx::set_on_top` | No z-index |
| `Align`, `Center` | Places a child at a fractional alignment | **Partial** | `Align::Center` and `Justify::Center` | No fractional alignment such as `Alignment(0.3, -0.5)` |
| `Padding`, margins | Insets around a child | **Done** | `LayoutStyle.padding`, `margin`; `Flex::padding`, `padding_xy` | No `auto` margins |
| `SizedBox` | Fixed width and height | **Done** | `LayoutStyle.width`, `height` with `Dimension::Dp`, through `BuildCx::element` and `bind_layout` (Extending §5.2) | A convenience only: `Flex` has no width or height option (BL docs "`Flex` has no width, height, min or max options"). Was Partial until 2026-11-15 (completion check B1) |
| `ConstrainedBox`, `BoxConstraints` | Min and max sizes | **Done** | `LayoutStyle.min_width`, `max_width`, `min_height`, `max_height`, through `bind_layout` | The same `Flex` convenience (BL docs). Was Partial until 2026-11-15 (B2) |
| `Container` | Size, padding, margin, decoration, alignment in one widget | **Partial** | `Flex` (padding, background, radius, shadow) plus `bind_layout` for sizes | Same `Flex` gap (BL docs) |
| `FractionallySizedBox` | Size as a fraction of the parent | **Partial** | `Dimension::Percent` | A percentage child of a content-sized row is sized from its content: BL P2 "percentage-width child" |
| `AspectRatio` | Keeps a width to height ratio | **Done** | `LayoutStyle.aspect_ratio`; `Flex::aspect_ratio` | A box with a ratio is not stretched across its parent (CSS flexbox stretches it and ignores the ratio); built, not measured (D-SCOPE-29). Was Not planned until 2026-12-14 |
| `FittedBox` | Scales a child to fit | **Not planned** | none (no scale transform) | No document mentions it |
| `IntrinsicHeight`, `IntrinsicWidth` | Sizes a child to its intrinsic size (costly) | **Not applicable** | Content sizing is part of flex: `Dimension::Auto`, and `Align::Stretch` gives equal-height siblings | An `Auto` minimum size is 0, not min-content (architecture §5) |
| Baseline alignment (`Baseline`, `CrossAxisAlignment.baseline`) | Aligns text baselines | **Not planned** | none | Architecture §5 lists it as not supported; no plan |
| `LayoutBuilder` | Builds from the incoming constraints | **Partial** | `BuildCx::frame_signal` gives the laid-out frame after layout (at most 3 rounds); `width_layout(make)` builds its child for the window's width class and rebuilds it only on a class change | No constraints at build time: `width_layout` reads the window's width class, not the parent's size; a resize rebuilds what reads `frame_signal` |
| `MediaQuery` (size, padding, text scale, brightness) | Window metrics and settings for the subtree | **Partial** | `Env`: `scale`, `font_scale`, `safe_area`, `dark`, `power_saving`, `foreground`, `window_size` (with its width class, `WindowSize::width_class`) | One `Env` for the whole app: a subtree cannot be given values of its own |
| `SafeArea` | Pads for system bars and cutouts | **Done** | `Env::safe_area` (dp; includes the keyboard inset); `Flex::safe_area` pads a box by it, on top of its own padding, without a rebuild | Apply `Flex::safe_area` once, at the app's root: a nested one counts the bars twice |
| `Table` | Column-aligned rows | **Not planned** | none | No document mentions it |
| `GridView` (non-scrolling grids, `SliverGrid`) | Grids with fixed or max cross-axis extent | **Partial** | `grid(columns, children)`: equal columns, each row as tall as its tallest cell | Columns by cell width are in `virtual_grid` only, which scrolls (see Scrolling); measured 2026-12-26 |
| `CustomMultiChildLayout`, `CustomSingleChildLayout`, `Flow` | App-defined layout algorithms | **Not planned** | `framebind_layout::Measure` sizes leaves only | No document mentions custom layout delegates |
| Overflow handling (`OverflowBox`, `ClipRect`, the debug overflow stripe) | Clip or overflow; a visible warning in debug | **Partial** | `Visual::clip`; sizes capped at `MAX_DP`; `LayoutTooDeep` warning | No overflow warning |
| `Visibility`, `Offstage` | Hide a child, keep or drop its state | **Partial** | `Semantics::hidden`, `Visual::opacity`, `bind_children` as building blocks | BL docs "No widget shows or hides its child from a signal" (roadmap R-CORE-9). `bind_children` on a `memo` does it today (Extending §3.6); no ready-made widget (D-SCOPE-19) |
| Text direction and RTL layout (`Directionality`, `TextDirection.rtl`) | Mirrors layout for right-to-left locales | **Planned** | none | Full right-to-left support in tier 2, with logical start and end edges in tier 1 (D-LAYOUT-04; roadmap R-CORE-18) |

### Scrolling and lists

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Scrolling a column (`SingleChildScrollView`, `ListView(children:)`) | Scrolls its content | **Done** | `scroll_view` | |
| Horizontal scrolling (`scrollDirection: Axis.horizontal`) | Either axis | **Done** | `ScrollView::horizontal` | |
| Lazy list (`ListView.builder`) | Builds rows on demand | **Done** | `virtual_list(len, row_height, row)`; 10,000 rows at `frames=120` on the test phone (`framework.md`) | Rows of one height, or measured ones (next row) |
| Variable row heights in a lazy list | Rows of any height | **Done** | `VirtualList::measured`: each row is as tall as its content, and the rows on screen stay where they are when a row above them changes height | An estimate is needed for rows not built. Vertical lists only; measured 2026-12-26. Was Planned until 2026-12-26 |
| Fixed extent (`itemExtent`, `prototypeItem`) | Faster layout for equal rows | **Done** | The row height argument of `virtual_list` | |
| Separated lists (`ListView.separated`) | A separator between rows | **Partial** | A divider drawn inside each row | No separator builder |
| Lazy grid (`GridView.builder`) | Builds tiles on demand | **Done** | `virtual_grid(len, columns, cell_height, cell)`: a fixed number of columns or as many as fit (`GridColumns`), square cells, a gap, keys | Every row has one height, and no cell spans columns; measured 2026-12-26. Was Not planned until 2026-12-26 |
| `CustomScrollView` and slivers (`SliverList`, `SliverGrid`, `SliverAppBar`, `SliverPersistentHeader`) | Mixed lazy content in one scroll | **Not planned** | none | No document mentions slivers |
| `PageView` | Paged horizontal or vertical scrolling | **Not planned** | none | No document mentions it |
| `RefreshIndicator` (pull to refresh) | Material pull-to-refresh | **Done** | `refresh` on `scroll_view`, `virtual_list` and `virtual_grid`, in Material 3's form, with an accessibility action | No key starts it (component contract); no iOS form; measured 2026-12-26. Was Planned until 2026-12-26 |
| `Scrollbar`, `CupertinoScrollbar` | Scroll thumbs, draggable | **Not planned** · desktop part: deferred to the desktop parity map | none | No document mentions it. In scope here: a scroll indicator and fast-scroll thumb on phones |
| `ScrollController` (offset, `jumpTo`, `animateTo`) | Reads and drives the position | **Done** | `ScrollView::offset`, `VirtualList::offset` (`Signal<f32>`: read and jump); `ScrollHandle::jump_to` and `animate_to` | The animated scroll has one spring, with no duration or curve of the app's; measured 2026-12-26. Was Partial until 2026-12-26 |
| Scroll to an item (`scrollable_positioned_list` package, `Scrollable.ensureVisible`) | Scrolls to an index or a widget | **Done** | `ScrollHandle::jump_to_row` and `animate_to_row`, for fixed and measured rows and for a grid's cells; a focused element is revealed by `BuildCx::on_reveal` | |
| Scroll notifications (`NotificationListener<ScrollNotification>`) | Start, update, end and overscroll events | **Done** | `on_phase` with `ScrollPhase` (`Idle`, `Dragging`, `Flinging`, `Bouncing`, `Animating`); the offset signal, which is past the ends while overscrolled | Told to the scroller's own listener, not up the tree; measured 2026-12-26. Was Partial until 2026-12-26 |
| Nested scrolling (`NestedScrollView`) | Coordinated inner and outer scrolls | **Partial** | The innermost claiming pan wins; `ScrollView::fit` and `extent` for an inner scroll | No hand-over of leftover scroll between scrollers |
| Overscroll effect (`StretchingOverscrollIndicator`, `BouncingScrollPhysics`) | Android stretch, iOS bounce | **Done** | Rubber-band resistance (0.55, at most 25% of the viewport) and a spring back (`framebind-widgets/src/scroll/mod.rs`) | One edge behaviour on every platform; Android's stretch is not copied |
| Scroll physics per platform (`ScrollPhysics`, `ScrollBehavior`) | Android clamping and iOS bouncing | **Partial** | On Android the platform's own `OverScroller` runs each fling (D-ANIM-06); elsewhere stock Android's `OverScroller` spline in the framework; the host sets the curve (`Env::fling`) | iOS decay: D-IOS-10, iOS §5.6 |
| Keep-alive (`AutomaticKeepAliveClientMixin`) | Keeps an off-screen row's state | **Not planned** | Rows past the 4-row buffer are disposed | No document mentions it |
| `ReorderableListView` | Drag to reorder | **Not planned** | none | No document mentions it |
| `Dismissible` | Swipe a row away | **Done** | `swipe_row`, `SwipeRow::on_swipe`, `SwipeRow::button_label` (keyboard and accessibility alternative), `SwipeRow::background` (the colour behind, shown only where a swipe uncovers it) | |
| Sticky headers (`SliverPersistentHeader`, `pinned`) | Headers that stay at the top | **Done** | `VirtualList::sticky_rows`: the section's header stays at the top and the next one pushes it up, in fixed and measured lists | A header that shrinks as it scrolls is not built (see `SliverAppBar`); measured 2026-12-26. Was Not planned until 2026-12-26 |

### Widgets: Material and Cupertino

The groups follow Flutter's widget catalog. This framework has one look (its own theme), not Material and Cupertino.

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| App widget (`MaterialApp`, `CupertinoApp`, `WidgetsApp`) | Theme, routes, localisation, title | **Not applicable** | `framebind_android::app!(\|\| AppConfig::new(root_view))` and a root view | |
| `Scaffold` | App bar, body, FAB, drawer, bottom bar, snackbar slots | **Not planned** | A screen is a `column` wrapped in `snackbar_host` | No document mentions a scaffold |
| `AppBar` | Top bar with title and actions | **Planned** | none (the gallery builds its own row) | P3 "app bar" |
| `SliverAppBar` (collapsing) | Collapses while scrolling | **Not planned** | none | No document mentions it |
| `BottomNavigationBar`, `NavigationBar` | Bottom destinations | **Partial** | `tab_bar`: tabs as selectable buttons in one group (no tab roles, R-CORE-24; no badges) | `docs/reference/framebind-widgets.md`, "Tab bar" |
| `BottomAppBar` | Bottom bar with actions | **Planned** | none | P3 "tabs and bottom bar" |
| `NavigationRail` | Side destinations for wide screens | **Not planned** · desktop part: deferred to the desktop parity map | none at `Touch`; `sidebar` is for `Compact` windows | No document mentions it. In scope here: tablets and unfolded foldables |
| `Drawer`, `NavigationDrawer` | Side sheet with destinations | **Not planned** | none | No document mentions it |
| `TabBar`, `TabBarView` | Tabs and their pages | **Planned** | none | P3 "tabs" |
| `FilledButton` (and `ElevatedButton`) | Primary action | **Done** | `button` with `ButtonVariant::Filled` | |
| `FilledButton.tonal` | Secondary filled action | **Done** | `ButtonVariant::Tonal` | |
| `TextButton` | Low-emphasis action | **Done** | `ButtonVariant::Plain` | |
| `OutlinedButton` | Bordered action | **Not planned** | none | No document mentions it |
| Disabled buttons (`onPressed: null`) | Greyed, not tappable, announced disabled | **Partial** | `Button::enabled` (milestone 2.5 part E, 2026-11-17): dimmed, stopped on every path, announced disabled; `IconButton::enabled` | BL docs "`Button` has no `enabled`"; Partial until the native comparison of part E (AGENTS.md rule 17, R-DX-7) |
| `IconButton` | Icon in a 48 dp target | **Done** | `icon_button`, `IconButton::variant`, `enabled` | |
| `FloatingActionButton` (and `.extended`) | Floating primary action | **Not planned** | none | No document mentions it |
| `SegmentedButton`, `ToggleButtons` | One or several of a set | **Partial** | `Button::selected` marks the chosen one for screen readers | No segmented widget |
| `MenuAnchor`, `PopupMenuButton` | Menus anchored to a widget | **Planned** | The text field's own Cut/Copy/Paste menu only | P3 "menu / dropdown"; overlay layer BL 2.5 UI |
| `DropdownButton`, `DropdownMenu` | Pick one from a list | **Planned** | none | P3 "menu / dropdown" |
| `TextField` | Text input | **Done** | `text_field`, `secret_field` (see Text) | |
| `TextFormField`, `Form` (validation, error text) | Validators and an error line | **Partial** | `TextField::on_change`; `TextField::error` (milestone 2.5 part E, 2026-11-17): the error line, the field's accessibility error, announced once | No validator or form API: the app validates and sets the message |
| `Checkbox` | Check box | **Done** | `checkbox` (`Role::Checkbox` with `toggled` and `mixed`, the tristate of `Checkbox(tristate: true)`) | `docs/reference/framebind-widgets.md`, "Checkbox"; built, not measured (D-SCOPE-28). Was Planned until 2026-12-14 |
| `Radio` | One of a set | **Done** | `radio_group` and `radio` (`Role::RadioGroup` and `Role::Radio`, a focus group entered at the chosen radio) | `docs/reference/framebind-widgets.md`, "Radio group"; built, not measured (D-SCOPE-28). Was Planned until 2026-12-14 |
| `Switch` | On/off | **Done** | `switch` and `switch_row` (`Role::Switch`; the Glass look's Mac density draws a checkbox) | `docs/reference/framebind-widgets.md`, "Switch" |
| `Slider` | Pick a value on a track | **Done** | `slider` (`Role::Slider` with its range, adjustable by keys and services through `BuildCx::on_adjust`; one thumb, continuous or with a step; no tick marks or value label) | `docs/reference/framebind-widgets.md`, "Slider"; built, not measured (D-SCOPE-28). Was Planned until 2026-12-15 |
| `RangeSlider` | Pick a range | **Not planned** | none | No document mentions it |
| `showDatePicker`, `DatePickerDialog` | Date picker dialog | **Planned** | none | R2 |
| `showTimePicker` | Time picker dialog | **Planned** | none | R2 |
| `Autocomplete` | Suggestions while typing | **Not planned** | none | No document mentions it |
| `SearchBar`, `SearchAnchor` | Search field with suggestions view | **Partial** | `search_field`: an inline field with a magnifier and a clear button (no suggestions view) | `docs/reference/framebind-widgets.md`, "Search field" |
| Chips (`Chip`, `FilterChip`, `InputChip`, `ChoiceChip`, `ActionChip`) | Compact tags and choices | **Partial** | `chip` and `chip_row`: a filter chip the app owns, with an optional icon, in a row that scrolls sideways (no delete icon, avatar or menu) | `docs/reference/framebind-widgets.md`, "Chips" |
| `AlertDialog`, `showDialog` | Modal dialog with actions | **Done** | `dialog(open, title, body)`, `Dialog::button` (up to three), `Dialog::dismissible` | Must be built outside any scroll view (overlay layer: BL 2.5 UI) |
| `SimpleDialog` | List of options in a dialog | **Partial** | `dialog` with a column of buttons as body | No option-list dialog |
| Full-screen dialog (`Dialog.fullscreen`) | A dialog that covers the screen | **Not planned** | A pushed screen does the job | No document mentions it |
| `BottomSheet`, `showModalBottomSheet` | Sheets from the bottom | **Planned** | none | P3 "bottom sheet" |
| `SnackBar`, `ScaffoldMessenger` | Short message with an action | **Done** | `snackbar_host`, `show_snackbar`, `Snackbar::button` | Not reachable while a dialog shows; API revisit: BL 2.5 UI (M8) |
| `MaterialBanner` | Persistent message at the top | **Not planned** | none | No document mentions it |
| `Tooltip` | Label on long press or hover | **Not planned** · desktop part: deferred to the desktop parity map | none | No document mentions it. In scope here: a label on long press; hover tooltips are desktop |
| Popovers and context menus (`CupertinoContextMenu`, `ContextMenuRegion`) | Menus on long press or right click | **Not planned** · desktop part: deferred to the desktop parity map | `BuildCx::on_long_press`, `on_context_key` handlers | No document mentions a context-menu widget. In scope here: a menu on long press; right-click menus are desktop |
| `Card` | Raised container | **Done** | `card` | |
| `ListTile` | Leading, title, subtitle, trailing row | **Done** | `list_row` (an icon tile or a view, title, subtitle, value, chevron) and `list_section`; `list_row_height` for a `virtual_list` | `docs/reference/framebind-widgets.md`, "Grouped list" |
| `Divider` | Thin line | **Done** | `divider` (1 dp, hidden from screen readers) | |
| `Badge` | Count or dot on an icon | **Not planned** | none | No document mentions it |
| `CircularProgressIndicator` | Determinate and indeterminate ring | **Partial** | `spinner` (indeterminate, drawn as dots, steps 8 times a second) | Determinate ring needs arcs: BL P2 |
| `LinearProgressIndicator` | Determinate and indeterminate bar | **Done** | `progress_bar(\|\| Some(0.4))`, `None` for a sweep | Reaches TalkBack as text, not a range: BL P2 |
| `DataTable`, `PaginatedDataTable` | Tables with sorting | **Not planned** · desktop: deferred to the desktop parity map | none | No document mentions it |
| `Icon` | Icon from a font | **Done** | `icon`, `Icon::size`, `color`, `label` | |
| Icon set (`Icons`, `CupertinoIcons`) | About 2,000 Material symbols; Cupertino icons | **Partial** | 40 Lucide icons (`framebind_widgets::icons`, `icons::ALL`) | More by adding an SVG and running `gen-icons.ts` |
| `CircleAvatar` | Round picture or initials | **Partial** | `avatar`: a circle with two initials or a check; no picture (no images) | `docs/reference/framebind-widgets.md`, "Avatar" |
| `ExpansionTile`, `ExpansionPanelList` | Collapsible sections | **Not planned** | none | No document mentions it |
| `Stepper` | Multi-step form | **Not planned** | none | No document mentions it |
| `CarouselView` | Carousel of items | **Not planned** | none | No document mentions it |
| Adaptive constructors (`Switch.adaptive`, `Slider.adaptive`) | Picks the Material or Cupertino look per platform | **Not planned** | One look everywhere | iOS §15.4: "a per-platform look is a later widget task"; no plan |
| `CupertinoPageScaffold`, `CupertinoNavigationBar`, `CupertinoSliverNavigationBar` | iOS page and large-title bar | **Not planned** | none | Per-platform look not planned (iOS §15.4) |
| `CupertinoTabScaffold`, `CupertinoTabBar` | iOS tab bar | **Not planned** | none | Same |
| `CupertinoButton` | iOS button | **Not planned** | none | Same |
| `CupertinoSwitch`, `CupertinoCheckbox`, `CupertinoRadio` | iOS controls | **Not planned** | none | Same |
| `CupertinoSlider`, `CupertinoSlidingSegmentedControl` | iOS slider and segmented control | **Not planned** | none | Same |
| `CupertinoTextField`, `CupertinoSearchTextField` | iOS text fields | **Not planned** | none | Same |
| `CupertinoAlertDialog`, `CupertinoActionSheet` | iOS alerts and action sheets | **Not planned** | none | Same |
| `CupertinoDatePicker`, `CupertinoPicker`, `CupertinoTimerPicker` | iOS wheel pickers | **Not planned** | none | Same |
| `CupertinoActivityIndicator` | iOS spinner | **Not planned** | none | Same |
| `CupertinoListSection`, `CupertinoListTile`, `CupertinoFormSection` | iOS grouped lists and forms | **Not planned** | none | Same |
| `CupertinoSliverRefreshControl` | iOS pull to refresh | **Not planned** | none | Same |

### Text

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Plain text (`Text`) | One style, wraps | **Done** | `text(content)`, `Text::style`, `color`, `max_lines` | Content is a fixed text or a closure (`TextValue`, D-API-14) |
| Rich text (`Text.rich`, `RichText`, `TextSpan`) | Mixed styles in one paragraph | **Not planned** | One style per text element | No document mentions spans |
| Inline widgets in text (`WidgetSpan`) | Widgets inside a paragraph | **Not planned** | none | No document mentions it |
| Size, weight, line height (`TextStyle.fontSize`, `fontWeight`, `height`) | Per style | **Done** | `TextStyle` `size`, `weight`, `line_height`; `TypeStyle` | |
| Italic, underline, strike-through, letter and word spacing, shadows (`TextStyle`) | Per style | **Not planned** | none | No planning document; a doc comment in `framebind-text/src/wrap/mod.rs` names italic and letter spacing as possible later fields |
| Text alignment (`TextAlign`: start, end, center, justify) | Per paragraph | **Planned** | Lines start at the left; a `Flex` can centre the text box | Roadmap R-CORE-29, tier 1 (D-SCOPE-20) |
| Max lines and ellipsis (`maxLines`, `TextOverflow.ellipsis`) | Ellipsis, fade, clip | **Partial** | `Text::max_lines`, ellipsis (`TextLayout.truncated`) | No fade or clip choice |
| Text themes (`TextTheme`, `DefaultTextStyle`) | Named styles, inherited | **Done** | `TypeRole` (Headline, Title, Body, Label, Caption), `TypeScale` | A look sets the type scale (`set_look`); the text widget follows it. |
| Bundled fonts (`pubspec.yaml` `fonts:`, `fontFamily`) | Ship and choose font families | **Planned** | `Font::from_bytes` exists in `framebind-text`, but an app cannot choose a family for a text | Decided 2026-11-16: an app may ship its own font as an opt-in; system fonts stay the default and the first-party app keeps them (D-TEXT-08; roadmap R-CORE-16) |
| `google_fonts` (first-party package) | Fonts fetched or bundled at run time | **Not planned** | none | Same decision (D-TEXT-01) |
| System fonts | The platform's default font | **Done** | `fonts.xml` read, files mapped read-only (D-MEM-02) | iOS: CoreText cascade (iOS §8) |
| Font fallback | Engine fallback by script and locale | **Done** | `FontCollection` from `fonts.xml` with script hints, read on a worker thread (D-TEXT-02) | |
| Variable fonts (`FontVariation`) | Any axis | **Partial** | `wght` set for weight and bold text, on `glyf` and `CFF2` faces (`framebind-text/src/weight/mod.rs`) | `opsz` planned for iOS (iOS §15.2); no app axis API |
| Mixed scripts in one run | Itemised by script | **Done** | Each run is split where the script changes and shaped with its own script (`framebind-text/src/fallback/script/mod.rs`, UAX #24) | A bracket pair is not matched across scripts, and Script_Extensions are not read |
| Text scaling (`MediaQuery.textScaler`) | System font size, applied to text | **Done** | `Env::font_scale` (0.5 to 3), followed without a rebuild | |
| Bold text setting (`MediaQuery.boldText`) | Reported to the app | **Done** | `App::set_font_weight_adjustment`, applied to all text | Not seen on a device: BL 2d "The look of bold text" |
| Selectable text (`SelectableText`, `SelectionArea`) | Select and copy static text | **Not planned** | Selection in fields only | No document mentions it |
| Copy and paste in fields (`AdaptiveTextSelectionToolbar`) | Platform-styled toolbar | **Done** | Own menu: Cut, Copy, Paste, Select all; handles; Ctrl shortcuts | Labels are English (Internationalisation); handle is a circle (BL 2d T7) |
| Text input and IME (`TextInputClient`) | Composition, autocorrect, CJK input | **Done** | `BuildCx::text_input`, `EditBuffer`, `ImeEdit`; typed in Latin, CJK and emoji on the phone (spec §9 2c) | |
| Controllers (`TextEditingController`) | Text, selection and composing state | **Done** | `Signal<EditBuffer>` | |
| Keyboard type and action (`TextInputType`, `TextInputAction`) | Keyboard layouts and Enter action | **Done** | `InputKind` (Text, Multiline, Email, Url, Number, Secret), `EnterAction` (Done, Go, Next, Search, Send) | No phone, date or decimal kinds |
| Capitalisation and suggestions (`textCapitalization`, `autocorrect`, `enableSuggestions`) | Keyboard hints | **Done** | `Capitalize`, `InputConfig.suggestions` | |
| Input formatters and max length (`inputFormatters`, `maxLength`) | Filter and limit input, counter | **Partial** | `EditFilter` with `BuildCx::set_edit_filter` (2026-12-17), and `TextField::accept` and `TextField::max_chars` over it (also on `secret_field` and `search_field`): the characters a field takes and a limit in characters (grapheme clusters, as `maxLength`), on the keyboard's commit and composition, typed keys and paste; `EditBuffer::with_max_len` (bytes); `on_change` may rewrite the buffer | No counter option (the gallery shows one from a memo); no formatter that rewrites text |
| Focus (`FocusNode`, `FocusScope`, `requestFocus`) | Move focus from code | **Partial** | `Env::focus` (`Signal<Option<ElementId>>`); `View::build` returns a field's `ElementId`, and writing `Env::focus` moves the focus; `FocusHandle` with `TextField::focus_handle` and `BuildCx::bind_focus_handle` (milestone 2.5 part E, 2026-11-17; building-an-app §10) | No focus scopes. The BL docs line "no way to get a field's `ElementId`" is inaccurate (completion check C1) |
| Hint and helper text (`InputDecoration.hintText`, `helperText`, `errorText`) | Field decorations | **Partial** | `TextField::placeholder`; `TextField::error` (milestone 2.5 part E, 2026-11-17) | Helper slot: BL docs |
| Obscured text (`obscureText`) | Bullets instead of characters | **Done** | `secret_field`, `InputKind::holds_secret`; masked, wiped (see Security) | |
| Autofill (`AutofillGroup`, `autofillHints`) | Platform autofill of credentials | **Partial** | `TextField::autofill` with an `AutofillHint`; the Android host gives the hinted fields to the user's autofill service, without their texts, and takes its fills (works on a phone (2026-12-26, Android 17 with a password manager)); the iPhone host sets `textContentType` for the focused field (built, not checked on a device) | Android and iPhone; no saving of a new password; no payment cards. Roadmap R-APP-5 ([D-SEC-24](decisions.md#d-sec-24)). The other direction, an app built on the framework acting as an autofill provider, is planned as a package (roadmap R-OFF-23, tier 2); Flutter has no row for it |
| Bidirectional text (Arabic, Hebrew) | Bidi per paragraph | **Planned** | Shaped, but laid out left to right | BL docs "Text is laid out left to right only"; D-TEXT-02 cost; full right-to-left support in tier 2 (D-LAYOUT-04; roadmap R-CORE-18) |
| Line breaking for CJK and Thai | ICU line breaking, dictionaries | **Partial** | UAX #14 (`unicode-linebreak`, Unicode 15.0) breaks CJK | No dictionary breaking for Thai, Lao, Khmer, Myanmar: D-TEXT-04 "revisit when localisation adds such a script" |
| Colour emoji | Platform emoji fonts | **Done** | COLRv1 painted in-house, CBDT and sbix bitmaps (D-TEXT-03) | |
| Hyphenation | Not in Flutter's paragraph API (check against Flutter's docs) | **Not planned** | none | No document mentions it |
| Text measurement (`TextPainter.layout`, `computeLineMetrics`) | Size, lines, caret and box queries | **Done** | `Painter::measure_text`, `TextPainter::layout`, `TextLayout::caret`, `offset_at`, `selection_rects` | |

### State and architecture

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Widget rebuild model (`StatelessWidget`, `StatefulWidget`, `setState`, `build`) | `build` reruns on state change; elements diff | **Not applicable** | `View::build` runs once; bindings rerun when signals change | |
| Observable values (`ValueNotifier`, `ChangeNotifier`, `ValueListenableBuilder`) | Listenable state | **Done** | `signal`, `memo`, `effect`, `untrack` | Effects run at a flush only (BL docs) |
| State management packages (`provider`, `riverpod`, `bloc`) | Packages on top of the widget tree | **Not applicable** | Signals and memos are the state model; pass them as arguments | |
| Inherited values (`InheritedWidget`, `InheritedModel`, `Provider.of`) | Values looked up from the tree | **Done** | `provide(value, \|\| view)` and `inherited` (by type, for that view and what is in it; a provided `Signal` makes the value change; 2026-12-16); `Env` for host values (`BuildCx::env`) | |
| Keys and identity (`ValueKey`, `ObjectKey`) | Keep state across reorders | **Done** | `BuildCx::bind_keyed_children`, `VirtualList::key` | |
| `GlobalKey` | Reach another widget's state or size | **Not applicable** | `ElementId`, `BuildCx::frame_signal`, signals passed by hand | |
| Lifecycle (`initState`, `dispose`, `didChangeDependencies`) | Per-state callbacks | **Done** | `Scope`, `on_cleanup`; work in a scope ends with it | |
| App lifecycle (`AppLifecycleListener`, `WidgetsBindingObserver`) | resumed, inactive, hidden, paused, detached | **Partial** | `Env::foreground` | One flag; no inactive or detached states |
| Async results (`FutureBuilder`, `StreamBuilder`) | Builds from futures and streams | **Partial** | `Channel::call_signal`, `Channel::listen`; the pattern in the guide §11; `ui_channel` hands a value from any thread to an `on_value` on the UI thread, which can set a signal, and `spawn` hands a worker's result to `done` there (milestone 2.5 part C, built, native comparison open) | No generic future or stream builder; part C's native comparison is open (AGENTS.md rule 17, roadmap R-CORE-2) |
| `async`/`await`, `Future`, `Stream` | Language-level async | **Not planned** | Callbacks and signals | Decided: no async runtime (D-REUSE-03) |
| Background work (`Isolate`, `compute`) | Isolates with message passing | **Partial** | Plain Rust threads; `spawn` (work on a bounded pool of 2 threads, its result back on the UI thread) and `ui_channel` (a value from any thread, a long-lived worker's included, back to the UI thread, with a wake), milestone 2.5 part C, built, native comparison open; `BlockingChannel` for platform calls off the UI thread | The channel from core threads back to the UI thread (BL 2.5 host O-I7) is built; part C's native comparison is open (AGENTS.md rule 17, roadmap R-CORE-2) |
| Timers (`Timer`, `Timer.periodic`) | Event-loop timers | **Done** | `after`, `Timer::cancel`; `ticker` | Fire inside frames only |
| Error handling (`FlutterError.onError`, `ErrorWidget.builder`) | Hooks and a red error screen in debug | **Partial** | JNI calls guarded (panics become a log line); warnings (`warn`, `App::take_warnings`) | Failure screen and fatal state: BL 2.5 host O-I3 |
| Several app instances or windows | One engine, several views (desktop) | **Partial** · desktop: deferred to the desktop parity map | A second `App` inside the first works (BL 2d O-M22) | No host has several windows; iPad scenes are a non-goal (iOS §1.4) |

### Navigation and routing

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Stack navigation (`Navigator.push`, `pop`) | Imperative screen stack | **Done** | `navigator(root)`, `Navigator::push`, `pop`, `depth`, `can_pop` | The root closure receives the navigator's handle (D-API-15) |
| Page transitions (`MaterialPageRoute`, `CupertinoPageRoute`, `PageRouteBuilder`) | Platform transitions, custom ones | **Partial** | One slide with a spring; the screen below shifts and dims | No custom or per-platform transitions; no document mentions them |
| Predictive back (`PredictiveBackPageTransitionsBuilder`) | Android 14+ predictive back (check against Flutter's docs) | **Done** | `BackEvent` progress drives the navigator (`App::back`) | The animated form needs Android 14+; Android 13 gets a plain back callback (architecture §9) |
| Back interception (`PopScope`) | Blocks or handles a pop | **Done** | `BuildCx::on_back(e, enabled, f)` | |
| Returning a result (`Navigator.pop(result)`) | A future completes with the result | **Partial** | Pass a `Signal` from the screen below | No result API |
| Named routes (`MaterialApp.routes`, `pushNamed`) | String routes (not recommended by Flutter) | **Not planned** | none | No document mentions it |
| Declarative routing (`Router`, `go_router` first-party package) | URL-like routes, deep-linkable pages | **Not planned** | none | No document mentions it |
| Deep links and app links (`go_router`, Android App Links, iOS Universal Links) | Opens a screen from a link | **Not planned** | none | No document mentions it for the framework |
| Nested navigators (`Navigator` in a tab, `StatefulShellRoute`) | Per-tab stacks | **Planned** | One navigator per app | Guide §7: "nested navigators are not supported"; tabs with their own stacks are tier 1 since 2026-11-16 (D-SCOPE-20; roadmap R-CORE-19) |
| Modal routes and overlays (`Overlay`, `OverlayEntry`, `ModalRoute`) | Window-level layer for popups | **Planned** | `BuildCx::set_on_top`; a dialog's scrim covers the window (`BuildCx::set_covers_window`) | BL 2.5 UI "a window-level overlay layer" |
| `Hero` | Shared-element transition between routes | **Not planned** | none | No document mentions it |
| State restoration (`RestorationMixin`, `restorationScopeId`) | Restores state after the process ends | **Not planned** | none | iOS §11.3: "None, as on Android" |
| Surviving configuration changes (activity recreation) | The engine survives in `FlutterActivity` (check against Flutter's docs) | **Partial** | Listed `configChanges` do not recreate the activity (D-ANDROID-04) | An unlisted change loses state; process-scoped host: BL 2.5 host O-I4 |

### Animation

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Explicit animations (`AnimationController`, `Ticker`) | Frame-driven controllers | **Done** | `ticker`, `Ticker::start`, `stop`, `sleep`; `Animated` from `spring` and `tween`; `frame_time` | |
| Implicit animations (`AnimatedContainer`, `AnimatedOpacity`, `AnimatedPadding`, `TweenAnimationBuilder`) | Animate when a property changes | **Partial** | `spring(target, ..)` or `tween(target, ..)` read inside `bind_visual`, `bind_transform`, `bind_layout`; `framebind_motion::animated_show` (a child fades in and out, and its height grows and shrinks; 2026-12-15) and `animated_size` (a box follows its child's size; 2026-12-16) | No ready-made widget for another property: a position, a padding, a colour (roadmap R-OFF-13). Stays Partial: Done means a ready-made, tested piece (D-SCOPE-19) |
| Tweens and curves (`Tween`, `CurvedAnimation`, `Curves`) | Typed tweens, about 40 curves, custom curves | **Partial** | `Tween` (duration, `Easing`): `Linear`, `Standard`, `StandardAccelerate`, `FastOutSlowIn`, `EaseOut`, `EaseInOut` | No custom curves; no document mentions more |
| Physics (`SpringSimulation`, `FrictionSimulation`, `GravitySimulation`) | Simulations driving a controller | **Partial** | `SpringConfig` (`SNAPPY`, `GENTLE`, `BOUNCY`), retargeting keeps velocity; fling friction inside `scroll_view` | No public friction or gravity simulation |
| Staggered animations (`Interval`) | Several tweens on one controller | **Partial** | `after` timers plus tweens | No interval API |
| Animated layout (`AnimatedSize`, `AnimatedPositioned`, `AnimatedAlign`) | Layout changes animate | **Partial** | `framebind_motion::animated_size` (a box moves to its child's width and height, as Compose's `animateContentSize`; relayout per frame while it moves) | No ready-made widget for a position or an alignment: `bind_transform` or `bind_layout` reading an `Animated`. `animated_size` is built, not measured (D-SCOPE-28): `docs/reference/framebind-motion.md`. Stays Partial: Done means a ready-made, tested piece (D-SCOPE-19) |
| Switch animations (`AnimatedSwitcher`, `AnimatedCrossFade`) | Cross-fade between children | **Done** | `framebind_motion::cross_fade` (one child per key, the old one fading out under the new one) | `docs/reference/framebind-motion.md`, "`cross_fade`"; the box takes the new child's size at once when the fade ends, where `AnimatedCrossFade` animates it; built, not measured (D-SCOPE-28). Was Not planned until 2026-12-15 |
| `AnimatedList` | Animated inserts and removals | **Not planned** | none | No document mentions it |
| Scale and rotation animations (`ScaleTransition`, `RotationTransition`) | Transform animations | **Planned** | none (translation and opacity only) | BL docs "`Transform` translates only" |
| Lottie and Rive (packages) | After Effects and Rive files | **Not planned** | none | No document mentions it |
| Animated icons (`AnimatedIcon`) | Morphing Material icons | **Not planned** | none | No document mentions it |
| Frame scheduling (`SchedulerBinding`, `scheduleFrame`) | One frame per vsync while needed | **Done** | Frames only on change, animation or input; `App::next_deadline_ns`; `Ticker::sleep` | See section 4 |
| Refresh-rate control (`FlutterView.display`, platform hints) | Engine picks the rate; no app API on Android (check against Flutter's docs) | **Planned** | none | R11 (next item of work, `status.md`) |
| Reduce motion (`MediaQuery.disableAnimations`) | Reported to the app | **Partial** | `Env::reduce_motion`, set on Android from the animator duration scale (0 is "Remove animations") and on Apple systems from Reduce Motion; read by the dialog, the navigator, the switch, the segmented control, the scroll view, `animated_show`, `cross_fade` and `animated_size` | An animation that does not read it yet |

### Gestures and input

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Tap (`GestureDetector.onTap`, `InkWell`) | Tap with press state | **Done** | `BuildCx::on_tap`, `on_tap_at`, `on_press_change` | |
| Double tap (`onDoubleTap`) | Second tap within a time | **Done** | `BuildCx::on_double_tap_at` (300 ms, 100 dp) | |
| Long press (`onLongPress`, `onLongPressMoveUpdate`) | Long press and drag after it | **Done** | `BuildCx::on_long_press`, `on_long_press_at`, `on_long_press_drag` (500 ms) | |
| Pan and drag (`onPanUpdate`, `onHorizontalDragUpdate`) | Drags with velocity | **Done** | `BuildCx::on_pan(e, Axis, f)`, `PanEvent` with velocity | |
| Gesture arena | Competing recognisers, one winner | **Done** | `framebind-core/src/gesture/arena.rs`: innermost claiming pan wins | |
| Scale and rotation (`onScaleUpdate`) | Pinch zoom and rotate | **Not planned** | Only the first pointer counts until it lifts | No document mentions multi-touch |
| Custom recognisers (`RawGestureDetector`, `GestureRecognizer` subclasses) | App-defined gestures in the arena | **Not planned** | Adding a gesture means changing `framebind-core` (architecture §15) | No document mentions a public recogniser API |
| Raw pointer events (`Listener`) | Down, move, up, cancel, hover, signal | **Partial** | `BuildCx::on_down` | No raw move or up handler for app code |
| Drag and drop (`Draggable`, `DragTarget`, `LongPressDraggable`) | Drag data between widgets | **Not planned** · desktop part: deferred to the desktop parity map | `on_long_press_drag` gives moves only | No document mentions it. In scope here: dragging inside one app; between windows is desktop |
| Ink ripple (`InkWell`, `InkRipple`) | Material press feedback | **Partial** | Pressed colours (`ColorRole::SurfacePressed`, `PrimaryPressed`) | No ripple; no document mentions it |
| Mouse hover and cursors (`MouseRegion`, `SystemMouseCursors`) | Hover, enter, exit, cursor shape | **Planned** · desktop: deferred to the desktop parity map | none | BL 2d O-M26; D-DESKTOP-02; roadmap R-DESK-1 |
| Mouse buttons and right click | Secondary and tertiary buttons | **Planned** · desktop: deferred to the desktop parity map | `PointerKind::Mouse` is recognised; clicks act as touches | BL 2d O-M26; roadmap R-DESK-1 |
| Scroll wheel and trackpad (`PointerScrollEvent`, `PointerPanZoomStartEvent`) | Wheel and trackpad scrolling | **Planned** · desktop: deferred to the desktop parity map | none | BL 2d O-M26; roadmap R-DESK-1. The phone part (a mouse wheel on a phone or tablet scrolling a list) stays in scope: roadmap R-CORE-25 |
| Keyboard shortcuts (`Shortcuts`, `Actions`, `Intent`, `CallbackShortcuts`) | App-defined key bindings | **Partial** · desktop: deferred to the desktop parity map | Fixed keys: Tab, arrows, Enter, Space, context-menu key; Ctrl shortcuts in fields | No app-defined shortcut map; no document mentions one. A hardware keyboard on a phone or tablet stays in scope through the Hardware keys row |
| Focus traversal (`FocusTraversalGroup`, `FocusTraversalOrder`) | Ordered, grouped traversal | **Partial** | Tab and D-pad in tree order, confined to a shown modal | No custom order or groups |
| Hardware keys (`KeyboardListener`, `HardwareKeyboard`) | All key events | **Partial** | `Key` (Char, arrows, Tab, Enter, Escape, Home, End, Page Up, Page Down, Backspace, Delete, ContextMenu), `Modifiers`; dead keys composed (not seen on a device: BL 2d); a focused element and the elements around it claim any key but Tab (`BuildCx::on_key`), after the focused field's own keys and before the focus moves | No function or media keys (C2); no claim is asked while a text field has the focus (shortcuts still see the keys a field refuses) |
| Stylus (`PointerDeviceKind.stylus`, pressure, tilt; Scribble) | Pen kind, pressure, tilt, handwriting | **Partial** | The Android host reports a stylus or eraser as `PointerKind::Pen` (`framebind-android` `pointer_kind`), but no `framebind-core` handler passes the kind on, so app handlers cannot tell a pen from a finger (C3) | No pointer kind, pressure or tilt in app handlers; no handwriting input |
| Haptics (`HapticFeedback`) | Light, medium, heavy, selection clicks | **Partial** | The host buzzes on a refused paste only | No app haptics API; no document mentions one |
| Platform touch constants (`kTouchSlop`, `kLongPressTimeout`) | Shared constants | **Done** | Android's values: 8 dp slop, 500 ms long press (D-INPUT-02) | |

### Theming and adaptivity

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Theme data (`ThemeData`, `Theme.of`) | App-wide and subtree themes | **Partial** | `Theme` (colours, type scale, space, radius, controls, materials), `default_theme(dark)`, `Look`, `set_look`, `ThemeSource` | An installed look reaches the built-in widgets through `ThemeSource` (read 2026-12-18), and `theme_override` themes a subtree (Per-widget themes); R-CORE-15's further colour roles are missing. |
| Colour schemes and Material 3 (`ColorScheme`) | About 45 roles, Material 3 by default (check against Flutter's docs) | **Partial** | `ColorRole`: 11 roles | No Material 3 scheme |
| Seed colours (`ColorScheme.fromSeed`) | Scheme from one colour | **Not planned** | none | No document mentions it |
| Dark mode (`ThemeMode`, `MediaQuery.platformBrightness`) | System, light, dark | **Done** | `Env::system_dark`, `Env::dark_override`, `Env::dark` | |
| Dynamic colour (`dynamic_color` package) | Android 12+ wallpaper colours | **Not planned** | none | No document mentions it |
| Typography (`Typography`, `TextTheme`) | Material type scale | **Done** | `TypeScale` with five roles | Fixed scale |
| Density (`VisualDensity`, `MaterialTapTargetSize`) | Compact or comfortable | **Not planned** · desktop: deferred to the desktop parity map | 48 dp targets everywhere (`MIN_TOUCH_DP`) | No document mentions it |
| Per-widget themes (`FilledButtonTheme`, `Theme` on a subtree) | Overrides for one widget kind or one subtree | **Partial** | `theme_override(adjust, child)`: one widget or a subtree under the theme around it passed through `adjust`, following the installed look, dark mode and the density with no rebuild (R-CORE-15) | No theme per widget kind: an override changes the roles every widget in it reads |
| Responsive layout (`LayoutBuilder`, `MediaQuery.sizeOf`, breakpoints) | Size-driven layouts | **Partial** | `BuildCx::frame_signal`, wrapping rows, `Env::window_size`, Material 3's width classes (`WidthClass`, `WindowSize::width_class`, the `MIN_*_WIDTH_DP` edges), `width_layout` (a child per width class) | No builder by the parent's size: `width_layout` follows the window's width class |
| Platform adaptation (`Theme.platform`, `defaultTargetPlatform`) | Per-platform look and behaviour | **Planned** | none: nothing adapts per platform, and `Env` has no platform value (was Partial until 2026-11-15, C4) | D-IOS-10, iOS §5.6: a host-set fling curve. A per-platform look is not planned (iOS §15.4) |
| Orientation (`OrientationBuilder`) | Portrait or landscape | **Done** | Rotation without recreating the activity (D-ANDROID-04), redraw at the new size | |
| Orientation lock (`SystemChrome.setPreferredOrientations`) | Set at run time | **Not planned** | The app's manifest | No document mentions a run-time API |
| System bars (`SystemChrome.setSystemUIOverlayStyle`, `setEnabledSystemUIMode`) | Bar colours, icon brightness, immersive mode | **Partial** | Edge to edge with insets; bar icons follow dark mode (`HostActivity`) | No app control, no immersive mode |
| High contrast (`MediaQuery.highContrast`) | Reported to the app | **Not planned** | none | No document mentions it |
| Foldables (`MediaQuery.displayFeatures`) | Hinges and folds | **Not planned** | none | No document mentions it |

### Accessibility

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Semantics annotations (`Semantics`) | Roles, labels, values, flags, actions | **Done** | `Semantics` (role, label, value, hidden, disabled, toggled, selected, live, set size, position, modal), `BuildCx::bind_semantics` | |
| Merge and exclude (`MergeSemantics`, `ExcludeSemantics`) | Combine or hide subtrees | **Done** | `BuildCx::set_merge_semantics` (one node named by its descendants; those that stand on their own keep their nodes; 2026-12-15); `Semantics.hidden` | |
| Android screen reader (TalkBack) | Semantics mapped to Android | **Done** | AccessKit tree, vendored `accesskit_android` (D-A11Y-03) | Automated tests only, no device walk-through (D-A11Y-04) |
| iOS screen reader (VoiceOver) | Semantics mapped to iOS | **Partial** | The iPhone's host maps the accessibility tree to UIKit elements for VoiceOver and Switch Control (`b4187edb`) | A check with VoiceOver on a real iPhone |
| Desktop screen readers (Narrator, Orca, VoiceOver on macOS) | Windows, Linux and macOS support (check against Flutter's docs) | **Planned** · desktop: deferred to the desktop parity map | none | BL after v1 "desktop and iOS accessibility adapters" (a section title; its items are checks for when adapters arrive); roadmap R-DESK-4 |
| Announcements (`SemanticsService.announce`) | Speak a message now | **Done** | `announce(text, Urgency)` | |
| Live regions (`Semantics.liveRegion`) | Changes read automatically | **Done** | `Semantics.live` (`LiveRegion::Polite`) | |
| Headings and list positions (`Semantics.header`, collection info) | Navigation by headings and lists | **Done** | `Role::Heading`, `Role::List`, `Semantics.set_size`, `position` | |
| Custom actions (`CustomSemanticsAction`) | Extra actions in the screen reader's menu | **Done** | `BuildCx::accessibility_action`, `on_activate`, `on_scroll_page` | |
| Numeric ranges (`Semantics.value` with increase and decrease) | Progress and slider values | **Partial** | `Semantics::range` (`RangeValue`) on the node; `BuildCx::on_adjust` takes a service's increment, decrement and set value and the arrow, Home, End and page keys (2026-12-14), and `slider` uses them (2026-12-15); the Apple host delivers no increment or decrement | BL P2 "`Semantics` has no numeric range" |
| Disabled elements | Not tappable and announced | **Partial** | `Semantics.disabled` refuses focus and accessibility actions; the opt-in `BuildCx::bind_enabled` (milestone 2.5 part E, 2026-11-17) skips an element's tap, press-down, long press and activation handlers while its `EnabledValue` reads false | On an element with `Semantics.disabled` alone a pointer tap still runs: D-A11Y-07 stays in force (the 2.5 spec's decision 13, answered no on 2026-11-17: each widget handles it, through the opt-in or its own handlers) |
| Large fonts and bold text | See Text | **Done** | `Env::font_scale`, font weight adjustment | |
| Reduce motion (`MediaQuery.disableAnimations`) | See Animation | **Partial** | `Env::reduce_motion` on Android and Apple systems; read by the dialog, the navigator, the switch, the segmented control, the scroll view, `animated_show`, `cross_fade` and `animated_size` | An animation that does not read it yet |
| Guideline tests (`meetsGuideline`: tap targets, labels, contrast) | Checks in widget tests | **Partial** | The component contract (48 dp, labels) checked per widget; the gallery's `checked(phone, page)` asserts every button and field has a name | No contrast check, no generic checker |
| Semantics debugger (`showSemanticsDebugger`) | Overlay of the semantics tree | **Not planned** | none | No document mentions it |

### Internationalisation

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Built-in widget strings (`flutter_localizations`, `GlobalMaterialLocalizations`) | Framework strings in many languages | **Planned** | English only ("Show", "Hide", menu labels) | BL 2d T6/T7 ("Strings go through localisation once it exists"); `status.md` "Before the open-source release"; roadmap R-CORE-17. No mechanism is designed (C7) |
| Message catalogues (`gen-l10n`, ARB files, `AppLocalizations`) | Generated, typed message lookup | **Not planned** | none | No document mentions an app message system |
| Plurals and selects (`intl` `Intl.plural`, ICU syntax) | Per-locale plural rules | **Not planned** | none | No document mentions it |
| Date and number formats (`DateFormat`, `NumberFormat`) | Locale-aware formatting | **Not planned** | none | No document mentions it |
| Locale-aware pickers | Week start, 12/24-hour time | **Planned** | none | R2 "follow the system locale for week start and 12/24-hour time" |
| Right-to-left locales | Direction from the locale | **Planned** | none | Full right-to-left support in tier 2 (D-LAYOUT-04; roadmap R-CORE-18) |
| Locale switching (`Localizations.override`, `Localizations.localeOf`) | Read and change the locale | **Not planned** | No locale in `Env` | Whether `locale` joins `configChanges` is open: BL 2.5 host O-I4 |
| Locale-aware fonts | Locale picks CJK glyph variants | **Done** | The system locale's language picks the preferred CJK face (architecture §6) | |

### Platform integration

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Method calls to platform code (`MethodChannel`) | Named async calls, `StandardMessageCodec` | **Done** | `framebind_core::plugin::Channel::call`, `CallHandle::cancel`, Kotlin `Plugin.onCall`; on the iPhone `PlatformHalf::call`, in Rust | No Swift side |
| Event streams (`EventChannel`) | Platform events to Dart | **Done** | `Channel::listen`, Kotlin `PluginHost.emit` | A listener cannot be removed before its scope goes: BL docs |
| Calls from background threads (`BackgroundIsolateBinaryMessenger`) | Channels from background isolates | **Done** | `BlockingChannel` (`Send + Sync`, timeout) | Not on the UI thread |
| Message codec (`StandardMessageCodec`, `JSONMessageCodec`, `BinaryCodec`) | Maps, lists, typed data | **Partial** | `Writer`, `Reader`: u8, u32, u64, i64, f64, bool, bytes, str, list, option | Untyped; no maps; the generator (next row) is the planned answer |
| Type-safe generated bindings (Pigeon, first-party) | Generates both sides from a spec | **Planned** | none | R3 |
| Background task queues (`makeBackgroundTaskQueue`) | Per-channel background threads | **Planned** | Built in milestone 2.5 part B (2026-11-17): a pool per background plugin sized by `Plugin.concurrency`, and the `plugin-control` thread for its cancel, listen and unlisten (D-PLUGIN-11) | R10 (with M2.5); Planned until its native comparison (AGENTS.md rule 17, R-DX-7) |
| iOS side of plugins (Swift, Objective-C) | Every plugin has one | **Partial** | An Apple half in Rust for each of the framework's plugins: HTTPS, connectivity, the file picker, Live Updates and the demo (`plugins/<name>/apple`) | Their comparison with SwiftUI (rule 17); no plugin bridge in Swift |
| Native interop (`dart:ffi`, FFIgen) | Calls C from Dart | **Not applicable** | Rust calls C directly | |
| Direct JNI from app code (JNIgen) | Generated Java bindings | **Not planned** | none | Decided: a plugin API that needs JNI is an anti-goal (components design §3) |
| Plugin packages (federated plugins, `plugin_platform_interface`) | pub packages with native code, automatic registration | **Partial** | A Rust crate plus a Gradle module, listed by hand in `HostActivity.plugins`; permissions allowlisted (D-PLUGIN-02) | No package listing: R7. Automatic discovery is an anti-goal (components design §3) |
| Runtime permissions (`permission_handler`, community package) | Ask and check permissions | **Partial** | `PluginHost.requestPermission` for plugin authors | Shared permissions plugin: R5 |
| Activity results (`ActivityResultListener` in plugins) | Start an activity for a result | **Done** | `PluginHost.startForResult` | |
| Camera (`camera`, first-party) | Preview, photo, video | **Planned** | none | R5 |
| Image picker (`image_picker`, first-party) | Pick from gallery or camera | **Planned** | none | R5 |
| File picker (`file_selector`, first-party; `file_picker`, community) | Open and save dialogs | **Partial** | `framebind-plugin-file-picker`: one file, at most 32 MiB, from the system's own picker on Android and the iPhone | No save dialog and no choice of several files; the native comparison (rule 17); roadmap R-OFF-4 |
| App directories (`path_provider`, first-party) | Documents, cache, temp paths | **Not planned** | none | No document mentions it |
| Key-value storage (`shared_preferences`, first-party) | Small persistent settings | **Not planned** | none | No document mentions it |
| Secure storage (`flutter_secure_storage`, community) | Keystore and Keychain | **Planned** | none | CD §5.3 "Secure storage (Keystore) and biometrics" (M1d); iOS §12.4 |
| Biometrics (`local_auth`, first-party) | Fingerprint and face unlock | **Planned** | none | CD §5.3 (M1d); spec §7.1 (`BiometricPrompt` with a `CryptoObject`) |
| Open URLs (`url_launcher`, first-party) | Browser, mail, phone links | **Planned** | none | CD §5.3 "Open URL" (M3) |
| Share (`share_plus`, community) | System share sheet | **Planned** | none | CD §5.3 "share text" (M3) |
| Web view (`webview_flutter`, first-party) | Embedded browser | **Planned** | none | R4 |
| Maps (`google_maps_flutter`, first-party) | Map view | **Planned** | none | R9, after R4 |
| In-app purchase (`in_app_purchase`, first-party) | Store purchases | **Planned** | none | R9 |
| Local notifications (`flutter_local_notifications`, community) | Scheduled notifications | **Planned** | none | R5 |
| Push notifications (`firebase_messaging`, Firebase package) | FCM and APNs | **Not planned** | none | Components design §3 lists "push notifications" as not in that work; no roadmap item |
| Video player (`video_player`, first-party) | Playback | **Planned** | none | R4 (video as an embedded native view) |
| Sensors (`sensors_plus`, community) | Accelerometer, gyroscope | **Not planned** | none | No document mentions it |
| Connectivity (`connectivity_plus`, community) | Network state | **Partial** | `framebind-plugin-connectivity`: online, metered and the kind of network, once or on each change, on Android and the iPhone | The native comparison (rule 17); roadmap R-OFF-9 |
| Device and package info (`device_info_plus`, `package_info_plus`, community) | Model, OS, app version | **Partial** | The demo plugin returns model, OS version and app version (`plugins/demo`) | A demo, not a framework plugin |
| Sign-in (`google_sign_in`, first-party) | Google sign-in | **Not planned** | none | Spec §2 "Not in v1: … Google sign-in" (app scope) |
| Quick actions (`quick_actions`, first-party) | Home-screen shortcuts | **Not planned** | none | No document mentions it |
| Background execution (`workmanager`, community; background isolates) | Work while the app is closed | **Not planned** | none | No document mentions it |
| Clipboard (`Clipboard.setData`, `getData`) | Plain text copy and paste | **Done** | `clipboard_copy`, `clipboard_cut`, `clipboard_paste`; sensitive copies (see Security) | |
| Add to an existing native app (add-to-app) | Embed in a native app | **Not planned** | The host is a whole activity (`HostActivity`) | No document mentions it |

### Storage, networking and data

What the framework provides or plans, what belongs to the app, and what is a plugin. An app can use any Rust crate on its own threads, for example `tungstenite` for WebSocket or `rusqlite` for SQLite.

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| HTTP client (`http` package, `dart:io` `HttpClient`) | Built-in client plus packages | **Partial** | `framebind-plugin-https`, the framework's HTTPS plugin over the platform stack, with tests (an Android half, compared with a direct call on 2026-12-12, and an Apple half over `NSURLSession`; D-PLUGIN-18, D-PLUGIN-20). Missing: the native comparison on the iPhone (roadmap R-IOS-13) | Was Planned until 2026-11-15 (C8), then Not planned as the app's work. D-PLUGIN-18 made it a framework plugin on 2026-12-11 (roadmap R-OFF-5). Not planned to Partial on 2026-12-12 |
| WebSocket (`dart:io` `WebSocket`, `web_socket_channel`) | Built in | **Not planned** | Nothing | Belongs to the app; no framework document mentions it |
| JSON (`dart:convert`, `json_serializable`) | Built in plus code generation | **Not applicable** | The Rust ecosystem (`serde`); the app's choice | |
| Local database (`sqflite`, `drift`, packages) | Packages | **Not planned** | Nothing | Belongs to the app |
| Files (`dart:io` `File`) | Built in | **Not applicable** | `std::fs` | App directories: see `path_provider` above |
| Assets (`pubspec.yaml` `assets:`, `rootBundle`) | Bundled files read at run time | **Not planned** | Icons compiled in; `include_bytes!` | No document mentions an asset system |
| Network image cache | Package (`cached_network_image`) | **Planned** | none | R1 (memory cache; network through a plugin) |
| Offline sync and conflict handling | Packages or app code | **Not planned** | Nothing | Belongs to the app |

### Tooling and developer experience

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Hot reload | Injects code, keeps state; debug builds | **Planned** | none | An attempt, after a feasibility spike (tier 3); the design is open (D-SCOPE-15; roadmap R-DX-4) |
| Hot restart | Restarts the app with new code | **Planned** | A rebuild and reinstall (`scripts/build-android.sh`) | Fast restart, the first deliverable of the hot-reload work, with the release (D-SCOPE-15; roadmap R-DX-4) |
| Widget inspector (DevTools) | Tree, layout, properties | **Not planned** | none | No document mentions it |
| Performance view and overlay (DevTools, `showPerformanceOverlay`) | Frame timeline, raster and UI times | **Partial** | `frames=… ui_avg_us … render_avg_us` log line once a second; `Env::show_frame_stats` | No timeline |
| CPU profiler (DevTools) | Dart CPU profile | **Not planned** | Native profilers apply to a native library; nothing documented | No document mentions profiling tools |
| Memory view (DevTools) | Heap snapshots, allocation tracking | **Partial** | `scripts/measure.sh` (PSS, graphics, GPU memory); allocation-count tests | No in-app heap view |
| Network view (DevTools) | HTTP traffic | **Not planned** | none (nothing may log payloads: `AGENTS.md` rule 7) | No document mentions it |
| App size tool (DevTools) | Size breakdown | **Partial** | Size measured by hand per milestone (spec §4.3) | No tool |
| Project creation (`flutter create`) | Templates for every platform | **Done** | `framebind create` writes an app for Android, iPhone, Mac, Linux and Windows, or for those `--platforms` names (guide §1) | On Windows the tool ran on GitHub's machine only |
| Build and run (`flutter run`, `flutter build`) | One CLI for every target | **Done** | `framebind build` and `framebind run` for all five platforms (guide §1) | Linux and Windows apps are built on their own system only. On Windows the tool ran on GitHub's machine only |
| Environment check (`flutter doctor`) | Checks SDKs and devices | **Done** | `framebind doctor`, and `--fix` for what it may install | On Windows it ran on GitHub's machine only |
| IDE support (VS Code and Android Studio plugins) | Run, debug, reload from the IDE | **Not planned** | Standard Rust tooling applies | No document mentions a framework IDE plugin |
| Debugger (DevTools debugger, IDE breakpoints) | Source-level Dart debugging | **Not planned** | Nothing documented | No document mentions it |
| Code generation (`build_runner`) | Generated serialisers, routes | **Not applicable** | Rust macros and `build.rs` (`app!`, the icon generator) | |
| Lints (`flutter_lints`, analyzer) | Recommended lint set | **Done** | `cargo clippy -D warnings`, `missing_docs` warned in the eight framework crates | |
| Formatting (`dart format`) | Standard formatter | **Done** | `cargo fmt` | |
| Logging (`debugPrint`, `dart:developer` `log`) | Free-form logs | **Not planned** | Warnings with kinds and counts only (`warn`, tag `Framebind`) | Decided against: no free-form text in logs (D-SEC-01). Was Partial until 2026-11-15 (B8) |
| Build modes (debug, profile, release) | Three modes | **Partial** | `android-dev` (optimised, debug checks) and release (D-PERF-05) | No profile mode; no release baselines (`status.md` "Measuring") |
| Flavours (`--flavor`, `--dart-define`) | Build variants and compile-time values | **Not planned** | `release --allow-screenshots` only | No document mentions flavours |
| Package manager and registry (`pub`, pub.dev) | Packages with native code | **Not applicable** | Cargo and crates.io for Rust, Maven for Android modules | |
| Documentation and samples | Docs site, API docs, cookbook, codelabs, samples | **Done** | `cargo doc`, five crate references, three guides, the gallery, `examples/widget-pack` | No cookbook |

### Testing

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Unit tests (`package:test`, `flutter test`) | On the development machine | **Done** | `cargo test --workspace` | |
| Widget tests (`testWidgets`, `WidgetTester`, `find`, `pumpWidget`) | Headless widget tests with finders | **Partial** | `App` driven in tests: `App::frame`, `pointer`, `key_event`, `back`, the accessibility tree; helpers per crate (`probe`, `Phone`, `assert_steady`) | No shared public test library or finders; helpers are copied (guide `testing.md` §2) |
| Fake time (`tester.pump(duration)`, `fakeAsync`) | Control time in tests | **Done** | Frame times passed to `App::frame`; `run_until_idle` | |
| Golden image tests (`matchesGoldenFile`) | Pixel comparisons | **Planned** | none | D-TEST-05 (2d-2, no plan); D-IOS-13 reference frames |
| On-device integration tests (`integration_test`) | Drive the app on a device | **Planned** | none on Android; `scripts/measure.sh` drives the gallery for measurements | iOS §2.3: a gallery UI-test target (`GalleryUITests/`) that waits for a device; iOS §16's milestones do not include it; nothing planned on Android (C9). Roadmap R-DX-6 proposes an Android driver |
| Driver tests (`flutter_driver`, Patrol, community) | Out-of-process driving | **Not planned** | none | No document mentions it |
| Accessibility tests (`ensureSemantics`, `meetsGuideline`) | Semantics in tests | **Partial** | The tree built in tests and checked through `accesskit_consumer` | No guideline checker |
| Mocking platform calls (`setMockMethodCallHandler`) | Fake channel handlers | **Done** | `TestNative::install`, `take`, `answer` | Held start-up calls must be answered by hand: BL P2 |
| Native-side plugin tests | Platform unit tests (JUnit, XCTest) | **Partial** | JUnit 4 in `:host` | A plugin's Kotlin half cannot be unit-tested: `PluginCall`'s constructor is internal (BL docs) |
| CI and coverage (`flutter test --coverage`, CI recipes) | Coverage output; documented CI services | **Planned** | Checks run by hand | CI for the public repository from the first public release (D-TEST-08; roadmap R-OSS-8); no document mentions coverage |

### Performance and footprint

Numbers are in [`framework.md`](framework.md) ("Scorecard against the native Kotlin app" and "Measured on the test phone"); only their status is listed here.

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Renderer (Impeller) | Default on iOS and on Android API 29+; OpenGL fallback below; default on desktop since 3.47 | **Done** | Own Vulkan 1.1 renderer (`framebind-render`) | Metal: iOS §3 |
| Fallback renderer | Android OpenGL when Vulkan is missing | **Planned** · desktop part: deferred to the desktop parity map | none: the app requires Vulkan 1.1 (D-RENDER-08), so a device without working Vulkan 1.1 cannot run it | D-RENDER-05 OpenGL ES 3.0 and 3.3; not scheduled since 2026-11-19 (lowest priority, looked at again only when a device or user shows Vulkan missing or broken; roadmap R-CORE-23). Kept as **Planned**, which this map's legend uses for a named item with no date. In scope here: the Android fallback; the Windows and Linux use belongs to track G |
| Shader compilation jank | Impeller compiles shaders and pipelines ahead of time | **Done** | WGSL compiled to SPIR-V at build time; five pipelines (D-RENDER-02) | |
| Frame time | DevTools frame chart | **Done** | Measured: `ui_avg_us` 816–930 on the List fling at 120 Hz | Not compared with native or Flutter frame times |
| Memory | DevTools memory view | **Done** | Measured against native and Flutter (link above) | One phone, one list app |
| Startup time | `flutter run --trace-startup` | **Partial** | Cold 560 ms, warm 176 ms, measured once | Not compared (`framework.md`) |
| App size | `--analyze-size` | **Done** | `scripts/check-app-size.sh`. The gallery's APK for one phone: 10.34 MB, 2.84 MB of it photos (2026-12-26). A small app's library: 3.80 MB ([results](../benchmarks/results/android/2026-12-26-app-size.md)) | The budget of 5 MB (spec §4.3) is passed by the gallery |
| Idle cost | Ticks while idle (check against Flutter's docs) | **Done** | No frames at rest (tested) | |
| Release baselines | Profile and release modes | **Partial** | Today's baselines are debug (`android-dev`) | `status.md` "Measuring"; no plan item |

### Platforms and distribution

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Android | API 24 to 37; x64, Arm32, Arm64 (Flutter 3.50) | **Done** | API 30 and later, Vulkan 1.1, `arm64-v8a` and `x86_64` | |
| Android below API 30, and 32-bit Arm | Supported from API 24, Arm32 | **Not planned** | none | Decided: D-SCOPE-02. An OpenGL spec could revisit the floor (spec §9), but the OpenGL fallback is not scheduled since 2026-11-19 (D-RENDER-05) |
| iOS | iOS 15 to 27, Arm64 | **Partial** | iOS 16 and later: the host is built, run on two Firebase Test Lab iPhones by scripted tests (2026-12-25) and on a Mac through Mac Catalyst | The measures on an iPhone ([status](status.md#platforms)) |
| iPad layouts, multiple windows, Split View | Supported (check against Flutter's docs) | **Not planned** · desktop part: deferred to the desktop parity map | none | iOS §1.4 non-goal, "recommended for a later spec". In scope here: iPad layouts and scenes; desktop windows are desktop |
| macOS | Monterey (12) to 27 | **Partial** · desktop: deferred to the desktop parity map | macOS 14 and later on Apple silicon: a native AppKit host, run on a Mac | The measures ([status](status.md#platforms)). What it must match is set by the desktop parity map (R-DESK-5) |
| Windows | 10 and 11, x64 and Arm64 | **Partial** · desktop: deferred to the desktop parity map | A window that draws with Vulkan and takes mouse, touch and keys, Windows 10 1809 and later | Text input, accessibility, Direct3D 11 ([status](status.md#platforms)) |
| Linux | Debian 10 to 13, Ubuntu 20.04 to 24.04 | **Partial** · desktop: deferred to the desktop parity map | A Wayland host with input, text entry and clipboard | Fractional scale, lifecycle, accessibility, X11 ([status](status.md#platforms)) |
| Web | Chrome, Edge, Firefox, Safari; WebAssembly | **Not planned** | none | Decided: D-SCOPE-04 |
| Embedded and custom embedders | Custom embedder API (check against Flutter's docs) | **Not planned** | none | No document mentions it |
| A host contract for new platforms | Embedder API | **Partial** | [`host-contract.md`](host-contract.md) lists every host duty | Shared host crate `framebind-host`: D-IOS-07. The contract document exists, no second host does (D-SCOPE-19) |
| TV, watch, car | Not first-class targets (check against Flutter's docs) | **Not planned** | none | No document mentions them |
| Android App Bundle | `flutter build appbundle` | **Partial** | The Gradle `bundle` task is gated like `assemble`; the script builds APKs | Store builds as a bundle: D-ANDROID-02; release in M4 |
| Signing | Documented per platform | **Planned** | Debug signing only (`android/gallery/build.gradle.kts`: "Store signing is Milestone 4") | M4; BL M4 O-M12 |
| App icon and launch screen (`flutter_launcher_icons`, `flutter_native_splash`, packages) | Packages generate them | **Partial** | The window shows after its first frame (D-ANDROID-07) | App icon: BL M4 O-M14 |
| Store requirements (Play target API, iOS privacy manifest) | Documented in the deployment guides | **Planned** | none | M4 (Play internal testing); iOS §13.4 |
| Code push (Shorebird, third-party service) | Not in Flutter (check against Flutter's docs) | **Not planned** | none | No document mentions it |
| Emulator support | Android emulator, iOS Simulator | **Done** | `x86_64` for the emulator (D-ANDROID-02) | API 30 and 34 emulator checks never ran (`status.md`) |
| Building iOS code without a device | Simulator | **Planned** | none | D-IOS-14: Mac Catalyst and real-target builds |

### Security and privacy

This framework puts some protections in the framework that Flutter leaves to the app. These are the facts on each side; neither is ranked.

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Secure text entry (`obscureText`) | Bullets; keyboard told it is a password | **Done** | `secret_field`; one rule for what is secret (`InputKind::holds_secret`, D-SEC-02) | |
| Wiping secret text | No framework API; text lives in Dart strings (check against Flutter's docs) | **Done** | Secret bytes zeroed on every edit and on drop (`EditBuffer::new_secret`); glyph and icon pixels wiped on eviction | |
| Re-masking a shown password | App code (check against Flutter's docs) | **Done** | Re-masks on focus loss, a press outside, Done and background (D-SEC-03) | Re-mask on lock: BL 2.5 lock F-M11 |
| Keyboard learning on secret fields | `enableIMEPersonalizedLearning` (check against Flutter's docs) | **Done** | `IME_FLAG_NO_PERSONALIZED_LEARNING` and the password variation on every secret | |
| Screenshot and recents protection (`FLAG_SECURE`) | Not built in; packages or platform code (check against Flutter's docs) | **Done** | `FLAG_SECURE` on by default; opt out with `allowScreenshots` (D-ANDROID-05) | iOS privacy cover: iOS §12.1 |
| Assistant and autofill structure | Platform default | **Done** | `onProvideVirtualStructure` is empty, and so is the autofill structure until a field with an autofill hint has the focus; content capture off | The structure then holds the hinted fields, without their texts ([D-SEC-24](decisions.md#d-sec-24)) |
| Accessibility exposure of passwords | Platform default | **Done** | Masked secrets read as bullets; data-sensitive flag on API 34+ (spec §7.3) | |
| Sensitive clipboard copies | `Clipboard.setData` has no sensitive flag (check against Flutter's docs) | **Partial** | Copies marked sensitive (refused below API 33), cleared 60 s to 105 s after the copy while the phone is awake, in the background too (a blind clear and an alarm, D-SEC-13); on HyperOS a clear due in the background is refused and runs at the next return | The clear may remove a later clip; it waits for the next wake in sleep and for a window in Doze, and standby limits alarms; a force stop or package update drops the alarm; phone check not run; Partial until the native comparison (AGENTS.md rule 17, R-DX-7); [security page](security.md) |
| Logging of user text | Up to the app | **Done** | Never logged, on either side of JNI; `Debug` shows lengths (D-SEC-01) | |
| Memory safety | Dart is memory-safe; the engine is C++ | **Done** | `#![forbid(unsafe_code)]` in every framework crate but `framebind-render` (D-SEC-04) | |
| Hostile font files | Engine's parser | **Done** | Fonts checked before parsing, bounded COLR walks (D-SEC-05) | |
| Wipe on lock (caches, atlases, scene) | Up to the app | **Partial** | `App::wipe_sensitive` and `wipe_sensitive()` (D-SEC-10), `TextPainter::wipe`, `Backend::purge` (D-SEC-11); the Android host runs the wipe and the renderer purge on every move to the background and draws no frame there (`AppConfig::keep_text_in_background` turns that off) | re-masking on lock, the sensitive text element, `Navigator::reset` and the `ui_channel` inbox wipe (part H): BL 2.5 lock O-I1; Partial until the native comparison (AGENTS.md rule 17, R-DX-7); [security page](security.md) |
| Overlay (tapjacking) protection | Platform default | **Partial** | The Android host drops touches another app's window covers (`AppConfig::accept_obscured_touches` turns that off), and hides other apps' overlay windows on Android 12 and later when the app declares `HIDE_OVERLAY_WINDOWS` (D-SEC-15) | A touch already under way when an overlay appears still reaches the app; a touch outside the covering window passes, so an overlay that only redraws part of the screen is not detected; phone check not run; Partial until the native comparison (AGENTS.md rule 17, R-DX-7); BL 2.5 input O-M11; [security page](security.md) |
| Secure storage, certificate pinning | Packages | **Planned** | none | Secure storage CD §5.3 (M1d); pinning "considered for milestone 4" (spec §7.3), an open decision |
| Code obfuscation (`--obfuscate`) | Renames Dart symbols in release builds | **Not planned** | A stripped native library | No document mentions obfuscation |
| Root and jailbreak detection | Packages | **Not planned** | none | No document mentions it |

### Project and community

| Capability (Flutter name) | Flutter | Status | What exists here | Planned, or the gap |
| --- | --- | --- | --- | --- |
| Licence | BSD-3-Clause | **Done** | `LICENSE-MIT`, `LICENSE-APACHE` at the root; every framework crate declares `MIT OR Apache-2.0` through `[workspace.package]` (D-OSS-01, D-OSS-04) | Publishing is the Public repository row. Was Planned until 2026-11-15 (B5) |
| Public repository | `github.com/flutter/flutter` | **Planned** | the repository is public from 0.1.0 | D-OSS-01, D-OSS-17, D-OSS-21: with 0.1.0, on five platforms, before Android v1 |
| Public name | Flutter | **Planned** | Framebind, chosen 2026-11-16 (D-OSS-11); every source identifier renamed the same day | R6 |
| Published releases and versions | Stable releases (cadence: check against Flutter's docs) | **Planned** | none; path dependencies have no `version` | R7; BL OSS "Workspace path dependencies need a `version`"; one version for all framework crates from 0.1.0, breaking changes in 0.x minor versions with a changelog (D-API-12) |
| Governance | Google-led open-source project | **Not planned** | One maintainer | No document mentions governance |
| Maturity | Stable since 1.0 (December 2018) | **Partial** | First release 0.1.0 | |
| Production use | Many production apps (check against Flutter's docs) | **Not planned** | One app: a widget gallery. No app in a store | No app in a store yet |
| Community and contributors | Large community | **Not planned** | none | No document mentions it |
| Hiring pool | Dart and Flutter developers (check against Flutter's docs) | **Not planned** | Rust developers; the framework is new | No document mentions it |
| Learning material | Docs site, codelabs, cookbook, videos, books | **Partial** | The guides, references and the gallery, inside the repository | Website: R7 "later a small website if the ecosystem grows" |
| Support and security disclosure | Issue tracker, security policy | **Not planned** | none | No document mentions it |

## 4. Where this framework is ahead today

Evidence only. Every number is from the test phone (Xiaomi 2511FPC34I, 120 Hz, Android 16), from [`framework.md`](framework.md) and the plans it cites. The conditions apply to every line: one phone, one simple list app of 10,000 two-line rows, one or a few runs per number, and this framework's **debug** build (`android-dev`, optimised with debug checks) against Flutter 3.47.1's **release** build. Start-up, complex screens and text-heavy screens were not compared.

- **Memory, settled:** total PSS 102 MB (99.3–104.1 MB with P2) against Flutter's 174 MB and native Kotlin's 111 MB. Graphics 37.5 MB against 77 MB; GPU memory 82 MB against 132 MB.
- **Memory in the background:** 69 MB PSS against Flutter's 112 MB (native: 68 MB).
- **Memory just after launch:** 131 MB (134–137 MB with P2) against Flutter's 183 MB; native is lower, at 114 MB.
- **CPU while flinging the list:** 58% of one core against Flutter's 81% (native debug: 69%). One run each.
- **CPU at rest:** 0 ticks in 60 s on the settled home screen; Flutter about 2% (16 ticks in 8 s, measured while memory dumps ran).
- **Battery, the app's CPU over 1 min of flinging and 1 min idle:** 0.85 mAh against Flutter's 0.96 mAh (native debug: 1.16 mAh). One run each.
- **Release size for one phone (arm64):** the gallery 10.34 MB on 2026-12-26, 2.84 MB of it photos (4.84 MB on 2026-11-15), against 14.8 MB for a Flutter app with one list (2026-11-14; native: 21 KB). The two apps do not hold the same screens.
- **No frames at rest:** a frame is asked for only when a signal changed, an animation runs or input arrives (`the_widgets_ask_for_nothing_at_rest`).
- **Stepped animation:** a spinner asks for 8 frames a second, not one per vsync; it went from 516 to 66 CPU ticks in 10 s. While the device saves power, the indeterminate bar drops to 16 frames a second (87 ticks in 10 s).
- **Zero UI-thread heap operations per steady frame** for repaints and stepped animations (tested by counting allocations); flings and springs still allocate.
- **Security defaults in the framework:** secret text masked and wiped, re-masked on background and focus loss, no keyboard learning on secrets, sensitive clipboard copies cleared after 60 s, no user text in logs, `FLAG_SECURE` on by default, no view structure for the assistant, and for autofill only the fields an app hints (section 3, Security and privacy).

## 5. The largest gaps for a product app

Ranked by how much each blocks a real product app (lists, forms, navigation, images, storage, networking).

1. **Networking from the UI.** Exists: `BlockingChannel`, the plugin channel. Missing: an HTTPS transport plugin, per-plugin executors and a cancel path for slow calls (note of 2026-12-12: the executors and the cancel path are milestone 2.5 part B, and the HTTPS plugin is `framebind-plugin-https`, built, with an Apple half since 2026-12-19 and no comparison on the iPhone, so the "HTTP client" row is Partial). Planned: CD §5.3 (M2.5), R10. The channel from core threads back to the UI thread (BL 2.5 host O-I7) is `ui_channel` and `spawn`: milestone 2.5 part C, built, native comparison open.
2. **Secure storage and biometrics.** Exists: nothing. Missing: Keystore and Keychain storage, biometric unlock. Planned: CD §5.3 (M1d), spec §7.1, iOS §12.4.
3. **Form controls.** Exists: `text_field`, `secret_field`, `button`. Missing: switch, checkbox, radio, menu and dropdown, chips, search field; a field's error text; a focus handle on fields (moving the focus works today through `Env::focus`, building-an-app §10); `Button` enabled state; the checkbox, radio, tab and menu roles (only `Role::Switch` exists). Planned: P3; BL docs; roadmap R-CORE-24 for the roles.
4. **Screen structure.** Exists: `navigator`, `dialog`, `snackbar_host`. Missing: app bar, tabs and bottom bar, bottom sheet, empty state. Planned: P3.
5. **Images.** Exists: icons only. Missing: decoding, the image widget, a cache, network images. Planned: R1; roadmap R-CORE-12, tier 1 since 2026-11-16, with the platform's decoders (D-RENDER-11).
6. **An overlay layer.** Exists: `set_on_top`, a dialog scrim that covers the window. Missing: window-level placement and ordering for dialogs, snackbars and menus; menus need it. Planned: BL 2.5 UI.
7. **Lists beyond fixed rows.** Exists: `virtual_list` with fixed or measured rows, pull to refresh, sticky headers, `virtual_grid`, `grid`, `swipe_row` (the lists, measured 2026-12-26). Missing: slivers, a pager, a reorderable list, cells that span columns, a grid by cell width inside a page. Planned: the pager and the reorderable list R-OFF-11.
8. **Host lifetime and failure.** Exists: no recreation for listed configuration changes. Missing: a host that survives activity recreation, a failure screen, the wipe path on lock. Planned: BL 2.5 host O-I4, O-I3; BL 2.5 lock O-I1.
9. **Text styling.** Exists: one style per text (size, weight, line height, colour). Missing: rich text spans, italic, underline, alignment, selectable static text. Alignment planned (R-CORE-29, tier 1); the rest not planned (no document mentions them).
10. **Custom themes.** Exists: theme constructors, `Look` with an accent and an adjust function, `set_look`, which eight widgets follow. Missing: the other widgets following it, per-widget overrides.
11. **Localisation.** Exists: English built-in strings; locale-aware CJK fonts. Missing: translated built-in strings, an app message system, plurals, date and number formats, locale in `Env`. Planned: built-in strings BL OSS; the rest not planned.
12. **Right-to-left.** Exists: nothing. Missing: bidi text and mirrored layout. Planned: full support in tier 2, with the start and end API in tier 1 (D-LAYOUT-04, roadmap R-CORE-18).
13. **Drawing primitives.** Exists: rectangles, lines, shadows, text, icons, rectangle clips. Missing: arcs, paths, gradients, scale and rotation. Planned: arcs and paths BL P2, transforms BL docs; gradients named in spec §4.2 ("planned, not built") with no plan item.
14. **Platform plugins a product needs early.** Exists: the HTTPS, connectivity, file picker, Live Updates and demo plugins. Missing: open URL, share, permissions, notifications, camera, image picker, app directories, preferences. Planned: open URL and share CD §5.3 (M3); R5 for the others listed there; app directories and preferences not planned.
15. **Developer tooling.** Exists: a frame statistics log line, `measure.sh`, `cargo doc`, project creation (`framebind create`). Missing: hot reload, an inspector, a profiler view, golden tests. Planned: golden tests D-TEST-05 (no plan); fast restart and a hot-reload attempt (D-SCOPE-15); CI for the public repository from the release (D-TEST-08); the rest not planned.

## 6. A suggested order to close gaps

**This is a proposal for the maintainer, not a decision, and [`roadmap.md`](roadmap.md) §5 now replaces it:** the roadmap is the one ordered plan, and its §4.6 ranks the core work that unblocks the most rows. This section is kept as written on 2026-11-15; since 2026-11-16 the first public release comes right after Android v1, before iOS (D-OSS-09). It groups the gaps above by the release they block; within a group the order follows section 5.

**Needed for the first app's Android v1**
- The HTTPS transport plugin with per-plugin executors and the core-thread channel (CD §5.3, R10, O-I7): M2.5. (Note of 2026-11-19: the core-thread channel is built as `ui_channel` and `spawn`, milestone 2.5 part C; its native comparison is open.)
- The overlay layer, then P3 (app bar, tabs and bottom bar, bottom sheet, switch, checkbox, radio, menu or dropdown, chip, search field, pull-to-refresh, empty state).
- The form gaps from BL docs: `Button` enabled, a field's error slot, a focus handle on fields, a show-or-hide widget.
- Secure storage and biometrics plugins (M1d), then open URL and share (M3).
- Host lifetime, failure screen and the wipe path (O-I4, O-I3, O-I1); the background clipboard clear (O-I6).
- Images (R1), if the first-party app's screens need them.
- Reduce motion and numeric ranges for accessibility (BL P2).
- Store signing, App Bundle, app icon and release baselines (M4).

**Needed for iOS**
- The shared host crate, the Metal backend and the iOS host (iOS §16, I0 to I12; I12 needs an iPhone), with the Swift half of plugins (R8).
- VoiceOver through `accesskit_ios` (D-IOS-15), the iOS fling curve (D-IOS-10), `Env::reduce_motion` and the text queries (D-IOS-12).
- The iOS halves of secure storage and biometrics.

**Needed before open-sourcing as a general framework**
- Every built-in widget following the installed look, and a decision on per-widget overrides.
- Arcs and paths, scale and rotation transforms (BL P2, BL docs); a decision on gradients.
- Variable-height lists (BL docs); a decision on a lazy grid and slivers.
- Localised built-in strings; a decision on bidi, RTL layout and an app message system.
- The API items in BL docs ("API before publishing"), the plugin code generator (R3), the public name and package listing (R6, R7).
- Golden tests (D-TEST-05) and a CI job (reopening D-TEST-01).
- Rich text, text alignment and selectable text: decide which belong in the framework.
- A decision on developer tooling (hot reload, inspector) and project creation.

**Later**
- Embedded native views (R4) and the plugins that need them: web view, maps, video (R4, R9); payments (R9); camera, image picker, notifications (R5).
- Date and time pickers (R2).
- macOS, then Windows and Linux (D-DESKTOP-01), measured against the desktop parity map, not this one (D-SCOPE-13, roadmap R-DESK-5); the Android OpenGL fallback (D-RENDER-05) is not scheduled since 2026-11-19: it has no date and is looked at again only when a device or user shows Vulkan missing or broken.
- Multi-touch gestures, drag and drop, haptics API, keyboard shortcut maps.
- iPad layouts and multiple windows (iOS §1.4).

## 7. Pages used

Fetched 2026-11-15:

- Flutter widget catalog (categories): <https://docs.flutter.dev/ui/widgets>
- Material components catalog: <https://docs.flutter.dev/ui/widgets/material>
- Cupertino widget catalog: <https://docs.flutter.dev/ui/widgets/cupertino>
- Supported deployment platforms (Flutter 3.50): <https://docs.flutter.dev/reference/supported-platforms>
- Impeller rendering engine: <https://docs.flutter.dev/perf/impeller>
- Navigation and routing: <https://docs.flutter.dev/ui/navigation>
- Assets and images: <https://docs.flutter.dev/ui/assets/assets-and-images>
- Accessibility: <https://docs.flutter.dev/ui/accessibility>
- Internationalizing Flutter apps: <https://docs.flutter.dev/ui/internationalization>
- Platform channels: <https://docs.flutter.dev/platform-integration/platform-channels>
- Testing overview: <https://docs.flutter.dev/testing/overview>
- DevTools: <https://docs.flutter.dev/tools/devtools>
- Hot reload: <https://docs.flutter.dev/tools/hot-reload>
- Obfuscating Dart code: <https://docs.flutter.dev/deployment/obfuscate>
- First-party packages (directory listing): <https://github.com/flutter/packages/tree/main/packages>

Not fetched, written from general knowledge (rows marked "check against Flutter's docs", plus the widget and API names in the Layout, Scrolling, Animation, Gestures, Theming and Text sections): api.flutter.dev class pages, the gestures, animation, layout and text-input guides, the deployment guides per platform, and Flutter's release and community pages.
