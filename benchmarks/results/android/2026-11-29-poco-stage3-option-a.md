# Renderer stage 3 with option A (no damage hash during runs of whole frames): Poco X8 Pro, 2026-11-29

The phone read of `d686f28b`, which stops hashing during runs of whole-damage frames, ends a skip run after an idle gap of 50 ms, and ends a frame as full damage once its own change passes half the surface (D-RENDER-20). The read before the fix is [2026-11-29-poco-stage3-checks.md](2026-11-29-poco-stage3-checks.md). Cable in. Builds: the release build of `d686f28b` with `--allow-screenshots` for parts A, C and S; `scripts/measure.sh debug` installs the debug APK of the same code for part D. Thermal status 0 before and after.

## A. `identity=partial` over every Lab frame

`partial=1,identity=partial`, all 22 Lab frames: **0 failing of 1,126 checks (light) and 1,122 (dark)**. Each check compares the presented image, all 3,494,608 px, with a full redraw of the same frame.

## C. Partial redraw off against on, on frames that change whole

`report=1` against `report=1,partial=1`, `debug.framebind.frame_stats=1`, five alternating rounds, as the read before the fix: S1's List flung eight times, then S7's feed and text-page frames. Each run's median, then the median over the runs:

| Place | Arm | GPU per frame | Render thread per frame | Before the fix (render thread) |
| --- | --- | --- | --- | --- |
| S1 flings | off | 1,067.8 µs | 469.5 µs | 457.5 µs |
| S1 flings | on | 1,054.8 µs | **483.0 µs (+13.5, +2.9%)** | 770.0 µs (+312, +68%) |
| S7 frames | off | 3,330.8 µs | 524.0 µs | 566.0 µs |
| S7 frames | on | 3,336.1 µs | **621.0 µs (+97, +18.5%)** | 994.0 µs (+428, +76%) |

GPU time does not rise. The render thread's extra cost on the List falls from 312 to 13.5 µs a frame. On S7's frames it falls from 428 to 97 µs: a page transition is a short run of whole frames, and each one after a pause starts hashed (the idle gap ends a skip run), so more of its frames are hashed than in a long fling. Raw: `raw/2026-11-29-poco-stage3-option-a-live.tsv`.

## S. "Run S6 × 30" right after S1's flings, in the same app start

Three rounds, partial redraw off against on: GPU median per spinner step **5.19 ms off against 0.122 ms on (−97.6%)** (5,189,539, 5,191,077, 5,171,385 ns against 122,385, 121,615, 121,538 ns); `damage_pixels` 212,940 with partial redraw on in every run, the same as sitting 3; all 300 steps counted in every run. The flings before it leave partial redraw working: S6's steps are drawn as regions after them.

## D. Gate D (`scripts/measure.sh debug`)

The renderer property empty (stages 0b and 1) against `partial=1`, alternating, three each:

| Run | Arm | PSS settled | GPU settled | Render average (List flings) | `idle_no_frames` |
| --- | --- | --- | --- | --- | --- |
| 1 | off | 108,386 KB | 80.5 MiB | 485 µs | PASS |
| 1 | on | 108,008 KB | 80.5 MiB | 516 µs | PASS |
| 2 | off | 105,621 KB | 78.5 MiB | 502 µs | PASS |
| 2 | on | 108,052 KB | 80.5 MiB | 527 µs | PASS |
| 3 | off | 107,626 KB | 80.5 MiB | 491 µs | PASS |
| 3 | on | 107,749 KB | 80.5 MiB | 534 µs | PASS |

Medians: render time 491 µs off against 527 on (**+36 µs, +7.3%**), inside gate D's bound of +10% or +50 µs on S1 (before the fix: +160 µs, +52%); settled PSS 107,626 against 108,008 KB (+0.37 MiB, inside 0.5 MiB); GPU memory the same. **Gate D passes for stage 3 with option A.**

## What stays open for stage 3

S7's transition frames still cost the render thread 97 µs a frame with partial redraw on (reported; gate D is read on S1). The research's option F (the core flags frames that move) would remove the hashed first frames of each motion. Gate E (battery, sitting 5 with `--workload rest`), the compositor check of the present region (`present=1`), and the allow-list (task 10) remain.

## Values changed and restored

Recorded: both renderer properties empty, night mode yes, brightness manual, screen timeout 600,000 ms, rotation 0 with the lock on, battery 60% on USB, thermal status 0, the gallery the release build of `68ea80b9`'s tree. Changed: night mode (no for the light pass), `debug.framebind.renderer` and `debug.framebind.frame_stats` (each part), the installed gallery (the release build of `d686f28b`; `measure.sh` installed the debug APK, and the release build was installed again), `/sdcard/fb-ui.xml` (each dump, removed). Restored and read back: night mode yes, both properties empty, brightness manual, screen timeout 600,000 ms, rotation 0, thermal status 0; the gallery installed is the release build of `d686f28b` with `--allow-screenshots`.
