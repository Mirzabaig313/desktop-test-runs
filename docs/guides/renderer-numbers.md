# Reading the renderer's numbers

What to put into a performance report, and what the numbers mean. The renderer's lines hold fixed keys, numbers and facts about the graphics device: no text, payload or pixel. The framework sends nothing; a number leaves the device only when you copy it.

## Reporting numbers in an issue

On Android:

1. Run `adb shell setprop debug.framebind.frame_stats 1`, then start the app and open the slow screen. The log tag is `Framebind`.
2. Copy the `vulkan=` line, three `frames=` lines and, if your app has the report on (below), three `report` lines.
3. Add the phone's model, the Android version, the build type (release numbers are the ones that count), the screen and what you did on it, and any renderer settings you changed.

On Apple systems, Linux and Windows only a debug build logs the `frames=` and `report` lines; say so in the issue.

## The lines

### `frames=`

`frames=<n> ui_avg_us=<a> ui_p99_us=<b> render_avg_us=<c> render_p99_us=<d> atlas=<side>`, once a second while the app draws. `ui_*` is the UI thread's time per frame in microseconds, `render_*` the render thread's, and `atlas` the side of the glyph atlas in pixels. An app that draws nothing logs nothing. An app that shows pictures adds an `images=` line.

### `vulkan=`

On Android: `vulkan=<major>.<minor> gpu=<name> driver=0x<hex> depth=<1|0> occlusion_precise=<1|0>`. Without the `frame_stats` switch in a release build it holds the version only. On Linux it is the version, with `cpu=1` when Vulkan draws in software. An Apple host logs `metal=apple<family>`.

`depth=1` means the renderer keeps paint order with a depth buffer, so that opaque areas are drawn once. `depth=0` means it does not: the app turned that stage off, the device cannot, or it failed since. `occlusion_precise=1` means `hidden_pixels` is exact.

### `report`

It follows each `frames=` line when the app asked for it, with `RendererConfig::with_frame_report(true)` in the config given to `AppConfig::with_renderer`. In the gallery the lab property `debug.framebind.renderer` value `report=1` does the same. An app can also read the numbers in `Env::frame_report` while it sets `Env::show_frame_stats`.

The numbers do not all describe one frame, and `--` means unknown. [`FrameReport`](https://docs.rs/framebind-render/0.1.0/framebind_render/) says what each one is.

| Keys | What they say |
| --- | --- |
| `ui_ns`, `render_ns`, `gpu_ns` | Time of a recent frame on the UI thread, the render thread and the GPU. `gpu_ns` is `--` on a device that gives no GPU time. |
| `instances`, `batches`, `draws`, `clip_runs`, `instance_bytes` | How much the scene holds and how many draw calls it takes. |
| `surface_px`, `overdraw` | The surface's size and the shaded area divided by it. |
| `<class>_instances`, `<class>_area_px` | Count and area for each shader class: `opaque_flat`, `blended_plain`, `rounded`, `shadow`, `glyph`, `color_glyph`, `line`, `outside_clip`, `hidden`, `picture`. |
| `glass_*` | The glass pass: surfaces, areas, how many reused the last blur, and its GPU time. |
| `hidden_pixels` | Vulkan with `depth=1` only: an estimate, erring upward, of the pixels the depth test saved. It needs `occlusion_precise=1` to be a count. |
| `replay_median_ns`, `damage_pixels` | For the framework's own lab; `--` in an app. |
