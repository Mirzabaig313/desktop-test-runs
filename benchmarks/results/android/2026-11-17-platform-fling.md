# The platform's fling: proof on the phone (2026-11-17)

The device proof of the platform fling (plan task 7, spec §10.3, decision [D-ANIM-06](../../../docs/decisions.md#d-anim-06)): the gallery's list fling, run by the phone's own `OverScroller`, against the native twin's `ListView`.

These are **debug readings**, as the budget's baselines are. They are not release baselines: a debug build slows the twin's Kotlin more than it slows our Rust, so the CPU rows are not a release result. Release baselines follow R-DX-7's method.

## Result

| Step | Pass rule | Result |
| --- | --- | --- |
| 1. Fling distance and duration | at each of three speeds, median distance within 5% of the twin's and last frame within 100 ms of the twin's | **Pass**: within 1.4% and within 24 ms at every speed |
| 2. The budget | `frames=120`, `ui_avg_us` under 1,000; settled memory within 3 MB of 102 MB PSS and 82 MB GPU memory | **Pass**: `frames=120`, `ui_avg_us` 501 to 946; settled 102.5 MB PSS, 82.4 MiB GPU memory |
| 3. Against the twin | CPU per presented frame, frames per fling, dropped frames; frames per fling behind the twin's starts plan task 9 | **Pass**: fewer frames than the twin, no dropped frames, CPU per frame ahead. Task 9 is not needed |
| 4. The look | by eye | **Not done by eye.** Scripted checks only (below); the maintainer's look is to do |

## Conditions

| | |
| --- | --- |
| Phone | Xiaomi 2511FPC34I, Android 16, 1268 × 2756, density 520 (3.25) |
| Apps | `dev.framebind.gallery` 0.1.0 (debug, commit `a659f03e` plus the Kotlin host of plan task 6, committed afterwards as `0348632e`) and `dev.framebind.nativetwin` 0.1.0 (debug, the build of 2026-11-16 with its review fixes: no scrollbars) |
| Compile state | step 1 and `measure.sh`: both run from the APK as installed. Step 3 and the settled readings: after `compare.sh`'s own install and compile step; the raw rows record the filter `verify`, except the gallery's first `page:list` run, whose `compile_filter` is empty |
| Phone state | thermal status 0 before and after, battery 78 to 79% on USB power, night mode on, font scale 0.9 (the phone's own setting), brightness as the phone had it |
| Frame source | `dumpsys SurfaceFlinger --latency`, polled and joined by present time; `--timestats` as the cross-check in step 3 |
| Input | `adb shell input swipe`, with the app checked as the focused window before each one |
| Raw rows | [`raw/2026-11-17-platform-fling-flings.tsv`](raw/2026-11-17-platform-fling-flings.tsv), [`raw/2026-11-17-platform-fling-page-list.tsv`](raw/2026-11-17-platform-fling-page-list.tsv), [`raw/2026-11-17-platform-fling-settled.tsv`](raw/2026-11-17-platform-fling-settled.tsv) |

## 1. One fling, distance and duration

One swipe up the List page's middle in 100 ms, from a cold start of the app each time, three runs a side, the two apps in turn. The scroll position is read from a row label and its bounds in a UI dump before the swipe and after the list is quiet (72 dp rows; the third label from the top, because the first can be cut by the list's edge). "Fling" is the change in position less the swipe's own length. The release is placed on SurfaceFlinger's clock from `dumpsys input` (uncertainty 30 to 40 ms per run); the last frame is the newest present time in `--latency` polls every 0.25 s until six polls in a row show nothing new. No poll join was suspect.

| Swipe (release speed) | App | Fling distance, three runs (dp) | Median | Last frame after the release, three runs (ms) | Median | Frames after the release |
| --- | --- | --- | --- | --- | --- | --- |
| 212 dp (2,120 dp/s) | Gallery | 959.6, 959.6, 957.5 | 959.6 | 2,310, 2,301, 2,314 | 2,310 | 277, 277, 277 |
| 212 dp (2,120 dp/s) | Native twin | 959.7, 969.6, 972.0 | 969.6 | 2,318, 2,320, 2,314 | 2,318 | 279, 279, 279 |
| 424 dp (4,240 dp/s) | Gallery | 1,926.7, 1,931.0, 1,931.0 | 1,931.0 | 2,635, 2,635, 2,631 | 2,635 | 316, 316, 317 |
| 424 dp (4,240 dp/s) | Native twin | 1,910.5, 1,917.3, 1,953.3 | 1,917.3 | 2,645, 2,650, 2,644 | 2,645 | 320, 319, 318 |
| 636 dp (6,360 dp/s) | Gallery | 2,900.0, 2,900.0, 2,887.0 | 2,900.0 | 2,807, 2,806, 2,801 | 2,806 | 337, 337, 337 |
| 636 dp (6,360 dp/s) | Native twin | 2,939.7, 2,872.3, 2,969.3 | 2,939.7 | 2,830, 2,830, 2,830 | 2,830 | 341, 341, 341 |

| Swipe | Gallery against twin, distance | Gallery against twin, last frame |
| --- | --- | --- |
| 212 dp | 1.0% shorter | 8 ms earlier |
| 424 dp | 0.7% longer | 10 ms earlier |
| 636 dp | 1.4% shorter | 24 ms earlier |

Beside them:

- The scroller probe of 2026-11-16 (spec §1): `finalY` 3,181 px (979 dp) at 6,890 px/s (2,120 dp/s) and 6,386 px (1,965 dp) at 13,780 px/s (4,240 dp/s). The probe did not fling at 6,360 dp/s.
- Probe P5 of 2026-11-16, the twin alone (spec §10.2): 982 dp and 2.32 s, 1,974 dp and 2.63 s, 2,906 dp and 2.83 s.
- Before this work ([first readings](2026-11-16-first-readings.md)): the gallery flung 2,353 dp in 1.65 s for the 424 dp swipe and 699 dp in 1.0 s for the 212 dp swipe, on the in-tree spline.

The gallery's distances vary less between runs than the twin's (at most 13 dp against at most 97 dp).

## 2. The budget

`scripts/measure.sh debug` on the gallery (its output was not kept; the figures below are not in `raw/`; `compare.sh`'s rows support the budget on their own: `host_frames_min` 120 and `ui_avg_us` 684, 764 and 680 in its three `page:list` runs):

- Every `frames=` line during the List flings reads `frames=120`; `ui_avg_us` 501 to 946, `ui_p99_us` 1,582 to 3,288, `render_avg_us` 307 to 404 (the last ten lines of the run).
- Idle with no frames: pass (0 `frames=` lines during a 3 s long press and 1 s after). No crashes.
- On the List page: graphics 23,433 KB (EGL mtrack) and 14,044 KB (GL mtrack), GPU memory 86,368,256 bytes (82.4 MiB), PSS 99,784 KB while animating and 107,133 KB idle. These are not the settled state.

Settled (the home screen after the List page and three flings), `scripts/compare.sh run settled`, three runs a side:

| Measure | Gallery (median, spread) | Native twin (median, spread) |
| --- | --- | --- |
| Total PSS | 102,490 KB, 2,970 | 102,830 KB, 2,031 |
| GPU memory | 86,441,984 bytes (82.4 MiB), 0 | 84,566,016 bytes (80.6 MiB), 69,632 |
| EGL mtrack | 23,433 KB, 0 | 23,433 KB, 0 |
| GL mtrack | 14,116 KB, 0 | 12,284 KB, 68 |

The gallery's GPU memory and GL mtrack read above the twin's, as in the first readings; the script marks both "behind; hardware acceleration differs". This work did not change them (82.4 MiB settled before, 86,437,888 bytes in the P2 plan, "Task 8: proof on the phone (2026-11-15)"; 82.4 MiB after, 86,441,984 bytes).

## 3. The List page against the twin

`scripts/compare.sh run page:list --apps gallery,twin --variant debug --runs 3`: ten flings in a 30 s window, medians of three runs.

| Measure | Gallery (median, spread) | Native twin (median, spread) | The script's verdict |
| --- | --- | --- | --- |
| Frames in the window | 3,198, 11 | 3,227, 9 | |
| Mean frame interval while moving | 8.29 ms, 0.01 | 8.29 ms, 0 | level |
| 99th percentile interval | 8.42 ms, 0.02 | 8.46 ms, 0.03 | design differs: input pacing |
| Dropped frames (timestats) | 0, 0 | 0, 0 | |
| Missed refreshes | 1, 1 | 0, 1 | design differs: input pacing |
| Longest interval | 16.57 ms, 32.77 | 8.69 ms, 16.19 | |
| Stalls | 0, 0 | 0, 0 | level |
| Time in motion | 26,835 ms, 25 | 26,992 ms, 41 | |
| CPU | 48.7% of one core, 4.0 | 68.6%, 1.3 | design differs: frames drawn |
| CPU per presented frame | 6.18 ms, 0.48 | 8.64 ms, 0.13 | ahead |
| `ui_avg_us` (the host's own line) | 684, 84 | | |

- **Frames per fling:** the gallery draws fewer frames than the twin, here (3,198 against 3,227 in ten flings) and in step 1 (277, 316 and 337 against 279, 319 and 341 after one release). The spec's estimate of about 13 extra frames per fling in the tail (§8.2) did not show. Plan task 9 does not run.
- **Missed refreshes:** the gallery's median is one in about 3,200 frames against the twin's none, and the longest interval in the three gallery runs was 8.56, 41.33 and 16.57 ms (the twin's: 24.84, 8.69 and 8.65 ms). The script reads both as input pacing (a gap at a swipe, not inside a fling).
- **CPU over the window** rose against the first readings (40% of one core then, 48.7% now) because the flings now last as long as the twin's; per presented frame the gallery reads 6.18 ms against 8.64 ms (6.0 against 8.1 ms in the first readings). Debug builds.

## 4. The look

Not looked at by eye in this run. Scripted in the gallery, with the crash log read afterwards (0 crash lines, 0 fatal or panic lines); the scripted checks' output was not kept, so the figures below are not in `raw/`:

- **A fling into the top end:** a 424 dp fling up (to 2,289 dp), then a 585 dp fling down, which carries further than the way back. The list ends at its start position exactly (the same row label at the same bounds as before the first fling). 246 frames in that fling and its bounce, 2 intervals over 12 ms.
- **A touch during a fling:** a finger put down about 0.6 s into a 636 dp fling stops the list (the same position 2 s later), and the List page stays open (no tap).

Not checked: a fling into the bottom end, a horizontal strip, an accessibility page during a fling, the first frames after a real finger's release, and how the start, the end, the edge hand-over and the throw-back look.
