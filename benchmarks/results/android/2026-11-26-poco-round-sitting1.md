# Renderer final round, sitting 1 (R1 and R2): Poco X8 Pro, 2026-11-26

The first sitting of the renderer's final test round (`2026-11-22-renderer-stage-0`, "Phone sessions"): R1, the read-only facts, and R2, the starts and the gates. Cable in. The build is commit `37eb7d8b` (renderer stages 0 to 3 built on the host).

## The phone

| Fact | Reading |
| --- | --- |
| Model | Poco X8 Pro, `2511FPC34I` (device `klee`), Android 16 (SDK 36), HyperOS 3.0 |
| Platform | `ro.board.platform=mt6899`, `ro.hardware.vulkan=mali`, ABI `arm64-v8a` |
| Display | 1268 × 2756 px, 120 Hz (SurfaceFlinger period 8,333,333 ns) |

## R1: read-only facts

`cmd gpu vkjson` exists on HyperOS; its output is [`2026-11-26-poco-vkjson.json`](2026-11-26-poco-vkjson.json).

| Fact | Reading | What the renderer does with it |
| --- | --- | --- |
| GPU | Mali-G720 MC8, Vulkan 1.3.278, driver `0xc401000` | |
| Timestamps | `timestampValidBits` 64 on the one queue family (graphics, compute, transfer; 2 queues), `timestampPeriod` 76.92 ns, `timestampComputeAndGraphics` 1 | GPU time per frame is measured (D-RENDER-13) |
| Memory types | 0: `DEVICE_LOCAL \| HOST_VISIBLE \| HOST_COHERENT` (7); 1: `DEVICE_LOCAL \| HOST_VISIBLE \| HOST_CACHED` (11); 2: `DEVICE_LOCAL \| LAZILY_ALLOCATED` (17); 3: `DEVICE_LOCAL \| PROTECTED` (33, heap 1) | a lazily allocated type exists: stage 2 runs in depth mode (D-RENDER-19) |
| D16 | optimal tiling features 122,369, depth-stencil attachment among them | depth mode's D16 attachment |
| `occlusionQueryPrecise` | 1 | `hidden_pixels` is exact in `passed` (D-PERF-09) |
| Device extensions | `VK_EXT_swapchain_maintenance1`, `VK_KHR_incremental_present`, `VK_EXT_host_query_reset`, `VK_EXT_calibrated_timestamps` / `VK_KHR_calibrated_timestamps` | present fences (D-RENDER-16), incremental present available |
| Instance extensions | `VK_KHR_get_surface_capabilities2`, `VK_EXT_surface_maintenance1` | present fences |
| `subPixelPrecisionBits` | 8 | the strips' one-pixel growth covers it (D-RENDER-18) |
| Perfetto data sources | `android.gpu.memory`, `android.power`, `linux.sysfs_power`; no `gpu.counters`, no `gpu.renderstages`, no `power/gpu_frequency` | no GPU counters from Perfetto |
| GPU frequency nodes | `/sys/class/devfreq/13000000.mali/{cur_freq,max_freq,min_freq,available_frequencies,governor}`, `/sys/kernel/ged/hal/current_freqency`, `/sys/kernel/ged/hal/gpu_utilization`, `/proc/gpufreqv2/gpufreq_status`: permission denied to the shell user; the Mali `misc` and `/proc/gpufreq` paths do not exist | the GPU clock is not readable without root |
| Power rails | no `android.hardware.power.stats.IPowerStats/default` service; the framework's `powerstats` service prints nothing | no power-rail energy on this phone |
| Thermal | status 0; CPU, GPU and NPU sensors each read 75.1 °C at the start (charging, cable in) | |

## R2: starts and gates (release build, `--allow-screenshots`)

A release build of `37eb7d8b` built with `--allow-screenshots` (no `FLAG_SECURE`, so each page could be captured) replaced the gallery build installed on 2026-11-21.

**Starts, every gallery page in six configurations.** Each configuration: `debug.framebind.renderer` set, the app stopped and started, Home and the nine pages visited (each page by its button, then Back), each screenshot compared with the "every switch off" one with the status bar and the footer cropped (`magick compare -metric AE`). The log was read for each start.

| Configuration | `vulkan=` line | Warnings at start | Pages that differ from "off" |
| --- | --- | --- | --- |
| every switch off (rule 9) | `depth=0 occlusion_precise=1` | none | (the reference) |
| `coordinates=1` (stage 0b) | `depth=0` | none | Home 678 px (the scroll indicator, which fades with time, and anti-aliased edges of rounded buttons a step apart: stage 0b's position coordinates); List 643 px (the scroll indicator only); Lab (its live numbers); the other seven under 3 px |
| `coordinates=1,clamp=1` (stage 1) | `depth=0` | none | as stage 0b, the same counts |
| `coordinates=1,clamp=1,opaque=1` (stage 2, depth mode) | **`depth=1`** | none | as stage 1, the same counts |
| `coordinates=1,clamp=1,opaque=1,depth=0` (stage 2, runs) | `depth=0` | none | as stage 1, the same counts |
| `partial=1` (stage 3) | `depth=0` | none | Home and List: the scroll indicator only; Lab; the other seven 0 px |
| `coordinates=1,clamp=1,opaque=1,partial=1` (every stage) | `depth=1` | none | as stage 1, the same counts |

So every page draws in every configuration, and stages 1 and 2 (both modes) give the same pixels as stage 0b on every page. This is the first device run of the opaque path's recording, of the depth pass and of partial redraw; no `DepthModeFailed`, `OpaquePipelineFailed`, `ClampedPipelinesFailed`, `RendererStageNeeds` or `PartialRedrawUnavailable` was logged.

**Rotations and a return from the background (present fences, release, every switch off).** Two rotations (through `settings put system user_rotation`, auto-rotate being off) and back: the first frame is presented 116 ms after the rotation command and three frames within 166 ms, each way (SurfaceFlinger's present times against a `logcat -v monotonic` marker); no `RetiredSwapchainLeak`, no 1 s stall. The Home key and back: the first frame 164 ms after the start command. Logged: `warning=ExtentMismatch` (a swapchain made with an extent other than the size the host passed, the surface's extent winning), `count=11` over the rotations: harmless here; the host's size lags the surface's during a turn (a finding, below).

**The timestamp gate: passes.** With `report=1` and `debug.framebind.frame_stats=1`:

| What | Instances | Overdraw | `gpu` |
| --- | --- | --- | --- |
| List page, flings (five `report` lines) | 490 to 548 | 0.87 | 1.22 to 1.27 ms |
| Calibration, one rounded quad, full surface (20 frames) | 1 | 1.00 | 1.34 ms |
| Calibration, shadow, full surface | 1 | 1.00 | 4.25 ms |
| Calibration, glyphs, full surface | 2,296 | 0.38 | 0.66 ms |
| Calibration, lines, full surface | 78 | 0.08 | 0.67 ms |

GPU time rises with the work (a blurred shadow over the surface costs about three times a rounded quad over it), and every steady reading is far below the 8.33 ms frame interval. The floor of about 0.66 ms for light scenes is steady, so it reads as a fixed cost of a frame, not a wait for the swapchain image (which would vary). Single frames drawn after the app rested read 3.9 to 5.5 ms in the footer on quiet pages: consistent with a GPU that clocked down at rest; sitting 2's replay (the GPU kept busy) measures the classes. The List flings' frame lines: `frames=120 ui_avg_us=628` to `824`, `render_avg_us=399` to `475` (release).

**The retention gate.**

- `retain=1` (the byte check, on a swapchain with `TRANSFER_SRC`): `retention images=5 usage=159 kept=1 differing=0` at the start, after the rotation (twice: landscape and back), and after a return from the background. The Poco keeps a swapchain image's content from its present to its next acquire; 5 images, within `MAX_RETENTION_FRAMES` (8).
- `retain=look` (the production swapchain), release build: the maintainer looked once and saw the app's screen solid magenta, steady; the compositor's screenshot reads magenta too (mean 226, 55, 239). No `retention look …` line was seen, **but the log command used here dropped every line holding `frames=`** (it was meant to hide the `frames=120 …` statistics lines, and the look line is `retention look … frames=<n>`), so the release run's line was filtered out, not missing: found on the host afterwards, since `run_retention_check` settles every check it runs into a line (`Retention::settle`). The release run's `frames=` value is not known (the log was cleared before the mistake was found).
- `retain=look`, debug build (the property was still set when the debug build started): the line was logged, `retention look images=5 usage=159 frames=8`, 90 ms after the `vulkan=` line, and the screenshots read near black (7, 7, 8). **That was the capture, not the screen:** the debug APK was built without `--allow-screenshots`, so its window has `FLAG_SECURE` (`HostActivity.kt`), which blacks the window out of screenshots and recordings.
- **Re-run, the log read unfiltered:** the release build (`--allow-screenshots`) logs `retention look images=5 usage=159 frames=8`, and a 5 s screen recording (`screenrecord`, the centre of the app area by frame) goes from the launcher to magenta (246, 7, 247) 0.23 s into the start and stays unchanged to the end: the 8 frames that load the images presented magenta each time. The debug build without the validation layer logs the same line; its recording is black (`FLAG_SECURE`); the maintainer looked at the debug build's screen and saw it solid magenta, steady.
- **The retention gate passes on the Poco:** the byte check reads `kept=1` (a swapchain with `TRANSFER_SRC`, at the start, after a rotation and after the background) and the look check holds the marker through its 8 load frames on the production swapchain, in both builds. Stage 3's allow-list rule also needs `identity=partial` (sitting 2).

## R2: the debug build with validation layers

A debug build of `37eb7d8b` (the `android-dev` profile) with the Khronos validation layer `vulkan-sdk-1.4.363.1` (`android-binaries-1.4.363.1.zip`, SHA-256 `2c17b00a…c41af4`; `arm64-v8a/libVkLayer_khronos_validation.so`, 27,686,464 bytes, SHA-256 `7d36b66e…6760ae`; approved by the maintainer on 2026-11-26), copied into the gallery's data folder with `run-as` and enabled through `enable_gpu_debug_layers`, `gpu_debug_app` and `gpu_debug_layers`. Each run's log shows `Loaded layer VK_LAYER_KHRONOS_validation`. The layer's default checks (core validation; the synchronization checks are sitting 2's).

| Configuration | `vulkan=` line | Validation messages (every page visited) |
| --- | --- | --- |
| every switch off | `depth=0` | 0 |
| `coordinates=1,clamp=1` | `depth=0` | 0 |
| `coordinates=1,clamp=1,opaque=1` | `depth=1` | 0 |
| `coordinates=1,clamp=1,opaque=1,depth=0` | `depth=0` | 0 |
| `partial=1` | `depth=0` | 0 |
| `coordinates=1,clamp=1,opaque=1,partial=1` | `depth=1` | 0 |
| every stage on: two rotations and a return from the background | `depth=1` | 0 (`ExtentMismatch` twice) |

This answers stage 2 task 3's open question: the validation layer accepts the frame pushing the first 16 of the 32 push-constant bytes, and the 4-byte `sequence_base` at byte 16 through the glyph layout. The depth pass, pass A and pass B, the runs, the region pass and the present fences give no message on this layer version.

## Findings

1. **`retain=look` looked contradictory between builds, from two measurement mistakes, not a defect** (closed the same day). The release run's line was dropped by the log filter used here on `frames=`; the debug run's near black was `FLAG_SECURE` blacking the window out of the captures. Re-run with the log unfiltered, a recording of the release build and the maintainer's look at the debug build: both builds log `frames=8` and hold the marker. Lessons for the next sittings: never filter `frames=` out of a log that can hold a retention line; capture only builds made with `--allow-screenshots` (a debug build without it captures black).
2. **`ExtentMismatch` during rotations** (11 in two turns, release; 2 to 3 per pair under validation): the host passes a size that lags the surface's in a turn; the surface's extent wins and nothing drew wrong. Recorded, not a defect so far.
3. The single-frame GPU time after rest (3.9 to 5.5 ms) against steady runs (0.66 to 4.25 ms): sitting 2's replay is the measure; the timestamp gate itself passes on steady frames.

## Values changed and restored

Recorded before the first change: `debug.framebind.frame_stats` and `debug.framebind.renderer` empty; brightness automatic (26); screen timeout 600,000 ms; `stay_on_while_plugged_in` 0, `mStayOn=false`; `enable_gpu_debug_layers` 0, `gpu_debug_app`, `gpu_debug_layers` and `gpu_debug_layer_app` unset; auto-rotate off, `user_rotation` 0; the gallery and the three twins at `0.1.0`, the gallery installed 2026-11-21; `/data/local/tmp` holding five entries that are not ours.

Changed during the sitting: both properties, `user_rotation` (rotations), the three GPU debug settings, the validation layer in the gallery's data folder (pushed through `/data/local/tmp`, removed from there at once), the installed gallery (release, then debug, of `37eb7d8b`).

Restored at the end and read back: both properties empty; `enable_gpu_debug_layers` 0 and the other three unset; `user_rotation` 0, auto-rotate 0; the layer removed from the app's folder (0 found); `/data/local/tmp` holds the same five entries; the gallery stopped; brightness mode, timeout and stay-awake as recorded (the brightness value follows the room on automatic: 31 at the end). Thermal status 0 at the end. **Not restored:** the gallery's installed build is the debug build of `37eb7d8b`, since the build of 2026-11-21 was not kept; sitting 2 installs its own builds.
