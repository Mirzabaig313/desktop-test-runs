# The feed and the transition after the GPU-gap fixes: Pixel 8 through Firebase Test Lab, probe 8, 2026-12-04

Why: [the 2026-12-03 rerun](2026-12-03-pixel8-feed-rerun.md) read the gallery's GPU rails 1.7 mW over Compose's on the feed and 1.6 mW on the transition. The investigation found three causes: the scroll view's edge bounce drew about 20 frames that moved under half a pixel (fix F1), the gallery's Test Lab arms ran with the frame report on (F2), and the twins' transition drew less than the gallery's (F3). This run measures with all three in. `scripts/lab-energy.sh --probe 8`, Test Lab run, 14 test cases passed, 0 failed (the pin step, the warm-up, 12 arms). Device: `shiba` (Pixel 8), Android 16, SDK 36; the animation scales were found at 0, set to 1 for the run and restored.

Builds, all from a separate copy of commit `1a8509f4`'s successor tree (`d42dac53`) plus F1's three files (`scroll/physics.rs`, `glide.rs`, `view.rs`) as they stood before F1's review fix round:

- The gallery's release build: F1 in; every gallery arm's property starts with `report=0` (F2, `d42dac53`).
- The Compose twin's release build of `d42dac53`: the pushed page on the theme background and the 0.3 black dim over the page below, on the slide's spring (F3).
- The Flutter twin's release build of `d42dac53`: the same dim (its page already had a background).
- The probe: a 120 s unmeasured warm-up arm (the gallery's feed) before the first arm (`1a8509f4`).

Output `raw/2026-12-04-pixel8-probe8d-report.txt`.

## Results, median of 2 arms (mW)

| App and screen | GPU | CPU | Memory | All rails | Presented a second | The app's CPU ms per frame |
| --- | --- | --- | --- | --- | --- | --- |
| Framebind, feed | 10.7 (10.6, 10.8) | **240.3** | 90.7 | 1,371.1 | 12.2 | **5.47** |
| Compose, feed | 10.1 (9.9, 10.3) | 295.1 | 97.8 | 1,463.0 | 12.0 | 8.86 |
| Flutter, feed | 14.3 | 257.1 | 93.0 | 1,400.9 | 13.7 | 7.05 |
| Framebind, transition | 10.9 (10.1, 11.8) | **243.0** | 90.6 | 1,445.4 | 11.3 | **4.72** |
| Compose, transition | 9.7 (9.6, 9.8) | 297.0 | 94.6 | 1,474.8 | 12.2 | 7.85 |
| Flutter, transition | 14.6 | 260.9 | 99.5 | 1,469.9 | 15.2 | 6.42 |

- **Feed GPU: the gap to Compose falls from 1.7 to 0.6 mW** (+5.8%, beyond the two arms' spread of 0.2 and 0.4 mW). The gallery presents 12.2 frames a second against Compose's 12.0, where it presented 13.9 against 12.3 before F1: the extra frames are gone, and what is left is the cost per frame (about 5% over Compose's, as the investigation found). Ahead of Flutter by 3.6 mW.
- **Transition GPU: 10.9 against 9.7 mW** (+1.2 mW, inside the spread: the gallery's two arms read 10.1 and 11.8). The twin's dim (F3) raised Compose from 9.3 to 9.7 mW. By the spread rule the transition reads level; by the medians the gallery is 12.6% over Compose's per frame, which the investigation's F5 (locating the cost per frame) addresses. Ahead of Flutter by 3.6 mW.
- **CPU:** the gallery's rails are the lowest of the three on both screens (feed 240.3 against 295.1 and 257.1; transition 243.0 against 297.0 and 260.9, beyond the spread against Compose's), and its CPU per presented frame is the lowest (feed 5.47 against 8.86 and 7.05 ms; transition 4.72 against 7.85 and 6.42).

## The first arms, after the warm-up

With the gallery's 120 s warm-up, the gallery's first arm reads 266.1 mW of CPU against its second arm's 214.5 (on 2026-12-03, without the warm-up: 376.1 against 196.2). The Compose twin's first arm, the run's second, now reads highest: 341.0 against 249.3, with its memory rail 105.9 against 89.7. Each app's first arm carries a cost of its own, most of all the Compose twin's, whose code runs from a fresh install: the probe installs the APKs and does not compile them, where `scripts/compare.sh` runs `cmd package compile -m speed -f` on every app before it measures. Not identified on this data alone; the next change to the probes compiles every app before the run, as `compare.sh` does.

## Open after this run

- The feed's 0.6 mW and the transition's 1.2 mW are cost per frame: the investigation's F4 (the dim drawn as pre-darkened colours, a new public name) and F5 (locate the remaining cost per frame).
- The probes compile every app (`cmd package compile -m speed -f`) before the first arm, so no app's first arm carries its compilation.
- The compile step is built (2026-12-04): the brightness step of every arm probe runs `cmd package compile -m speed -f` for each app of the run before the warm-up, and the reports print each compile's status; no run has used it.
- F1's review fix round (a short first frame, the swipe row and the snackbar on the same rule) is not in this build; it adds back frames only where a bounce is large enough to see.
