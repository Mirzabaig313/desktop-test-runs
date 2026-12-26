# The transition with the dim drawn as a darken: Pixel 8 through Firebase Test Lab, probe 9, 2026-12-05

Why: task 7 of fix F4 (plan, design), the device proof. [Probe 9 of 2026-12-04](2026-12-04-pixel8-probe9-transition.md) left the gallery's transition at 1.36 times the Compose twin's GPU energy per presented frame, and [the run with the dim off](2026-12-04-pixel8-probe9-no-dim.md) at 1.02, so the navigator's blended dim carried the gap. Since `26bb1b18` the navigator darkens the page below (`Visual::darken`) instead of drawing a translucent black layer over it; task 6 of the plan predicted 1.03 when the part of the darkened page under the pushed page is rejected by the depth test, and 1.37 if it is not.

`scripts/lab-energy.sh --probe 9`, unchanged, Test Lab run, 14 test cases passed, 0 failed. Device: `shiba` (Pixel 8), Android 16, SDK 36; the animation scales were found at 0, set to 1 for the run and restored; both apps compiled with `-m speed -f` (exit 0); a 120 s warm-up of `Gtransition`, not measured. 12 arms of 40 s in three passes. Builds: the gallery's release build of `6339cd09` (the darken; `report=0` in every gallery arm); the Compose twin's release build of `d42dac53`, the same APK as probe 9 of 2026-12-04 (it keeps its blended dim). Output `raw/2026-12-05-pixel8-probe9-dim-report.txt`; per-frame energy with the floor of 1.13 mW.

## Results, median of 3 arms

| Arm | GPU mW | GPU mJ per presented frame | Presented frames a second | CPU mW | Memory mW | Display mW |
| --- | --- | --- | --- | --- | --- | --- |
| Framebind (`report=0,open=s7`) | 9.4 (8.8 to 9.6) | **0.735** (0.679 to 0.753) | 11.3 | **189.0** | 86.9 | 268.7 |
| Framebind, `depth=0` | 9.8 (9.3 to 9.9) | 0.764 (0.733 to 0.783) | 11.2 | 187.8 | 88.8 | 268.2 |
| Framebind, `opaque=0` (control) | 19.4 (18.9 to 21.5) | 1.614 (1.582 to 1.804) | 11.3 | 187.0 | 88.2 | 268.7 |
| Compose | 9.8 (9.5 to 10.3) | 0.720 (0.699 to 0.765) | 12.0 | 209.2 | 91.8 | 264.6 |

- **Level with the Compose twin on the GPU in this run,** by design §11's rule (the gallery's median at or under the twin's highest arm): 0.735 against 0.720 mJ a presented frame (1.02; the twin's arms 0.699 to 0.765), GPU power 9.4 against 9.8 mW (the twin's highest arm 10.3). With the blended dim the same probe read 1.36 (0.686 against 0.503 mJ); with the dim off, 1.02. The darken keeps the look within one level of the blended dim (`3c69fae0`, `26bb1b18`).
- **One run, with the twin far from its earlier readings.** The ratio within a run is the agreed measure, but the absolute readings moved between runs: the twin read 43% more than on 2026-12-04 (0.720 against 0.503 mJ), the gallery's own `opaque=0` control 8% more. The gallery's default arm over its control is 0.460 with the blended dim, 0.424 with the dim off and 0.455 with the darken, so by its own control the gallery saved little in this run; the move from 1.36 to 1.02 rests largely on the twin's higher reading. A second run, or one with the blended-dim build beside the darken in the same matrix, is needed before the gap is called closed.

| Run | Gallery default arm, mJ (GPU mW) | Compose twin, mJ (GPU mW) | Gallery `opaque=0`, mJ |
| --- | --- | --- | --- |
| 2026-12-04, blended dim | 0.686 (8.9) | 0.503 (7.2) | 1.490 |
| 2026-12-04, dim off | 0.590 (7.8) | 0.579 (8.1) | 1.392 |
| 2026-12-05, darken | 0.735 (9.4) | 0.720 (9.8) | 1.614 |

- **The model's two bounds are not settled by this run.** The default arm (1.02) sits near the bound in which the darkened page's part under the pushed page is rejected by the depth test (1.03), but the `depth=0` arm, which draws in paint order with no depth test and so shades that part, reads 0.764 mJ (1.06 times the twin), not about 1.37. What the run supports is narrower: the model's price of flat overdraw is higher than this GPU's cost of it; which mechanism makes it cheap is not shown.
- **CPU: ahead,** 189.0 against 209.2 mW (−9.6%, beyond the spread); the app's own CPU per presented frame 4.68 against 5.58 ms; the compositor's 10.42 against 9.92 ms a frame, every layer composed by the hardware (`DEVICE`) in both apps. No frame dropped in any arm.
- **Display: +4.1 mW (+1.6%, beyond the spread).** On an OLED panel display power follows the light emitted, so the gallery's frames emit slightly more light than the twin's over the window; GPU work does not enter this rail. Not explained in this run: the two apps present different frame counts (11.3 against 12.0 a second) and their pages differ in content. Open.
- **`depth=0` reads 4% dearer than the default arm (0.764 against 0.735),** where in both runs of 2026-12-04 it read cheaper (0.652 against 0.686, 0.554 against 0.590): the sign changed, which fits the darkened page box now sitting in the opaque pass. The opaque path's control (`opaque=0`, 2.20 times) behaves as in the earlier runs.
- **The colour-glyph pipelines on the device:** the captured logcat (it rotated; it holds 4 of the 10 gallery starts) has no renderer warning, and each start reports `depth=1` where the arm asked for depth (the line says `depth=1` only while the depth path has not failed). S7 draws no emoji, so no colour glyph with a factor below 1 was drawn: the emoji check on the phone (below) stays open.

## The confirming run: behind (×1.19)

The same probe again with the same APKs (the probe APKs rebuilt from `b4179a49`, whose `:lab-energy` code is unchanged since `6339cd09`), Test Lab run, 14 test cases passed, 0 failed, the same conditions (animation scales found at 0 and set to 1, both apps compiled, a 120 s warm-up). Output `raw/2026-12-05-pixel8-probe9-dim-run2-report.txt`.

| Arm | GPU mW | GPU mJ per presented frame | Presented frames a second | CPU mW |
| --- | --- | --- | --- | --- |
| Framebind | 7.8 (7.5 to 7.9) | **0.591** (0.563 to 0.599) | 11.2 | **209.5** |
| Framebind, `depth=0` | 7.6 (7.3 to 8.1) | 0.575 (0.554 to 0.619) | 11.3 | 209.3 |
| Framebind, `opaque=0` (control) | 20.0 (18.9 to 20.8) | 1.686 (1.585 to 1.751) | 11.2 | 210.3 |
| Compose | 7.1 (6.8 to 7.6) | 0.497 (0.473 to 0.538) | 12.0 | 238.9 |

- **Behind on the GPU energy per presented frame: 0.591 against 0.497 mJ (1.19),** the gallery's median above the twin's highest arm (0.538), so not level by design §11's rule; GPU power 7.8 against 7.1 mW (+9.6%, inside the spread). CPU ahead: 209.5 against 238.9 mW (−12.3%, beyond the spread). Display +4.0 mW (+1.6%) again.
- **The darken removes the dim's whole cost.** The gallery's default arm reads 0.591 mJ, against 0.590 with the dim off (2026-12-04) and 0.686 with the blended dim: 14% less than the blended dim, level with no dim at all. What remains against the twin is the transition itself, measured in a run where the twin read low.
- **The twin's reading moves widely between runs:** 0.503, 0.579, 0.720 and 0.497 mJ in the four runs of 2026-12-04 and 2026-12-05, against the gallery's default arm at 0.686 (blended), 0.590 (no dim), 0.735 and 0.591. The two darken runs read 1.02 and 1.19 against the twin.
- `depth=0` reads 0.575 against 0.591 (−3%), the sign of 2026-12-04 again, so the first run's +4% was within the noise.
- **Verdict across the two runs:** not level by the agreed rule in one of two runs; recorded as an open item for the maintainer (`docs/status.md`), as task 7 of the plan says. F4's own aim, the dim at no cost, holds.

## The look on the Poco: not judged

`scripts/compare.sh run page:transition --apps gallery,compose --runs 1` (release builds of `b4179a49`, raw `raw/2026-12-05-compose-page-transition.tsv`). The maintainer watched the phone but could not tell a difference either way, so the look is recorded as not judged. From the one run: 879 frames against the twin's 911 over the same 20 bursts, no stall, 9 missed refreshes against 7; the gallery's first frame of a burst is late in 9 of 20 bursts against the twin's 2, which puts its 99th-percentile present interval at 16.5 ms against 8.5. One run; a three-run comparison is open. The emoji check on a darkened page was not run.

## Not run, and open

- A within-run before and after (the blended-dim build `26bb1b18~1` as an extra arm of the same matrix), which the twin's spread between runs calls for.
- The first frame of a burst on the Poco (9 of 20 late), with three runs a side.
- The look on the Poco (a push and a pop beside the Compose twin, by eye, `scripts/compare.sh run page:transition`) and an emoji on a darkened page (the colour-glyph shader's darken on a device): task 7's phone steps, not run.
- The display rail's +1.6%: open, as above.
- The iOS half of rule 17 (a SwiftUI twin): there is no iOS host.
