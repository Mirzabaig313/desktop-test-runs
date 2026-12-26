# The island dialog and the heavy screens, three apps: Pixel 8 through Firebase Test Lab, probe 5, 2026-12-04

The rule 17 comparison of the island dialog motion (`DialogMotion::Island`, `2026-12-03-island-dialog` task 8, Test Lab half) against the Compose island twin, with the feed, sheets and transition screens of all three apps beside it. `scripts/lab-energy.sh --probe 5`, Test Lab run, 24 test cases passed, 0 failed. Device: `shiba` (Pixel 8), Android 16, SDK 36; the animation scales were found at 0, set to 1 for the run and restored. The first run with every fix to the probes in: each app compiled with `cmd package compile -m speed -f` before the run (all three `exit 0`, `94399bee`), a 120 s unmeasured warm-up (the gallery's feed, `1a8509f4`), the gallery's frame report off (`report=0`, `d42dac53`). 22 arms of 40 s in two passes, the second backwards.

Builds: the gallery's release build of `038fc704` (the island, scene S9, `open=s9`; the half-pixel settle `c34a68c4`); the Compose and Flutter twins' release builds of `d42dac53` (the island twin page, the push dim). Output `raw/2026-12-04-pixel8-probe5c-report.txt`.

The island arms of this run, the gallery's and the Compose twin's, used the first spring, stiffness 600 and damping ratio 0.7 (an enter of about 0.47 s). The maintainer tuned the spring to stiffness 100 on the phone after the run, on 2026-12-04 (600 looked too fast, 160 still fast); the island rows below are not measured on the tuned spring, whose enter takes about 1.1 s.

## Results, median of 2 arms (mW)

| App and screen | GPU | CPU | Memory | All rails |
| --- | --- | --- | --- | --- |
| Framebind, island dialog | **10.6** (9.7, 11.5) | **192.9** | 84.4 | 1,206.4 |
| Compose, island dialog | 13.8 (13.6, 14.1) | 230.0 | 93.8 | 1,202.7 |
| Framebind, platform dialog | **7.5** | **170.3** | **79.7** | 1,094.4 |
| Compose, platform dialog | 9.6 | 237.8 | 99.9 | 1,221.6 |
| Flutter, platform dialog | 15.9 | 223.4 | 93.7 | 1,180.3 |
| Framebind, feed | 9.7 (9.0, 10.3) | **198.9** | 87.9 | 1,164.7 |
| Compose, feed | 9.1 (8.4, 9.8) | 209.6 | 89.3 | 1,171.3 |
| Flutter, feed | 12.7 | 214.1 | 91.7 | 1,207.4 |
| Framebind, transition | 10.0 (9.9, 10.2) | **198.6** | 86.8 | 1,204.7 |
| Compose, transition | 8.9 (8.6, 9.1) | 213.3 | 88.4 | 1,279.4 |
| Flutter, transition | 13.9 | 220.1 | 96.6 | 1,240.4 |

- **The island dialog against the Compose island twin: ahead** (both on stiffness 600). GPU 10.6 against 13.8 mW (23% lower, beyond the spread), CPU 192.9 against 230.0 (16% lower, inside the spread), memory 84.4 against 93.8. Each app opens and closes its island dialog ten times in the window; the twin draws its shape and shadow in its own window, as the gallery does (`benchmarks/android-compose/README.md`).
- **The platform dialog: ahead** of both twins on GPU, CPU and memory (CPU 28% under Compose, beyond the spread). Each twin's dialog is a window the system animates, so its rails include the system's work for it.
- **The feed:** GPU 9.7 against Compose's 9.1 (+0.6 mW, inside the spread); CPU the lowest of the three.
- **The transition:** GPU 10.0 against Compose's 8.9 (+1.1 mW, 13%, beyond the spread): behind, the open item of the GPU-gap plan F4 and F5 (the cost per frame of the push). CPU the lowest of the three.
- **The first arms no longer read high:** with the compile step and the warm-up, the gallery's first and second feed arms read 205.2 and 192.6 mW of CPU, Compose's 216.8 and 202.3 (on 2026-12-03, without either: 376.1 against 196.2, and Compose's first arm 341.0 against 249.3 on 2026-12-04 with the warm-up alone).

The phone half of task 8 (the look and the spring's tuning by eye, `scripts/compare.sh run page:sheets-island` on the Poco) is in [`2026-12-04-poco-island-dialog.md`](2026-12-04-poco-island-dialog.md).

## Not run, and open

- Not run: probe 8 for the island (the frames each app's layer presents and the compositor's work per frame); on the Poco, `scripts/compare.sh run page:sheets` beside the island run and `scripts/measure.sh release` for settled memory.
- The island rows above are from stiffness 600. The GPU at the tuned stiffness of 100 is not measured.
- The iOS half of rule 17 (a SwiftUI twin of the island) is open: there is no iOS host.
