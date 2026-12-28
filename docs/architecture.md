# Architecture

How Framebind and its hosts work, and where the code of each part lives. Paths are relative to the repository's root, and `framebind-core/src/…` stands for `crates/framebind-core/src/…`.

[`AGENTS.md`](../AGENTS.md) has the commands and the rules of a change. [`host-contract.md`](host-contract.md) says what every host must do, and [`security.md`](security.md) what is and is not protected. Where this document and the code disagree, the code is right.

| Term | Meaning |
| --- | --- |
| dp | Logical pixel. Layout, styles and handler positions are in dp. Physical px = dp × `Env::scale`. |
| UI thread | The thread that owns the `App`: the platform's main thread. |
| Runtime | The arena of signals, memos, effects and scopes. One per `App`. |
| Binding | An effect that writes one property of one element. |
| Scene | The display list of one frame, in physical px. |
| Host | The layer between a platform and the `App`. `HostCore` (`framebind-host`) is the part all hosts share. |
| Steady frame | A frame in which nothing is created or removed: an animation step, a repaint. |
| At rest | Nothing moves and nothing changed. No frame is drawn. |

## 1. The picture in one page

```
   platform shell            UI thread                                render thread
  (Kotlin, Swift,    ┌─────────────────────────────┐              ┌───────────────────┐
   Wayland, Win32)   │ HostCore                    │              │ VulkanBackend     │
                     │  └ App                      │  FramePacket │  or MetalBackend  │
   tap ───────────►  │     arena ─► handler        │  (scene,     │  or D3dBackend    │
                     │     signal write ─► binding │   uploads,   │                   │
   vsync ─────────►  │     layout ─► paint ─► Scene├────────────► │ record, present   ├─► screen
                     │     accessibility tree      │ ◄──spare───  │                   │
                     └──────────────┬──────────────┘    scene     └───────────────────┘
                                    │ plugin calls ▲ replies and events
                                    ▼              │
                               platform plugins, on their own threads
```

**A tap, from finger to screen.**

1. The shell hands each pointer sample to the host as plain numbers. `HostCore::touch` checks them and calls `App::pointer`.
2. The app hit-tests against what the last frame painted, and the gesture arena decides which handler wins.
3. The handler writes a signal. No element is borrowed while it runs.
4. The flush runs the effects that read the signal. A binding writes one property of one element and marks the tree dirty.
5. The app answers that it wants a frame, and the host asks the platform for the next vsync.
6. `App::frame` delivers waiting plugin replies, advances timers and animations, flushes, lays out if the layout is dirty, and paints a `Scene`.
7. `HostCore` hands the scene and the atlas uploads to the render thread and then syncs accessibility. The render thread draws and presents.

### Crates

| Crate | What it is |
| --- | --- |
| `framebind-layout` | Flexbox subset. No dependencies. |
| `framebind-text` | Fonts, shaping, line breaking, glyph atlases, the edit buffer. `forbid(unsafe_code)`. |
| `framebind-render` | `Scene`, the backends for Vulkan, Metal and Direct3D 11, a CPU reference renderer. Names no window system. |
| `framebind-core` | Runtime, elements, views, input, gestures, frame scheduling, accessibility, the plugin channel. |
| `framebind-widgets`, `framebind-motion`, `framebind-look-glass` | Widgets, motion helpers and the Glass look, all built on `framebind-core`'s public API. |
| `framebind-host` | What every host shares: `HostCore`, the render thread, the surface slot, the plugin queue and Rust platform halves, the desktop `Driver`. |
| `framebind-android`, `framebind-apple`, `framebind-linux`, `framebind-windows` | One host each. `framebind-desktop` is the crate a Windows or Linux app depends on. |
| `framebind-settings`, `framebind-image-decoder`, `framebind-portal`, `framebind-notice-center` | A plain settings file, the picture decoder for desktops, the Linux desktop portal, the Apple notification center. |
| `framebind-test`, `framebind-cli` | Test harness (a dev-dependency only) and the `framebind` tool. |
| `plugins/*` | Each plugin's Rust crate and its platform halves. |

The text and render crates know no app, and no framework crate knows the gallery. `android/` holds the Kotlin host and the Gradle plugin, `apple/` the Swift shell, `vendor/` patched dependencies.

## 2. Threads and ownership

### The threads

| Thread | Owns | Must never |
| --- | --- | --- |
| UI (the platform's main thread) | the `App`, its runtime and element tree, the `TextPainter` with the CPU copies of the atlases, the accessibility adapter, the platform's views and windows | wait on the GPU; block on a plugin call; hold a `RefCell` borrow while user code runs |
| `framebind-render`, one per surface | the backend (device, swapchain, pipelines, buffers, GPU atlases), the last scene drawn. On Linux, every request on the window's `wl_surface` | touch app state; free a scene the UI thread could reuse |

Every other thread is made only when there is work for it, or by the one platform that needs it:

| Thread | Does | Rules |
| --- | --- | --- |
| `font-reader` | reads fallback font files | cannot wake the frame loop; the host polls for its answer |
| `framebind-image` | reads and decodes pictures | at most two; sends a result only into a place reserved for it |
| `framebind-spawn` | the app's `spawn` jobs | a small pool per app; `done` runs on the UI thread |
| `framebind-settings` | writes one settings file | holds no lock while it writes |
| `framebind-plugin`, `framebind-plugin-control` | a Rust platform half's `call`, and every half's other hooks | one pool per half; a hook on the control thread must be fast |
| `plugin-pump`, `plugin-bg`, `plugin-control` (Kotlin) | move messages to Android plugins and run their calls and hooks | one `plugin-bg` pool per plugin, so no plugin holds back another |
| `clip-reader`, `clip-writer`, `framebind-dbus` (Linux) | clipboard pipes, the desktop portal and session signals | bounded in time and size; hand the UI thread plain values |
| `framebind-vsync` (Windows) | waits for the compositor's tick | waits only when a tick is asked for |
| system threads | platform callbacks: network paths, HTTPS, notifications | copy what they need and return; no panic unwinds into the system |

A plugin may run threads of its own (pacing, removals, slow system calls). Their names and bounds are in its source and in section 14. Every thread, queue and pool has a stated bound, and a secret that a thread holds is wiped when the thread is done with it.

One thread never ends: the `async-io` reactor that the Linux D-Bus connections use. It holds no app data and sleeps at rest.

### What crosses between threads

| From → to | What | Through |
| --- | --- | --- |
| UI → render | `FramePacket` (scene, uploads, clear colour), resize, purge | an inbox with a mutex and a condvar (`framebind-host/src/render_thread/mod.rs`). At most one packet waits; a newer one replaces it and keeps its uploads. A purge is its own message and is never merged into a frame. |
| render → UI | spare scenes, render time, frame report, failed pictures | slots held only for a copy, and atomics for frame numbers |
| UI or any thread → platform | plugin calls, cancels, listen, unlisten | `PluginBridge` → `NativeSide::send`: the queue Kotlin's pump drains, or a Rust half's pool |
| platform → UI | replies and events | the bridge's UI inbox, run at the next delivery |
| any thread → UI | `UiSender` values and `spawn` results | the app's value inbox; the host's wake hook is called at most once per delivery |

Locks between these are held only to push, pop or swap. None is held while user code, a plugin's code or a wake hook runs.

### When the UI thread waits

This is the whole list. A new wait needs a bound and a line here.

| Where | Waits for | Bound |
| --- | --- | --- |
| every host, surface going | `RenderThread::stop`: the backend is dropped on its thread | fence and acquire waits end after `WAIT_TIMEOUT_NS` (1 s) |
| Android, paste | the read of a content URI | `READ_TIMEOUT_S`, then the paste is refused |
| Android, destroy | plugin shutdown, over all its waits | `JOIN_TIMEOUT_MS` |
| Android, destroy | asset reads in progress, before the `AssetManager` reference goes | at most one platform call on each image thread, no time limit |
| iPhone and Mac Catalyst, to the background | the render thread's purge, since the system refuses GPU work afterwards | `MAX_BACKGROUND_PURGE_WAIT_MS`; on an iPhone also the join, `MAX_LEAVE_MS` |
| Linux, start | the first read of the system's settings | `FIRST_SETTINGS_WAIT` |
| Linux, close | the D-Bus thread | `CLOSE_WAIT` |
| Windows, close | the backend's release, while still answering messages that a graphics driver sends the window; then the vsync thread | `MAX_END_WAIT_MS` for the vsync thread |
| desktops and Mac, close | the app's `CloseHold`s (`on_window_close`) | `MAX_CLOSE_WAIT_MS` for all together |
| desktops and Mac, close | Rust plugin halves' `close()` | `MAX_HALF_CLOSE_WAIT_MS` for all together |

Before the UI thread of a desktop or Mac app waits at its close for the platform halves, it waits once for the app: `App::window_closes` (`framebind-core/src/window_close/mod.rs`) runs the `on_window_close` handlers, then waits at most `MAX_CLOSE_WAIT_MS` (2 s, all holds together) until each `CloseHold` has dropped, and delivers the plugins' and `spawn`'s results every 5 ms meanwhile. The lock over the number of holds is held only to change or read it. There is no wait without a hold, in a second call, after the plugins closed, or where a panic of the app's code ends the program (Linux and Windows): the app's state is then not saved. `Driver::finish` calls it, `framebind_host_destroy` on macOS only, and the Windows host inside `WM_ENDSESSION`. A handler's own code has no limit, as every handler of the app.

### Re-entrancy

No `RefCell` borrow of the runtime graph or the element tree is held while user code runs: view builders, bindings, handlers, `Drop` of user values. A handler is taken out of its slot for the call and put back (`framebind-core/src/app/mod.rs`). User code can therefore do anything the public API allows, including removing the element it runs for.

### Thread-locals

Per-app state is never kept in a thread-local: tests, Android activities and desktop or iPad windows run several `App`s on one thread. Production code has these: the stack of entered runtimes (`CURRENT`), two debug-only checks (`READ_ONLY`, `SENDING_WITH`) and the Apple host's handle table. Per-app state a widget needs goes in `app_local`.

## 3. The reactive runtime

A view is built once. State lives in signals, and a change reruns only the bindings that read it. There is no virtual tree and no diff, so a theme or text size change repaints without rebuilding.

Files: `framebind-core/src/reactive/`.

- **Handles.** `Signal<T>`, `Memo<T>` and `Scope` are `Copy` and `!Send`: ids into one generational arena. A handle to a freed slot is detectably dead. A handle used in another runtime panics, and so does a reactive call outside `Runtime::enter`. The arena's slots and the elements' lie in blocks of 128 (`blocks/`), so a growing arena copies nothing and holds at most one block that is not needed.
- **Signals.** `get` and `with` inside an effect or memo subscribe it. `set` replaces the value, `update` changes it in place. Handlers and timers that may outlive the signal's scope use `try_*`, which do nothing on a dead signal.
- **Memos** are lazy and tell their readers only when the value differs. They must be pure.
- **Effects** run once at once, then at each flush after something they read changed. Each run collects its dependencies again.
- **Flush.** A write never runs an effect. It marks its readers and queues effects; `Runtime::flush` runs them in rounds, each at most once per round, in creation order. There is no batch call: all writes between two flushes are one batch. The `App` flushes after every input call and inside `App::frame`. Effects that keep writing are cut off after `MAX_FLUSH_ROUNDS` and the host logs `warning=EffectsCapped`. A panic in one effect does not stop the others; the first is raised again at the end.
- **Ownership.** Everything reactive belongs to the current owner, a `Scope` or an effect run. Each run gets a fresh scope, disposed before the next, so a rerun leaks nothing. Disposing a scope frees what is below it and runs `on_cleanup`.
- **Call scopes.** Each call of a handler or ticker runs in a fresh scope, disposed at its next call. State that must last belongs in the scope that registered the handler. An `after` timer escapes to that scope.
- **Inherited values.** `provide(value, view)` gives a subtree a value and `inherited` finds the nearest one up the owner chain. It is not reactive by itself: provide a signal for that.
- **Per-app values.** `app_local::<T>()` returns the app's one value of a type. Use a private type as the key. It is dropped with the runtime.
- **Paint callbacks are read-only.** A canvas callback runs inside the paint walk. It may read; creating reactive things or writing a signal panics in debug builds.

**Heap.** `signal`, `effect` and a memo's recompute allocate. Reading, `Signal::set`, `update` and an effect's rerun do not once the runtime's working lists have their size: the lists keep their room, and shrink again after a spike (`runtime/room.rs`; `framebind-test/tests/reactive_heap.rs`).

## 4. Elements and the view layer

Files: `framebind-core/src/view/`, `element/`, `style/`, `semantics/`.

- A **`View`** is anything that builds one element: `fn build(self, cx: &mut BuildCx) -> ElementId`. Widgets are builder structs that implement it.
- **`BuildCx`** makes elements (boxes, text, canvas, icon) in the current scope and binds their properties. Disposing that scope removes the element, its layout node and its handlers.
- The **element tree** (`Tree`) is a generational arena. Each `Element` mirrors one layout node and holds its layout style, visual, translation and optional text. A canvas, an icon, an image, a glass style and the semantics are a box each. What few elements have (the handlers, the text input, the shortcuts, the rarer bindings) is in one box, `Rare` (`element/rare.rs`), made when the first of it is set. A new part that few elements have belongs in `Rare`.
- A widget passes **closures, not values**. `bind_visual(e, || …)` becomes an effect that writes that one element.

| What a binding or call changes | It costs |
| --- | --- |
| `bind_layout` | a relayout |
| `bind_visual`, `bind_transform` | a repaint. Scrolling, swipes and page transitions move things by transform, so they lay nothing out. |
| `bind_semantics` | an accessibility update |
| `bind_children` | disposes the old children and builds new ones |
| `bind_keyed_children` | builds new keys only; kept rows keep their scope and state |

The last two are the only places that create elements after the first build. Handlers (`on_tap`, `on_pan`, `on_back` and the like) change nothing by being set.

`App::new` makes a root scope for the `Env` signals and builds the view in a child of it.

### Lists and grids

`virtual_list` (`framebind-widgets/src/list/`) builds only the rows near the viewport, keyed, each placed absolutely. Rows have one fixed height, or their content's (`measured`).

A measured list knows a row's height only after laying it out, so it corrects itself: the first row in view is the **anchor**, and when a row above it takes a new height, the list shifts the offset in the same flush, before the paint. The rows on screen do not move, and a running fling or drag goes on. A list that cannot settle within one frame's layout rounds asks for the next frame and finishes there.

`virtual_grid` (`framebind-widgets/src/grid/`) reuses the same mount, one slot per cell, and keeps the top cell in place across a change of width. Sticky headers are a copy of the header in a strip over the list, moved by transform (`list/sticky.rs`).

### Modules of `framebind-core`

From the bottom up: `input`, `style`, `unwind` import nothing of the crate. `reactive` sits on those, then `warnings`, `animation`, `plugin`, `ui_channel`. `element` and the features that attach to it (`gesture`, `canvas`, `editable`, `text_input`, `semantics`, `activation`, `scroll_input`) import each other, since an `Element` holds a field typed by each, some itself and the rest in its `Rare` box. `view` (`BuildCx`), `paint` and `accessibility` come above them, and `app` imports nearly everything.

## 5. Layout

A subset of CSS flexbox of our own, in dp, small enough to bound and to keep allocation-free where it matters.

Files: `framebind-layout/src/` (`style.rs`, `flex.rs`, `tree.rs`). Text is measured through the `Measure` trait, which `framebind-core/src/app/mod.rs` implements.

| Supported | Not supported or different |
| --- | --- |
| rows and columns, `gap`, `padding`, `margin` | `auto` margins, margin collapsing |
| `width`, `height`, `min_*`, `max_*`, `basis` as auto, dp or percent | an auto minimum size is 0, not min-content |
| `grow`, `shrink`, `align_items`, `align_self`, `justify` | baseline alignment; an overflowing line starts at the line's start |
| wrapping rows | columns never wrap; no `wrap-reverse` or `align-content` |
| relative and absolute position with `inset` | no `z-index`: paint order is tree order, plus `set_on_top` |
| `aspect_ratio` | a box with a ratio is not stretched across |

One deliberate difference from CSS: a wrapping row without a width of its own, whose children fit the width offered but not its content width, stays on one line. This keeps measuring and layout in agreement.

Input is sanitised: NaN, infinities and negatives become 0 and sizes are capped at `MAX_DP`. A node deeper than `MAX_DEPTH` gets zero size and raises a `LayoutTooDeep` warning, so a view that contains itself cannot overflow the stack.

Layout runs in a frame only when the tree is layout-dirty. `mark_dirty` clears a node and its ancestors; a clean subtree at the same size is reused, content-size answers are cached per node, and each text keeps a few layouts by width. A change that only paints marks nothing.

## 6. Text

Files: `framebind-text/src/`; font loading for Android in `framebind-android/src/system_fonts/`, and in `fonts/` of the other hosts.

### Fonts

The app carries no fonts, which keeps it small: the host reads the system's, and builds a `FontCollection` (the primary font, then fallbacks in order, with the user's language first). A fallback is read only when a character is missing from every font before it, on the `font-reader` thread. Until it arrives the text shows missing-glyph boxes; then every text is laid out again.

**Font files are untrusted.** `Font::from_data` checks a file's tables before a parser reads them. Every parser call runs under `catch_unwind`, and a font that panics is retired. `catch_unwind` cannot stop slow work, so each glyph also has a budget of work, counted and not timed, spent before the work is done. A glyph past it is left blank. A count gives the same result on every device, and one crafted glyph could otherwise hold the UI thread for minutes.

Large system fonts are mapped read-only, and only from folders the host names (`framebind-host/src/mapped_file/`).

### Shaping and lines

`TextPainter::layout` splits a text at mandatory breaks, shapes each paragraph once per run of one font and script (harfrust), and chooses lines greedily over the grapheme positions, so trying a break does not reshape. Shaped paragraphs are cached, but never for a sensitive style, and sensitive text is never sent to the font reader. Text is laid out left to right only: there is no bidi.

### Glyphs and atlases

Glyphs are rasterised by the crate's own code (outlines, colour bitmaps, COLR paint graphs) into two atlases, grey and colour, each a shelf packer with eviction and a CPU copy. Changed regions travel with the next frame as uploads. On Metal the CPU writes them into the atlas itself, once no frame that reads it runs, with no staging buffer in between. A new surface gets only the rows that hold glyphs, since a new texture is zero. Only `TextPainter` writes an atlas, and evicted pixels are wiped.

A glyph is first drawn on the UI thread, in the frame that needs it, so a frame draws new ones **only up to a budget**. A line that needs one more is left out whole, since a line with holes can change a number or a meaning. The app then asks for frames until nothing is owed. If an atlas is full of glyphs in use, the line draws without the missing ones and the frames stop (`framebind-text/src/layout/first_draws/`, `room.rs`).

### Editing and the keyboard

`EditBuffer` (`framebind-text/src/edit/`) holds the text, the selection and the composing range. The platform keyboard's calls take UTF-16 offsets and every offset is clamped. `BuildCx::editable` draws an editor, and `text_input` connects it to the platform: while `Env::focus` is that element, the app queues `PlatformRequest`s (start input, show the keyboard, copy, paste) that the host takes and carries out, and the host brings the keyboard's edits back. Widgets: `framebind-widgets/src/field/`.

### Secret fields

One rule decides what is secret: `InputKind::holds_secret` (a secret kind, or a secret buffer). The rules that follow from it:

- A secret buffer shows nothing in `Debug`, gives the keyboard bullets only, and wipes its bytes on each edit without letting its `String` reallocate behind its back.
- The host installs a page lock, so a secret buffer's pages stay out of swap. A refused lock leaves the buffer working, and `locked_memory()` says `Partial`.
- A plain buffer that becomes a secret field is moved into a new one and the old memory wiped, before any edit or menu action (`framebind-core/src/app/secret.rs`).
- A masked secret is laid out and reported to accessibility as bullets, and is never copied or cut. A revealed one may be copied: the clip is marked sensitive and cleared later. `secret_field` masks again when the focus leaves, on a press elsewhere and in the background.
- Small copies of keyboard text (dropped edits, unclaimed copy requests, dead keys) are wiped.

### Wipes

`App::wipe_sensitive` is the wipe for a lock and a sign-out: text caches, both atlases, laid-out text, accessibility text, recycled scenes, pictures, and then a purge of the renderer. Cleared hash tables are replaced, since a cleared table keeps its keys in memory. App code asks with `wipe_sensitive()`, which runs after the current handler has returned, or before the next frame's layout. **The lock screen must replace the old screen in the same flush**: a page transition would draw the old one again. Under memory pressure only the caches are dropped (`clear_text_caches`). What these do not reach is in [`security.md`](security.md).

## 7. Paint and render

The renderer is our own, with no GPU abstraction library, for the lowest memory use and control over what stays in GPU memory.

### The paint walk

`framebind-core/src/paint.rs` walks the tree once per drawn frame, with a stack it keeps. For each element that is not culled it records a `Hit` (the visible box, used by input and accessibility), then pushes shadow, background and border or glass, text, icon, canvas, and the children under the element's transform and clip. On-top elements come after the tree. Positions are multiplied by the scale and not rounded here.

**Glass never shows a secret.** A glass surface blurs what is behind it. The walk notes the box of every secret it paints (`glass_secrets.rs`), and a surface whose reach meets one is drawn as its solid fallback. A picture marked secret is checked a second time in the renderer's glass plan. The same notes answer `App::shows_secret`, and hide secrets while the screen is captured, where the platform reports that. A secret the app draws itself must be marked with `BuildCx::mark_secret` or be text in a sensitive style.

### The scene

`Scene` (`framebind-render/src/scene/`) is one list per kind: shadow, glass, quad, picture, line, glyph, colour glyph. Within a layer the kinds draw in that order, each kind as one instanced batch. A primitive that would draw under an earlier, overlapping one of a later kind starts a new layer, so painter's order holds and a long list stays a few batches.

- Clips are axis-aligned rectangles. A rounded container clips to its bounding box.
- What lies wholly outside the clip is dropped on push.
- A background quad in exactly the clear colour, with nothing under it, is dropped. So a host and a backend **must clear to `FrameOutput::clear`**.
- `clear` keeps every allocation, so a recycled scene costs no heap. `wipe` overwrites every list up to its capacity first.

Instances are `#[repr(C)]` structs whose field order is the shader's input order (`instances/mod.rs`; `framebind-render/tests/shader_layout.rs` checks the two). Colours are converted to linear premultiplied there.

### Backends

The render thread drives the `Backend` and `RenderBackend` traits (`framebind-render/src/backend/`), which name no graphics API.

| Backend | Used on | Notes |
| --- | --- | --- |
| `vulkan/` | Android, Linux, Windows | Vulkan 1.1 and newer. Each host supplies a `PlatformSurface`. The only backend with the optional stages below. |
| `metal/` | iPhone, Mac | The same WGSL, translated to MSL by naga. |
| `d3d/` | Windows, tried first | Shaders compiled ahead of time. Opaque surfaces are drawn first, with a depth buffer, so what they cover is not shaded. Glass draws as its fallback. |

On Windows the order is Direct3D 11 on the GPU, Vulkan, then Direct3D 11 on the CPU (WARP); an app can put Vulkan first.

**Shaders** are written once in WGSL (`framebind-render/shaders/`) and compiled by `build.rs` with naga, so no shader compiler ships. Rounded rectangles and shadows are signed-distance fields, lines are capsules, icons are rasterised into the grey atlas and drawn as tinted glyphs.

**CPU reference.** `framebind_render::testing::reference` renders a `Scene` on the CPU with copies of the shaders' maths, so tests check pixels without a GPU.

### The Vulkan frame

`FrameLoop::draw` (`vulkan/flow/mod.rs`) is pure logic over a `FrameOps` trait, so it is tested without a device: recreate the swapchain if needed, wait the frame's fence, acquire, submit, present. A wait that times out skips the frame and keeps its uploads. An error after acquire poisons the loop. `vulkan/frame.rs` makes the calls: atlas uploads through a staging buffer, then one render pass with one draw per batch, reading instances from a ring split between the two frames in flight. Instances past the ring's budget are dropped with a `RingOverflow` warning.

After a rotation the surface can report its new size late; the render thread redraws the last scene a few times. `OutOfDate` is retried. `SurfaceLost`, `Device` and `Unsupported` stop the render thread, and the host deals with it.

Where the device offers present fences, a replaced swapchain is destroyed once its presents' fences have signalled, because waiting for the device to be idle does not prove that the presentation engine is done (`vulkan/retire/`). Something whose fence never signals is leaked, not destroyed.

**Optional stages** (`RendererStage`; each falls back with a warning on a device that cannot run it):

| Stage | What it does | Default |
| --- | --- | --- |
| `PositionCoordinates` | shaders compute coordinates from the pixel position | on |
| `ClampedClip` | quads are cut to their clip in the vertex shader, so fragments need no clip test. A line that crosses its clip keeps the old pipeline. | on |
| `OpaquePath` | opaque interiors are drawn without blending; with a depth image that costs no memory they also hide what is under them (`pack/opaque/`, `vulkan/depth/`) | on |
| `PresentTiming` | each present carries its wanted time | on |
| `PartialRedraw` | redraws only what changed (`vulkan/partial/`) | off, lab only: it relies on the device keeping an image's content |

`draw_plan/` turns a packed frame into a list of steps as plain values, so draw order is tested without a device. Glass is planned there too and shared by Vulkan and Metal: a backdrop is drawn and blurred off screen, and reused while nothing behind the surface changed.

The measuring tools (replay, readback and retention checks, partial redraw) are behind the Cargo feature `lab`, off in an app that ships.

### The Vulkan backend's private helpers

Three private modules of `framebind-render` are kept apart so they can be tested without a GPU.

- `pack/mod.rs` splits the instance buffer into one region per frame in flight and writes a scene into it, one instance at a time, allocating nothing. It also cuts opaque quads into interior and edge strips for the opaque path.
- `vulkan/select/mod.rs` holds the choices over raw Vulkan values: device, format, extent, image count, composite alpha, pre-transform. The swapchain asks for the fewest images, since each is a full screen of memory, and uses the identity transform so the compositor rotates.
- `shaders/mod.rs` embeds the compiled SPIR-V.

### What the renderer keeps, and wipes

GPU memory holds glyph pixels, a shown password among them.

- **Staging:** the bytes of an upload are wiped at that buffer's next use, and at swapchain teardown. On Metal only pictures pass through staging.
- **Purge** (`purge/mod.rs`): after a lock or a move to the background the render thread uploads the cleared atlas, presents the masked scene into the swapchain images it gets back, waits for the device, then wipes the instance ring and staging, clears the atlases whose clear is still queued (on Metal the CPU does it in every purge; Vulkan only in the background on Linux; Direct3D not at all), frees released pictures and glass images, and wipes the scenes it kept. Its order matters and is tested with a fake.
- **Atlas images** are cleared before their memory is freed.
- **A failed idle wait** other than a lost device means the GPU may still read: nothing is destroyed, and the objects are leaked.

[`security.md`](security.md) says what stays unwiped on each backend.

### Surfaces

`SurfaceSlot` (`framebind-host/src/surface/`) holds the window and its render thread. The backend is always dropped, on the render thread, before the window reference is released.

### Pictures

The image cache (`framebind-core/src/image/`) reads and decodes on its own threads and hands the host upload and release steps, which travel in the same frame packet after the text uploads. A new surface decodes every picture again. A picture whose upload failed is decoded once more, then fails `OutOfMemory`. The background releases pictures from the GPU. File and asset readers refuse what is not a plain file where the app may look (`framebind-host/src/files/`, `assets/`).

### The canvas

`BuildCx::canvas` gives a `Painter` in the element's dp: rectangles, lines, shadows, text, icons, images, clips. Bad geometry is dropped, not a panic. What the callback reads is tracked, and a change repaints. A steady canvas allocates nothing.

## 8. Frame scheduling

A frame happens only when something asks for one. There is no render loop.

### Inside the app

`App::frame(now_ns)` returns `None` when there is nothing to draw, else the scene and whether another frame is wanted. `App::wants_frame` is true only for a reason: a dirty tree, a running animation or awake ticker, a timer about due, a gesture that follows a moving finger, a reveal or wipe that waits, glyphs still owed. `App::next_deadline_ns` gives the next timer or sleeping ticker, so the host can sleep until then.

- **Time** comes from frame and event times only, so tests drive it. The exception is a fling the platform runs.
- **Animations** (`framebind-core/src/animation/`): `spring` and `tween` write a signal each frame. A long gap is capped, and a time that jumps is a new base.
- **Timers** (`after`) fire only inside `App::frame`, earliest first.
- **Tickers** (`ticker`) are called each frame while they run. `sleep` skips frames and asks for none. The spinner is paced this way, with its phase in a `Cell`, so it writes no signal.
- **Layout feedback** (`frame_signal`) can change the layout again. A frame runs a few layout rounds; one that still moves goes on in the next frame, at most `MAX_CONTINUED_FRAMES` in a row, then rests.
- **A frame lost to a panic** is asked for once more. If the lost frame was the one that should take a secret off the screen (the first after a wipe or a capture), an empty page is shown in its place.
- **Values from other threads** ask for no frame by themselves. The delivery runs the receiver, and a frame is wanted only if something ran.
- **Flings.** On Android a fling follows the platform's own scroller, so lists glide as that phone's other apps do (`framebind-core/src/fling/`). The host reports the position before each frame, and a fling with no report for a few frames is dropped. Elsewhere the framework's own curve runs in a ticker.

### In a host

The host's next wake is the earliest of the app's deadline, a held-back accessibility change and waiting plugin work. On Android, `HostActivity` posts one vsync callback when a frame is wanted, else one delayed callback at the deadline, else nothing. Desktops use `VsyncArm` (`framebind-host/src/vsync_arm/`): at most one tick is ever owed, and one timer. Apple's shell drives a `CADisplayLink`, and leaves it running when the next deadline is no later than its next tick, since a timer can fire late.

**No frames in the background.** After the wipe, `HostCore::frame` draws nothing and reports no deadline, since a frame would fill the caches again. Plugin replies are still delivered and painted on the return. An app that keeps its text in the background (`AppConfig::keep_text_in_background`) has no such block.

### What must not allocate

A steady frame does **zero heap operations on the UI thread and on the render thread**. That is why the scene is recycled, walk and hit lists keep their room, the frame time is written in place, and a pan's moves reach the handler off the heap. Exceptions: a running spring or fling writes signals and allocates (`Clock::step` returns a `Vec`), and the statistics line, once a second when shown, allocates.

Both promises are tests. Counting allocators check the heap (`framebind-android/src/host/tests/frames.rs`, `framebind-host/src/render_thread/tests/`, `vulkan/flow/tests.rs`), and `framebind-widgets/src/tests/at_rest.rs` checks that widgets ask for nothing at rest. A change that adds a source of frames adds a test that it stops.

## 9. Input

Files: `framebind-core/src/input.rs`, `gesture/`, `app/`, `scroll_input/`.

### Pointer and gestures

- Only the first pointer counts until it lifts. Other mouse buttons are handled before the gesture arena (secondary click, back button).
- **Hit testing** searches the last paint's hit list from the top, so input hits what the user saw, and walks up to the root. Opacity is ignored. A hit outset makes a small control easier to hit without taking a neighbour's own box.
- The **arena** collects the recognisers on that path, decides, and hands back actions. It runs no user code itself. A pan claims after the slop along its axis, and the innermost wins. A long press wins after its time within the slop. A tap wins on release within the slop. Inside a scroller the pressed look waits briefly, so a scroll does not flash it.
- Handler positions are in the element's own dp, undoing its transform.
- Wheel and trackpad scrolling skip the arena (`on_scroll_input`).

Scroll views (`framebind-widgets/src/scroll/`) own the physics: phases, handles for programmatic scrolls, pull to refresh.

### Focus, keys and clipboard

`Env::focus` is the focused element of any kind. After every flush the app starts or stops text input to match it. Tab and the arrows move focus through the accessibility focus order, held inside a shown modal; Enter and Space activate; a focused field takes its edits. A key press shows the focus ring. After a paint the focused box or caret is scrolled into view.

Copy and paste are `PlatformRequest`s the host carries out. Autofill: a field carries a hint, `framebind-core/src/app/autofill.rs` lists the fields that can be filled, and the Android and iPhone hosts tell the system.

### Back

The last `on_back` handler registered on a live element is active. The Android host registers with the system only while `App::can_go_back` is true, so back on the root screen leaves the app. Progress events drive the navigator's predictive back.

## 10. Accessibility

The tree is built from what was painted, in AccessKit's model.

- `Semantics` (role, label, value, state, live, modal and so on) is bound per element; text and handlers give defaults.
- `framebind-core/src/accessibility/` builds an `accesskit::TreeUpdate` from the last paint's hits. Culled and hidden elements are absent. While a modal is shown, everything outside it is left out. Node ids are stable and never reused, and a field that turns masked gets new ones, so a service is not told of the change together with the old text.
- A masked secret is a password field of bullets.
- Changes are routine or urgent. Urgent ones (focus, typing, actions, announcements) go at once; routine ones are paced (`framebind-host/src/accessibility_pacing/`).
- `announce` adds a live node for a short time, then wipes it. Nothing is kept while accessibility is off.
- A build walks the whole painted tree, so it happens only when the platform asks or something changed.

| Host | Adapter |
| --- | --- |
| Android | `framebind-android/src/accessibility/`, over a patched `accesskit_android` in `vendor/accesskit_android` (changes in its `PATCHES.md`) |
| iPhone, Mac | `framebind-apple/src/accessibility/`: our own, an element for each node the system has asked for; built when first asked, dropped when assistive technology stops |
| Windows | `framebind-windows/src/accessibility/`: `accesskit_windows` (UI Automation) |
| Linux | none: screen readers are not supported |

Events reach the platform after the host's borrow of the app has ended, since the platform may call back at once.

## 11. Host state: `Env`

`Env` (`framebind-core/src/view/mod.rs`) is a `Copy` bundle of signals, one per thing the platform knows about the app's surroundings. Read a field inside a binding to follow it. Each setter writes only on a change and flushes. A host passes its values through `HostCore`, which checks them.

| Fields | What they say |
| --- | --- |
| `dark`, `system_dark`, `dark_override` | the theme. `dark` follows the override, else the system |
| `safe_area`, `keyboard_inset`, `scale`, `window_size`, `font_scale`, `locale`, `system_accent`, `color_emoji` | the screen and the user's settings |
| `reduce_motion` (with `system_` and `_override`), `reduce_transparency`, `increase_contrast`, `power_saving`, `backdrop_blur_available` | what widgets and looks tone down. No framework host clears `backdrop_blur_available`: the glass blurs inside the app's own frame |
| `glass_level`, `glass_level_override`, `glass_material` | the app's own choices for glass |
| `foreground`, `lifecycle`, `window_active`, `window_focused`, `window_frame` | whether and how the app is on screen |
| `screen_captured`, `secrets_hidden`, `hide_in_capture`, `secret_copies` | what may be shown or copied; `hide_in_capture` is the app's choice |
| `focus`, `press`, `touch_input` | what the user is doing |
| `density`, `caret_handle`, `fling` | how controls, text handles and flings behave on this platform |
| `frame_stats`, `frame_report`, `show_frame_stats` | statistics, written at most once a second, only when shown and only on a frame drawn anyway |

Not every host sets every field; the field's doc comment and [`host-contract.md`](host-contract.md) say which. A new field needs a safe value at start, for the hosts that never set it.

## 12. The plugin channel

The one way Rust reaches platform code that needs the platform's own language or libraries. A channel carries bytes both ways; each plugin defines its methods and wire format.

Files: `framebind-core/src/plugin/`; `framebind-host/src/plugin_native/` (queue to Kotlin) and `plugin_halves/` (Rust halves); `android/host/src/main/java/dev/framebind/host/plugin/`. To write one, see [Writing a plugin](guides/writing-a-plugin.md).

- A **`Channel`** has a name, a message limit and a sensitive flag. `call` takes a reply callback on the UI thread; `listen` takes events. Both belong to the current scope: disposing it cancels them.
- A **`BlockingChannel`** is `Send + Sync` and parks the calling thread, with a timeout and a `CancelToken`. Never on the UI thread (a debug assertion). After `cancel` returns, no new call of that token reaches the platform.
- The **bridge** is thread-safe. Its lock is never held while a platform's or user's code runs. Calls made while the root view is built are held until the platform is connected. Pending calls and queues are bounded, and a call past a bound answers `Busy`. Unknown replies are dropped and wiped.
- The **codec** is little-endian and untyped, and decoding checks every length. `plugins/codec-vectors.txt` is tested from Rust and Kotlin.
- **Sensitive channels** wipe every buffer once delivered or dropped, and payloads never appear in `Debug`.
- **The other side is untrusted.** A plugin checks what Rust sends again, and Rust reads replies strictly.
- **Without a device:** `framebind_core::plugin::testing::TestNative` answers calls in a test.

**Rust never attaches a thread to the Java VM.** One Kotlin thread, `plugin-pump`, waits inside a JNI call for the next message and hands it on. Replies come back through JNI on any thread, and Kotlin posts a delivery to the main thread.

A **platform half** is one platform's implementation. Android's is a Kotlin `Plugin`, run on the main thread or on the plugin's own pool. The Apple and desktop halves are Rust types implementing `PlatformHalf`, registered with `AppConfig::platform_half`; each builds everywhere and answers like a missing half off its own system.

**Values from other threads** need no plugin: `ui_channel` gives a `UiSender`, and `spawn` runs work on a small pool and calls `done` on the UI thread. A full inbox hands the value back.

One call, end to end, with the demo plugin: `device_info` (`plugins/demo/rust/src/lib.rs`) calls `framebind.demo` → the call waits in the queue → `plugin-pump` takes it → `DemoPlugin.onCall` replies → the reply waits in the UI inbox → the next delivery runs the callback, which sets a signal → the frame shows it.

## 13. The Android host

A host owns the platform's side: the window, the frame source, input, the keyboard, the clipboard, accessibility, system settings and the plugins' platform end. It turns all of it into checked calls on `HostCore`. It treats every value from the platform as untrusted, and lets no panic cross into foreign code. [`host-contract.md`](host-contract.md) is the full list of duties.

### What an app writes

An app is a `cdylib` with `framebind_android::app!(|| AppConfig::new(root_view))`, and an activity that subclasses `HostActivity` and names the library. The macro also installs the `ZeroOnFree` allocator, which zeroes memory before it is freed (an app can opt out). Only the macro, `AppConfig` and a few configuration types are public; the crate's modules are private.

### The two sides

`RustBridge.kt` declares each JNI call and documents its contract. The exports are in `framebind-android/src/lib.rs` and `jni_exports/`, the only place with JNI `unsafe`. Each runs guarded (a panic becomes a fallback value and a log line), takes the host's handle and checks every argument. Text crosses as UTF-16 and is wiped after use.

| File | Role |
| --- | --- |
| `HostActivity.kt` | lifecycle, surface, frame loop, touch, keys, back, platform requests, insets |
| `HostView.kt` | focus, input connection, accessibility provider, autofill; never draws |
| `framebind-android/src/host/mod.rs` | `Host`: `HostCore` plus Android's accessibility adapter, dead keys and flings |
| `framebind-host/src/host/` | `HostCore`: input checks, the frame, background and lock, lost frames, statistics |

### Surface and lifecycle

The app draws into **the window's own surface** (`Window.takeSurface`), not a `SurfaceView`, and the activity turns hardware acceleration off: one layer, one set of buffers and no second GPU context save memory. A debuggable build checks the manifest for this.

`onCreate` sets `FLAG_SECURE` (unless the app allows screenshots), turns content capture off, creates the host, takes the surface and starts the plugins. `onStop` runs the move to the background: the masked frame, the wipe, a fresh accessibility tree, the renderer's purge, then no frames until `onStart`. Touches that another app's window covers are dropped unless the app accepts them. `onDestroy` stops flings, shuts the plugins down, then destroys the host.

### Build

`scripts/build-android.sh` runs Gradle. The Gradle plugin `dev.framebind.app` (`android/build-logic`) builds the Rust library with `cargo ndk`, for one processor type per APK by default, and checks the merged manifest: permissions must be listed in `framebind-app.properties`, only the launcher is exported, no backup, no clear-text traffic. `framebind-android`'s JNI code does not compile off Android, so check it with clippy for the Android target.

**Logs** are fixed words and numbers, never text from the app or the user: tag `Framebind`, lines such as `warning=…`, `render_error=…`, `panic_at=file:line`, and `frames=` when the statistics switch is on.

A lab build (the feature `lab`) reads the system property `debug.framebind.renderer` to switch renderer stages without a rebuild. The value is parsed as hostile input and never logged.

### The other hosts

| | Apple (`framebind-apple`) | Linux (`framebind-linux`) | Windows (`framebind-windows`) |
| --- | --- | --- | --- |
| Shell | Swift (`apple/FramebindHost`) for iPhone and Mac, calling the C functions `framebind_host_*` | Rust over Wayland, one `poll` with no timeout | Rust over Win32, one wait on messages, an event and a timer |
| App | a `staticlib` with `framebind_apple::app!` | a binary with `framebind_desktop::app!` | the same |
| Frames | `CADisplayLink` | `wl_surface` frame callbacks | a thread that waits for the compositor |
| Text input | the system's text input protocols | `zwp_text_input_v3` | Text Services Framework |
| System settings | from the shell | the desktop portal, over D-Bus | the registry, system parameters, `UISettings` and window messages |

- **Apple.** Every `framebind_host_*` call is for the main thread, asserted in debug builds; a host is named by a number, never an address. The host calls into Swift only through the log callback and the wake hook. An iPhone app is covered whenever it is not active, so the app switcher does not show it, and lets go of the GPU in the background.
- **Desktops** share the `Driver` (`framebind-host/src/driver/`), which holds no OS object and is tested everywhere with a fake backend. The shell decodes OS events into plain numbers; the driver says when to ask for a tick and set the timer. Controls are compact and flings run in the framework.
- **Linux.** Only the render thread makes requests on the `wl_surface`: a commit from the UI thread during a Vulkan present can be a fatal protocol error. A hidden window never presents twice, since the present can block without limit. Secret fields get no input method.
- **Windows.** The window's client never calls Windows itself, since many calls run the window procedure again; the calls are made after it returns, with nothing borrowed. Secret fields get no text service and no input method.

## 14. Limits and invariants

| Name | Value | File | When exceeded |
| --- | --- | --- | --- |
| `MAX_ACTIONS` | 64 | `framebind-windows/src/accessibility/mod.rs` | an action queued before the window's turn is dropped |
| `MAX_FLUSH_ROUNDS` | 32 | `framebind-core/src/reactive/runtime/mod.rs` | the rest of the flush is dropped; `effects_capped`, `warning=EffectsCapped` |
| `MIN_KEPT_ROOM`, `MAX_ROOM_PER_NEED` | 32, 4 | `framebind-core/src/reactive/runtime/room.rs` | a reactive working list with room for over 4 times its last need (counted as at least 32) shrinks to twice that need |
| `MAX_LAYOUT_ROUNDS` | 3 | `framebind-core/src/app/layout_rounds.rs` | the frame is painted from the last layout, its signals stay a frame behind, `effects_capped`; the next frame goes on |
| `MAX_CONTINUED_FRAMES` | 8 | `framebind-core/src/app/layout_rounds.rs` | no further frame is asked for: the layout and its signals rest until something else changes the layout |
| `FOCUS_ROUNDS` | 3 | `framebind-core/src/app/mod.rs` | the flush and input sync loop stops |
| `MIN_SCALE`..`MAX_SCALE` | 0.25..16 | `framebind-core/src/app/mod.rs` | clamped (non-finite → 1) |
| `MIN_FONT_SCALE`..`MAX_FONT_SCALE` | 0.5..3 | `framebind-core/src/app/mod.rs` | clamped |
| `MAX_FONT_WEIGHT_ADJUSTMENT` | ±999 | `crates/framebind-host/src/host/mod.rs` | the host treats a value outside `FONT_WEIGHT_ADJUSTMENT_RANGE` as 0 and logs; `app/mod.rs` clamps to its own constant of this name |
| `SPARE_FLOOR`, `SPARE_SLACK` | 1,024, ×4 | `framebind-core/src/app/mod.rs` | the recycled scene is dropped, not kept |
| `MAX_DP` | 8,388,608 dp | `framebind-layout/src/flex.rs` | sizes are capped |
| `MAX_TRANSFORM_SCALE` | 8 | `framebind-core/src/style/mod.rs` | a larger `Transform::scale` is clamped (NaN → 1) |
| `MIN_TRANSFORM_SCALE` | 0 | `framebind-core/src/style/mod.rs` | a negative `Transform::scale` is clamped |
| `MAX_FOCUS_RING_DP` | 8 dp | `framebind-core/src/style/mod.rs` | a larger `Visual::focus_ring_width` or `focus_ring_offset` is clamped; a negative or non-finite one becomes the default of 2 dp |
| `MAX_DEPTH` | 256 levels | `framebind-layout/src/flex.rs` | deeper children get size zero; `LayoutTooDeep` warning |
| `MAX_FLEX_PASSES` | 32 | `framebind-layout/src/flex.rs` | items keep their last proposal |
| `MAX_CACHED_SIZES` | 16 content-size answers per node | `framebind-layout/src/flex.rs` | the oldest answer is dropped and computed again when asked |
| `TEXT_LAYOUTS_KEPT` | 4 | `framebind-core/src/element/text_content.rs` | the oldest layout of a text is dropped |
| `SLOP_DP` | 8 dp | `framebind-core/src/input.rs` | the press is released and a pan may claim the pointer |
| `LONG_PRESS_MS`, `PRESS_DELAY_MS` | 500 ms, 100 ms | `framebind-core/src/gesture/recognizers/mod.rs` | — |
| `DOUBLE_TAP_NS`, `DOUBLE_TAP_SLOP_DP` | 300 ms, 100 dp | same | the second tap is a plain tap |
| `WINDOW_NS`, `MAX_SAMPLES` (velocity window) | 100 ms, 64 samples | `framebind-core/src/gesture/velocity/mod.rs` | older samples are ignored |
| `MAX_POINTER_ID` | 31 | `framebind-host/src/host/mod.rs` | the event is ignored |
| `KEEP_STAGING_BYTES`, `STAGING_SHRINK_AFTER_FRAMES` | 64 KiB, 120 frames | `framebind-render/src/staging/mod.rs` | a larger staging buffer is wiped and replaced by a 64 KiB one at the slot's next small upload |
| `MAX_PURGE_PRESENTS` | 2, and at most the swapchain's image count minus one | `framebind-render/src/backend/mod.rs` | no more presents: the other swapchain images keep what they last showed. With 0 asked, waiting uploads still draw once |
| `MAX_PICTURE_TEXTURES` | 128 slots | `framebind-render/src/backend/mod.rs` | the `TextureSlot` names no slot: `Scene::push_picture` drops the picture, the picture plan refuses its create and release (`PictureUploadInvalid`), a `SlotSet` leaves it out |
| `MAX_PICTURE_SIDE_PX` | 4,096 px | `framebind-render/src/backend/mod.rs` | a create with a side of 0 or past it is dropped, its pixels wiped, its slot marked failed; `PictureUploadInvalid` |
| `MAX_PENDING_PICTURE_BYTES` | 32 MiB | `framebind-render/src/backend/mod.rs` | counts whole buffers of creates waiting to be drawn, skipped frames included: a create past it is dropped, its pixels wiped, its slot marked failed; `PicturePendingFull`. A create still in the render thread's inbox does not count yet |
| `MAX_DEFERRED_PICTURES` | 128 textures | `framebind-render/src/vulkan/pictures/mod.rs` | a release first waits for the oldest entry's frame (at most `WAIT_TIMEOUT_NS`) and frees that frame's entries. A failed wait or timeout fails the frame and every later draw; the host then drops the backend, which clears and frees every texture |
| `MAX_RELEASED_PICTURES` | 128 textures | `framebind-render/src/metal/released.rs` | the initial room of each `Released` list, not a cap: pictures alone never pass it, replaced atlases and glass targets can make a list grow |
| `MAX_OWED_TEXTURES` | 512 textures | `framebind-render/src/metal/owed.rs` | textures of dropped renderers whose clear did not complete, held for the next renderer to clear; a renderer that would pass it leaks its own |
| `PICTURE_DESCRIPTOR_SETS` | 256 sets | `framebind-render/src/vulkan/pictures/mod.rs` | never reached: one set for each slot and each deferred entry. A create with no free set would count `PictureCreateFailed` and mark its slot failed |
| `MAX_PERIOD_NS` | 50 ms | `framebind-android/src/vsync/mod.rs` | a longer gap between two frame timelines is no vsync period: the frame asks for no present time |
| `MAX_SEGMENTS` | 6 | `framebind-widgets/src/segmented/mod.rs` | later segments are left out |
| `MAX_CHIPS` | 12 | `framebind-widgets/src/chip.rs` | later chips are left out |
| `MAX_GRID_COLUMNS` | 12 | `framebind-widgets/src/grid/mod.rs` | `GridColumns::Fixed` and `grid` clamp to it; an adaptive grid has as many columns as fit |
| `MAX_LOOK_SCROLLS` | 8 | `framebind-widgets/src/grid/cells.rs` | an arrow key that has scrolled past this many views with nothing to focus leaves the grid |
| `MAX_FOCUS_TRIES` | 32 | `framebind-core/src/focus_handle/mod.rs` | further `move_focus_or_else` requests that may need their fallback wait for the next flush |
| `MIN_CELL_DP` | 16 dp | `framebind-widgets/src/grid/mod.rs` | an adaptive grid's `min_dp` and a square cell's height are at least this, so a squeezed grid builds a bounded number of cells |
| `MAX_TABS` | 5 | `framebind-widgets/src/tab_bar.rs` | `TabBar::tab` adds no more tabs |
| `MIN_WIDTH_WITH_SIDEBAR_DP` | 640 dp | `framebind-widgets/src/sidebar.rs` | a narrower window hides the sidebar's pane, which then shows over the content; `sidebar_fits` is false |
| `MAX_RADIOS` | 16 | `framebind-widgets/src/radio.rs` | later radios are left out |
| `MAX_CROSS_FADE_CHILDREN` | 2 children | `framebind-motion/src/cross_fade.rs` | a third key during a fade disposes the child that was fading out, or the one fading in if nothing of it was drawn yet |
| `MAX_PHASE_TELLS` | 8 | `framebind-widgets/src/scroll/phase.rs` | a phase listener that keeps changing the phase is told the rest at the next event or frame; one `ScrollPhaseLoop` warning a view |
| `MAX_ANIMATED_VIEWPORTS` | 3 viewports | `framebind-widgets/src/scroll/physics.rs` | a farther `ScrollHandle::animate_to` first jumps to 3 viewports short of the target, then springs |
| `REFRESH_TRIGGER_DP`, `MAX_PULL_DP` | 80 dp, 160 dp | `framebind-widgets/src/refresh/mod.rs` | a pull released above 80 dp refreshes nothing; the indicator stops at 160 dp |
| `MAX_ITEM_SEARCH_ROWS` | 1,000 rows each way | `framebind-widgets/src/list/anchor.rs` | an item that moved farther counts as gone: the nearest found item below takes its place, else the list keeps the row's index |
| `MAX_MEASURED_ROWS` | 1,048,576 rows (12 bytes a row, about 12.6 MB, reached only with an estimate of 8 dp or less: `MAX_DP` cuts first above it) | `framebind-widgets/src/list/heights.rs` | the rows past it are cut and take no height; one `ListRowsCut` warning a list |
| `MIN_BLOCK_BYTES` | 8 MiB | `framebind-host/src/zero_on_free/huge_pages.rs` | Linux: a smaller block asks for no huge pages |
| `HUGE_PAGE_BYTES` | 2 MiB | `framebind-host/src/zero_on_free/huge_pages.rs` | Linux: the ends of a block outside whole huge pages keep small pages |
| `MAX_ILLUSTRATION_LAYERS` | 8 | `framebind-widgets/src/illustration.rs` | later layers are left out; one `IllustrationLayersCut` warning with their count |
| `MAX_ILLUSTRATION_MASK_PX` | 512 px | `framebind-widgets/src/illustration.rs` | a larger layer is drawn from a mask of this side, scaled up |
| `MAX_LOCKED_PAGES` | 64 pages, and at most as many whole pages as `RLIMIT_MEMLOCK` allows (the page size is read at run time) | `framebind-host/src/page_lock/mod.rs` | the request is refused whole and nothing of it stays locked: the secret buffer works unlocked and `locked_memory()` reads `Partial` until it is released. The same when the kernel refuses `mlock` |
| `MAX_PROP_VALUE_BYTES` | 92 bytes | `framebind-host/src/statistics/mod.rs` | `lab_property::parse` refuses a value this long unread and counts one ignored pair; `framebind_host_create_lab` refuses a longer one (`lab_error=BadValue`) |
| `MAX_REPLAY_PASSES` | 64 | `framebind-render/src/renderer_config/lab.rs` | `replay=` outside 1 to 64 is ignored and counted; `BackendChoices` turns such a count into no replay |
| `MAX_REPLAY_QUERIES` | 128 (a start and an end timestamp for each of the 64 passes) | `framebind-render/src/vulkan/lab/replay.rs` | never passed: the pool and the arrays of pass times have this size |
| `REPLAY_WINDOW_FRAMES` | 20 | `framebind-render/src/vulkan/lab/replay.rs` | the window drops the oldest frame; medians exist once it is full, and a line is due every 20 frames |
| `MAX_REPLAY_TARGET_BYTES` | 64 MiB | `framebind-render/src/vulkan/lab/mod.rs` | a larger surface gets no replay (`ReplayFailed`) or no check frame (`IdentityFailed`). A check holds up to four times this. Images are cleared before they are freed, except after a lost device |
| `MAX_LIVE_HOSTS` | 8 per thread | `framebind-host/src/handles/mod.rs` | `nativeCreate` or `framebind_host_create` drops the new host, returns 0 and logs `render_error=TooManyHosts`; a destroyed host's handle, or one used on another thread, finds no host |
| `MAX_PLUGIN_BRIDGES` | 8 per process | `framebind-android/src/plugin_handles/mod.rs` | `nativePluginBridge` returns 0 and logs `render_error=TooManyPluginBridges`; every plugin entry refuses a zero, unknown or released handle |
| `MAX_STEP_NS` | 64 ms | `framebind-core/src/animation/mod.rs` | the step is capped; a host-run fling follows the host's reports instead |
| `MAX_HOST_FLINGS` | 8 | `framebind-core/src/fling/host.rs`; Kotlin `PlatformFlings.MAX_FLINGS` | `HostFling::start` returns false and the fling runs on the spline |
| `MAX_AUTOFILL_FIELDS`, `FIELD_INTS`, `MAX_FIELD_INTS` | 32 fields, 8 numbers a field, 256 numbers | `framebind-android/src/host/autofill.rs` | `nativeAutofillFields` gives the first 32 hinted fields in reading order; `HostAutofill.kt` has the twins |
| `MISSED_REPORTS` | 3 frames | `framebind-core/src/fling/table.rs` | the host fling is dropped where it shows; `FlingStop` is queued |
| `MAX_SAMPLE_FLOATS` | 32 floats (8 reports of 4) | `framebind-android/src/host/fling.rs`, `jni_exports/fling.rs` | later reports in the array are not read |
| `TIME_JUMP_NS` | 10 s | `framebind-core/src/animation/mod.rs` | a new time base, step 0 |
| `MAX_IDLE_NS` | 1 day | `framebind-core/src/animation/mod.rs` | the event time is not trusted for timers |
| `MAX_POLYLINE_POINTS` | 4,096 | `framebind-core/src/canvas/mod.rs` | later points are ignored |
| `MAX_PAINTER_TEXTS` | 256 per paint | `framebind-core/src/canvas/mod.rs` | later texts draw nothing and measure 0; one `CanvasTextsCut` warning |
| `MAX_PAINTER_IMAGES` | 64 per paint | `framebind-core/src/canvas/mod.rs` | later images draw nothing; one `CanvasImagesCut` warning a canvas |
| `MAX_PAINTER_TEXT_CHARS` | 4,096 | `framebind-core/src/canvas/mod.rs` | the text is cut |
| `MAX_ENCODED_IMAGE_BYTES` (public) | 32 MiB of one encoded picture | `framebind-core/src/image/mod.rs` | refused as `TooLarge`: by the reader before it reads the whole, for a loader's bytes (wiped), and when a held or bundled source is made |
| `MAX_SOURCE_SIDE_PX`, `MAX_SOURCE_PIXELS` (public) | 32,768 px, 108,000,000 px a picture's header declares | `framebind-core/src/image/mod.rs` | `ImageHeader::new` refuses with `ImageError::TooManyPixels`, before any pixel buffer |
| `LARGE_DECODE_PIXELS` (public) | 16,777,216 source pixels | `framebind-core/src/image/mod.rs` | a larger source needs the image cache's one large-decode permit; a second waits, and a cancel ends the wait |
| `MAX_DECODED_IMAGE_BYTES`, `MAX_IMAGE_SIDE_PX` (public) | 16 MiB, 4,096 px of one decoded picture | `framebind-core/src/image/mod.rs` | `DecodedImage::new` refuses with `ImageError::TooManyPixels` and wipes the buffer; `DecodeAsk::new` clamps each side to 1..4,096 |
| `IMAGE_SIZE_STEP_PX` (public) | 64 px | `framebind-core/src/image/mod.rs` | the image cache's `ask_for` (`image/cache/mod.rs`) rounds a drawn size up to a multiple of it |
| `MAX_ASSET_PATH_BYTES` (public) | 1,024 bytes | `framebind-core/src/image/mod.rs` | `AssetPath::new` refuses with `ImageError::TooLarge`, before any copy |
| `MAX_FILE_PATH_BYTES` (public) | 4,096 bytes | `framebind-core/src/image/mod.rs` | `FilePath::new` refuses with `ImageError::TooLarge`, before any copy |
| `MAX_FOLDER_PATH_BYTES` (public) | 4,096 bytes of a folder path's encoded form | `framebind-core/src/host_values/mod.rs` | `AppFolders::new` refuses with `HostValueError::PathTooLong`; `app_folders()` answers `None` |
| `MAX_DEVICE_TEXT_BYTES` (public) | 128 bytes of UTF-8 | `framebind-core/src/host_values/mod.rs` | `DeviceInfo::new` and `AppVersion::new` refuse with `HostValueError::TextTooLong`; `device_info()` or `app_version()` answers `None` |
| `MAX_LOCALE_TAG_BYTES` (public), `MAX_SUBTAG_BYTES` | 64 bytes, 8 bytes a subtag (ASCII only) | `framebind-core/src/locale.rs` | `Locale::parse` answers `None` and `Env::locale` keeps `und`; Android's font list ignores a longer tag and keeps the order of `fonts.xml` |
| `MAX_IMAGE_ENTRIES` (public) | 512 image cache entries in every state | `framebind-core/src/image/mod.rs` | the least recently drawn entry not drawn in the last two frames is evicted, failed and lost ones first, its key wiped; with none, the picture fails `CacheFull` with an `ImagesOverBudget` warning |
| `MAX_IMAGE_DECODE_THREADS` (public) | 2 `framebind-image` threads and result places | `framebind-core/src/image/mod.rs` | a job without a reserved result place waits in the cache's queue until a delivery frees one |
| `MAX_PENDING_IMAGES` (public) | 64 entries waiting for a decode job | `framebind-core/src/image/mod.rs` | newest first: a new entry replaces the oldest one not drawn in this frame, which waits until drawn again; with none, the new one waits until a job ends |
| `ASSET_READ_CHUNK_BYTES` | 256 KiB of one `AAsset_read` | `framebind-android/src/assets/plan.rs` | a larger asset is read in steps, the cancel checked between them; its whole length is checked against the cap first |
| `MAX_IMAGE_CACHE_BYTES` (public) | 32 MiB of decoded pixels | `framebind-core/src/image/mod.rs` | the least recently drawn pictures not drawn in the last two frames are evicted; with none, the new picture fails `CacheFull` with an `ImagesOverBudget` warning, and decodes again once there can be room |
| `MAX_IMAGES` (public) | 128 pictures on the GPU, one renderer slot each | `framebind-core/src/image/mod.rs` | the least recently drawn picture not drawn in the last two frames is evicted; with none, as at `MAX_IMAGE_CACHE_BYTES` |
| `MAX_IMAGE_UPLOAD_BYTES` (public) | 8 MiB of creates a frame | `framebind-core/src/image/mod.rs` | the rest waits for the next frame; a frame's first create may pass it alone |
| `MAX_KEPT_ENCODED_BYTES` (public) | 32 MiB of encoded bytes, only with `App::set_keep_pictures_in_background` | `framebind-core/src/image/mod.rs` | the least recently drawn picture's bytes are wiped and dropped; a lock and memory pressure drop them all |
| `MAX_DECODE_WORK_BYTES` (`framebind-image-decoder`) | 256 MiB that one decode holds at its fullest, the packages' buffers and the result included | `framebind-image-decoder/src/budget.rs` | refused with `ImageError::TooManyPixels` before its buffers are made, from the header (for a lossless WebP also its data) |
| `LARGE_WORK_BYTES` (`framebind-image-decoder`) | 64 MiB, past which one decode of a decoder runs at a time | `framebind-image-decoder/src/budget.rs` | the next such decode waits before it makes a buffer, until its time is up or it is cancelled |
| `MAX_DECODE_MS` (`framebind-image-decoder`) | 10,000 ms of one decode, its wait included | `framebind-image-decoder/src/budget.rs` | the decode ends with `ImageError::TooManyPixels` at its next check, where a cancel ends it too; a lossy WebP has no check once its data is read |
| `MAX_LOSSY_MS` (`framebind-image-decoder`) | 1,000 ms that a lossy WebP may take, worked out as 27 ns a pixel and 91 ns a byte of its data | `framebind-image-decoder/src/webp/mod.rs` | refused with `ImageError::TooManyPixels` before decoding, since nothing can stop that decode |
| `MAX_JPEG_SCANS` (`framebind-image-decoder`) | 100 scans of one JPEG | `framebind-image-decoder/src/jpeg.rs` | refused with `ImageError::Malformed` at the next scan |
| `MAX_READ_BYTES` (`framebind-image-decoder`) | 16 KiB handed to a package at a time | `framebind-image-decoder/src/pieces.rs` | the package reads again for more; the time and the cancel are checked at some of the reads |
| `MAX_PNG_CHUNK_BYTES` (`framebind-image-decoder`) | 256 KiB of a PNG's row, a chunk read whole and an unpacked colour profile | `framebind-image-decoder/src/png.rs` | a larger profile is ignored; a file whose profile leaves too little for its row is read again without it |
| `MAX_PROFILE_BYTES` (`framebind-image-decoder`) | 64 KiB of a picture's colour profile | `framebind-image-decoder/src/color.rs` | the profile is ignored and the picture is read as sRGB |
| `MAX_EXIF_BYTES` (`framebind-image-decoder`) | 64 KiB of a picture's EXIF block | `framebind-image-decoder/src/orientation.rs` | the block is ignored and the picture is upright |
| `MAX_IMAGE_KEY_BYTES` (public) | 8,192 bytes of a loader's key | `framebind-core/src/image/mod.rs` | the loader source is refused with `TooLarge` when made, before any copy |
| `MAX_ANNOUNCEMENTS`, `MAX_ANNOUNCE_CHARS` | 4, 1,000 | `framebind-core/src/announce/mod.rs` | the burst is dropped and wiped; the text is cut |
| `ANNOUNCE_KEEP_MS` | 1,000 ms | `framebind-core/src/announce/mod.rs` | the node leaves the tree |
| `MAX_GLASS_SECRETS` | 16 secrets | `framebind-core/src/glass_secrets.rs` | every later glass element of that frame draws its fallback; `GlassSecretsFull` once in the app's life. A secret inside an earlier one's box takes no place |
| Warnings `MAX_KINDS` | 32 | `framebind-core/src/warnings/mod.rs` | `WarningsDropped` |
| `SENSITIVE_CLIP_MS` | 60 s; the twin of Kotlin's `Clipboard.SENSITIVE_CLEAR_MS` (a test on each side reads the other's source) | `framebind-core/src/text_input/mod.rs` | a `ClearClipboard` request is queued, and the host clears only while the clipboard still holds that clip. On the desktops `ClipPolicy` (`framebind-host/src/clip_policy/mod.rs`) also runs an OS timer, which works in the background, and closing the app clears a clip still ours |
| `MAX_URL_BYTES` (public) | 8 KiB | `framebind-core/src/host_actions/mod.rs` | `open_url` refuses with `ActionError::TooLong`; nothing is queued |
| `MAX_SHARE_TEXT_BYTES` (public) | 64 KiB | `framebind-core/src/host_actions/mod.rs` | `share_text` refuses with `ActionError::TooLong`; nothing is queued |
| Host actions, `MAX_PENDING_PER_KIND` | 1 request each of `OpenUrl`, `ShareText`, `Haptic` and `OpenAppSettings` | `framebind-core/src/host_actions/mod.rs` | a newer request replaces the pending one of its kind, whose text is wiped. `App::set_foreground(false)` drops waiting ones; texts no host took are wiped when the app or the outbox drops |
| `DEFAULT_MAX_LEN_BYTES` | 1 MiB | `framebind-text/src/edit/mod.rs` | the text is cut to fit |
| IME string, `MAX_TEXT_UNITS` | 512 Ki UTF-16 units; the twin of Kotlin's `Clipboard.MAX_PASTE_UNITS`; `FRAMEBIND_MAX_TEXT_UNITS` in `framebind_host.h`, which Swift's paste checks before it makes an array (`HostSession.paste`), and which `framebind_host_ime_edit` and `framebind_host_paste` refuse above | `framebind-host/src/utf16/mod.rs`; `RustBridge.nativeImeEdit` / `nativePaste` docs | the call is rejected whole |
| IME text query, `MAX_IME_QUERY_UNITS` (Apple), `MAX_QUERY_UNITS` (Android) | 32 Ki units, 32 Ki units (one more for a start inside a surrogate pair); twins, each doc names the other; `FRAMEBIND_MAX_IME_QUERY_UNITS` in `framebind_host.h` | `framebind-apple/src/codes.rs`, `framebind-android/src/ime/mod.rs` | clamped: `framebind_host_ime_text` answers the start of a longer range; `getTextBeforeCursor` and `getTextAfterCursor` cap `n` |
| Grey atlas, `GREY_ATLAS_INITIAL_PX` → `MAX_GREY_ATLAS_PX` | 1,024 → 2,048 px | `framebind-text/src/layout/mod.rs`: `TextPainter::new`, `TextPainter::with_collection` | least recently used glyphs are evicted; a glyph with still no room is left out and tried again when room may have come |
| `GREY_RETRY_PIXELS` | 262,144 px, a sixteenth of the largest grey atlas; the most pixels of a grey glyph that is cheap to rasterise again | `framebind-text/src/layout/room.rs` | a larger glyph that found no room waits 60 frames, not 2, where frames have no budget |
| `COLOR_ATLAS_INITIAL_PX`, `MAX_COLOR_ATLAS_PX` (colour atlas) | 512 → 1024 px | `framebind-text/src/layout/mod.rs` | the glyph is left out and tried again when room may have come (after 60 frames in a frame without a budget) |
| `MAX_ICONS`, `MAX_ICON_COMMANDS`, `MAX_ICON_PATH_BYTES` | 1,024, 4,096, 64 KiB | `framebind-text/src/icon/mod.rs` | the icon is refused; one warning |
| COLR `MAX_PAINT_VISITS`, `MAX_DEPTH`, `MAX_SIDE`, `MAX_STACK_BYTES` | 4,096, 64, 1,023 px, 64 MiB | `framebind-text/src/colr/` | the glyph falls back to its outline or is drawn degraded; version 0 layers count one visit each |
| `MAX_XML`, `MAX_FAMILIES`, `MAX_FONTS_PER_FAMILY` (`fonts.xml` caps) | 4 MiB, 2,048 families, 64 fonts each | `framebind-android/src/system_fonts/fonts_xml/mod.rs` | the parse is refused or the list cut |
| `MAX_FONT_BYTES` | 64 MiB; the largest font file a host maps or reads | `framebind-host/src/mapped_file/mod.rs` | the file is not loaded |
| `MAX_COLLECTION_FACES` | 256; the most faces of one font file looked at for a PostScript name (`PingFangUI.ttc`, the largest collection read on a Mac, has 32) | `framebind-text/src/font/face.rs` | later faces are not read; a name only they carry is not found: a missing fallback slot, or `BadFontList` for a primary |
| `MAX_TABLES_PER_TAG` | 4; the most tables of one tag the hostile-font pre-pass checks in a face's directory (a font names each once; 4 rather than 1, so a font with a few repeated records, which every reader opens, still loads) | `framebind-text/src/font/directory.rs` | the font is refused before its tables are checked: `BadFont`, or a missing fallback slot |
| `MAX_REGION_INDEXES`, `MAX_REGION_AXES`, `MAX_DICT_WORK`, `MAX_DICTS_WORK` | 64, 64, 20,000, 2,000,000; what the pre-pass allows of the parts of a `CFF` or `CFF2` table that a glyph is read with: the region indexes one data subtable of a `CFF2` variation store names and the axes of its regions, which one `blend` walks; and the work, in the units of `GLYPH_WORK` below, of reading one DICT (the top DICT, a Font DICT or a Private DICT) and of reading all the Font DICTs and Private DICTs of a font. The store is the one read-fonts draws with, and a table is read as its first byte says, whatever its tag. `MAX_REGION_INDEXES` also bounds the variation store of a `COLR` table, which each number of a variable paint walks | `framebind-text/src/font/cff2.rs` | the font is refused before its tables are read: `BadFont`, or a missing fallback slot |
| `MAX_LOCATION_WORK` | 1,000,000; the work, in the units of `GLYPH_WORK` below, of placing a font on its axes for one weight, which the first glyph at the weight waits for: 32 units for each axis of `fvar`, one for 2 bytes of `avar`, and with an `avar` of version 2 four for each axis of each region of each axis's row | `framebind-text/src/font/mod.rs` | the font is refused before its tables are read: `BadFont`, or a missing fallback slot |
| `GLYPH_READ_WORK`, `GLYPH_WORK`, `GLYPH_PX_WORK`, `MAX_GLYPH_WORK`, `LARGE_GLYPH_PX_WORK` | 370,000, 650,000, 2,700, 950,000, 1,700; the budget of one grey glyph, in units of work, about a nanosecond each of a release build on an Apple M4: for reading its outline; for reading and filling it together at any size, for each px of its size besides, and the most of those two; and what a large glyph may cost for each px of its size, which is more from 559 px on. The work is counted before it is done, not timed: the bytes of a charstring as they are asked for, with its subroutines, accented parts, flexes and `blend`s; the parts, points, contours and axes of a `glyf` outline, and for each tuple of its variation data the points it names, works out or passes; the points moved for synthetic bold; and the lines, curves, pixel steps and grid tiles of the fill. Of the 2.8 million glyphs of macOS 27.3 the costliest takes 83,104 units to read (STIX Two Math, a margin of 4.4), and in all 137,363 at 32 px (Kokonor; the budget there is 736,400), 287,969 at 200 px (Zapfino) and 1,674,622 at 2,000 px (Apple Symbols); with synthetic bold it takes 223,966 at 32 px (Kokonor) and 1,456,947 at 1,000 px (STIX Two Math; the budget there is 1,700,000, and that is the smallest margin, 1.17) | `framebind-text/src/raster/work/mod.rs` | the glyph is blank and cached, so it is not tried again; the font is kept |
| `FRAME_GLYPH_WORK`, `WINDOW_GLYPH_WORK` | 1,500,000, 8,000,000; the work one frame may spend on new glyphs, in the units of `GLYPH_WORK`, before it starts no more: in any frame, and in one in which all of the window's text is new. The last glyph started may pass it | `framebind-text/src/layout/first_draws/mod.rs` | lines that need another new glyph are left out whole and come in the next frames |
| `TURN_GLYPH_WORK`, `MAX_LABEL_GLYPHS` | 500,000 units, 64 glyphs; the work that the texts that go first may spend together in a frame when its budget is spent, and the most glyphs of a text that goes first because it was on screen in the frame before. The last glyph started may pass the work | `framebind-text/src/layout/first_draws/mod.rs` | past the work, those texts wait as others do; a longer text that was on screen goes in paint order |
| `UNPACKABLE_KEPT` | 1,024 glyphs and icons that found no room, remembered so that they are not drawn in every frame | `framebind-text/src/layout/room.rs` | entries that neither this frame nor the last asked for are dropped; one on screen never is |
| `MAX_GLYPH_SQUARE_EMS` | 256 square ems; the control box of a grey glyph, whose bitmap is made and swept whatever its edges (the largest of macOS 27.3 takes 30, Zapfino) | `framebind-text/src/raster/work/mod.rs` | as `GLYPH_WORK` |
| `MAX_WEIGHT_INSTANCES` | 8 per font | `framebind-text/src/weight/mod.rs` | a ninth weight replaces the oldest, which is built again when needed; a retired font drops them all |
| `MAX_OUTLINE_MEMORY_BYTES` | 4 MiB; read-fonts' working memory for one glyph outline (an outline at read-fonts' own bound of 65,536 points needs about 2.3 MB with its variation deltas; read-fonts does not bound the contours of a composite) | `framebind-text/src/raster/outline.rs` | the outline is not drawn and no memory grows for it: the glyph is blank, or a `COLR` glyph falls back to its own outline |
| `MAX_OUTLINE_POINTS` | 65,536 points, and twice as many verbs; the same number as read-fonts' bound on a `glyf` outline, which a `CFF` charstring does not have (read-fonts stops one only after a million operations) | `framebind-text/src/raster/outline.rs` | the outline is not drawn: the glyph is blank and cached, the font is kept; a `COLR` glyph with a longer clip or layer outline falls back to its own outline |
| `MAX_FLATTEN_POINTS` | 262,144 points, four times `MAX_OUTLINE_POINTS`; the points one COLR clip or layer outline that leaves the canvas is flattened into (a curve wholly outside one side of the canvas counts as its chord) | `framebind-text/src/colr/path/mod.rs` | counted before any list is made; the glyph falls back to its outline |
| `COLOR_OUTLINE_WORK`, `COLOR_OUTLINE_PX_WORK`, `COLOR_PASS_WORK`, `COLOR_PASS_PX_WORK`, `MAX_COLOR_PASS_WORK` | 2,470,000, 9,500, 800,000, 222, 234,000,000; the two budgets of one COLR glyph, in the units of `GLYPH_WORK`: for its outlines, read once for its painting and once more for its box when the font gives none, flattened, and filled as a grey glyph's is, line by line, with the clip boxes (at any size, and for each px of its size; one whose coverage is kept costs nothing again); and for its walks, its canvas and the passes over its pixels: clips, paints and layers, each for its own box, with its gradient stops and variation deltas (at any size, for each square px of its em, and the most at any size). The costliest glyphs of Noto Color Emoji 2.051 take 854,806 units of outlines and 237,750 of passes at 32 px; the smallest margins are 3.008 for the outlines (3,148,493 units at 737 px) and 4.043 for the passes (38,846,850 at 839 px), measured over all its glyphs at every size from 1 to 100 px and from 730 to 750, and in steps of a fiftieth to 1,000 (`colr/glyph/tests/real.rs`). They are not 8, as the costliest emoji alone takes about 0.6 ms at 32 px | `framebind-text/src/raster/work/mod.rs` | nothing more of the glyph is painted, and it falls back to its outline |
| `MIN_PAINTS`, `KEPT_PAINT_BYTES`, `KEPT_PX_BYTES` | 512 paints, 24 bytes a paint, 2 bytes a px of the glyph's canvas; the coverage of the outlines a COLR glyph has painted, kept while it is drawn: only for a glyph of at least so many paints, and at most so many bytes (their list may have room for twice as many) | `framebind-text/src/colr/kept.rs` | outlines past it are read and filled at each painting; everything kept is wiped when the glyph is drawn |
| `MAX_PAINT_PIXELS` | 256 Mi (268,435,456); the paints of one COLR glyph times the pixels of its canvas | `framebind-text/src/colr/glyph/mod.rs` | checked before anything is painted: the glyph falls back to its outline |
| `MAX_STRIKE_TABLES` | 2,048; the strikes and index subtables of a font's colour bitmaps together, which are looked through for each glyph (Apple Color Emoji has 9 strikes, Noto Color Emoji 1 with 3 index subtables) | `framebind-text/src/raster/strike.rs` | no strike is searched: the glyph comes from its `COLR` records, else its outline, else it is missing |
| `MAX_STRIKE_PNG_BYTES` | 1 MiB; the PNG of one colour bitmap of a `CBDT` or `sbix` strike (the largest of Apple Color Emoji is 53,185 bytes, of Noto Color Emoji 7,778) | `framebind-text/src/raster/png/mod.rs` | the PNG is not decoded: the glyph comes from its `COLR` records, else its outline, else it is missing (`Raster::Missing`); the result is cached |
| `MAX_STRIKE_SIDE_PX` | 512 px; the width and height of a strike's bitmap, checked from the strike's header before the PNG is read and from the PNG's own header (`IHDR`, which must give the same size) before any image buffer is made (Apple Color Emoji's largest is 160 by 160, Noto Color Emoji's 136 by 128) | same | as `MAX_STRIKE_PNG_BYTES`; a bitmap that would scale past `MAX_SIDE` is not drawn (`Raster::TooBig`) and its PNG not decoded. Scaling buffers are bounded by `MAX_SIDE` and wiped |
| `MAX_STRIKE_DECODE_BYTES` | 1 MiB; the PNG decoder's two buffers together, the inflated rows with their filter bytes and the RGBA (Apple Color Emoji's largest image needs 204,960); it bounds the area, so an image of 512 by 512 RGBA (2,097,664 bytes) is refused | same | as `MAX_STRIKE_PNG_BYTES`; the inflater stops at the first byte past the image's exact size |
| `MAX_STRIKE_DEFLATE_BLOCKS`, `EXTRA_BLOCK_EVERY_BYTES` | 64, 1 KiB; the DEFLATE blocks one strike PNG's image data may have: 64, and one more per KiB of its inflated rows (1,088 at the decode bound), so a strike font made with zlib at its smallest `memLevel` (a block every 127 symbols) still decodes; Apple Color Emoji's PNGs have at most 11, Noto Color Emoji's 9; a block can cost ten bits of input and make its Huffman codes anew, so the count bounds the work of a stream of block headers | `framebind-text/src/raster/png/mod.rs` | as `MAX_STRIKE_PNG_BYTES` |
| `MAX_CONTEXT_CHARS` | 5 characters on each side of a run, harfrust 0.16.2's own context length | `framebind-text/src/shape/mod.rs` | the shaper sees no text further from the run; the buffer's copy is overwritten after each run |
| `MAX_SHAPE_PLANS` | 8 shape plans per font: a paragraph of Japanese with Latin words uses 5 (Latin, Han, Hiragana, Katakana, and none for text with no script of its own), and 3 more cover another script or two or a second weight of a font whose lookups vary | `framebind-text/src/shape/plans.rs` | a new plan replaces the least recently used one; `TextPainter::clear_text_caches` (and so `wipe`) drops them all |
| `MAX_FONT_ENTRIES` | 64 | `framebind-apple/src/lib.rs` | `framebind_host_create` returns 0 and logs `font_error=TooManyEntries`; for a malformed entry or a kind outside 0 to 9, `font_error=BadEntry`. A path outside `ALLOWED_FONT_DIRS` (`framebind-apple/src/fonts/mod.rs`) is `BadEntry` for the primary font, before any file is opened, and skipped and counted (`fonts_skipped=<n>`) for a fallback. An unreadable primary is `font_error=Unreadable`; a fallback opens when first needed, and a failure makes its slot missing. Every open checks the path as given and with its links resolved |
| `MAX_MAPPED_FONT_BYTES` | 256 MiB; the largest font file the Apple host maps (Apple Color Emoji is 192 MB; Android keeps `MAX_FONT_BYTES`, 64 MiB) | `framebind-apple/src/lib.rs` | the file is not loaded and its slot is missing; a mapping costs only the pages read |
| `MAX_ZERO_ON_FREE_REASON_CHARS` | 512 characters; the Android manifest's `security.off.*` reasons have the same limit (`MAX_SECURITY_REASON` in the Gradle plugin's `ManifestValidator`) | `framebind-desktop/src/lib.rs` | the `security.off.zero-on-free` line of `framebind-app.toml` does not count, so `app!(.., zero_on_free = off)` fails to build |
| `MAX_FONT_PATH_BYTES`, `MAX_POSTSCRIPT_NAME_BYTES`, `MAX_LOCALE_BYTES` | 1,024, 128, 64 bytes | `framebind-apple/src/fonts/mod.rs` | the entry (or the locale, `locale_error=BadLocale`) is refused and no host is made |
| `MAX_SURFACE_SIDE_PX` | 16,384 px | `framebind-host/src/host/viewport.rs` (re-exported by `framebind-apple/src/lib.rs`) | for a larger side, or one of 0 or less, `framebind_host_attach_layer` and `framebind_host_resize` return false and `viewport_from_window` returns `None` |
| `MIN_DISPLAY_SCALE`..`MAX_DISPLAY_SCALE` | 0.25..16 | `framebind-host/src/host/viewport.rs` (re-exported by `framebind-apple/src/lib.rs`) | for a scale outside it or not finite, `framebind_host_config` returns false and changes nothing, and `viewport_from_window` returns `None` |
| `UNASKED_TREE_LIMIT_NS` | 30 s | `framebind-apple/src/accessibility/mod.rs` | with no question for this long and no assistive technology reported, the Apple host drops its accessibility tree at the next frame; the next question or focus move builds it again |
| `MAX_DEADLINE_DELAY_MS` (desktop frame arming) | 60 s; the twin of Android's `MAX_DEADLINE_DELAY_MS` in `HostActivity.kt` (its row is below in this table) and the Apple `FrameDriver`'s `longestWaitMilliseconds` | `framebind-host/src/vsync_arm/mod.rs` | `VsyncArm` caps the timer; the early wake draws nothing and sets it again for the rest |
| `MAX_FONT_ENTRIES` | 256; larger than the Apple host's 64, because fontconfig lists every font that adds a character where CoreText gives a short cascade: 164 fonts on Ubuntu 24.04 with Noto's core, CJK and emoji packages | `framebind-linux/src/fonts/mod.rs` | later fonts are left out and counted (`fonts_skipped=<n>`), except the first font of a language of `LANGUAGES`, which takes the place of the last other one |
| `MAX_SORTED_FONTS` | 4,096 | `framebind-linux/src/fonts/mod.rs` | later entries of fontconfig's list are not read, but counted (`fonts_skipped=<n>`) |
| `MAX_FONT_PATH_BYTES` | 4,095 bytes (Linux's `PATH_MAX` without its NUL) | `framebind-linux/src/fonts/mod.rs` | the entry is left out and counted (`fonts_skipped=<n>`) |
| `MAX_FORMAT_BYTES` | 32 bytes | `framebind-linux/src/fonts/fontconfig/mod.rs` | the format's name is not read; the entry is left out and counted |
| `MAX_FONT_ENTRIES` | 64 | `framebind-windows/src/fonts/mod.rs` | never reached: a compile-time check keeps the probes and the primary within it |
| `MAX_FONT_PATH_UNITS` | 32,766 UTF-16 units (Windows' longest path without its NUL) | `framebind-windows/src/fonts/mod.rs` | the font is left out and counted (`fonts_skipped=<n>`) |
| `MAX_LANGUAGE_UNITS` | 85 UTF-16 units (`LOCALE_NAME_MAX_LENGTH`) | `framebind-windows/src/fonts/mod.rs` | the user's language is not read, and the chain keeps the probes' order |
| `MAX_DESCRIPTOR_BYTES` | 4,096 bytes of a font file's owner and access list | `framebind-host/src/mapped_file/windows/view.rs` | the file counts as one others can change: it is read, not mapped |
| `MAX_CLOCK_WAIT_MS`, `MAX_END_WAIT_MS` | 100 ms, 1,000 ms | `framebind-windows/src/vsync/mod.rs` | a wait for the compositor's clock with no tick becomes a sleep of `PAUSE_MS` (16 ms); a closing window stops waiting for its vsync thread, which ends by itself |
| `MAX_SHORT_WAITS` | 8 waits | `framebind-windows/src/vsync/mod.rs` | from the eighth wait in a row under `MIN_WAIT_NS` (1 ms), each is followed by a sleep of `PAUSE_MS` (16 ms) |
| `MAX_APP_NAME_BYTES` | 64 bytes | `framebind-linux/src/wayland/window/mod.rs` | with no `WindowIdentity`, the window's title and app id are `framebind-app`, not the program's file name; also for a name with other characters than ASCII letters, digits, `.`, `_` and `-` |
| `MAX_WINDOW_TITLE_BYTES` (public) | 50 bytes of a window title | `framebind-host/src/app_config/identity/mod.rs` | the `WindowIdentity` is refused at compile time in `framebind_desktop::app!` and at a desktop host's start (`start_error=BadWindowIdentity`, exit 2, no value printed) |
| `MIN_APP_ID_BYTES`, `MAX_APP_ID_BYTES` (public) | 3..247 bytes of an app id (with `.desktop` behind it, a file name of 255) | same | refused as a title is |
| `MAX_PROCESS_APP_ID_CHARS` | 128 characters (Windows' longest app id for a process) | `framebind-windows/src/start/mod.rs` | the process gets no app id (`limit=app_id`): no notifications, and the taskbar groups by the program's path |
| `CLOSE_WAIT` | 500 ms the Linux UI thread waits at its close for the `framebind-dbus` thread's end | `framebind-linux/src/dbus/mod.rs` | the thread is left to end on its own after `dbus_error=CloseLate`; its later values reach nothing |
| `FIRST_SETTINGS_WAIT` | 150 ms the Linux UI thread waits at start, before the first configure draws, for the D-Bus thread's first read | `framebind-linux/src/dbus/mod.rs` | the first frame draws with the defaults, and late values redraw it |
| `CALL_BOUND_MS`, `SUBSCRIBE_BOUND_MS` | 2,000 ms, 6,000 ms | `framebind-linux/src/dbus/portal.rs` | a read's keys keep their values; if neither first read came, `settings=defaults` and a later retry. After a subscription or a `systemd-logind` call, the bus counts as lost and is connected again |
| `START_BOUND_MS`, `END_BOUND_MS` | 3,000 ms, 250 ms | `framebind-linux/src/dbus/following.rs` | the bus counts as not there (`dbus_error=SystemBusLost`, `dbus_error=SessionBusLost`, the latter with `settings=defaults`); what is left of an ending connection is dropped |
| `LOST_BUS_GRACE_MS` | 5,000 ms | same | the app is told of a lock, once for each loss of a followed `systemd-logind`, until the hint is read again |
| `FIRST_RETURN_PAUSE_MS`, `MAX_RETURN_PAUSE_MS` | 1,000 ms, 60,000 ms | same | the pause before a lost bus is looked for doubles up to the second; a connection that held that long starts again at the first. With no `systemd-logind` (`dbus_error=NoLogind`), the second at once |
| `MAX_VARIANT_LAYERS` | 2 variants around a value from the bus (the portal's `Read` answers inside two) | `framebind-linux/src/dbus/settings.rs` | the value is refused (`warning=DbusValueRefused`) and the setting keeps its value |
| `MIN_TEXT_SCALE`, `MAX_TEXT_SCALE` | 0.5, 3 (GNOME's `text-scaling-factor` range and the app's) | `framebind-linux/src/dbus/settings.rs` | clamped; a scale that is not a number is refused |
| `CHECK_REST_WINDOW_MS`, `CHECK_POLL_MS` | 10 s, 100 ms | `framebind-host/src/driver/check/mod.rs` | desktop `--check` runs only: the rest window ends with the `rest_frames=` line and the window closes; the first frame is looked for at the second interval |
| `MAX_QUEUED_LOCK_GRANTS` | 1 lock request | `framebind-windows/src/tsf_map/lock.rs` | a further asynchronous lock request is refused (`TS_E_SYNCHRONOUS`); the waiting one is granted when the current lock ends |
| `MAX_LOCK_GRANTS_PER_REQUEST` | 16 locks, the first among them | `framebind-windows/src/tsf_map/lock.rs` | a further asynchronous request is refused (`TS_E_SYNCHRONOUS`), so a text service cannot hold the UI thread |
| `MAX_TEXT_READ_UNITS` | 4,096 UTF-16 units | `framebind-windows/src/tsf/methods.rs` | one `GetText` copies this much and answers where it stopped (`pacpNext`) |
| `EVDEV_KEY_CODES` | 195 codes; the last is F24's | `framebind-host/src/key_codes/evdev.rs` | a code past it, or in a gap, is `KeyCode::UNKNOWN` |
| `WINDOWS_SCAN_CODES` | 243 scan codes in each of two tables, without and with the extended bit | `framebind-host/src/key_codes/windows.rs` | a scan code past it, or in a gap, is `KeyCode::UNKNOWN` |
| `MAX_FUNCTION_KEY` | 24 | `framebind-host/src/key_codes/mod.rs` | `function_key` answers `None`, as for 0 |
| `MAX_POINTERS` | 32 pressed pointers | `framebind-windows/src/messages/pointer.rs` | a further pointer's press and later messages are dropped until a place is free |
| `MAX_POINTER_SAMPLES` | 16 samples of one pointer message | `framebind-windows/src/input/pointer/mod.rs` | the oldest samples of a coalesced move are dropped |
| `VELOCITY_WINDOW_NS` | 100 ms of a touchpad's moves for its release velocity | `framebind-windows/src/manipulation/mod.rs` | older moves do not count; at most 32 are kept (`MAX_VELOCITY_SAMPLES`, `manipulation/velocity.rs`) |
| `MAX_IDLE_PUMP_NS` | 2 s of the viewport's pump after a touchpad's contact, or after the last tick a manipulation ran, while none runs | `framebind-windows/src/manipulation/mod.rs` | the pump stops and asks for no tick until the next contact |
| `MAX_TOUCHES` | 31 touches; the mouse has the first of the host's pointer ids 0 to 31 (`MAX_POINTER_ID`) | `framebind-linux/src/wayland/touch/mod.rs` | a further touch and its later events are dropped until a place is free |
| `MAX_FRAME_TOUCHES`, `MAX_FRAME_BUTTONS` | 32, 8 changes | `framebind-linux/src/wayland/touch/mod.rs`, `framebind-linux/src/wayland/pointer/mod.rs` | the changes so far are applied and a new part starts; nothing is dropped |
| `MAX_WINDOW_REQUESTS` | 16 requests; the oldest is dropped | `framebind-core/src/window_request.rs` | the oldest window request not yet pulled (`App::take_window_requests`) is dropped |
| `MAX_HELD_PRESSES` | 8; the oldest press is dropped | `framebind-linux/src/wayland/decorations/mod.rs` | the oldest held press is dropped, and no window move, resize or menu then uses its serial |
| `MAX_OUTPUTS` | 16 outputs | `framebind-linux/src/wayland/outputs/mod.rs` | a further output is never bound, so a window on it takes no scale from it |
| `MAX_INTEGER_SCALE` | 16 | `framebind-linux/src/wayland/outputs/mod.rs` | a scale outside 1 to it is refused and the last good one stays |
| `MIN_SCALE_120THS`, `MAX_SCALE_120THS` | 30, 1,920 | `framebind-linux/src/wayland/scale/mod.rs` | a `wp_fractional_scale_v1` scale outside them is refused and the last good one stays |
| `MAX_EVENT_LAG_NS` | 10 s | `framebind-linux/src/wayland/input/mod.rs` | an event further behind its receipt counts as a jump of the compositor's clock, and timing starts over |
| `MAX_FIRST_LAG_MS` | 2,000 ms | `framebind-linux/src/wayland/input/mod.rs` | a first event further behind is on another clock and takes the time it was received at |
| `MIN_UNKNOWN_STEP_NS` | 5 ms | `framebind-linux/src/wayland/input/mod.rs` | an event of unknown distance read sooner after the last one takes that one's time, so a burst has no speed |
| `MAX_SCROLL_MOVES` | 32 moves | `framebind-linux/src/wayland/pointer/scroll.rs` | the oldest move is dropped, and the velocity covers those kept |
| `VELOCITY_WINDOW_MS`, `FINGER_REST_MS`, `MIN_VELOCITY_SPAN_MS` | 100 ms, 50 ms, 5 ms | `framebind-linux/src/wayland/pointer/scroll.rs` | older moves do not count; a last move older than the second, or moves shorter than the third, end the scroll with no velocity |
| `MAX_KEYMAP_BYTES` | 1 MiB | `framebind-linux/src/xkb/keymap_file/mod.rs` | the keymap is refused and the last one stays (`keyboard_error=Keymap`) |
| `MAX_REPEATS_PER_SECOND` | 100 | `framebind-linux/src/wayland/keyboard/repeat.rs` | a faster repeat rate is slowed to it |
| `MAX_PASTE_READ_MS`, `MAX_PASTE_BYTES` | 2,000 ms, 1,572,864 bytes (3 for each of `MAX_TEXT_UNITS`' units) | `framebind-linux/src/wayland/clipboard/reader.rs` | the read ends, its bytes are wiped and the paste is refused; so is text that is not UTF-8 or passes `MAX_TEXT_UNITS` |
| `MAX_PASTE_BLOCK_BYTES` | 1,048,578 bytes (`MAX_TEXT_UNITS` UTF-16 units and the terminating NUL) | `framebind-windows/src/clipboard/mod.rs` | a block larger by more than `BLOCK_SLACK_BYTES` (16), or of size 0, is refused unread; text past `MAX_TEXT_UNITS` or not UTF-16 is refused too |
| `EXCLUDE_FROM_CAPTURE_BUILD`, `DARK_TITLE_BAR_BUILD` | 19041, 22000 | `framebind-windows/src/security/mod.rs` | below the first, the window gets `WDA_MONITOR` and `limit=capture_monitor` is logged; below the second, the title bar is not set and `limit=light_title_bar` is logged |
| `MIN_TEXT_SCALE`, `MAX_TEXT_SCALE` (Windows) | 1.0, 2.25 | `framebind-windows/src/settings/mod.rs` | clamped; a scale that is not a finite number keeps 1 |
| `MAX_CLIP_SEND_MS`, `MAX_CLIP_WRITERS` | 2,000 ms, 2 threads | `framebind-linux/src/wayland/clipboard/writer.rs` | a send of our clip is cut short and its descriptor closed; one more send closes its descriptor unwritten, which reads as an empty clip |
| `MAX_MASKED_TICKS` | 3 (one and `MAX_PURGE_PRESENTS`) | `framebind-linux/src/background/mod.rs` | after the move to the background, no more ticks draw the masked frame until the app returns |
| `LAST_REQUEST_WAIT_MS` | 250 ms | `framebind-linux/src/wayland/client.rs` | the closing app stops waiting for the compositor to read its request to drop a clip |
| `MIN_REPEAT_DELAY_MS`, `MAX_REPEAT_DELAY_MS` | 100 ms, 5 s | `framebind-linux/src/wayland/keyboard/repeat.rs` | clamped |
| `MAX_WAITING_KEYS` | 10 keys, the longest sequence `libxkbcommon` takes | `framebind-linux/src/wayland/keyboard/pending.rs` | what waits becomes typed text, and the key starts anew |
| `MAX_COMPOSED_BYTES` | 255 bytes of UTF-8 | `framebind-linux/src/wayland/keyboard/mod.rs` | the composed text is not typed, and its preview goes |
| `MAX_IME_TEXT_BYTES` | 4,000 bytes of UTF-8 in one `preedit_string` or `commit_string` of `zwp_text_input_v3` | `framebind-linux/src/wayland/text_input/mod.rs` | the event is refused: its `done` changes nothing, and the input method starts again |
| `MAX_SURROUNDING_BYTES` | 4,000 bytes of surrounding text sent, the protocol's bound; also the longest side of a `delete_surrounding_text` | `framebind-linux/src/wayland/text_input/offsets.rs` | the text sent is cut on code points around the cursor; a longer delete is refused with its `done` |
| `MAX_LOCALE_BYTES` | 128 bytes | `framebind-linux/src/xkb/locale/mod.rs` | the locale counts as none: the compose table is that of `C` |
| `MAX_XML_BYTES` | 1 MiB | `framebind-android/src/system_fonts/mod.rs` | the file is not loaded |
| `MAX_FONT_FILE_NAME_BYTES` | 255 bytes | `framebind-android/src/system_fonts/mod.rs` | the font is not loaded; for the default font the list is refused (`BadFontList`) and the host uses Kotlin's single font |
| `FONTS_OWED_MAX_NS` | 5 s | `framebind-host/src/host/mod.rs` | the host stops polling frames; `warning=FontsOwed` |
| `MAX_LINE_WIDTH_PX` | 4,096 px | `framebind-render/src/scene/mod.rs` | the line is narrowed |
| `MAX_GLASS_BLUR_PX` | 256 px | `framebind-render/src/scene/glass.rs` | `Scene::push_glass` clamps the blur (negative → 0; NaN drops the push); past the widest rung (170.33 px) the blur is lighter than asked |
| `MAX_GLASS_BAND_PX` | 256 px | `framebind-render/src/scene/glass.rs` | `Scene::push_glass` clamps the lens's band and curve and the rim and border widths (negative → 0; NaN drops the push); the band is also held to half the shorter side |
| `MAX_GLASS_TONE` | 4 | `framebind-render/src/scene/glass.rs` | `Scene::push_glass` clamps q0, q1 and q2 to -4..4 and s to 0..4 (NaN drops the push) |
| `MAX_RIM_LEVEL`, `MAX_SIDE_POWER` | 255, 16 | `framebind-render/src/scene/glass.rs` | `Scene::push_glass` clamps the rim's levels and the power of its fall-off, from 0 up (NaN drops the push) |
| `DEEPEST_LEVEL` | 6 levels under the half-size one | `framebind-render/src/glass/levels.rs` | a read past the last rung (170.33 px) gets that rung, a lighter blur than asked |
| `HALF_TEXEL_FOOTPRINT_PX`, `REACH_SIGMAS` | 1 px, 2.5 sigmas | `framebind-render/src/glass/levels.rs` | content farther than the reach (at most 2.5 sigmas, at least 3 px) never shows through the glass |
| `MAX_GLASS_LAYERS` | 4 layers | `framebind-render/src/draw_plan/glass/mod.rs` | a surface that would start a fifth layer draws its fallback fill; `GlassLayersFull` once a frame |
| `GLASS_TARGET_IDLE_NS` | 10 s | `framebind-render/src/draw_plan/glass/sizes/mod.rs` | the next drawn frame zeroes and drops a target or blur unused for this long; nothing wakes for it, so a screen at rest keeps its targets |
| `GLASS_BUDGET_NS`, `GLASS_BUDGET_FRAMES`, `GLASS_BUDGET_SPAN`, `GLASS_RUN_GAP` | 2 ms, 30 frames, 500 ms, 100 ms | `framebind-render/src/glass/session/mod.rs` | glass work over the budget on that many timed frames in a row, over at least the span, ends glass for the session in every backend of the process: targets are zeroed and dropped, surfaces draw their opaque fallback, `GlassOverBudget` once. A gap over `GLASS_RUN_GAP` restarts the run |
| `MIN_APPLE_FAMILY` | 6 | `framebind-render/src/glass/session/mod.rs` | a weaker Metal GPU without `Mac2` draws every surface as its opaque fallback; `GlassGpuTooWeak` once a session |
| `MIN_IMAGE_SIDE_PX` | 4,096 px | `framebind-render/src/vulkan/glass/support.rs` | a Vulkan device below it, or without another need of the pass, draws every surface as its opaque fallback; `GlassGpuTooWeak` once a session |
| `TILE_PX` | 64 px | `framebind-render/src/vulkan/glass/passes.rs` | page passes on Vulkan have render areas on whole tiles of this side, so no tile is loaded for the part beside it |
| `TARGET_STEP_PX` | 128 px of the texture | `framebind-render/src/draw_plan/glass/mod.rs` | target sides are rounded up to multiples of it, so a slowly growing surface rarely needs a new target |
| `MAX_GLASS_SURFACES` | 64 surfaces | `framebind-render/src/draw_plan/glass/mod.rs` | a further surface draws its fallback fill; `GlassSurfacesFull` once a frame |
| `MAX_BACKDROP_SIDE_PX` | 4,096 px of the half-size backdrop target (8,192 surface px) | `framebind-render/src/draw_plan/glass/mod.rs` | a surface that does not fit its layer's target draws its fallback fill; `GlassTargetFull` once a frame |
| `MAX_PAGE_HEIGHT_PX` | 1,024 px | `framebind-render/src/draw_plan/glass/page.rs` | a taller surface's page is cut into strips, side by side where they fit, else with a pass for each row |
| `MIN_STRIP_PX` | 256 px | `framebind-render/src/draw_plan/glass/page.rs` | a cut page's strips are no lower, so a surface has at most 32 |
| `MAX_BACKDROP_PICTURES` | 256 picture draws a layer | `framebind-render/src/draw_plan/glass/mod.rs` | every surface of the layer draws its fallback fill; `GlassBackdropFull` once a frame |
| `MAX_BACKDROP_INSTANCES`, `MAX_BACKDROP_RUNS` | 2,048 draws a layer, 8,192 runs | `framebind-render/src/draw_plan/glass/mod.rs` | every surface of the layer draws its fallback fill; `GlassBackdropFull` once a frame. The run list never grows |
| `MAX_LINE_OVERHANG_PX` | 16,384 px | `framebind-render/src/lines/mod.rs` | a line reaching farther past an open clip side, or not finite, keeps the clip test under stage 1 |
| `RING_BYTES` | 4 MiB (2 per frame) | `framebind-render/src/frame/mod.rs` | instances are dropped from each array's end; `RingOverflow` |
| `DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE` | 1: one D16 image, view and framebuffer for each swapchain image, so exactly the swapchain's actual image count (the driver may make more than `choose_image_count` asks for), made only in depth mode and from a lazily allocated memory type, never any other | `framebind-render/src/vulkan/depth/mod.rs` | only in depth mode, from lazily allocated memory. Without that or D16, the packer splits runs; a failed image turns the mode to runs and counts `DepthModeFailed` |
| `FRAMES_IN_FLIGHT` | 2 | `framebind-render/src/frame/mod.rs` | — |
| `MAX_DEVICE_NAME_BYTES` | 64 bytes | `framebind-render/src/vulkan/device/mod.rs` | the GPU's name is cut; `DeviceName` keeps printable ASCII, with a space as `_` and `=` or any other byte as `?` |
| `MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND` | 15 (pixels of ten thousand) | `framebind-render/src/identity/mod.rs` | the device check fails: the two routings of a scene differ on too many pixels (`meets_coordinates_bound`) |
| `MAX_DEVICE_CHANNEL_DELTA` | 4 (levels) | `framebind-render/src/identity/mod.rs` | the device check fails: a channel differs by more between the two routings (`meets_coordinates_bound`) |
| `MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE` | 1 (pixels of a thousand) | `framebind-render/src/identity/mod.rs` | test code only: the reference renderer's test fails (`testing/reference/tests/position.rs`) |
| `MAX_REFERENCE_CHANNEL_DELTA` | 1 (level) | `framebind-render/src/identity/mod.rs` | test code only: the reference renderer's test fails (`testing/reference/tests/position.rs`) |
| `MAX_RETENTION_FRAMES` | 8 (frames) | `framebind-render/src/vulkan/lab/retention/sequence.rs` | the retention check ends with `kept=unknown`, as it can with more than 8 swapchain images; its buffer is wiped and freed in the same draw unless a wait failed |
| `MAX_CHECK_DRAWS` | 10 (draws) | `framebind-render/src/vulkan/lab/retention/mod.rs` | the retention check ends unknown |
| `MAX_CHECK_REARMS` | 2 (swapchains) | same | the retention check ends unknown when another new swapchain comes |
| `MAX_DAMAGE_INSTANCES` | 16,384 (instances; 128 KiB of hashes and 128 KiB of extents) | `framebind-render/src/damage/mod.rs` | the frame is full damage and stores no hashes, so the next one is too. The arrays hold geometry and colours, never pixels, and are zeroed on a new swapchain, a purge and drop |
| `MAX_DAMAGE_RECTS` | 8 (rectangles) | same | a ninth rectangle merges into the one it enlarges least |
| `MAX_DAMAGE_FRAMES` | 8 (frames) | same | an image last drawn further back, or never, takes full damage; with more than 8 images every region does, and `DamageHistoryShort` is warned once a swapchain |
| `MAX_DAMAGE_PERCENT` | 50 (percent) | same | a region whose bounding box covers more is full damage |
| `MAX_DAMAGE_SURFACE_PX` | 16,384 (px, the longest side) | same | a surface with a longer side, or an empty one, is full damage and stores no hashes, so the next frame is too |
| `MIN_WHOLE_FRAMES_TO_SKIP` | 2 (frames) | `framebind-render/src/damage/skip.rs` | after this many whole frames in a row the tracker stops hashing (a skip run); a frame with small damage, a rest, a new swapchain or size, a purge or a failed frame resets the count |
| `MIN_SKIPPED_FRAMES` | 4 (frames) | same | the first skip run ends; its frames and the one after are full damage |
| `MAX_SKIPPED_FRAMES` | 32 (frames) | same | a skip run never grows longer. After each run a probe compares again: a whole frame doubles the next run, small damage ends the skipping |
| `MIN_IDLE_GAP_NS` | 50,000,000 (ns, 50 ms) | `framebind-render/src/vulkan/partial/mod.rs` | a frame that starts this long after the last ends the skip run, so a small change after a fling is drawn in its region |
| `MAX_ROTATION_IMAGES` | 8 (images) | `framebind-render/src/vulkan/lab/partial_check/mod.rs` | lab only: the partial check ends with `IdentityUnavailable`. Its images are cleared before they are freed |
| `MAX_OPAQUE_COORD_PX` | 16,384 (px) | `framebind-render/src/pack/opaque/mod.rs` | the quad gets no interior and draws whole |
| `INTERIOR_MARGIN_PX` | 0.015625 (px, one sixty-fourth) | same | not a bound: how far inside the border and corners a pixel's centre must lie to count as interior, so rounding cannot move it out |
| `MIN_INTERIOR_PIXELS` | 256 (pixels) | same | a smaller interior is dropped and the quad draws whole |
| `MAX_DEPTH_SEQUENCE` | 32,767 | same | the frame is packed without paint-order numbers and drawn in runs or plain; `DepthSequenceFull` once a frame that wanted them |
| `MAX_RUN_PIECES` | 64 (pieces) | same | the run ends and the next begins; nothing is dropped, only drawn in more runs |
| `MAX_OPEN_BOXES` | 64 (boxes) | `framebind-render/src/cost/opaque.rs` | the box counts as open without a further cut, so the cost model's `hidden` is never more than the interiors cover |
| `PUSH_CONSTANT_BYTES` | 48 (bytes) | `framebind-render/src/pipelines.rs` | not a bound: every frame pushes the first 16 bytes, the depth pass also `sequence_base`, and the glass backdrop variants use the backdrop map |
| `MAX_TIMESTAMP_QUERIES` | 4 (two timestamps for each frame in flight) | `framebind-render/src/vulkan/timing/mod.rs` | never passed: each frame slot reuses its pair. Without a pool (`TimestampPoolFailed` when the device could not make it) `VulkanBackend::last_gpu_ns` is `None` |
| `MAX_OCCLUSION_QUERIES`, `OCCLUSION_SAMPLE_INTERVAL_NS`, `MAX_HIDDEN_AGE_NS` | 4, 1 s, 2 s | `framebind-render/src/vulkan/occlusion/mod.rs` | never passed: one query a second, in turn. A number is dropped after two seconds; without a pool (`OcclusionPoolFailed` when the device could not make it) `FrameReport::hidden_pixels` is `None` |
| `MAX_RETIRED_SWAPCHAINS` | 4 (swapchains) | `framebind-render/src/vulkan/retire/mod.rs` | a replace waits for the oldest entry's fences (`WAIT_TIMEOUT_NS` each) and destroys it; after a timeout it is leaked (`RetiredSwapchainLeak`), and the backend's drop leaks the device too |
| `MAX_PRESENT_FENCES` | 10 (fences) | same | the present goes without a fence, `PresentFencesEmpty` once for that swapchain, which is then replaced on the device wait |
| `WAIT_TIMEOUT_NS` | 1 s | `framebind-render/src/vulkan/mod.rs` | the frame is skipped; `FenceTimeout` or `AcquireTimeout` |
| `WAIT_TIMEOUT_MS` | 1 s | `framebind-render/src/metal/mod.rs` | the frame is skipped, `FenceTimeout`, uploads kept; a readback answers `Device(METAL_WAIT_TIMED_OUT)` |
| `MAX_TEXTURE_SIDE_PX` | 16,384 px | `framebind-render/src/metal/mod.rs` | an atlas resize past it is dropped with `AtlasResizeInvalid`; a surface past it, or with a side of 0, is refused with `Device(METAL_ALLOCATION_FAILED)` |
| `MAX_DRAWABLES` | 2 | `framebind-render/src/metal/backend.rs` | with every drawable in use, the frame is skipped after a second with `AcquireTimeout`, its uploads kept. A purge presents at most this minus one times |
| `LATENCY_WAIT_MS` | 1 s | `framebind-render/src/d3d/mod.rs` | the frame is skipped, `AcquireTimeout`, uploads kept; a wait on the GPU answers `Device(DXGI_ERROR_WAIT_TIMEOUT)` |
| `MAX_FRAME_LATENCY` | 1 | `framebind-render/src/d3d/swapchain.rs` | the next frame waits (at most `LATENCY_WAIT_MS`): the CPU queues no more than one frame ahead |
| `BUFFER_COUNT` | 2 | `framebind-render/src/d3d/flow/mod.rs` | a purge presents at most this minus one times, since the buffer on screen shows the kept scene already |
| `MAX_INPUT_ELEMENTS` | 16 | `framebind-render/src/d3d/layout.rs` | the layout is refused with `Unsupported("d3d layout")` when the backend is made |
| `QUERY_SETS` | 3 | `framebind-render/src/d3d/report.rs` | a result not ready after two frames is skipped, and the last GPU time stays |
| `RING_BYTES`, `FRAMES_IN_FLIGHT` | 4 MiB, 2 | `framebind-render/src/frame/mod.rs` | Metal: two frame slots, each with a buffer of its own that starts at 128 KiB (`FIRST_RING_BYTES`, `metal/render_core.rs`) and grows to at most half of `RING_BYTES`; the one it replaces is wiped. Instances past it are dropped with `RingOverflow`, as on Vulkan |
| `REPORT_EVERY_FRAMES` | 600 | `framebind-render/src/warnings/mod.rs` | a warning is counted and reported later |
| `MAX_STALE_REDRAWS` | 6 × 16 ms | `framebind-host/src/render_thread/mod.rs` | the redraws stop |
| `MAX_LEAVE_MS` | 3,000 ms | `framebind-host/src/surface/mod.rs` | the renderer's waits in `SurfaceSlot::leave_screen` end; what it could not clear waits for the next renderer |
| `RETURN_CHECK_MAX_NS` | 5 s | `framebind-host/src/host/return_check.rs` | the full repaints after a return stop; `return_check=late` |
| `DRAW_AGAIN_FIRST_NS`, `DRAW_AGAIN_SECOND_NS` | 100 ms, 200 ms | `framebind-host/src/host/new_surface.rs` | when the newest picture is drawn again on a new Apple layer, each once; a newer frame restarts the time |
| `MAX_BACKGROUND_PURGE_WAIT_MS` | 1,000 ms | `framebind-apple/src/host.rs` | `background_purge=late`. In Mac Catalyst the purge goes on; on an iPhone the layer is let go, and the renderer's drop clears the rest |
| `MAX_PENDING_PURGES` | 1 | `framebind-host/src/render_thread/mod.rs` | a second purge merges into the pending one, both uploads kept. One handed over or waiting when the thread stops is dropped (the backend's drop wipes) |
| `MAX_PENDING_SURFACE_CALLS` | 1 | `framebind-host/src/render_thread/mod.rs` | a newer surface call replaces the pending one, which never runs; one waiting when the thread stops or a draw fails is dropped too |
| Channel `max_message` | 1 MiB default | `framebind-core/src/plugin/bridge/mod.rs`: `DEFAULT_MAX_MESSAGE`; Kotlin `Plugin.maxMessage` | the call is `TooLarge`; an event is dropped |
| `MAX_PENDING_EVENTS` | 1,024 | `framebind-core/src/plugin/bridge/mod.rs` | the oldest event is dropped and wiped; `PluginEventsDropped` |
| `MAX_HELD_CALLS` | 256 | same | the call is answered `Missing` |
| `MAX_PENDING_CALLS` | 4,096 calls sent and not answered, cancelled or timed out, per bridge, UI and blocking together | same | the call is refused `Busy` and never sent, its payload wiped when sensitive. A native side that never answers keeps the bound full until the app cancels its calls |
| `MAX_QUEUED` | 1,024; the twin of Kotlin's `MAX_QUEUED_CALLS` (a test on each side reads the other's source) | `framebind-host/src/plugin_native/mod.rs` | the call is answered `Busy`, its payload wiped; a cancel, listen or unlisten always queues |
| Rust `MAX_QUEUED_BYTES` | 16 MiB of call payloads waiting for the pump; admitted while no bytes wait or when it fits, a zero-length payload counts 0 (Kotlin's rule); the twin of Kotlin's `MAX_QUEUED_BYTES` | same | the call is answered `Busy`, its payload wiped |
| `MAX_QUEUED`, `MAX_QUEUED_BYTES` (a platform half's queue) | 1,024 calls, 16 MiB of call payloads waiting for one half's `framebind-plugin` threads, by the same admission rule (`plugin_native::admits`) | `framebind-host/src/plugin_native/mod.rs` | the call is answered `Busy`, its payload wiped; so is every queued call when no thread of the pool can start |
| `MAX_QUEUED` (control jobs) | 1,024 cancels waiting for the `framebind-plugin-control` thread | `framebind-host/src/plugin_native/mod.rs` | the cancel job is dropped and counted, but the half still sees `is_cancelled()`; a listen, unlisten or close always queues |
| `MAX_HALF_THREADS` (public) | 8 threads per platform half; a half's `concurrency()` is 1 to it | `framebind-core/src/plugin/half.rs` | the half is refused at the host's start (`plugin_half_refused=concurrency`); its channel answers as one with no half |
| `MAX_PLATFORM_HALVES` (public) | 32 platform halves per app | `framebind-host/src/app_config/mod.rs` | a further half is refused (`plugin_half_refused=too_many`); its channel answers as one with no half |
| `MAX_CLOSE_WAIT_MS` (public) | 2 s the UI thread of a desktop or Mac app waits at its close for the `CloseHold`s of `on_window_close` | `framebind-core/src/window_close/mod.rs` | the window closes; the work that still runs ends with the process |
| `MAX_WINDOW_SIDE_DP` (public) | 4,096 dp a side of the window that an app asks for | `framebind-host/src/app_config/mod.rs` | the side is this |
| `MAX_HALF_CLOSE_WAIT_MS` (public) | 500 ms the UI thread of a desktop or Mac app waits at its close for the platform halves' `close()` | `framebind-host/src/plugin_halves/mod.rs` | the halves' thread is left to end on its own after `plugin_half_close=late`, or `plugin_half_close=refused` when there was no thread |
| `HALF_KEEP_ALIVE_MS` (public) | 30 s; the twin of Kotlin's `IDLE_THREAD_KEEP_ALIVE_MS` | `framebind-host/src/plugin_halves/pool.rs` | the idle thread ends; the next call or job starts a new one |
| `UI_CHANNEL_CAPACITY` (public) | 256 values waiting per `ui_channel` receiver between two deliveries | `framebind-core/src/ui_channel/mod.rs` | `UiSender::send` hands the value back in `UiSendError::Full(value)` |
| `MAX_INBOX_VALUES` | 4,096 values waiting in one app's value inbox, all receivers together | `framebind-core/src/ui_channel/inbox.rs` | `UiSendError::Full(value)`; a `spawn` result is dropped on the pool thread and `done` never runs |
| `SPAWN_THREADS` (public) | 2 pool threads per `App` | `framebind-core/src/ui_channel/mod.rs` | the job waits in the queue |
| `SPAWN_QUEUE_CAPACITY` (public) | 64 `spawn` jobs waiting (running ones not counted) | `framebind-core/src/ui_channel/mod.rs` | `spawn` returns false and drops `work` and `done` on the UI thread |
| `SPAWN_KEEP_ALIVE` (crate-private) | 30 s | `framebind-core/src/ui_channel/pool.rs` | the idle thread ends; the next job starts a new one |
| `MAX_SETTING_KEY_BYTES` (public, `framebind-settings`) | 64 bytes | `crates/framebind-settings/src/names.rs` | a longer key is `BadKey`, a longer settings name `BadName`; in a file, `Corrupt` |
| `MAX_SETTING_TEXT_BYTES` (public, `framebind-settings`) | 4,096 bytes of UTF-8 | `crates/framebind-settings/src/format/mod.rs` | `set_text` refuses with `TooLarge`; in a file, `Corrupt` |
| `MAX_SETTINGS` (public, `framebind-settings`) | 512 settings in one file | `crates/framebind-settings/src/format/mod.rs` | a new key is refused with `Full`; in a file, `Corrupt` |
| `MAX_SETTINGS_FILE_BYTES` (public, `framebind-settings`) | 65,536 bytes | `crates/framebind-settings/src/format/mod.rs` | the change is refused with `Full`; an open answers `Corrupt` for a version 1 file and reads at most one byte past it |
| `MAX_SAVE_RETRIES` (private, `framebind-settings`) | 2 | `crates/framebind-settings/src/settings/saver.rs` | after retries at 100 ms and 500 ms (`RETRY_DELAYS_MS`) the changes stay in memory until the next change or `flush`; `last_error()` says why |
| `MAX_OPEN_TRIES` (private, `framebind-settings`) | 8 | `crates/framebind-settings/src/settings/opened/mod.rs` | the open answers `Io`; it reads again when others replaced the file during the read |
| `MAX_RENAME_TRIES` (private, `framebind-settings`) | 2 | `crates/framebind-settings/src/folder/mod.rs` | the save fails with `Io` and the changes stay in memory; it writes again when another process's open removed the file |
| `MAX_TEMPORARY_NAMES` (private, `framebind-settings`) | 16 | `crates/framebind-settings/src/folder/mod.rs` | the save fails with `Io` |
| `MAX_SWEPT_ENTRIES` (private, `framebind-settings`) | 1,024 | `crates/framebind-settings/src/folder/mod.rs` | old temporary files past it wait for a later open |
| `MAX_JNI_PAYLOAD` | 64 MiB | `crates/framebind-host/src/plugin_native/mod.rs` | the call fails or the event is dropped |
| `MAX_ERROR_MESSAGE_CHARS` | 256 | `crates/framebind-host/src/plugin_native/mod.rs` | the message is cut |
| `MAX_LIVE_UPDATES` | 4 live updates running at once, per app | `plugins/live-update/rust/src/limits.rs` | `start` is `LiveUpdateError::TooManyLiveUpdates` and nothing is sent. A refused, removed or ended one keeps its slot until its handle is ended or dropped, and until a refused end is taken. A Rust half answers a fifth id as a bad message |
| `MAX_TITLE_BYTES`, `MAX_TEXT_BYTES`, `MAX_CHIP_TEXT_BYTES` | 96, 192, 28 (bytes of UTF-8; the title limit also covers the public title and the channel name) | same | `ContentError::TooLong(field)` |
| `MAX_SEGMENTS`, `MAX_POINTS` | 10, 4 (items of a journey's bar) | same | `ContentError::TooManyItems(field)` |
| `MAX_PROGRESS` | 2,147,483,647 (the largest progress maximum: a determinate `max`, or the sum of a journey's segment lengths) | same | `ContentError::OutOfRange(Field::Progress)` |
| `MIN_STALE_AFTER_MS`, `MAX_STALE_AFTER_MS`, `DEFAULT_STALE_AFTER_MS` | 60 s, 1 day, 120 s | same | `ContentError::OutOfRange(Field::StaleAfter)` |
| `MAX_COUNTDOWN_MS` | 1 day | same | `ContentError::OutOfRange(Field::Countdown)`, as for 0 |
| `MIN_UPDATE_INTERVAL_MS` | 1 s | same | the next show waits: the platform half answers this long after each post. On Android this stays under the system's 5 updates a second |
| `MAX_BUSY_RETRIES` | 3 | same | the show is `Refused(Failed)` and an end is owed; a busy end-all is sent again as one end for each live update |
| `FIRST_END_RETRY_MS`, `MAX_END_RETRY_MS` (crate-private) | 1,000 ms, 60,000 ms | same | the wait before an owed end or a failed removal is tried again doubles from the first to the second, until it succeeds, the app ends or the half closes |
| `COUNTDOWN_GRACE_MS` (crate-private) | 60,000 ms | same | a Rust half removes a live update as stale no sooner than this after its countdown |
| `MAX_MESSAGE_BYTES` | 1,024 bytes | same | `PluginError::TooLarge`, in both directions |
| `MAX_CLOSE_REMOVAL_MS` (public) | 250 ms | `plugins/live-update/rust/src/platform/shared.rs` | `close` returns with the removal under way; one that fails is left to the next run's first call |
| `MAX_NOTICE_WAIT_MS` (public, `framebind-notice-center`) | 2,000 ms | `crates/framebind-notice-center/src/notices/mod.rs` | the call has failed; Live Updates removes a show posted later, and the engine makes an end again |
| `MAX_DUE_SHOW_WAIT_MS` (public, `framebind-notice-center`) | 2,500 ms | `crates/framebind-notice-center/src/notices/mod.rs` | a show waiting for a scheduled one fails and hands nothing over |
| `MAX_DELEGATE_WAIT_MS` (private, `framebind-notice-center`) | 500 ms | `crates/framebind-notice-center/src/notices/mod.rs` | the notification is posted with no delegate, so it does not show while the app stays in front; a question whether taps are told is answered no |
| `LINGER_MS` (crate-private, `framebind-notice-center`) | 1,250 ms | `crates/framebind-notice-center/src/background/mod.rs` | an iPhone app's one background task ends this long after the last call; an owed removal holds it longer, until the system takes the time back |
| `REST_MS` (crate-private, `framebind-notice-center`) | 10,000 ms | `crates/framebind-notice-center/src/background/mod.rs` | for this long after the system took the background time back no background task begins, and none is held with less time left; calls run without one |
| `CHECK_MS` (crate-private, `framebind-notice-center`) | 2,000 ms | `crates/framebind-notice-center/src/background/mod.rs` | the time left is checked this often, only while a background task is held |
| `MAX_NOTICE_OWNERS` (public, `framebind-notice-center`) | 4 | `crates/framebind-notice-center/src/owners/mod.rs` | a fifth plugin is refused (`RegisterError::TooManyOwners`), and its half answers as with no system |
| `SECOND_REMOVAL_MS` (public, `framebind-notice-center`) | 1,000 ms | `crates/framebind-notice-center/src/notices/mod.rs` | a removal sooner after the first counts as a first again |
| `ARRIVAL_MS`, `EARLY_MS` (private, `framebind-notice-center`) | 1,000 ms, 100 ms | `crates/framebind-notice-center/src/notices/posts.rs` | a show replacing a schedule removed as it came due waits at most until the first; one due later than the second counts as removed in time |
| `MAX_NOTICE_NAMES` (public, `framebind-notice-center`) | 64 | `crates/framebind-notice-center/src/names/mod.rs` | a constant with more does not compile |
| `MAX_SHIM_WAIT_MS` (private, Live Updates plugin on Apple) | 10,000 ms | `plugins/live-update/apple/src/surface.rs` | the show or end has failed; the engine makes an end again |
| `MAX_WAITING_SHOWS` (private, Live Updates plugin on Apple) | 16 | `plugins/live-update/apple/src/shim/mod.rs` | the show fails and asks nothing of ActivityKit; ends do not count |
| `MAX_NOTIFY_CALL_MS` (public, `framebind-portal`) | 2,000 ms | `crates/framebind-portal/src/notification/mod.rs` | the call has failed: the engine makes a removal again, and until a late post answers, that slot's next show and end fail at once |
| `REMOVAL_HOLD_MS` (private, `framebind-portal`) | 500 ms | `crates/framebind-portal/src/notification/slots/mod.rs` | a removal waits until its post is this old, since the GTK and KDE portals can otherwise lose the notification's name |
| `CLOSE_REMOVAL_HOLD_MS` (private, `framebind-portal`) | 200 ms from the close | same | after the close, a removal is held back no longer than this |
| `SECOND_REMOVAL_MS` (public, `framebind-portal`) | 1,000 ms | same | a removal sooner after the first counts as a first again; with no portal the second has failed |
| `MAX_NAME_BYTES` (private, `framebind-portal`) | 128 bytes | `crates/framebind-portal/src/notification/names/mod.rs` | the app's name in a notification's name is cut |
| `MAX_ACTIVATION_TOKEN_BYTES` (public, `framebind-portal`) | 1,024 bytes, one token for the process | `crates/framebind-portal/src/activation/mod.rs` | a longer, empty or not printable ASCII token is not kept; a newer one replaces one nobody took |
| `MAX_CALL_BYTES` (private, the notifications plugin on Linux) | 8,192 bytes | `plugins/notifications/desktop/src/taps/call.rs` | the call is refused before it is decoded |
| `MAX_QUEUED_CALLS`, `MIN_TAP_INTERVAL_MS` (private, the same) | 1 message, 250 ms | `plugins/notifications/desktop/src/taps/line.rs` | with more waiting the socket is not read, and the bus holds them; of taps that come sooner, only the newest is told, later |
| `MAX_BUS_CALL_MS`, `MAX_STANDING_WAIT_MS` (private, the same) | 2,000 ms, 1,000 ms | `plugins/notifications/desktop/src/taps/mod.rs` | the bus counts as lost; a post that waited the second time has no action, and a look counts as no |
| `MAX_APP_ID_WAIT_MS` (private, the same) | 10,000 ms | same | a program the bus started takes no name until it listens |
| `FIRST_RETURN_WAIT_MS`, `MAX_RETURNS` (private, the same) | 1,000 ms, 6 | same | the wait before a lost bus is looked for doubles; after the last look the thread ends, until the next post or question about abilities |
| `MAX_REMOVAL_WAIT_MS` (private, the notifications plugin on Windows) | 2,000 ms, with a look every `LOOK_INTERVAL_MS` (25 ms) | `plugins/notifications/desktop/src/toast_surface/mod.rs` | the removal has failed and the engine makes it again; after the close it looks once |
| `ARRIVAL_MS`, `EARLY_MS` (private, the same) | 1,000 ms, 100 ms | `plugins/notifications/desktop/src/toast_surface/arrivals/mod.rs` | a post of an id whose scheduled toast just came due or was removed waits until then, so the older text does not cover it; the close makes the post fail |
| `MAX_APP_ID_CHARS` (crate-private, the same) | 128 characters | `plugins/notifications/desktop/src/toast_rules/identity/mod.rs` | the app has no notifications: a post is `Unavailable` and nothing is written |
| `MIN_SCHEDULE_AHEAD_MS` (crate-private, the same) | 1,000 ms | `plugins/notifications/desktop/src/toast_rules/content/mod.rs` | a shorter delay counts as this one, since Windows refuses a time in the past |
| `MAX_LAUNCH_UNITS` (crate-private, the same) | 32 UTF-16 units | `plugins/notifications/desktop/src/toast_rules/launch/mod.rs` | a longer launch text tells the app nothing |
| `MIN_TAP_INTERVAL_MS` (private, the same) | 250 ms | `plugins/notifications/desktop/src/toast_taps/turns/mod.rs` | of taps that come sooner, only the newest is told, when the time is over |
| `MAX_APP_ID_WAIT_MS`, `MAX_SERVE_WAIT_MS` (private, the same) | 10,000 ms, 1,000 ms | `plugins/notifications/desktop/src/toast_taps/mod.rs` | with no app id the app's class is served at the next post or listen; a call that waited the second time goes on and says that no tap is told |
| `MAX_SHELL_ANSWER_MS` (private, Live Updates plugin on Windows) | 1,000 ms | `plugins/live-update/desktop/src/tray/icon.rs` | the taskbar counts as silent and the call as unanswered |
| `REFUSED_WAIT_MS` (private, Live Updates plugin on Windows) | 500 ms | `plugins/live-update/desktop/src/tray_surface/mod.rs` | a show the notification area refused is tried once more, then answered `Busy` |
| `SECOND_REMOVAL_MS` (private) | 1,000 ms | `plugins/live-update/rust/src/platform/shared.rs` | the second removal is made once, this long after one a surface only asked for, unless a newer live update has the slot |
| `MAX_LIVE_UPDATES` (Kotlin twin) | 4 ids in the plugin's set of live updates in play | `plugins/live-update/android/src/main/java/dev/framebind/plugin/liveupdate/LiveContentModel.kt` | a fifth id is answered a bad message and posts nothing; a show at the full set first drops posted ids that Android no longer holds |
| `MAX_TITLE_BYTES`, `MAX_TEXT_BYTES`, `MAX_CHIP_TEXT_BYTES`, `MAX_SEGMENTS`, `MAX_POINTS`, `MAX_MESSAGE_BYTES` (Kotlin twins) | 96, 192, 28, 10, 4, 1,024 | same | the message is answered a bad message and nothing is posted |
| `MAX_PROGRESS`, `MIN_STALE_AFTER_MS`, `MAX_STALE_AFTER_MS`, `DEFAULT_STALE_AFTER_MS`, `MAX_COUNTDOWN_MS`, `MIN_UPDATE_INTERVAL_MS` (Kotlin twins) | 2,147,483,647, 60 s, 1 day, 120 s, 1 day, 1 s | same | as above; `MIN_UPDATE_INTERVAL_MS` delays a show's answer |
| `COUNTDOWN_GRACE_MS` (Kotlin twin) | 60 s | same | not a refusal: a countdown's notification times out at the longer of `stale_after_ms` and the countdown plus this |
| `MAX_QUEUED_COMMANDS` | 4 commands waiting for the gallery's step thread | `framebind-gallery/src/plugins/live_update/stepper/mod.rs` | `try_send` refuses and the command is dropped |
| `MAX_MESSAGE_BYTES` (HTTPS plugin) | 33,619,968 bytes | `plugins/https/rust/src/limits.rs` | `PluginError::TooLarge` and nothing is sent, in both directions; `const` assertions hold a full body with the largest framing under it |
| `MAX_BODY_BYTES` | 32 MiB | `plugins/https/rust/src/limits.rs` | a larger `HttpsConfig::max_body_bytes`, or 0, is `ConfigError::BodyLimit`; it is also the default |
| `DEFAULT_CONNECT_TIMEOUT_MS` | 10 s | `plugins/https/rust/src/limits.rs` | none: a default |
| `MAX_CONNECT_TIMEOUT_MS` | 30 s | `plugins/https/rust/src/limits.rs` | a larger `connect_timeout_ms`, or 0, is `ConfigError::ConnectTimeout` |
| `DEFAULT_DEADLINE_MS` | 30 s | `plugins/https/rust/src/limits.rs` | none: a default |
| `MAX_DEADLINE_MS` | 300 s | `plugins/https/rust/src/limits.rs` | a larger `deadline_ms`, or 0, is `ConfigError::Deadline`; a request's own deadline outside 1 ms to it is refused before encoding (`RequestError::Limits`) |
| `MAX_ALLOWED_HOSTS` | 16 entries | `plugins/https/rust/src/limits.rs` | `ConfigError::TooManyHosts` |
| `MAX_URL_BYTES` | 8,192 bytes | `plugins/https/rust/src/limits.rs` | the request is refused before encoding (`RequestError::Url`) |
| `MAX_HEADERS` | 64 headers | `plugins/https/rust/src/limits.rs` | the request is refused before encoding (`RequestError::Header`) |
| `MAX_HEADER_BYTES` | 32,768 bytes | `plugins/https/rust/src/limits.rs` | names and values together: the request is refused before encoding (`RequestError::Header`) |
| `MAX_KEPT_HEADERS` | 8 headers | `plugins/https/rust/src/limits.rs` | the request is refused before encoding (`RequestError::KeptHeader`) |
| `MAX_KEPT_VALUE_BYTES` | 1,024 bytes | `plugins/https/rust/src/limits.rs` | a longer value, or one with a byte outside printable ASCII and tab, is code 4 (`HttpsError::Io`); the decoder also refuses such a reply, whole and wiped (`HttpsError::Malformed`) |
| `MAX_HOST_BYTES` (crate-private) | 253 bytes | `plugins/https/rust/src/limits.rs` | an allowed host is `ConfigError::BadHost`; a request is refused before encoding (`RequestError::Host`) |
| `MAX_LABEL_BYTES` (crate-private) | 63 bytes | `plugins/https/rust/src/limits.rs` | as `MAX_HOST_BYTES` |
| `MAX_PORT_DIGITS` (private) | 5 digits | `plugins/https/rust/src/config/host.rs` | as `MAX_HOST_BYTES` |
| `MAX_KEPT_NAME_BYTES` | 64 bytes | `plugins/https/rust/src/limits.rs` | the request is refused before encoding (`RequestError::KeptHeader`) |
| `MAX_MESSAGE_BYTES`, `MAX_BODY_BYTES`, `MAX_CONNECT_TIMEOUT_MS`, `MAX_DEADLINE_MS`, `MAX_ALLOWED_HOSTS`, `MAX_URL_BYTES`, `MAX_HEADERS`, `MAX_HEADER_BYTES`, `MAX_KEPT_HEADERS`, `MAX_KEPT_VALUE_BYTES` (HTTPS plugin, Kotlin twins) | 33,619,968, 32 MiB, 30 s, 300 s, 16, 8,192, 64, 32,768, 8, 1,024 | `plugins/https/android/src/main/java/dev/framebind/plugin/https/HttpsPlugin.kt` | the Kotlin half checks each request again: code 6 before any connection, code 4 for a bad kept value (never sent), `IllegalArgumentException` for too many allowed hosts at construction |
| `DEFAULT_CONCURRENCY`, `MAX_CONCURRENCY` (HTTPS plugin, the Kotlin half) | 2 calls at a time, 8 calls at a time | same | a value outside 1 to `MAX_CONCURRENCY` throws `IllegalArgumentException` at construction. Further calls queue (`MAX_QUEUED_CALLS`); a stalled DNS lookup holds its thread, even after a cancel. One call can hold about 4 times the body cap, with no budget shared across calls: size both to the Java heap |
| `MAX_KEPT_NAME_BYTES` (HTTPS plugin, Kotlin twin) | 64 bytes | `plugins/https/android/src/main/java/dev/framebind/plugin/https/RequestCheck.kt` | code 6 before any connection |
| `DEFAULT_CONCURRENCY`, `MAX_CONCURRENCY` (HTTPS plugin, the Rust halves) | 2, 8 | `plugins/https/rust/src/platform/running.rs` | `HttpsHalf::new` refuses a concurrency outside 1 to `MAX_CONCURRENCY` (`ConfigError::Concurrency`); on Linux one more idle libcurl handle is cleaned up |
| `PIECE_BYTES`, `MAX_PIECES` (private; HTTPS plugin, the Rust halves) | 64 KiB, 512 pieces | `plugins/https/rust/src/platform/pieces.rs` | a full piece is followed by a new one; the body cap refuses a body (code 5) before `MAX_PIECES` is passed. Every piece is wiped and freed |
| `MAX_RESPONSE_HEADER_BYTES` (HTTPS plugin, desktop half) | 300 KiB (307,200 bytes) | `plugins/https/desktop/src/engine/exchange.rs` | the transfer stops with code 4 (`HttpsError::Io`). All header lines of a call count together, except a proxy's below libcurl 7.64.0; on Windows the cap is for each response |
| `MIN_VERSION` (HTTPS plugin, Linux half) | 472,576, libcurl's number for 7.54.0 | `plugins/https/desktop/src/curl_rules/load.rs` | an older library is not used: every call is `PluginError::Missing` |
| `BUFFER_BYTES` (HTTPS plugin, Windows half) | 64 KiB | `plugins/https/desktop/src/winhttp_rules/steps.rs` | a longer body goes in several pieces; one buffer a request, plus those of ended calls WinHTTP still holds |
| `MAX_SPARE_SESSIONS` (HTTPS plugin, Windows half) | 8, `MAX_CONCURRENCY` | `plugins/https/desktop/src/winhttp_rules/write_sessions.rs` | one more session is closed, not kept; only a call with a whole response keeps one |
| `ADDRESSES_IN_THE_CONNECT_BOUND` (HTTPS plugin, Windows half) | 2 | `plugins/https/desktop/src/winhttp_rules/settings.rs` | each address gets the connect bound divided by this, so a second is tried; the half's own bound holds the whole connect |
| `MAX_MESSAGE_BYTES` (connectivity plugin) | 64 bytes | `plugins/connectivity/rust/src/lib.rs` | a message is `PluginError::TooLarge` and not sent; an event is dropped |
| `MAX_FIRST_PATH_WAIT_MS` (crate-private, connectivity plugin on Apple) | 2,000 ms | `plugins/connectivity/apple/src/source.rs` | a `state` call while the app does not listen ends its monitor and answers `PluginError::Missing` |
| `MAX_STATUS_CALL_MS` (private, connectivity plugin on Linux) | 2,000 ms | `plugins/connectivity/desktop/src/portal/mod.rs` | a `state` read is `PluginError::Missing`; in a watch the state is "not known" until the answer comes |
| `MAX_CONNECTION_END_MS` (private, the plugin halves on Linux) | 500 ms | `crates/framebind-portal/src/connection.rs` | the thread goes on, and what is left of the closed connection stays until the process ends |
| `MAX_APP_ID_BYTES` (public, `framebind-portal`), `MAX_REGISTER_MS` (private) | 247 bytes, 1,000 ms | `crates/framebind-portal/src/identity/mod.rs` | `set_app_id` refuses a longer id; a portal that did not answer the registration is called without it |
| `MAX_MESSAGE_BYTES` (notifications plugin) | 1,024 bytes | `plugins/notifications/rust/src/limits.rs` | `PluginError::TooLarge`, in both directions |
| `MAX_NOTIFICATIONS` | 24 ids, for shown and scheduled notifications together | `plugins/notifications/rust/src/limits.rs` | another id does not compile in a `const` and is `None` from `NotificationId::try_new`; a tap with one is dropped |
| `MAX_TITLE_BYTES`, `MAX_TEXT_BYTES`, `MAX_CHANNEL_ID_BYTES` (notifications plugin) | 96, 192, 32 (bytes of UTF-8; the title limit also covers the public title and the channel name) | `plugins/notifications/rust/src/limits.rs` | `ContentError::TooLong(field)`, and nothing is sent |
| `MAX_CHANNELS` (notifications plugin) | 8 channels in one run of an app, the default one always counted | `plugins/notifications/rust/src/limits.rs` | `TooManyChannels`, and nothing is sent |
| `MIN_SHOW_INTERVAL_MS` | 1,250 ms | `plugins/notifications/rust/src/limits.rs` | the next show waits: the half answers this long after each post |
| `MAX_WAITING_SHOWS` | 8 shows | `plugins/notifications/rust/src/limits.rs` | one more is `Busy`; a newer show of a waiting id replaces it and the old text is wiped |
| `MAX_SCHEDULE_AHEAD_MS` | 30 days | `plugins/notifications/rust/src/limits.rs` | a longer delay, or 0, is `DelayOutOfRange`, and nothing is sent |
| `FIRST_CLEAR_RETRY_MS`, `MAX_CLEAR_RETRY_MS` (crate-private) | 1,000 ms, 60,000 ms | `plugins/notifications/rust/src/limits.rs` | the wait before a refused `clear` or a failed removal is tried again doubles from the first to the second, until it succeeds or the app ends |
| `SECOND_REMOVAL_MS` (crate-private, notifications plugin) | 1,000 ms | `plugins/notifications/rust/src/limits.rs` | a removal the system only took as a request, or of an id this run posted, is made once more after this, unless the id was shown again; a schedule of the id waits |
| `MAX_SURFACE_CALL_MS` (public) | 5,000 ms | `plugins/notifications/rust/src/limits.rs` | the engine gives up on the `NoticeSurface` method: the call has failed, a removal stays owed, and a late post is removed if a removal came for its id |
| `MAX_HUNG_CALLS`, `MAX_HUNG_BEFORE_POSTS_STOP` (crate-private) | 4, 2 methods of a surface that hang at once | `plugins/notifications/rust/src/limits.rs` | at the second only removals are tried, at the first nothing: calls fail and removals stay owed |
| `HUNG_REMOVAL_HOLD_MS` (crate-private) | 60,000 ms | `plugins/notifications/rust/src/limits.rs` | while an abandoned removal hangs, shows and schedules fail for this long, since it could take a newer one away |
| `MAX_CLOSE_REMOVAL_MS` (public, notifications plugin) | 250 ms | `plugins/notifications/rust/src/limits.rs` | `close` returns with an owed removal still under way |
| `FIRST_RETRY_MS`, `MAX_RETRY_MS`, `MAX_REMOVAL_THREADS` (`:host`) | 1,000 ms, 60,000 ms, 4 threads | `android/host/src/main/java/dev/framebind/host/plugin/RemovalRetry.kt` | the wait before an owed removal is made again doubles from the first to the second; with that many hung tries of one plugin none starts |
| `MAX_TURN_WAIT_MS` (`:host`) | 2,000 ms | `android/host/src/main/java/dev/framebind/host/plugin/NotificationRemovals.kt` | a call that finds another thread at work on its id has failed; a removal stays owed |
| `MIN_GAP_MS`, `MAX_WAITING_POSTS` (`:host`) | 250 ms, 64 posts | `android/host/src/main/java/dev/framebind/host/plugin/PostGate.kt` | the next post waits for `framebind-notification-post`; one post too many has failed |
| `MAX_ON_ANDROID_11`, `MAX_FROM_ANDROID_12` (`:host`) | 25, 50 | `android/host/src/main/java/dev/framebind/host/plugin/TaggedNotifications.kt` | a new notification past Android's own limit is answered as failed, since Android would drop it silently |
| `MAX_OWNERS` (internal, Live Updates plugin's Kotlin half) | 16 ids | `plugins/live-update/android/src/main/java/dev/framebind/plugin/liveupdate/LiveRemovals.kt` | the oldest id's owner is forgotten, and an ended activity can then take it away |
| `MAX_MESSAGE_BYTES` (secure store plugin) | 16,512 bytes | `plugins/secure-store/rust/src/limits.rs` | `PluginError::TooLarge`, in both directions; the largest valid message fits |
| `MAX_NAME_BYTES`, `MAX_SECRET_BYTES` (secure store plugin) | 64, 16,384 bytes | `plugins/secure-store/rust/src/limits.rs` | `SecureStoreError::BadName` or `TooLarge`, and nothing is sent; the platform half checks again, and a reply with a larger secret is refused whole and wiped (`Unavailable`) |
| `MAX_SECRETS` (secure store plugin) | 256 names of one app | `plugins/secure-store/rust/src/limits.rs` | a put of a new name is `Full`; a known name is replaced |
| `CALL_DEADLINE_MS` (secure store plugin) | 10,000 ms | `plugins/secure-store/rust/src/limits.rs` | the call is `TimedOut` and may still have done its work; `unlock` has no deadline |
| `MAX_WORK_THREADS`, `MAX_UNLOCK_THREADS` (public, the secure store plugin's `platform`) | 1, 1 | `plugins/secure-store/rust/src/limits.rs` | another call is code 15 (`Busy`) at once |
| `MAX_BLOB_BYTES` (internal, secure store plugin's Kotlin half) | 16,414 bytes, the largest secret with its 30 bytes around it | `plugins/secure-store/android/src/main/java/dev/framebind/plugin/securestore/BlobCodec.kt` | a larger stored file is code 6 (`Corrupt`), read at most one byte past the bound |
| `MAX_SERVICE_CALL_MS` (private, secure store plugin on Linux) | 5,000 ms | `plugins/secure-store/desktop/src/service/mod.rs` | the call ends as code 16 (`TimedOut`); a put may have stored |
| `MAX_CREATE_PROMPT_MS` (private, secure store plugin on Linux) | 2,000 ms | same | the service's prompt is dismissed, and the put or delete is code 12 (`Locked`) |
| `MAX_STORE_CALL_MS` (private, secure store plugin on Linux) | 15,000 ms | same | the question ends as code 16 (`TimedOut`) and its connection is given up; `unlock` has no such bound |
| `MAX_TRIES` (private, secure store plugin on Linux) | 2 | same | a second loss of the connection or service is code 7 (`Unavailable`) |
| `MAX_ANSWER_BYTES` (private, secure store plugin on Linux) | 1 MiB | `plugins/secure-store/desktop/src/service/line.rs` | the answer is not read: code 6 (`Corrupt`) about an item, else code 7 |
| `MAX_COLLECTIONS` (private, secure store plugin on Linux) | 256 collections | `plugins/secure-store/desktop/src/service/items.rs` | code 7 (`Unavailable`) |
| `MAX_PUT_ROUNDS` (private, secure store plugin on Linux) | 3 | same | a put whose item another program keeps deleting is code 7 |
| `MAX_SEARCH_MATCHES` (crate-private, secure store plugin on Linux) | 1,024 items, four for each name | `plugins/secure-store/desktop/src/service_rules/mod.rs` | code 6 (`Corrupt`), and nothing is deleted |
| `MAX_NOTED_ITEMS` (private, secure store plugin on Linux) | 1,024 items | `plugins/secure-store/desktop/src/service/link.rs` | the oldest item with an open prompt or no secret is forgotten: a late "yes" can then reach what a put wrote over it |
| `MAX_BLOB_FILE_BYTES` (crate-private, secure store plugin on Windows) | 32,768 bytes | `plugins/secure-store/desktop/src/blob/mod.rs` | a larger file is not read: code 6 (`Corrupt`); a put that would make one is code 7 (`Unavailable`) |
| `MAX_WRITES` (private, secure store plugin on Windows) | 2 | `plugins/secure-store/desktop/src/blob_files/mod.rs` | a put whose folder was gone again is code 8 (`Io`), and the old secret is there |
| `MAX_TEMPORARY_NAMES` (private, secure store plugin on Windows) | 16 names | same | the put is code 8 (`Io`) |
| `MAX_HELD_WAITS`, `HELD_WAIT_MS` (private, secure store plugin on Windows) | 40, 50 ms | same | a file that another program holds longer makes the call code 8 (`Io`); nothing is changed |
| `MAX_SWEPT_ENTRIES` (private, secure store plugin on Windows) | 1,024 entries | same | old temporary files past it wait for a later run |
| `MAX_MESSAGE_BYTES` (file picker plugin) | 33,619,968 bytes | `plugins/file-picker/rust/src/limits.rs` | a reply is `PluginError::TooLarge`, which a pick answers as `PickError::TooLarge`; a file at the cap fits with its framing |
| `MAX_PICKED_FILE_BYTES` | 32 MiB | `plugins/file-picker/rust/src/limits.rs` | code 1 (`PickError::TooLarge`); the decoder also refuses such a reply, whole and wiped |
| `MAX_TYPES` (file picker plugin) | 8 types | `plugins/file-picker/rust/src/limits.rs` | `PickOptions::with_types` refuses with `PickError::BadType` before anything is sent; the platform half answers code 3 |
| `MAX_TYPE_BYTES` (file picker plugin) | 127 bytes | `plugins/file-picker/rust/src/limits.rs` | `PickOptions::with_types` refuses with `PickError::BadType`; a reply with a longer type is refused whole and wiped (`PickError::Unreadable`) |
| `MAX_FILE_NAME_BYTES` (file picker plugin) | 1,024 bytes | `plugins/file-picker/rust/src/limits.rs` | the platform half cuts a longer name at a character boundary; a reply with one is refused whole and wiped (`PickError::Unreadable`) |
| `READER_KEEP_ALIVE_MS` (file picker plugin, Kotlin only) | 10 s | `plugins/file-picker/android/src/main/java/dev/framebind/plugin/filepicker/FilePickerPlugin.kt` | the idle `framebind-file-picker` thread ends; the next read makes a new one |
| `MAX_QUEUED_READS` (file picker plugin, Kotlin only) | 1 read waiting for `framebind-file-picker` (one pick at a time) | `plugins/file-picker/android/src/main/java/dev/framebind/plugin/filepicker/FilePickerPlugin.kt` | the pick answers code 2 (`PickError::Unreadable`) |
| `CONCURRENCY` (file picker plugin's engine, private) | 2 calls | `plugins/file-picker/rust/src/platform/engine.rs` | a second pick is answered code 4 at once; a third waits for a thread |
| `READ_CHUNK_BYTES` (public, file picker plugin's `platform`) | 64 KiB | `plugins/file-picker/rust/src/platform/read.rs` | a longer file is read in steps; a cancel is seen between them |
| `MAX_CLOSING_WAIT_MS` (crate-private, file picker plugin on Apple) | 2,000 ms | `plugins/file-picker/apple/src/presenter.rs` | a pick that waited this long for an earlier picker or motion to leave the screen answers `ErrorCode::Unreadable` |
| `MAX_DIALOG_CALL_MS` (private, file picker plugin on Linux) | 2,000 ms | `plugins/file-picker/desktop/src/portal/mod.rs` | code 2 (unreadable); a `Close` with no answer is given up. The wait for the user has no bound. A URI over 12,295 bytes (`MAX_URI_BYTES`, `picked_path/mod.rs`) is code 2 |
| `MAX_OPEN_CALL_MS` (private, file picker plugin on Linux) | 25,000 ms | `plugins/file-picker/desktop/src/portal/mod.rs` | code 2 (unreadable), and the dialog is closed |
| `MAX_GLOBS_BYTES` (private, file picker plugin on Linux) | 1 MiB | `plugins/file-picker/desktop/src/portal/file.rs` | the rest of `globs2` is not read; a type only it names is `application/octet-stream` |
| `MAX_PATH_UNITS` (crate-private, file picker plugin on Windows) | 32,767 UTF-16 units with the prefix and the NUL | `plugins/file-picker/desktop/src/wide_path/mod.rs` | the path is code 2 (unreadable) |
| `MAX_CLASS_KEYS` (crate-private, file picker plugin on Windows) | 65,536 registry keys | `plugins/file-picker/desktop/src/filter/mod.rs` | the dialog offers every file |
| `MAX_FILTER_EXTENSIONS` (crate-private, file picker plugin on Windows) | 1,024 extensions | `plugins/file-picker/desktop/src/filter/mod.rs` | the dialog offers every file |
| `MAX_KEY_UNITS` (crate-private, file picker plugin on Windows) | 255 UTF-16 units, Windows' own limit for a key's name | `plugins/file-picker/desktop/src/filter/mod.rs` | a longer extension has no type and is in no filter |
| `CONCURRENCY` (demo plugin's engine, private) | 4 calls | `plugins/demo/rust/src/platform/engine.rs` | a fifth call waits for a thread |
| `TICK_INTERVAL_MS` (demo plugin) | 1,000 ms | `plugins/demo/rust/src/platform/mod.rs` | one tick event; the wait ends at once with its listener |
| `MAX_SETTINGS_WAIT_MS` (private, demo plugin on Apple) | 2,000 ms | `plugins/demo/apple/src/info/mod.rs` | the read is `PluginError::Missing` |
| `MAX_KERNEL_TEXT_BYTES` (private, demo plugin on Apple) | 1,024 bytes | `plugins/demo/apple/src/info/mod.rs` | the text reads as none: the model is then read as `hw.model`, else empty |
| `MAX_FILE_BYTES` (private, demo plugin on Linux) | 64 KiB | `plugins/demo/desktop/src/linux/mod.rs` | the rest of the file and the cut line are not read |
| `MAX_REGISTRY_TEXT_UNITS` (private, demo plugin on Windows) | 512 UTF-16 units with the NUL | `plugins/demo/desktop/src/registry/mod.rs` | the value counts as not there and is empty |
| `DEFAULT_INTERVAL_MS`, `MAX_INTERVAL_MS` (accessibility interval) | 100 ms, 1 s | `framebind-host/src/accessibility_pacing/mod.rs` | a routine change is held to the deadline |
| A11y `MAX_PENDING` | 64 batches | same | the oldest events are dropped |
| `MAX_QUEUED_ACTIONS` (Apple accessibility) | 32 element actions | `framebind-apple/src/accessibility/shared.rs` | the newest action is refused (`Shared::queue` answers false) and counted; the background, a lock and a deactivation empty the queue |
| `MAX_DEADLINE_DELAY_MS` | 60 s | `HostActivity.kt` | the host wakes and asks again |
| `REPORT_TIMEOUT_MS` | 500 ms | `HostActivity.kt` | the window shows without its frame |
| `JOIN_TIMEOUT_MS` (plugin shutdown) | 2 s, one budget over the pump, every `plugin-bg` pool and `plugin-control` | `PluginBridge.kt` | the running `onCall`, hook or block is left running; scheduled blocks not yet due are dropped |
| `IDLE_THREAD_KEEP_ALIVE_MS` | 30 s | `PluginExecutors.kt` | idle `plugin-bg` threads of a pool above `concurrency` 1 and the idle `plugin-control` thread end |
| `MAX_QUEUED_CALLS` | 1,024 calls waiting per `plugin-bg` pool, besides the `concurrency` running, and 1,024 calls per main-thread plugin posted to the main thread and not started (`QueuedCalls`); the twin of `MAX_QUEUED` | `PluginExecutors.kt` | the call is answered `REPLY_BUSY` (Rust `Busy`), its payload wiped when sensitive; `onCall` never runs |
| `MAX_QUEUED_BYTES` | 16 MiB of payload waiting per plugin, background or main-thread, beside `MAX_QUEUED_CALLS`; a call is admitted while no bytes wait (a lone call up to `maxMessage` always) or when it fits; a zero-length payload counts 0; the twin of Rust's `MAX_QUEUED_BYTES` | `PluginExecutors.kt` | as `MAX_QUEUED_CALLS` |
| `MAX_SCHEDULED_BLOCKS` | 1,024 `PluginHost.schedule` blocks waiting per plugin (scheduled, not started, not cancelled) | `ScheduledBlocks.kt` | `schedule` throws `RejectedExecutionException` to the plugin; nothing waiting is dropped |
| `MAX_PENDING_REQUESTS` | 36,864 permission requests and activity results pending at once, all plugins together: one per request code, `FIRST_REQUEST_CODE` (0x7000) to 0xffff | `PluginBridge.kt` | answered at once, without the platform: `requestPermission` false, `requestPermissionState` `DENIED`, `startForResult` `RESULT_CANCELED`. A code whose result never arrives stays used until shutdown |
| `MIN_BUFFER_BYTES` (`ReplyArray`, Kotlin only; the HTTPS and file picker plugins' replies) | 16 KiB | `ReplyArray.kt` | none: a floor for the first array. A longer body doubles it up to the prefix plus the cap, each outgrown or trimmed array zero-filled; a byte past the cap ends the read (`End.TOO_LARGE`) |
| `MAX_REPLY_BYTES` (`ReplyArray`, Kotlin only) | 2,147,483,639 bytes | `ReplyArray.kt` | refused at construction (`IllegalArgumentException`), before any array is made |
| `READER_KEEP_ALIVE_MS` | 10 s | `Clipboard.kt` | the idle `clip-reader` thread ends; the next content-URI paste makes a new one |
| `MAX_QUEUED_READS` | 1 read waiting for `clip-reader` (with `reading`, one read at a time) | `Clipboard.kt` | the paste is refused |
| `MAX_PASTE_UNITS` | 512 Ki UTF-16 units of one paste, every item's text and the newlines that join them; the twin of Rust's `MAX_TEXT_UNITS` (a test on each side reads the other's source) | `Clipboard.kt` | reading stops and the paste is refused (`Paste.Refused`), with a haptic and a sound (`PlatformActions.refuse`), as for a refused copy |
| `READ_TIMEOUT_S` | 2 s the UI thread waits for `clip-reader`'s read of a clip's content URIs | `Clipboard.kt` | the read is cut off, its descriptor closed, and the paste refused |
| `SENSITIVE_CLEAR_MS` | 60 s; the twin of Rust's `SENSITIVE_CLIP_MS` (a test on each side reads the other's source) | `Clipboard.kt` | the posted clear runs only while the clipboard still holds that clip, but blind when it cannot be read; `clearExpired`, on resume and focus, catches up and never clears blind. A later plain copy in the app ends the wait |
| `CLEAR_ALARM_REQUEST_CODE` | 1 pending alarm for the clipboard clear: one request code, so a later sensitive copy replaces the earlier alarm; inexact, due 60 s after the copy and run within 75% of that delay after it while the phone is awake, at the next wake when it is asleep, later in Doze | `ClipClearReceiver.kt` | covers an app that was frozen or ended: a later sensitive copy replaces the alarm, and a clear that ran cancels it; it can run late, more so in Doze. Without an alarm manager none is set |
| `MAX_QUEUED_LISTEN_HOOKS` (the `plugin-control` queue) | 2 listens and unlistens per background plugin, one Unlisten then one Listen | `ListenClaim.kt` | a Listen not started when its Unlisten arrives is dropped with it, so pairs stay balanced; no hook is refused while open. Queued cancels are bounded by `MAX_PENDING_CALLS`, blocks by `MAX_SCHEDULED_BLOCKS` |
| Touch target `MIN_TOUCH_DP` | 48 dp | `framebind-widgets/src/button.rs` | contract rule |
| `CargoRun.TIMEOUT` | 30 min per `cargo metadata` run | `android/build-logic/.../CargoRun.java` | cargo and the processes it started are killed and the check fails, saying so when cargo waited for its lock |
| `CargoRun.MAX_OUTPUT_BYTES` | 16 MiB of `cargo metadata` output, read into memory while cargo runs | same | cargo and its children are killed at once and the check fails |
| `BoundedProcess.MAX_ERROR_BYTES` | 64 KiB of error output kept, the first part (`CargoRun.LIMITS` passes it to each `cargo metadata` run) | `BoundedProcess.java` | the rest is read and dropped while cargo runs on; a failed run then reports that its error output was too long |
| `CargoRun.MAX_ERROR_LINE` | 300 UTF-16 units of the error line a failure quotes, cut on a code-point boundary before escaping | `CargoRun.java` | the line is cut, as for `llvm-nm` and `llvm-readelf` |
| `CheckNativeLibraryTask.TOOL_TIMEOUT`, `CargoRun.MAX_OUTPUT_BYTES`, `BoundedProcess.MAX_ERROR_BYTES` | 300 s, 16 MiB, 64 KiB | `CheckNativeLibraryTask.java` (also used by `CheckPackagedLibrariesTask`), `CargoRun.java`, `BoundedProcess.java` | for each `llvm-nm` or `llvm-readelf` run: past the time or output the tool and its children are killed and the check fails; further error output is dropped |
| `BoundedProcess.READ_BUFFER_BYTES` | 8 KiB per read step | `android/build-logic/.../BoundedProcess.java` | at most this much is read past a tool's output cap before the tool is killed |
| `NetworkConfigRules.MIN_TARGET_SDK` | 28 | `android/build-logic/.../NetworkConfigRules.java` | `checkNetworkConfig<Variant>` fails a variant with a lower target (key `uses-sdk.android:targetSdkVersion`): below 28 Android allows clear text unless a network security config forbids it |
| `PID_ATTEMPTS`, `PID_PAUSE` | 20, 250 ms | `framebind-cli/src/run/mod.rs` | `framebind run` stops looking for the app's process and exits 1 |
| `MAX_READ_BYTES` | 1 MiB | `framebind-cli/src/system/mod.rs` | `System::read` refuses the file (exit 2, the option named, not the file); `System::read_at` refuses a longer part |
| `MAX_CAPTURE_BYTES` | 1 MiB | same | `System::run` drops the rest of a tool's output; a `security cms -D` output this long is refused as a bad profile |
| `MAX_LINE_BYTES` | 64 KiB | same | `System::run_lines` drops the rest of the line |
| `MAX_CHECK_RUN_MS` | 20,000 ms | same | `System::run_lines_within` stops the desktop check run and answers `TimedOut`; the `--check` fails (exit 1). A plain run has no limit |
| `MAX_WAITING_LINES` | 16 lines of at most `MAX_LINE_BYTES` | `framebind-cli/src/system/deadline.rs` | the reading thread waits until a line is taken; the deadline ends it |
| `MAX_DRAIN_MS` | 500 ms | same | when an ended tool left a process holding its output open, later lines are not handed over; the tool's own status counts |
| `MAX_PIECE_BYTES`, `MAX_NAME_BYTES` | 64 KiB, 255 bytes | `framebind-cli/src/binary/mod.rs` | a larger read is refused; a longer name, or one not printable ASCII, is refused as malformed |
| `MAX_PROGRAM_HEADERS`, `MAX_DYNAMIC_ENTRIES`, `MAX_INTERPRETER_BYTES` | 256, 4,096, 4,096 bytes | `framebind-cli/src/binary/elf.rs` | the ELF file is refused, naming the table |
| `MAX_SECTIONS`, `MAX_IMPORTED_DLLS`, `MAX_RESOURCE_TYPES`, `MAX_DEBUG_ENTRIES`, `MAX_FILE_ALIGNMENT_BYTES` | 96, 256, 1,024, 64, 64 KiB | `framebind-cli/src/binary/pe.rs` | the PE file is refused |
| `MAX_WINDOW_TITLE_BYTES`, `MAX_APP_ID_BYTES` | 50 bytes, 247 bytes | `framebind-cli/src/pins/mod.rs` | a longer `desktop.title`, `desktop.id` or `apple.name` is refused (exit 2, no value printed), and a longer `--name` or `--id` of `create` (exit 64); the twins are in `framebind-host` |
| `MAX_ICON_BYTES`, `MAX_ICON_IMAGES`, `MAX_BITMAP_SIDE_PX`, `MAX_EXE_NAME_BYTES`, `MAX_VERSION_BYTES` | 1 MiB, 64, 256 px, 64 bytes, 64 bytes | `framebind-cli/src/desktop/resources.rs` | no Windows resource file is written; the refusal names the icon, the exe's name or the version, never its value |
| `TEAM_ID_CHARS` | 10 characters | `framebind-cli/src/project/apple.rs` | an `apple.team` not of 10 capital letters and digits is refused (exit 2), and so is a provisioning profile whose application identifier starts otherwise (no value quoted) |
| `MAX_PROFILE_TEAMS` | 8 entries | `framebind-cli/src/apple/profile.rs` | a team past the first 8 of a profile's `TeamIdentifier` is not seen, and the build stops (exit 2) |
| `MAX_FRAMEWORKS`, `MAX_NAME_CHARS` | 64, 64 characters | `framebind-cli/src/apple/frameworks.rs` | the Apple build stops (exit 1, the crate's `Cargo.toml` named, no value); so does a name with anything but ASCII letters and digits |
| `MAX_PROGRAM_NAME_BYTES` | 64 bytes | `framebind-cli/src/desktop/route.rs` | the desktop build stops (exit 2, the name not quoted); so does a name with anything but ASCII letters, digits, `_`, `-` and `.` |
| `MAX_PLACE_TRIES` | 100 | `framebind-cli/src/desktop/route.rs` | the desktop build stops (exit 1): other builds kept taking its folder's place |
| `MAX_BUSY_TRIES` | 20 | same | the build stops (exit 1): Windows still refuses to rename the folder after tries 100 ms apart |
| `MAX_WORK_FOLDER_TRIES` | 100 | `framebind-cli/src/system/real.rs` | the build stops (exit 1) and deletes none of the hidden folders that stopped runs left |
| `MAX_VERSION_FILES`, `MAX_VERSIONS` | 256, 1,024 | `framebind-cli/src/binary/elf_versions.rs` | the ELF file is refused, naming the table |
| `MAX_COUNT_DIGITS` | 18 digits | `framebind-cli/src/desktop/launch.rs` | the check run fails as malformed |
| `MAX_DEVICE_CHARS` | 128 characters | `framebind-cli/src/apple/launch/device.rs` | `framebind run ios` refuses the `--device` (exit 64, nothing quoted), as it does one that starts with `-` or holds a control character, so `devicectl` never reads it as an option |

Limits in the Swift files of the Live Updates plugin (`plugins/live-update/apple/swift/`), which `scripts/check-doc-facts.sh` does not read:

- `LiveEnding.limit`, 5 s (`LiveEnding.swift`): the end fails, and the engine makes it again.
- `LiveActivities.maxOpenEndCalls`, 8, and before iOS 18 at most the cores minus two, at least 1 (`LiveActivities.swift`): a further activity is asked to end when a call returns.
- `LiveActivities.maxOpenLists` and `maxOpenLooks`, 4 and 8 (`LiveActivities.swift`): the read is tried again every 100 ms, until the end is out of time.
- `LiveActivities.restSeconds`, 10 s (`LiveActivities.swift`): the twin of `REST_MS`.
- `LiveActivities.emptyListProof`, 1 s (`LiveActivities.swift`): an empty list is believed from then on.
- `FramebindLiveUpdateAttributesV1.maxEncodedBytes`, 4,096 bytes (`LiveAttributes.swift`): the show fails, and nothing is posted.

Bounds with no constant of their own, which `scripts/check-doc-facts.sh` does not read:

- **The element map (Apple accessibility)**, `framebind-apple/src/accessibility/shared.rs`: one element per node UIKit asked for, so at most the tree's node count. An element leaves with its node, and all leave in `drop_tree` (the move to the background, a lock, a deactivation, the glue's drop). `element_for` does not hand out a hidden node's element.

### Public enums

The public enums of `framebind-core`, `framebind-layout`, `framebind-render`, `framebind-text` and `framebind-widgets` (files under `crates/<crate>/src/`). Each has one of three classes:

- **host-facing**: exhaustive, so a new variant fails to compile in each host until it is handled.
- **error** and **other**: `#[non_exhaustive]`, so a new variant does not break an app. `IconProblem` says why an icon was not drawn and is no error type.

| Enum | Crate | File | `#[non_exhaustive]` | Class |
| --- | --- | --- | --- | --- |
| `EnabledValue` | `framebind-core` | `activation/mod.rs` | yes | other |
| `Easing` | `framebind-core` | `animation/mod.rs` | yes | other |
| `Urgency` | `framebind-core` | `announce/mod.rs` | yes | other |
| `AutofillHint` | `framebind-core` | `autofill/mod.rs` | no | host-facing |
| `Density` | `framebind-core` | `density.rs` | yes | other |
| `Cursor` | `framebind-core` | `cursor.rs` | yes | other |
| `FlingCurve` | `framebind-core` | `fling/mod.rs` | yes | other |
| `FlingAxis` | `framebind-core` | `fling/host.rs` | no | host-facing |
| `FlingState` | `framebind-core` | `fling/host.rs` | yes | other |
| `ActionError` | `framebind-core` | `host_actions/mod.rs` | yes | error |
| `Haptic` | `framebind-core` | `host_actions/mod.rs` | no | host-facing |
| `Axis` | `framebind-core` | `gesture/mod.rs` | yes | other |
| `PanPhase` | `framebind-core` | `gesture/mod.rs` | yes | other |
| `HostValueError` | `framebind-core` | `host_values/mod.rs` | yes | error |
| `Lifecycle` | `framebind-core` | `lifecycle.rs` | yes | other |
| `BackEdge` | `framebind-core` | `input.rs` | yes | other |
| `BackEvent` | `framebind-core` | `input.rs` | yes | other |
| `PointerButton` | `framebind-core` | `input.rs` | yes | other |
| `PointerKind` | `framebind-core` | `input.rs` | yes | other |
| `PointerPhase` | `framebind-core` | `input.rs` | yes | other |
| `Outgoing` | `framebind-core` | `plugin/bridge/mod.rs` | yes | other |
| `PluginError` | `framebind-core` | `plugin/bridge/mod.rs` | yes | error |
| `DecodeError` | `framebind-core` | `plugin/codec/mod.rs` | yes | error |
| `LockScreen` | `framebind-core` | `plugin/outside_text.rs` | yes | other |
| `OutsideTextError` | `framebind-core` | `plugin/outside_text.rs` | yes | error |
| `PermissionState` | `framebind-core` | `plugin/permission.rs` | yes | other |
| `AccessibilityChange` | `framebind-core` | `semantics/mod.rs` | no | host-facing |
| `LiveRegion` | `framebind-core` | `semantics/mod.rs` | yes | other |
| `Role` | `framebind-core` | `semantics/mod.rs` | yes | other |
| `ScrollStep` | `framebind-core` | `semantics/mod.rs` | yes | other |
| `Capitalize` | `framebind-core` | `text_input/mod.rs` | no | host-facing |
| `EnterAction` | `framebind-core` | `text_input/mod.rs` | no | host-facing |
| `ImeEdit` | `framebind-core` | `text_input/mod.rs` | no | host-facing |
| `ImeText` | `framebind-core` | `text_input/mod.rs` | yes | other |
| `InputKind` | `framebind-core` | `text_input/mod.rs` | no | host-facing |
| `Key` | `framebind-core` | `text_input/mod.rs` | yes | other |
| `MenuAction` | `framebind-core` | `text_input/mod.rs` | no | host-facing |
| `PlatformRequest` | `framebind-core` | `text_input/mod.rs` | no | host-facing |
| `UiSendError` | `framebind-core` | `ui_channel/mod.rs` | yes | error |
| `ResizeEdge` | `framebind-core` | `window_request.rs` | no | host-facing |
| `WindowButton` | `framebind-core` | `window_request.rs` | yes | other |
| `WindowRequest` | `framebind-core` | `window_request.rs` | no | host-facing |
| `WidthClass` | `framebind-core` | `window_size.rs` | yes | other |
| `GlassMaterial` | `framebind-core` | `glass_material.rs` | yes | other |
| `ScrollInputPhase` | `framebind-core` | `scroll_input/mod.rs` | yes | other |
| `AxisScroll` | `framebind-core` | `scroll_input/mod.rs` | yes | other |
| `Adjust` | `framebind-core` | `semantics/mod.rs` | yes | other |
| `ImageError` | `framebind-core` | `image/error.rs` | yes | error |
| `ImageFit` | `framebind-core` | `view/image.rs` | yes | other |
| `ImageState` | `framebind-core` | `view/image.rs` | yes | other |
| `FocusTo` | `framebind-core` | `focus_handle/mod.rs` | yes | other |
| `Align` | `framebind-layout` | `style.rs` | yes | other |
| `Dimension` | `framebind-layout` | `style.rs` | yes | other |
| `Direction` | `framebind-layout` | `style.rs` | yes | other |
| `FlexWrap` | `framebind-layout` | `style.rs` | yes | other |
| `Justify` | `framebind-layout` | `style.rs` | yes | other |
| `Position` | `framebind-layout` | `style.rs` | yes | other |
| `Atlas` | `framebind-render` | `backend/mod.rs` | yes | other |
| `RenderError` | `framebind-render` | `backend/mod.rs` | yes | error |
| `TextureUpload` | `framebind-render` | `backend/mod.rs` | yes | other |
| `BackendPreference` | `framebind-render` | `renderer_config/mod.rs` | yes | other |
| `IdentityCheck` | `framebind-render` | `renderer_config/lab.rs` | yes | other |
| `RendererStage` | `framebind-render` | `renderer_config/mod.rs` | yes | other |
| `RetentionCheck` | `framebind-render` | `renderer_config/lab.rs` | yes | other |
| `StageChoice` | `framebind-render` | `renderer_config/mod.rs` | yes | other |
| `Kind` | `framebind-render` | `scene/mod.rs` | yes | other |
| `RegionOrigin` | `framebind-render` | `vulkan/surface.rs` | yes | other |
| `PictureUpload` | `framebind-render` | `backend/mod.rs` | yes | other |
| `OpaqueOrdering` | `framebind-render` | `testing/reference/ordered.rs` | yes | other |
| `D3dDevice` | `framebind-render` | `d3d/backend.rs` | yes | other |
| `AtlasUpload` | `framebind-text` | `atlas/mod.rs` | yes | other |
| `CaretMotion` | `framebind-text` | `edit/mod.rs` | yes | other |
| `TextError` | `framebind-text` | `font/mod.rs` | yes | error |
| `IconProblem` | `framebind-text` | `icon/mod.rs` | yes | other |
| `FirstDraws` | `framebind-text` | `layout/first_draws/mod.rs` | yes | other |
| `LockedMemory` | `framebind-text` | `secret_memory/mod.rs` | yes | other |
| `FaceName` | `framebind-text` | `fallback/chain/mod.rs` | yes | other |
| `ButtonVariant` | `framebind-widgets` | `button.rs` | yes | other |
| `SwipeEdge` | `framebind-widgets` | `swipe/mod.rs` | yes | other |
| `DialogMotion` | `framebind-widgets` | `dialog/mod.rs` | yes | other |
| `ColorRole` | `framebind-widgets` | `theme.rs` | yes | other |
| `TypeRole` | `framebind-widgets` | `theme.rs` | yes | other |
| `ButtonShape` | `framebind-widgets` | `controls.rs` | yes | other |
| `ToggleShape` | `framebind-widgets` | `controls.rs` | yes | other |
| `MaterialRole` | `framebind-widgets` | `material.rs` | yes | other |
| `Material` | `framebind-widgets` | `material.rs` | yes | other |
| `NoticeTone` | `framebind-widgets` | `notice.rs` | yes | other |
| `ScrollPhase` | `framebind-widgets` | `scroll/phase.rs` | yes | other |
| `ScrollBar` | `framebind-widgets` | `scroll/bar/mod.rs` | yes | other |
| `GridColumns` | `framebind-widgets` | `grid/mod.rs` | yes | other |

## 15. Where to change what

Paths without a folder are in `framebind-core/src/`.

| To change | Start at | Also |
| --- | --- | --- |
| A widget | `framebind-widgets/src/`, exported in its `lib.rs`; a gallery page in `framebind-gallery/src/` | tests with accessibility and at-rest checks; the public API file (below) |
| A custom-drawn element | `BuildCx::canvas`; example in `examples/widget-pack` | |
| Looks and theme tokens | `framebind-widgets/src/look.rs`, `theme.rs`; `framebind-look-glass/src/tokens.rs` | the reference screenshots |
| Motion helpers | `framebind-motion/src/` | |
| Layout | `framebind-layout/src/style.rs`, `flex.rs` (sanitising too), cache keys in `tree.rs` | |
| A paint primitive | `framebind-render/src/scene/`, `instances/`, `shaders/`, `pipelines.rs`, `pack/`, `draw_plan/` | every backend and the CPU reference; `tests/shader_layout.rs` |
| Glass | `style/glass.rs`, `paint.rs`, `glass_secrets.rs`; `framebind-render/src/draw_plan/glass/` | each backend's `glass/` |
| The Metal or Direct3D renderer | `framebind-render/src/metal/`, `d3d/` | |
| What a lock or the background wipes | `app/wipe.rs`, `framebind-host/src/host/background.rs`, `framebind-render/src/purge/` | [`security.md`](security.md) |
| Text shaping, fonts, glyphs | `framebind-text/src/` (`shape/`, `font/`, `raster/`, `layout/`) | the fuzz targets in `fuzz/` |
| A gesture | `gesture/`, `app/mod.rs`, `element/`, `view/` | |
| Frame scheduling | `animation/`, `app/mod.rs`, `framebind-host/src/host/` | the at-rest and heap tests |
| An accessibility role | `semantics/`, `accessibility/` | each host's adapter |
| A host value in `Env` | `view/`, `app/`, `framebind-host/src/host/`, then each host | |
| A platform request | `text_input/mod.rs` (`PlatformRequest`), then each host's handling | |
| Values from other threads | `ui_channel/` | |
| The plugin channel | `plugin/`, `framebind-host/src/plugin_native/`, `plugin_halves/`, the Kotlin `plugin/` folder | `plugins/codec-vectors.txt` |
| A plugin | `plugins/<name>/` (`rust`, `android`, `apple`, `desktop`) | [Writing a plugin](guides/writing-a-plugin.md) |
| A JNI or C call | `RustBridge.kt` with `framebind-android/src/lib.rs`; `framebind-apple/src/ffi/` with `framebind_host.h` | |
| A desktop window | `framebind-linux/src/wayland/`, `framebind-windows/src/window/`, `framebind-host/src/driver/` | |
| An icon | `crates/framebind-widgets/assets/lucide/`, then `bun scripts/gen-icons.ts` | |
| A limit | the constant, and its row in section 14 | `scripts/check-doc-facts.sh` |

A change to a crate's public API also updates its file in `docs/public-api/`: run that crate's `public_api` test with `UPDATE_PUBLIC_API=1`.
