# The glass bar against Jetpack Compose on the test phone, 2026-12-26

Task 12, the Android half, of the glass plan. Ten flings of the List page's rows under a floating glass bar, in 40 s. Framebind takes less than half of Compose's processor time for each frame (4.49 against 9.62 ms) and about 12 MB less memory. The GPU memory is level, and neither side stalls. **Behind Compose:** late frames at the start of a fling, 13 against 2 in 50 flings, and the native heap, 20.2 against 13.8 MB. The GPU time is not comparable.

**Setting.** Poco 2511FPC34I (Mali-G720 MC8, 120 Hz, 1,268 x 2,756 px), Android 17, on the USB cable, font scale 0.9, dark, brightness automatic, thermal status 0, release against release, the two apps in turn. `scripts/compare.sh run page:glass --apps gallery,compose --runs 6`, then `page:glass-gpu` with `--runs 4`.

**The builds.** The raw rows say commit `88c3841e9`: the script writes the repository's HEAD at the time of the run, not what an app was built from. The gallery's APK was built from `3ffad9a7c`. The twin was built from `88c3841e9` and the lines of its Glass page, which were not committed then (tree `01941c3e`).

**The rounds.** Five of six count. The script has no warm-up round: it left out round 1 because Compose's frame record may have lost frames there (`invalid lost-frames`). In that round the gallery's own run was valid and had the longest gap of the sitting, 66.5 ms, as its one late frame; its cause is not known. With round 1 the medians of the first table move by less than 5 %, and the medians of the late frames do not change.

## Processor, frames and memory

Median of five rounds, lowest to highest in brackets.

| Measure | Compose | Framebind | Verdict of `compare.sh` |
| --- | --- | --- | --- |
| Processor time a frame | 9.62 ms (9.60 to 9.70) | 4.49 ms (4.24 to 4.57) | ahead |
| Processor in total, of one core | 47.9 % (47.6 to 48.7) | 35.3 % (33.9 to 36.1) | design differs: frames drawn |
| Frames drawn | 2,021 | 3,214 | |
| Late frames (missed refreshes) | 12 (11 to 15) | 1 (0 to 7) | design differs: rest length |
| Late frames of all frames drawn, five rounds together | 61 of 10,112 (0.60 %) | 13 of 16,058 (0.08 %) | |
| of these, at the start of a fling | 2 | 13 | |
| Longest gap in motion | 25.0 ms (25.0 to 33.3) | 24.9 ms (8.6 to 25.0) | |
| Stalls | 0 | 0 | level |
| Interval between frames, average | 8.37 ms | 8.31 ms | level |
| Memory (PSS) | 96.4 MB (90.8 to 102.2) | 84.4 MB (80.7 to 86.3) | ahead; hardware acceleration differs |
| GPU memory | 73.9 MB | 74.1 MB | level; hardware acceleration differs |
| Native heap | 13.8 MB (5.1 to 14.5) | 20.2 MB (14.5 to 20.5) | |
| Java heap | 15.3 MB (12.5 to 17.0) | 3.2 MB (2.9 to 3.3) | |

A MB of PSS or heap is 1,000 of `meminfo`'s kB; a MB of GPU memory is 1,000,000 bytes.

## GPU time a frame

Median of four rounds of `page:glass-gpu`. **No verdict:** the two figures are not the same measure.

| Measure | Compose | Framebind | Framebind, the glass pass alone |
| --- | --- | --- | --- |
| Middle frame (p50) | 4 ms | 1.79 ms | 0.64 ms |
| p90 | 6 ms | 1.86 ms | 0.69 ms |
| p99 | 8 ms | 1.91 ms | 0.73 ms |

Compose's figure (HWUI's, in steps of 1 ms, over every frame) runs from the swap call to the GPU's fence, so it holds the wait before the GPU starts. Framebind's is the time between two timestamps on the GPU, from 20 sampled frames a round, so its p99 is the largest sample. This favours Framebind.

## What makes the two unequal

| Difference | Favours |
| --- | --- |
| Compose's list comes to rest sooner after a fling: 20.7 s of rest in the window against 11.8 s, 2,008 judged intervals against 3,187. So the processor total and the plain count of late frames cover fewer frames of Compose's | Compose |
| Compose's bar blurs only what lies under it, with a tint and a rim. Framebind's also has the lens, the tone curve and the glow, and reads the page past the bar's edge | Compose |
| The gallery starts in the Soft look, so the script goes through Home and the Lab page to the Glass List, and both stay in memory. The twin opens its page alone | Compose |
| The twin's rows have Material's `SwipeToDismissBox` with a red box under every row, drawn also when nothing is swiped. The gallery paints its red only during a swipe. The cost is not measured | Framebind |
| HWUI's GPU time holds the wait before the GPU | Framebind |

## What is behind

- **The start of a fling.** All 13 late frames of Framebind came among the first 8 frames after a rest: 1, 0, 1, 7 and 4 in the five rounds. Compose had 2 there, and its other 59 during the motion. The display may still be at its resting rate at that moment, for both apps. It is the known open defect of the first frames of a fling ([`status.md`](../../../docs/status.md), "Baseline defect"); whether glass adds to it is not measured. The computer that ran the script was busy (load average 28 in the mean, 78 at most), but during the round with 7 it was at 3 to 5, so that does not explain it.
- **The native heap**, by 6.4 MB. The Java heap is 12.1 MB smaller, and the memory in total is less. Framebind keeps its views and text in the native heap, Compose most of its own in the Java heap; what the two kept pages take of it is not measured.
- **The longest gap** is level in the median. The 66.5 ms gap of the round left out is the worst of the sitting on either side.

By rule 17 the start of a fling stays open until it is level or the maintainer accepts it.

**Not measured:** energy, the glass weight of the cost model, Clear and Blur, a light theme, photos under the bar, and any other phone. The iPhone and Mac half of task 12 is open.

Raw rows, as the script wrote them: [`raw/2026-12-26-compose-page-glass.tsv`](raw/2026-12-26-compose-page-glass.tsv) and [`raw/2026-12-26-compose-page-glass-gpu.tsv`](raw/2026-12-26-compose-page-glass-gpu.tsv).
