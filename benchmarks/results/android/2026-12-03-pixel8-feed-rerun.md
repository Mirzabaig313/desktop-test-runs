# The card feed and the transition again, three apps: Pixel 8 through Firebase Test Lab, probe 8, 2026-12-03

Why: the feed's CPU rails in [the probe 8 rerun of 2026-12-02](2026-12-02-pixel8-compositor-per-frame.md) spread from 240.5 to 409.0 mW across the gallery's two arms, and its GPU rails read 13.1 mW against Compose's 11.2. This run repeats probe 8 unchanged to settle both. `scripts/lab-energy.sh --probe 8`, its lab module built from commit `d46e1aac` in a separate copy, so no uncommitted lab change ran, started with `--async`: Test Lab run, 13 test cases passed, 0 failed. Device: `shiba` (Pixel 8), Android 16, SDK 36, a user build; the probe found the three animation scales at 0, set them to 1 for the run and restored them. Builds: the gallery's release build of 2026-12-03 (the dialog's Material motion, commit field `13c16bd4-dirty`; the feed and the transition are as in `6f53c0d0`), the Compose and Flutter twins' release builds of 2026-11-30. 12 arms of 40 s, each app and screen twice, the second pass backwards. Output `raw/2026-12-03-pixel8-probe8c-report.txt`.

**Correction, 2026-12-04:** the gallery's arms in this run ran with the frame report on (`report` unset; the probes set only `open=`, and the gallery turns its report on itself), so the gallery's numbers here include the report's cost, which is not measured; the twins paid nothing for it. The old numbers below are not rewritten.

## Per arm (mW, average over the window)

| Arm | App and screen | Pass | GPU | CPU | Memory | All rails |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Framebind, feed | 1 | 12.5 | 376.1 | 126.7 | 1,496.7 |
| 2 | Compose, feed | 1 | 10.4 | 302.8 | 110.5 | 1,495.6 |
| 3 | Flutter, feed | 1 | 14.0 | 319.2 | 118.0 | 1,669.8 |
| 4 | Framebind, transition | 1 | 10.5 | 207.2 | 94.2 | 1,297.4 |
| 5 | Compose, transition | 1 | 9.0 | 269.5 | 98.4 | 1,491.4 |
| 6 | Flutter, transition | 1 | 13.9 | 234.3 | 103.6 | 1,593.4 |
| 7 | Flutter, transition | 2 | 14.2 | 220.6 | 99.2 | 1,311.9 |
| 8 | Compose, transition | 2 | 9.7 | 265.6 | 96.6 | 1,508.2 |
| 9 | Framebind, transition | 2 | 11.3 | 204.1 | 89.3 | 1,615.8 |
| 10 | Flutter, feed | 2 | 15.2 | 205.7 | 89.9 | 1,294.5 |
| 11 | Compose, feed | 2 | 9.8 | 224.2 | 91.0 | 1,373.0 |
| 12 | Framebind, feed | 2 | 11.1 | 196.2 | 91.6 | 1,499.1 |

## What it shows

- **The first arms of a run read high, for every app.** The three feed arms of the first pass (arms 1 to 3, the first two minutes after the apps are installed) read 376.1, 302.8 and 319.2 mW of CPU; the same three in the second pass (arms 10 to 12) read 196.2, 224.2 and 205.7. Their memory rails fall the same way (126.7, 110.5, 118.0 against 91.6, 91.0, 89.9). The transition arms, in the middle of the run, agree between passes within 15 mW. The gallery's arm is always the run's first, so its feed median carries the most of this. Probes 3 to 5 and the 2026-12-02 rerun showed the same first-arm reading; it is the run's start, not the gallery. Not identified: what the phone does then (the install's compilation, a governor ramp, the screen's first minutes). A probe that starts with an unmeasured warm-up arm removes it; not built.
- **Feed CPU, the late pass (arms 10 to 12):** Framebind 196.2, Flutter 205.7, Compose 224.2 mW: the gallery the lowest. The medians over both passes (286.2, 262.5, 263.5) are inside each other's spread and read nothing.
- **Feed GPU:** Framebind 11.8 mW (11.1 and 12.5), Compose 10.1 (9.8 and 10.4), Flutter 14.6 (14.0 and 15.2). **Behind Compose by 1.7 mW (17%), beyond the spread**; ahead of Flutter by 2.8 mW. The 2026-12-02 rerun read the same order (13.1, 11.2, 13.5).
- **Transition GPU:** Framebind 10.9, Compose 9.3, Flutter 14.1 mW: **behind Compose by 1.5 mW (16%), beyond the spread**, ahead of Flutter (2026-12-02: 11.1, 9.2, 14.3). The GPU is under 1% of the all-rails power in every arm.
- **Transition CPU:** Framebind 205.6, Compose 267.5, Flutter 227.4 mW: **ahead**, beyond the spread (23% under Compose, 10% under Flutter), as on 2026-12-02.
- **The app's CPU per presented frame** (from `/proc`): feed 5.29 ms against Compose 8.69 and Flutter 6.82; transition 5.07 against 7.66 and 6.33: **ahead on both**. SurfaceFlinger's CPU per presented frame of the app's layer: feed 10.01 against 9.87 and 8.23 ms, transition 9.21 against 8.28 and 9.01; every layer `DEVICE` composed.

## Open after this run

- The GPU rails behind Compose by about 1.5 to 1.9 mW on both screens (rule 17: an open defect; under 1% of the phone's power). The 2026-12-01 card shadow change (`4e90a187`) cut the feed from 14.0 to about 12 mW; what is left is not located.
- A warm-up arm at the start of the arm probes (3 to 8), so the first arm's app is not charged with the run's start.
