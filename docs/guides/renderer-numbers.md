# Reading the renderer's numbers

The renderer logs two kinds of lines about its frames: the device line (`vulkan=`) and the frame report (`report …`). Both hold fixed keys and numbers only: no text, payload, pixel or glyph shape. The framework opens no network connection and sends nothing; a number leaves the device only when the developer copies it.

This guide covers the lines, the switches that turn them on and what two numbers of the opaque path (stage 2) mean: the `depth=` value of the `vulkan=` line and `hidden_pixels` of the report. The reference ([`framebind-render.md`](../reference/framebind-render.md), "Frame report"; [`framebind-android.md`](../reference/framebind-android.md)) has every field.

## Switching the lines on

- The `frames=` line, and with it the device facts of the `vulkan=` line, are logged once a second while the app draws. A debug build logs them always. A release build logs them when the system property `debug.framebind.frame_stats` reads exactly `1` when the app starts: `adb shell setprop debug.framebind.frame_stats 1`, then start the app. The log tag is `Framebind`.
- The `report …` line follows each `frames=` line, and only when the app asked for the report: `RendererConfig::with_frame_report(true)` in the app's `AppConfig::with_renderer` value, or, in a build with Framebind's own lab (the gallery), `report=1` in the lab property `debug.framebind.renderer`. Your app needs no lab for these numbers: the two lines, the report and `Env::frame_stats` are in every build. The keys `replay_median_ns` and `damage_pixels` of the line are the lab's and read `--`.
- `gpu_ns` reads `--` on a device that gives no GPU time.

## The `vulkan=` line

`vulkan=<major>.<minor> gpu=<name> driver=0x<hex> depth=<1|0> occlusion_precise=<1|0>`. The device name and the driver's raw version number are device facts; the vendor id is not logged. Without the frames switch the line holds the version only.

`depth=1` means the opaque path keeps paint order by depth on this device: the path is on, the device has D16 as a depth attachment format and a lazily allocated memory type for a transient D16 image, and nothing failed since. `depth=0` means it does not: the path is off (an app that opted out of it, or of stage 1 or stage 0b, which it needs), or the device has no such type or format, which draws the path in runs, or the device lost its depth images. On a device that reports depth, stage 2 is on by default, so the line reads `depth=1` unless an app opted out.

`occlusion_precise=1` means the device was made with `occlusionQueryPrecise`, which needs the frame report on and the device listing the feature. It decides how exact `hidden_pixels` is.

In a build with the lab, with the lab override, the lab key `depth=0` forces runs on a device that has depth, and `depth=1` asks for depth; a device without depth ignores it and counts one `DepthModeFailed` warning.

## The frame report

`report ui_ns=… render_ns=… gpu_ns=… replay_median_ns=… damage_pixels=… hidden_pixels=… instances=… batches=… draws=… clip_runs=… instance_bytes=… surface_px=… overdraw=…`, then `<class>_instances` and `<class>_area_px` for nine shader classes, and last the glass pass's model: `glass_surfaces=… glass_backdrop_instances=… glass_backdrop_area_px=… glass_blur_area_px=… glass_composite_area_px=… glass_reused=… glass_gpu_ns=…` (`FrameCost::glass`, then the GPU time of the pass). In a build with the `glass` feature the first six are of the surfaces drawn as glass, `glass_reused` says how many of them kept the last frame's blur, and `glass_gpu_ns` is the GPU time of the last frame that drew a backdrop (on Metal, one that carried no atlas upload). Without the feature they price the pass, `glass_gpu_ns` is `--`, and a glass surface is drawn as its fallback quad, which the other numbers count. A number that is unknown prints as `--`. The numbers do not all describe one frame; each field's doc in the reference says which moment it is from.

### `hidden_pixels`

The pixels that pass B of a depth frame drew and the depth test rejected. In a depth frame the opaque path draws every opaque interior first (pass A, nearest first), then everything else in paint order (pass B); the depth test rejects the pass B fragments that a later interior covers. The number is the area the cost model prices for pass B, less the samples that one occlusion query around pass B counted as passing, and 0 when more passed than the area holds.

- It is sampled once a second, on a depth frame of the app, while the report is on, and it belongs to a frame drawn two draws before the latest. It drops back to `--` when two seconds pass with no new number, or after a second in which the app drew no depth frame.
- It is an estimate that errs upward: the area is continuous and the passed count counts samples, so the edges of each primitive move the difference by at most half a pixel for each pixel of edge, and the clamp at 0 keeps only the positive errors. The area also counts every instance of the scene, so an instance the ring dropped is in it.
- With `occlusion_precise=1` the passed count is exact. With `occlusion_precise=0` the query tells zero from non-zero: the number is the whole drawn area when no sample passed, and `--` when one did.
- It reads `--` before the first sample is read, with the opaque path off, in runs mode (a runs frame has no pass B) and when the device lost its depth mode.

### `damage_pixels`

The pixels the last frame the app drew redrew, with partial redraw (stage 3, a lab stage) on: the area of the frame's render pass. That is the whole surface for a full redraw, the bounding box of the changed region otherwise, and 0 for a frame that kept the image as it was. It counts the pixels the pass covers, not the pixels that differ. It reads `--` with the stage off, and when the stage is on but its path could not start (`PartialRedrawUnavailable`).

### `replay_median_ns`

A lab number: with the lab's replay mode on (`RendererConfig::with_replay_passes`, the lab key `replay=`), the median time of one replay pass over the last 20 lab frames. It reads `--` with replay off, and until 20 lab frames have been measured.

## Reporting numbers in an issue

1. Set `debug.framebind.frame_stats` to `1`, start the app and open the screen.
2. Copy the `vulkan=…` line and three `report …` lines from logcat.
3. Paste them into the issue with the phone's model and Android version, typed by the developer, and the screen, its state and the renderer switches that were on or off.
