# Renderer stage 3's open device checks, with stage 1 as the default: Poco X8 Pro, 2026-11-29

The items of session Q3b (stage 3 plan, "Phone sessions") that need no code change and had not run, now that stage 1 is the default under stage 3. Cable in. Builds: the release build of `68ea80b9`'s tree with `--allow-screenshots` for parts A to C (stages 0b and 1 on by default); `scripts/measure.sh debug` installs the debug APK of the same tree for part D. Thermal status 0 before and after. Night mode, the rotation lock and the rotation were recorded, changed for parts A and B, and put back.

Not run: what the compositor does with the incremental present's region (Q3b's last item). `incremental_present_choice` keeps incremental present off in every config, and no lab key turns it on, so it cannot be read without a code change.

## A. `identity=partial` over every Lab frame, stage 1 under stage 3

`partial=1,identity=partial`, every one of the 22 Lab frames, each frame's run and report wait (`scripts`: `stage3-checks.sh`, `run_frames`):

| Theme | Checks | Failing |
| --- | --- | --- |
| light | 1,131 | 0 |
| dark | 1,106 | 0 |

Each check compares the presented image, all 3,494,608 px, with a full redraw of the same frame. Sitting 2's 2,186 checks ran with stage 1 off; these run on the clamped pipelines.

## B. The same check after a turn

S6 at rest shown, then the rotation set to 90°, 180° and back to 0° (5 s each, the rotation lock on): 304 checks, 0 failing. One `warning=ExtentMismatch` at the 90° turn: one check met a swapchain whose extent had just changed and was skipped, as the check is built to do.

## C. Partial redraw off against on, on frames that change whole

`report=1` against `report=1,partial=1`, `debug.framebind.frame_stats=1`, five alternating rounds: S1's List pushed from the Lab page and flung eight times; S7's feed and text-page frames. The frame report's GPU time (`report … gpu_ns`, one a second) and the `frames=` lines' times, each run's median, then the median over the runs:

| Place | Arm | GPU per frame | Render thread per frame | UI per frame | `damage_pixels` |
| --- | --- | --- | --- | --- | --- |
| S1 flings | off | 1,050.6 µs [1,039.8 to 1,056.3] | 457.5 µs [451 to 467] | 732 µs | not measured |
| S1 flings | on | 1,045.0 µs [1,038.9 to 1,061.0] | 770.0 µs [720 to 793] | 733 µs | 3,494,608 (every frame whole) |
| S7 frames | off | 3,353.8 µs [3,330 to 3,369] | 566.0 µs [522 to 591] | 643 µs | not measured |
| S7 frames | on | 3,336.9 µs [3,305 to 3,349] | 994.0 µs [608 to 1,009] | 610 µs | 3,494,608 |

GPU time does not rise on these frames (the gate C rule for the other scenes). **The render thread's time rises by 312 µs (+68%) on S1's flings and by 428 µs (+76%) on S7's frames.** Every frame of these is whole damage, so partial redraw saves nothing on them, and the hash of the packed instances (stage 3 task 4, hashing while packing) and the region work are spent on every frame. The report and `frames=` lines of every run are `raw/2026-11-29-poco-stage3-live.tsv`.

## D. Gate D (`scripts/measure.sh debug`)

The renderer property empty (stages 0b and 1 on) against `partial=1`, alternating; the third "on" run stopped before its input because the notification shade had the focus (`measure.sh` refuses to send input then), so the "on" arm has two runs.

| Run | Arm | PSS settled | GPU settled | Render average (List flings, 10 `frames=120` lines) | `idle_no_frames` |
| --- | --- | --- | --- | --- | --- |
| 1 | off | 107,519 KB | 80.5 MiB | 308 µs | PASS |
| 1 | on | 108,819 KB | 80.5 MiB | 484 µs | PASS |
| 2 | off | 107,507 KB | 80.5 MiB | 300 µs | PASS |
| 2 | on | 106,908 KB | 80.5 MiB | 451 µs | PASS |
| 3 | off | 105,821 KB | 80.5 MiB | 325 µs | PASS |

Settled memory: level within the runs' spread (off 105,821 to 107,519 KB; on 106,908 and 108,819), GPU memory the same. **Render time on the List flings: about 308 µs off against about 468 µs on (+52%, +160 µs)**, above gate D's bound of +10% or +50 µs. The debug build's render times are lower than part C's release figures because part C also runs the frame report's GPU timestamps; the rise is there in both.

## What this means for stage 3

On frames that change whole (scrolling, a page transition), stage 3 as built costs the render thread 160 to 430 µs a frame and saves no GPU time; on frames that change little (S6's spinner, sitting 3) it saves 97.8% of the GPU time. Gate D fails on the List. A way to keep the saving and drop the cost on whole frames (for example, not hashing while the previous frames were whole damage) is a design change for the maintainer; stage 3 stays in the Lab state until then.

## Values changed and restored

Recorded: both renderer properties empty, night mode yes, `user_rotation` 0, rotation lock on (`accelerometer_rotation` 0), screen timeout 600,000 ms, the gallery the release build of `68ea80b9`'s tree. Changed: night mode (no for the light pass, then yes), `user_rotation` (1, 2, 0), `debug.framebind.renderer` and `debug.framebind.frame_stats` (each part), the installed gallery (`measure.sh` installed the debug APK), `/sdcard/fb-ui.xml` (each dump, removed). Restored and read back: night mode yes, `user_rotation` 0, rotation lock on, both properties empty, screen timeout 600,000 ms, thermal status 0; the release build of the same tree installed again. The notification shade was open at the end (it took the focus during part D's last run); it was left as it was.
