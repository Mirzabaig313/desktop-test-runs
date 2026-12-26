# The transition's depth path and opaque path against Compose: Pixel 8 through Firebase Test Lab, probe 9, 2026-12-04

Why: the gallery's page transition reads 1.1 mW of GPU over the Compose twin's ([probe 5, 2026-12-04](2026-12-04-pixel8-probe5-island.md)), all of it cost per frame (the GPU-gap plan §5 and F5). This probe asks whether the renderer's depth path or its opaque path carries it. `scripts/lab-energy.sh --probe 9` (`109d0a50`), Test Lab run, 14 test cases passed, 0 failed. Device: `shiba` (Pixel 8), Android 16, SDK 36; the animation scales found at 0, set to 1 and restored; both apps compiled with `-m speed -f` (`exit 0`); a 120 s unmeasured warm-up (`Gtransition`). Builds: the gallery's release build of `038fc704`, the Compose twin's of `d42dac53` (its pushed page on the theme background, with the 0.3 dim). 12 arms of 40 s in three passes (forward, backward, forward): each arm taps the first "Open", waits 2 s, goes Back, waits 2 s. Output `raw/2026-12-04-pixel8-probe9-report.txt`; the per-frame energy with the floor of 1.13 mW (`--gpu-floor 1.13`).

## Results, median of 3 arms

| Arm | GPU mW | GPU mJ per presented frame | CPU mW | Presented a second | The app's CPU ms per frame |
| --- | --- | --- | --- | --- | --- |
| Framebind (`report=0,open=s7`) | 8.9 (8.6 to 9.0) | 0.686 | **203.4** | 11.3 | 5.13 |
| Framebind, `depth=0` | 8.5 (8.4 to 8.9) | 0.652 | 201.3 | 11.3 | 4.94 |
| Framebind, `opaque=0` | 18.0 (17.3 to 18.8) | 1.490 | 209.7 | 11.3 | 4.93 |
| Compose | **7.2** (6.9 to 7.3) | **0.503** | 229.9 | 12.0 | 5.45 |

- **The depth path is not the cause.** Turning it off lowers the gallery's GPU by 0.3 mW (3.6%, inside the spread), 0.034 mJ a frame. It carries about a fifth of the gap at most.
- **The opaque path (renderer stage 2) halves the transition's GPU.** Without it the gallery reads 18.0 mW against 8.9: stage 2 is right as the default here too.
- **The gap to Compose in this run: 1.7 mW (24%, beyond the spread), 0.183 mJ a presented frame (36%).** The Compose twin read 7.2 mW here against 8.9 in probe 5's run of the same day, so the twin's absolute numbers move between runs; the gallery's per-frame excess is the stable reading. The gallery's CPU is lower (203.4 against 229.9 mW, beyond the spread).
- **What is left:** the gap is not the depth path and not the frame count (the gallery presents 11.3 frames a second against 12.0). The plan's next candidate is the dim over the page below (F4: about 23% of a push's modelled GPU time, drawn as a blended layer), then the shadows and the glyphs (the text page's 1,107 glyphs over the cards).
