# First readings against the native twin (2026-11-16)

These are the first side-by-side readings of the Framebind gallery and its native twin. They are **not baselines** and carry no verdicts:

- Both apps were **debug builds**. A debug build slows the twin's Kotlin more than it slows our Rust (which is built at `opt-level = 2`), so the CPU rows cannot be read as a result.
- Each window was recorded **once**, by a hand-run recorder, before `scripts/compare.sh` was finished. The method needs three runs a side and release builds for a verdict.
- The twin was the build from before its review fixes (scrollbars still on, mixed typefaces, the dim layer's offscreen buffer).

The release baselines will be written to `baselines.md` and the page files of this folder (spec §7). This file stays as the dated record of what the first comparison showed.

## Conditions

| | |
| --- | --- |
| Phone | Xiaomi 2511FPC34I, Android 16, 1268 × 2756, panel modes 30, 60, 90 and 120 Hz |
| Apps | `dev.framebind.gallery` 0.1.0 (debug, commit `05a2980c` plus uncommitted work) and `dev.framebind.nativetwin` (debug) |
| Compile state | both run from the APK (not compiled ahead of time) |
| Phone state | thermal status 0, battery 77% on USB power, night mode on, font scale 0.9 (the phone's own setting; kept and recorded with every run), automatic brightness |
| Frame source | `dumpsys SurfaceFlinger --latency`, polled every 0.5 s and joined by present time; `--timestats` as the cross-check |
| CPU source | `utime + stime` of the process from `/proc/<pid>/stat` at both ends of the window |
| Input | `adb shell input`, with the app checked as the focused window before each one |

## List page: ten flings in 30 seconds

One fling every 3 s, half the screen in 100 ms, the same in both apps.

| Measure | Gallery | Native twin | Note |
| --- | --- | --- | --- |
| Median frame interval while moving | 8.285 ms | 8.286 ms | Both present at 120 frames a second |
| Dropped frames (timestats) | 0 | 0 | |
| Longest interval while moving | 16.8 ms | 16.9 ms | |
| Intervals over 12.5 ms | 46 | 48 | All during the 100 ms drag: `input swipe` sends one move about every 16 ms and both apps draw one frame per move. Not late frames |
| Frames presented | 2,023 | 3,234 | The twin's flings last longer (next two rows) |
| Frames per fling | 202–203 | 323–325 | |
| Fling length | about 1.7 s | about 2.7 s | Scroll physics differ: design differs |
| Frames counted by timestats | 2,021 | 3,238 | Agrees with the join |
| CPU over the window | 12.2 s (40% of one core) | 26.1 s (86% of one core) | Debug builds, and the twin draws 60% more frames: not like for like |
| CPU per presented frame | 6.0 ms | 8.1 ms | Debug builds: not a result |
| Total PSS after the window | 100.7 MB | 101.3 MB | Read on the List page |
| Graphics (EGL + GL mtrack) | 36.5 MB | 35.9 MB | |
| GPU memory | 81.4 MiB | 80.8 MiB | |

The gallery's own log during the window gave `ui_avg_us` 774–894 and `render_avg_us` 314–397 (UI-thread and render-thread work per frame).

## A finger held still on a list row for one second

| Measure | Gallery | Native twin |
| --- | --- | --- |
| Frames presented in the first 150 ms | 11 (one per refresh, from 40 ms to 123 ms after the touch) | 1 (at 129 ms, the pressed colour) |
| Frames from 150 ms to the release | 0 | 0 |
| Frames at the release | 1 | 2 |
| Total | 12 | 3 |

Both apps wait 100 ms before showing a press inside a scrollable. The gallery asked for a frame on every refresh while it waited; the platform waits on a timer. This is a defect in the framework (it breaks "no frame when nothing changes"), found by this comparison. It was fixed the same day (the press delay now waits on a deadline with no frames); these numbers are from before the fix. Rechecked on the phone with the fix: 2 frames (one at 130–145 ms, when the press shows, and one at the release), three times out of three, against the twin's 3.

## One fling, distance and duration

One fling in each app at two swipe speeds; the scroll position is read from the screen's row labels before and after. "Fling" is the distance after the drag itself.

| Swipe | App | Fling distance | Last frame after the release |
| --- | --- | --- | --- |
| 424 dp in 0.11 s | Gallery | 2,353 dp (twice, identical) | 1.65 s |
| 424 dp in 0.11 s | Native twin | 1,944 and 1,940 dp | 3.3 s |
| 212 dp in 0.11 s | Gallery | 699 dp | 1.0 s |
| 212 dp in 0.11 s | Native twin | 950 dp | 2.97 s |

Stock Android's fling (`OverScroller`'s spline with its standard friction) predicts 2,387 dp in 1.61 s at 4,240 dp/s and 716 dp in 0.97 s at 2,120 dp/s. The gallery matches both, so its fling is stock Android's (D-ANIM-03 in [`decisions.md`](../../../docs/decisions.md#d-anim-03)).

The platform list on this phone follows a different curve: its distance is linear in the release speed (about 0.45 s times the speed) and it runs about 3 s whatever the speed, which is an exponential-decay fling with a friction of about 2.2 per second. The phone's maker replaces the platform fling. A probe of the public `android.widget.OverScroller` on the phone gave that same curve (1,965 dp, finished at 2.74 s for the fast swipe's speed), while the platform's friction constant still reads the stock 0.015. The maintainer decided the framework will take its fling from the platform's own scroller on Android (D-ANIM-06 in [`decisions.md`](../../../docs/decisions.md#d-anim-06)); it is not built yet.

## Cold start (one run each)

| Measure | Gallery | Native twin |
| --- | --- | --- |
| `am start -W` TotalTime | 341 ms | 487 ms |
| First presented frame after the system's "Displayed" log line | 23 ms | 33 ms |
| Frames presented in the 1.7 s after the start | 1 | 27 |

The second row is the check that the start-up reading is like for like: the system's "Displayed" time covers the gallery's first Vulkan frame as it covers the twin's first frame. The times themselves are debug-build readings from one run.

## Motion page (gallery only; the twin's page is not built yet)

Five taps on Toggle and five on Run, one every 2 s, in a 20 s window.

| Measure | Gallery |
| --- | --- |
| Frames presented | 1,009, in 10 bursts of 92–109 frames |
| Median frame interval while moving | 8.286 ms |
| Dropped frames (timestats) | 0 |
| Intervals over 12.5 ms | 8, all within the first 7 frames of a burst |

The 8 slow intervals come right after a rest of more than a second, when the panel has dropped to 60 Hz. With this frame source a 16.6 ms interval at 60 Hz cannot be told from a missed refresh at 120 Hz, so they stay counted as missed, with a separate count beside them.

## What the readings changed

- **Frame rate is equal.** Both apps hold 120 frames a second in a list fling with nothing dropped.
- **Memory is equal** on the List page, within 1 MB on every row.
- **Framework defect found and fixed:** frames drawn while a press waits to show (above).
- **Fling length differs, and the cause is the phone:** see "One fling, distance and duration" below.
- **Method:**
  - The pauses between inputs are told from late frames by each input's time on the phone's clock (`dumpsys input` for the event's age, `/proc/uptime` and `dumpsys meminfo` for the clock).
  - CPU is compared per presented frame when the two apps draw different numbers of frames.
  - No frames were lost between polls (61 polls a window, each taking under 0.1 s).
- **"Buffer stuffing" is the phone's, not ours:** timestats marks nearly every frame of both apps as `appBufferStuffingJankyFrames` (2,021 of 2,021 and 3,149 of 3,238). It is not used for a verdict.
- **To look at in the twin:** 25 frames about 1.5 s after its start, where it should be at rest.
