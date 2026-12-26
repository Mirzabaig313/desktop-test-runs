# The transition's dim before and after, in one run: Pixel 8 through Firebase Test Lab, probe 9, 2026-12-06

Why: the two darken runs of 2026-12-05 ([results](2026-12-05-pixel8-probe9-dim.md)) read 1.02 and 1.19 against the Compose twin, while the twin's own readings ranged from 0.497 to 0.720 mJ a presented frame over four runs, so a comparison across runs could not say what the darken saves. The maintainer chose a before and after inside one run (2026-12-06): the same gallery build draws the navigator's old blended dim when the lab property holds `open=s7,dim=blend` (`5d47402e`), and probe 9's arm `GtransitionBlend` runs it beside the darkened default.

`scripts/lab-energy.sh --probe 9` with the arm list `Gtransition`, `GtransitionBlend`, `GtransitionNoOpaque`, `Ctransition` (`GtransitionBlend` takes the place of `GtransitionNoDepth`, so the run stays 12 arms inside the 25-minute timeout), Test Lab run, 14 test cases passed, 0 failed. Device: `shiba` (Pixel 8), Android 16, SDK 36; the animation scales were found at 0, set to 1 for the run and restored; both apps compiled with `-m speed -f` (exit 0); a 120 s warm-up of `Gtransition`, not measured. 12 arms of 40 s in three passes, the second backwards. Builds: the gallery's release build of `5d47402e`'s tree (`report=0` in every gallery arm); the Compose twin's release build of `b4179a49` (the twin is unchanged since; it keeps its blended dim). Output `raw/2026-12-06-pixel8-probe9-blend-report.txt`; energy per presented frame with the floor of 1.13 mW, `(GPU mW - 1.13) x 40 s / presented frames`.

## Results, median of 3 arms

| Arm | GPU mW | GPU mJ per presented frame | Presented frames a second | CPU mW |
| --- | --- | --- | --- | --- |
| Framebind, darkened dim (`report=0,open=s7`) | 8.1 (6.7 to 8.2) | **0.619** (0.497 to 0.628) | 11.2 | **205.9** |
| Framebind, blended dim (`dim=blend`) | 8.7 (8.2 to 8.9) | 0.673 (0.626 to 0.694) | 11.2 | 207.8 |
| Framebind, `opaque=0` (control) | 16.8 (15.8 to 17.0) | 1.387 (1.306 to 1.408) | 11.2 | 217.1 |
| Compose | 6.6 (6.5 to 7.5) | **0.457** (0.451 to 0.535) | 11.9 | 224.4 |

## A shift on the device during the run

From arm 6 on, SurfaceFlinger's RenderEngine time rose from 380 to 410 ms an arm (arms 1 to 5) to 960 to 1,010 ms (arms 6 to 12), for every app alike, with each app's own layers composed `DEVICE` throughout. The GPU rail includes SurfaceFlinger's RenderEngine work, so every arm after the shift reads about 1 mW higher. The medians mix the two phases unevenly: the twin has 2 of its 3 arms before the shift, the darkened gallery 1 of 3. The per-arm energy and the pairs inside one phase:

| Arm | App | Phase | GPU mW | Presented | mJ per presented frame |
| --- | --- | --- | --- | --- | --- |
| 1 | darkened | before | 6.7 | 449 | 0.496 |
| 2 | blended | before | 8.2 | 450 | 0.628 |
| 3 | `opaque=0` | before | 16.8 | 451 | 1.390 |
| 4 | Compose | before | 6.6 | 478 | 0.458 |
| 5 | Compose | before | 6.5 | 478 | 0.449 |
| 6 | `opaque=0` | after | 15.8 | 450 | 1.304 |
| 7 | blended | after | 8.7 | 448 | 0.676 |
| 8 | darkened | after | 8.2 | 449 | 0.630 |
| 9 | darkened | after | 8.1 | 448 | 0.622 |
| 10 | blended | after | 8.9 | 449 | 0.692 |
| 11 | `opaque=0` | after | 17.0 | 450 | 1.411 |
| 12 | Compose | after | 7.5 | 479 | 0.532 |

## The darken against the blended dim: lower in every pass

- **Per pass, the darkened dim against the blended dim:** 0.496 against 0.628 mJ (0.79, pass 1), 0.630 against 0.676 (0.93, pass 2), 0.622 against 0.692 (0.90, pass 3). The medians: 0.619 against 0.673 (−8%); GPU power 8.1 against 8.7 mW (−0.6 mW, inside the spread by the reader's rule, which compares medians with ranges across both phases). The darken is lower in all three passes, from 7% to 21%; the same build and the same run, so the twin's swings between runs do not enter.
- The other readings move together (medians): presented frames 11.2 a second in both, SurfaceFlinger 9.09 against 9.11 ms a frame, the app's CPU 4.03 against 3.92 ms a presented frame.

## Against the Compose twin: behind

- **By design §11's rule, behind:** the darkened gallery's median, 0.619 mJ, is above the twin's highest arm, 0.535 (1.35 by medians). GPU power 8.1 against 6.6 mW (+1.5 mW, +22%, inside the spread by the reader's rule). The medians mix the phases against the gallery, as above.
- **Inside one phase:** before the shift, 0.496 against 0.458 and 0.449 mJ (1.08 and 1.10), GPU power 6.7 against 6.55 mW (+2%); after it, 0.630 and 0.622 against 0.532 (1.18 and 1.17), 8.15 against 7.5 mW (+9%).
- **Part of the per-frame gap is the frame count:** over the same 10 push and pop cycles in 40 s the gallery presents 448 to 451 frames and the twin 478 to 479, 6% fewer, so the same GPU power reads 6% more per presented frame. Where the frames go is not measured here; on the Poco the gallery's first frame of a burst came late in 9 of 20 bursts against the twin's 2 ([2026-12-05](2026-12-05-pixel8-probe9-dim.md), "The look on the Poco").
- **CPU: ahead,** 205.9 against 224.4 mW (−8.3%, beyond the spread); the app's own CPU 3.92 against 4.99 ms a presented frame. Display +3.0 mW (+1.2%), as in the two runs before.

## Verdict

F4's own aim holds inside one run: the darkened dim costs less than the blended dim in every pass (median −8% a presented frame). The transition stays behind the Compose twin by the agreed rule, by 1.08 to 1.18 inside one phase of the device and 1.35 by medians across the shift; 6% of it is the gallery presenting fewer frames for the same motion. An open defect under rule 17, for the maintainer.

## Not run, and open

- Where the gallery's missing 6% of frames go (a late first frame of each burst, or a shorter motion), on the Pixel's frame timeline.
- The cause of the RenderEngine shift at arm 6 (the apps' own layers stay `DEVICE` in the dumps; the other layers were not read).
- The look on the Poco and an emoji on a darkened page (task 7's phone steps).
