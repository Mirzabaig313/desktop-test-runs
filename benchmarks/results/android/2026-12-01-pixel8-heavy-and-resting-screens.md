# Heavy screens against Compose and Flutter, and resting screens: Pixel 8 through Firebase Test Lab, probes 5 and 6, 2026-12-01

The energy of the three heavy screens (S2 card feed, S3 stacked sheets with a dialog, S7 page transition) in the gallery and in the Compose and Flutter twins, and of resting screens (a still List, S6's spinner with and without partial redraw), after [probe 3](2026-11-30-pixel8-energy-ab.md) measured the List and [probe 4](2026-11-30-pixel8-cpu-breakdown.md) the CPU split. Device: `shiba` (Pixel 8), Android 16, SDK 36, a user build, in Firebase Test Lab. APKs: the gallery's release build of 2026-11-30 (`fdde581d`: stages 0b, 1 and 2 at their defaults, the frame report off, lab keys `open=s2|s3|s6|s7`), the Compose and Flutter twins' release builds of 2026-11-30 with their Feed, Sheets and Transition pages (opened with `--es open feed|sheets|transition`). Read by `bun scripts/lab-energy-cpu-report.ts`; outputs `raw/2026-12-01-pixel8-probe5-report.txt` and `raw/2026-12-01-pixel8-probe6-report.txt`.

**Correction, 2026-12-04:** the gallery's arms in this run ran with the frame report on (`report` unset; the probes set only `open=`, and the gallery turns its report on itself), so the gallery's numbers here include the report's cost, which is not measured; the twins paid nothing for it. The old numbers below are not rewritten. The words "the frame report off" below are wrong.

## Probe 5: the heavy screens

`scripts/lab-energy.sh --probe 5 --run`, Test Lab run, test time 1,539 s, 19 test cases passed (an earlier start recorded no results). 18 arms of 50 s, two passes (the second backwards), each app once early and once late. Workloads, one cycle every 4 s, tap positions found before the window with accessibility on, the window without it: feed, the feed swipes of probe 4 (60% to 40% of the height in 300 ms, up and down in turn); sheets, tap "Done" (the dialog opens over the sheet), 2 s, tap "Close", 2 s; transition, tap the first card's "Open" (the text page is pushed), 2 s, the Back key, 2 s. Every arm: all input events accepted, thermal status 0 before and after, the end state checked (the feed or sheet with "Card 1" shown, no dialog).

Median of 2 arms, in mW (CPU times are per 50 s window, from `/proc`):

| Screen | Part | Framebind | Compose | Flutter |
| --- | --- | --- | --- | --- |
| Feed | GPU | 14.0 | **7.2** | 12.0 |
| | CPU rails | 331.8 (419.3 and 244.3) | 264.5 | 257.6 |
| | memory | 105.7 | 90.7 | 90.3 |
| | app CPU time | **2,845 ms** | 4,910 ms | 3,445 ms |
| | compositor CPU time | 5,555 ms | 5,490 ms | **4,975 ms** |
| Sheets | GPU | **2.2** | 3.2 | 4.1 |
| | CPU rails | **206.0** | 239.4 | 231.9 |
| | memory | **75.5** | 88.8 | 81.4 |
| | app CPU time | **320 ms** | 1,190 ms | 1,150 ms |
| | compositor CPU time | **1,030 ms** | 2,510 ms | 1,690 ms |
| Transition | GPU | 11.3 | **2.8** | 3.8 |
| | CPU rails | 250.0 | 232.5 | **225.0** |
| | memory | 91.0 | **78.4** | 80.3 |
| | app CPU time | 3,220 ms | 1,490 ms | **1,105 ms** |
| | compositor CPU time | 5,300 ms | **1,475 ms** | 1,685 ms |

Android's per-app estimate, mAh per window: feed 0.074 / 0.094 / 0.084, sheets 0.0075 / 0.027 / 0.027, transition 0.068 / 0.043 / 0.022 (Framebind / Compose / Flutter).

- **Sheets:** Framebind is ahead of both on every part, beyond the spreads (CPU rails -14% and -11%, app parts -6% and -12% of all rails; app CPU time a quarter of the twins').
- **Feed:** Framebind's app uses the least CPU time (42% under Compose, 17% under Flutter), and its CPU rails read 244.3 mW in its second arm against 257.1 to 271.8 for Compose; its first arm, the first of the run, read 419.3 mW, as the run's first arms did in probes 3 and 4 (not explained). Its GPU power is about twice Compose's (14.0 against 7.2 mW) and its memory power 16% higher: behind on GPU and memory. Whether the apps drew the same number of frames is not recorded by this probe.
- **Transition:** Framebind is behind on every part: its app and the compositor work about as much as on S6's always-animating spinner (below), against a fraction of that for the twins, which points to frames drawn while nothing moves between transitions. Under investigation (rule 11: no frame at rest).

## Probe 6: resting screens

`--probe 6`, started with `--async` (a Test Lab run). 12 arms of 60 s, no input, three passes in rotating order: **rest** (the gallery's List, still), **S6** (`open=s6`: the card feed at rest with a 24 dp spinner, the defaults), **S6r** (`open=s6,depth=0`: stage 2 in runs), **S6p** (`open=s6,depth=0,partial=1`: runs plus stage 3's partial redraw). Every arm: thermal status 0, the end state right.

| Arm | GPU | CPU rails | memory | display | app CPU time | compositor CPU time |
| --- | --- | --- | --- | --- | --- | --- |
| rest | 1.2 | 181.2 | 79.7 | 239.9 | 20 ms | 80 ms |
| S6 | 14.5 | 234.6 | 98.9 | 253.5 | 3,180 ms | 4,990 ms |
| S6r | 14.6 | 237.9 | 98.4 | 253.4 | 3,170 ms | 5,000 ms |
| S6p | 10.0 | 236.1 | 98.4 | 253.3 | 3,390 ms | 5,060 ms |

- A spinning 24 dp spinner costs about as much as flinging the List: over the still List, +13.3 mW GPU, about +53 mW CPU and +19.2 mW memory, because the whole frame is drawn and presented at 120 Hz.
- Stage 3 (partial redraw) lowers S6's GPU power by 31% (14.6 to 10.0 mW, beyond the spread) and changes neither CPU nor memory power: about 4.6 mW of the screen's roughly 370 mW of app parts. This is the "worth" check that the pause of stage 3 (2026-11-30) asked for: small next to the CPU and presentation cost of drawing at 120 Hz.
- S6r against S6: no difference (depth against runs on this resting frame).

## Correction (2026-12-02)

The transition rows above do not compare the apps' transitions. [Probe 8](2026-12-02-pixel8-compositor-per-frame.md) counted the twins' presented frames on the same workload: about 3 a push-and-pop cycle, so the twins pushed and popped their pages without motion, most likely because the Test Lab phone runs with Android's animations off, which the twins follow and the gallery's navigator does not read. The host check of the same day found the gallery at rest between transitions. The sheets rows compare a dialog without motion in every app (the gallery's dialog had none then). The feed and the resting screens stand.
