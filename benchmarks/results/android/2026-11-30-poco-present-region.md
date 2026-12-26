# Incremental present: what the compositor receives (stage 3, Q3b's last item): Poco X8 Pro, 2026-11-30

Renderer stage 3 chains this frame's changed rectangles into the present (`VkPresentRegionsKHR`, `VK_KHR_incremental_present`), turned on for a lab check by the key `present=1` (with the lab override and partial redraw on). This read checks what Android's compositor receives. Cable in. Build: the release build of `d686f28b` with `--allow-screenshots`. Thermal status 0.

## Method

- `dumpsys SurfaceFlinger` on this phone (HyperOS, Android 16) prints no layer's surface damage (only the composition's "override damage region"), and the shell may not switch SurfaceFlinger's "show updates" flashing (`service call SurfaceFlinger 1010`: "Operation not permitted"). The maintainer approved a Perfetto trace instead.
- Three 6-second traces with the phone's own `perfetto` (data sources `android.surfaceflinger.layers` and `android.surfaceflinger.transactions`, `MODE_ACTIVE`), written to `/data/misc/perfetto-traces/`, copied to the Mac and deleted on the phone, decoded with `protoc --decode_raw`. The gallery started on S6 at rest (`open=s6`), whose only change per frame is the spinner. The layer record's field 8 is `damage_region` (Android's `layers.proto`: `RegionProto damage_region = 8`, rectangles as left 1, top 2, right 3, bottom 4).
- The spinner's place on the screen from a UI dump: the `ProgressBar` "Loading" at `[1085,625][1163,703]` (pixels, top-left origin).

## Results

| Trace | Renderer value | The gallery layer's `damage_region` |
| --- | --- | --- |
| present on, portrait | `open=s6,partial=1,present=1` | 14 rectangles inside (1086, 2053) to (1164, 2131) |
| present off, portrait | `open=s6,partial=1,present=0` | none (the whole buffer) |
| present on, after a 90° turn | `open=s6,partial=1,present=1`, `user_rotation` 1 | none |

1. **The compositor receives the region**: with `present=1` the layer's damage is the spinner's 14 small rectangles (a 78 × 78 px area), and without it the whole buffer.
2. **After a turn no region is passed**, as stage 3 is built to do while the swapchain's transform is not the identity.
3. **The region arrives mirrored vertically.** The rectangles' x matches the spinner (1086 to 1164 against 1085 to 1163), but their y is the spinner's measured from the bottom: 2,756 − 703 = 2,053 and 2,756 − 625 = 2,131. The renderer passes the rectangles in the image's own coordinates with the origin at the top (the space it draws in). Android's surface-damage call (`native_window_set_surface_damage`, `system/window.h`) documents "the origin of the surface is considered to be the bottom-left corner, as in OpenGL ES", and the platform Vulkan loader (`frameworks/native/vulkan/libvulkan/swapchain.cpp`) passes each rectangle's `offset.y` as its bottom edge without flipping it (read from a summary of the file, not verbatim). The loader is platform code, so the flip is not particular to this phone.

## What it means

With `present=1` the compositor is told that the wrong rows changed. A display that refreshes only the damaged part of the panel would show the spinner's area stale. `present=1` is a lab key and incremental present is off in every other config, so no build ships this; the fix is to flip each rectangle's y on Android (y' = image height − y − height) before the present, and to read the trace again.

## With the fix (`af40d521`)

The release build of `af40d521` (each rectangle's y measured from the image's bottom edge on Android) with `--allow-screenshots`, the same value `open=s6,partial=1,present=1`, four snapshots: two show the gallery layer's `damage_region` as **14 rectangles inside (1086, 625) to (1164, 703)**, the spinner's own rows; two show none (a frame drawn whole; the layer trace takes one snapshot, so it can catch such a frame). The region now reaches the compositor on the rows that changed.

## Values changed and restored

Recorded: both renderer properties empty, night mode yes, brightness automatic, screen timeout 600,000 ms, rotation 0 with the lock on, battery 35% on USB, thermal status 0. Changed: `debug.framebind.renderer` (each trace), `user_rotation` (1 for the third trace, then 0), the trace files in `/data/misc/perfetto-traces/` (removed after each copy), `/sdcard/fb-ui.xml` (one UI dump, removed). Restored and read back after both reads (the second): both properties empty, rotation 0 with the lock on, nothing of ours in `/data/misc/perfetto-traces/` or on `/sdcard`, the gallery stopped.
