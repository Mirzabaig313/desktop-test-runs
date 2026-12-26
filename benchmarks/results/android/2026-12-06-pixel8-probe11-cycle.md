# The transition per push-and-pop cycle, with Test Lab's recording off: Pixel 8 through Firebase Test Lab, probe 11, 2026-12-06

Why: the maintainer decided on 2026-12-06 that the transition's verdict against the Compose twin (rule 17) is read per push-and-pop cycle ([D-PERF-10](../../../docs/decisions.md#d-perf-10)): the gallery's motion stops at half a pixel from rest and presents 2 to 3 frames fewer than the twin for the same motion, which the per-frame measure counted against it (the GPU-gap plan, section 12). Section 12 also found that Test Lab's screen recorder, a virtual display SurfaceFlinger composes with the GPU, raised every arm's GPU rail by about 1 mW from a point mid-run in three of five probe 9 runs. Probe 11 is the confirming run: the same transition workload, the recording off, and the two apps in turns.

`scripts/lab-energy.sh --probe 11` (`1351372a`), Test Lab run, 14 test cases passed, 0 failed, `--no-record-video`. Device: `shiba` (Pixel 8), Android 16, SDK 36; the animation scales were found at 0, set to 1 for the run and restored; both apps compiled with `-m speed -f` (exit 0); a 120 s warm-up of `Gtransition`, not measured. 12 arms of 40 s: `Gtransition` and `Ctransition` in turns, the second half starting with the twin. Builds: the gallery's release build of `5d47402e`'s tree, the same APK as [probe 9 of 2026-12-06](2026-12-06-pixel8-probe9-blend.md) (`report=0`); the Compose twin's release build of `b4179a49`. Ten push-and-pop cycles an arm. Output `raw/2026-12-06-pixel8-probe11-cycle-report.txt`; floor 1.13 mW.

## Result: level

| App | GPU mJ per push-and-pop cycle, mean (standard error) | Median (range) | GPU mW, median (range) | CPU mW, median |
| --- | --- | --- | --- | --- |
| Framebind (`report=0,open=s7`) | **18.57** (0.18) | 18.55 (18.03 to 19.27) | 5.8 (5.6 to 5.9) | **149.8** |
| Compose | **18.26** (0.44) | 18.07 (16.61 to 19.47) | 5.6 (5.3 to 6.0) | 172.4 |

- **GPU per cycle: level.** The ratio of the means is 1.017, 95% interval 0.965 to 1.069 (delta method on the two standard errors): the interval includes 1. GPU power +0.1 mW (+2.1%, inside the spread).
- **CPU: ahead,** 149.8 against 172.4 mW (−13.1%, beyond the spread); the app's own CPU 5.41 against 5.60 ms a presented frame.
- **No compositor shift:** with the recording off, SurfaceFlinger's RenderEngine time reads 310 to 350 ms in every arm (335 against 330 ms by medians), against 380 to 1,010 ms with the recorder in probe 9; SurfaceFlinger 7.27 against 7.04 ms a presented frame; each app's layers composed `DEVICE`.
- **Per presented frame, for the record:** 0.412 against 0.377 mJ (1.09). The gallery presents 11.2 frames a second against the twin's 12.0 for the same ten cycles, as in every transition run.
- Display +3.7 mW (+1.5%, beyond the spread), as in every transition run before; on an OLED panel it follows the light the two pages emit, not GPU work. Open, as before.

## What this closes

Fix F4 (the dim as a darken) removed the dim's cost ([2026-12-06, probe 9](2026-12-06-pixel8-probe9-blend.md): the darken below the blended dim in all three passes). With the verdict per cycle and the recorder's shift removed, the transition reads level with the Compose twin on GPU energy and ahead on CPU. The transition's GPU gap of the GPU-gap plan is closed on the Test Lab Pixel 8.

## Not run, and open

- The look on the Poco (a push and a pop beside the Compose twin, by eye) and an emoji on a darkened page: F4 task 7's phone steps.
- The display rail's +1.5%.
- The iOS half of rule 17: there is no iOS host.
