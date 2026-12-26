# Frames drawn and presented, and the render thread's name: Pixel 8 through Firebase Test Lab, probe 7, 2026-12-01

Why the gallery's S6 (a spinner that steps 8 frames a second by design) and S7 (page transitions) cost about as much on the Pixel 8 as drawing every refresh ([probes 5 and 6](2026-12-01-pixel8-heavy-and-resting-screens.md)), while the host model gives far less, and what the Pixel's `Thread-2` is. `scripts/lab-energy.sh --probe 7`, started with `--async`: Test Lab run. Device: `shiba` (Pixel 8), Android 16, SDK 36, a user build. The gallery's release build of 2026-11-30, as in probes 5 and 6. 8 arms of 40 s: S6 (`open=s6`, no input) three times, S7 (`open=s7`, probe 5's transition cycle) three times, the still List twice. Every arm with `debug.framebind.frame_stats=1` (the gallery's `frames=` lines), SurfaceFlinger's timestats for the gallery's layer over the window, and a Perfetto trace of `task_newtask`, `task_rename` and `sched_switch` from before the gallery started. Read by `bun scripts/lab-energy-cpu-report.ts --logcat`; output `raw/2026-12-01-pixel8-probe7-report.txt`.

**Correction, 2026-12-04:** the gallery's arms in this run ran with the frame report on (`report` unset; the probes set only `open=`, and the gallery turns its report on itself), so the gallery's numbers here include the report's cost, which is not measured; the twins paid nothing for it. The old numbers below are not rewritten.

## `Thread-2` is the render thread

In every arm the trace shows the same history: the gallery's main thread creates a thread, which names itself `framebind-render` (`framebind-rende` in the kernel's 15 characters) and is renamed `Thread-2` about 70 ms later, during the renderer's start. That thread carries the gallery's largest CPU share (S6 1,070 ms, S7 1,280 ms per 40 s). So the second busiest thread of [probe 4](2026-11-30-pixel8-cpu-breakdown.md) is the render thread, as the architecture states; its name is lost on this phone (on the Poco it keeps it). A name set on a thread that the Java VM later attaches without a name is replaced by `Thread-<n>`; which call on the render thread attaches it is not read here. The name breaks AGENTS.md guideline 29 (a framework thread has a name) on this phone and makes profiles harder to read.

## Frames: S6 draws as designed

| Arm | drawn/s (the gallery's count) | presented/s (SurfaceFlinger) | UI µs per frame | render µs per frame |
| --- | --- | --- | --- | --- |
| S6 (3 arms) | 7.9 | 8.3 | 946 | 1,545 |
| S7 (3 arms) | not logged | 15.0 (the layer's last 127 frames 16.6 ms apart: 60 Hz during each transition) | not logged | not logged |
| still List (2 arms) | 0 | 0 | | |

S7 draws in bursts during the transitions only; its `frames=` lines were not read in the window (the gallery logs a line once a second while it draws; the reader found none in the S7 windows, which is not explained here).

## Where the CPU goes per frame

CPU per 40 s window (median of the arms, from `/proc`) and per presented frame:

| | S6 | S7 | still List |
| --- | --- | --- | --- |
| Presented frames in the window | about 340 | about 620 | 0 |
| Render thread (`Thread-2`) | 1,070 ms (3.1 ms a frame) | 1,280 ms (2.1 ms a frame) | |
| UI thread | 700 ms (2.1 ms a frame) | 970 ms (1.6 ms a frame) | |
| GPU driver thread (`mali-event-hand`) | 210 ms | 320 ms | |
| `surfaceflinger` | **3,800 ms (11 ms a frame)** | **5,160 ms (8.3 ms a frame)** | 75 ms |
| of it `RenderEngine` | 510 ms | 480 ms | |

For the Compose twin's transition in probe 5, `surfaceflinger` used 1,475 ms per 50 s; with its pushes and pops of about 300 ms each at 120 Hz (an estimate, not counted) that is about 1.7 ms a frame. **The compositor spends several times as much per frame on the gallery's frames as on the twin's.** `RenderEngine` is SurfaceFlinger's GPU composition: it works when a layer is composed by the GPU instead of handed to the display hardware as an overlay, which points to the gallery's layer being composed by the GPU (its pixel format, dataspace, alpha or another property of the swapchain or surface); this is not yet read. A `dumpsys SurfaceFlinger` of the composition type per layer, the gallery against a twin, settles it.

Rails: S6 GPU 15.0 mW, CPU 244.3, memory 101.9; S7 13.7, 226.2, 96.9; still List 0.8, 171.5, 76.7.

## Rerun with the fixes (a Test Lab run)

The same probe with the gallery's release build of that day (`460bc14c`: the navigator's push settles within half a pixel, `cbf1dd1f`; the render thread sets its name back after each wake, `460bc14c`). Output `raw/2026-12-01-pixel8-probe7b-report.txt`.

- **The render thread's name:** the trace shows the platform's rename `framebind-rende` → `Thread-2` and, in the same millisecond, the thread's own rename back to `framebind-rende`; `/proc` now lists the render thread as `framebind-rende` (S6 about 1,030 ms per window).
- **S7 (transitions):** presented frames 15.0 → 11.3 a second; the app's CPU 3,100 → 2,000 ms per 40 s window (-35%); `surfaceflinger` 5,160 → 3,530 ms (-32%).
- **S6:** unchanged, as expected (7.8 frames drawn and 8.3 presented a second; app 2,130 ms, `surfaceflinger` 3,410 ms per window).

## Correction (2026-12-02)

The comparison with the Compose twin's compositor cost above rests on an estimated twin frame count and does not hold. [Probe 8](2026-12-02-pixel8-compositor-per-frame.md) counted each app's presented frames: on the feed the compositor spends about the same per frame on all three apps (8.8, 9.5 and 7.4 ms), and every app's layer is composed by the display hardware (`DEVICE`). The twins' transition arms drew almost no frames (most likely Android's animations off on the Test Lab phone), so the probe 5 transition figure the estimate used came from a transition without motion.
