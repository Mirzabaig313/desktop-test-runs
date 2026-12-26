# The transition with the navigator's dim off: Pixel 8 through Firebase Test Lab, probe 9, 2026-12-04

Why: [probe 9 of the same day](2026-12-04-pixel8-probe9-transition.md) left the gallery's transition 36% over the Compose twin's GPU energy per presented frame, with the depth path ruled out. The design of fix F4 (spec) asks whether the dim over the page below (a blended black layer, alpha 0 to 0.3) carries that gap. The maintainer chose to measure before building (2026-12-04). This run uses a test build of the gallery with the navigator's `DIM` set to 0 (`crates/framebind-widgets/src/navigator.rs:31`, in a scratch copy of `337ea6ec`, never committed); the Compose twin keeps its dim (`d42dac53`, the same pushed-page background and 0.3 dim as the committed gallery). `scripts/lab-energy.sh --probe 9`, Test Lab run, 14 test cases passed, 0 failed. Device: `shiba` (Pixel 8), Android 16, SDK 36; animation scales set to 1 and restored; both apps compiled with `-m speed -f`; a 120 s warm-up. 12 arms of 40 s in three passes. Output `raw/2026-12-04-pixel8-probe9-no-dim-report.txt`; per-frame energy with the floor of 1.13 mW.

## Results, median of 3 arms

| Arm | GPU mW | GPU mJ per presented frame | CPU mW |
| --- | --- | --- | --- |
| Framebind, no dim (`report=0,open=s7`) | 7.8 (7.1 to 7.9) | 0.590 | **195.5** |
| Framebind, no dim, `depth=0` | 7.4 (7.1 to 8.6) | 0.554 | 196.7 |
| Framebind, no dim, `opaque=0` | 16.7 (16.6 to 17.3) | 1.392 | 199.0 |
| Compose, with its dim | 8.1 (7.4 to 8.2) | 0.579 | 220.6 |

- **Without the dim the gallery's transition is level with Compose's:** 0.590 against 0.579 mJ a frame (2%), GPU 7.8 against 8.1 mW (inside the spread), where the run with the dim read 0.686 against 0.503 (36%). The blended dim carries essentially the whole gap; fix F4 (the dim drawn without blending) is worth building.
- The Compose twin's per-frame energy differs between the two runs (0.503 and 0.579 mJ), so the comparison is the ratio to the twin within one run (1.36 with the dim, 1.02 without).
- The depth path and the opaque path behave as in the run with the dim: `depth=0` saves about 6% a frame, `opaque=0` more than doubles the GPU.
- CPU: the gallery's is the lowest (195.5 against 220.6 mW).
