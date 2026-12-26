# Gate C and gate D for renderer stages 1 and 2, with each frame's own replay windows: Poco X8 Pro, 2026-11-29

The read that the 2026-11-28 weights read left open ([that file](2026-11-28-poco-weights.md), "Not used"): S1 to S7 under stage 0b alone, stage 1 and stage 2 with depth, with windows of each frame alone; then gate D for stage 1 against stage 0b alone. Cable in. Builds: the release APK of `2303e590` with `--allow-screenshots` for the replay read; the debug APK of the same commit for `scripts/measure.sh debug`. Every arm names its keys (`coordinates=1,clamp=0`, `coordinates=1,clamp=1`, `coordinates=1,clamp=1,opaque=1`), so it means the same on a build where stage 1 is the default. Thermal status 0 before and after each part.

## Method

- **Replay at 8 passes, not 32.** A lab frame draws its 20 frames and then up to 1.5 s more while it waits for a report (`REPORT_WAIT_MS`, `crates/framebind-gallery/src/lab.rs`). At 32 passes a heavy frame draws about one window in that time, and that window mixes frames from before the tap; at 8 passes it draws several. Five rounds, the three arms in turn, each in a fresh app start; S2's top, S3's sheet and dialog, S4's top, S5 with no focus, S6 at rest, S7's feed and text page, from the Lab page, 5 s each; S1 is the List page itself, so its windows come from four flings of the same length after the push.
- **A frame's value.** The log of each frame splits at pauses of 1.5 s or more (the `uiautomator` read before a tap, the slow steps of S6's spinner). The frame's own windows are the last run of windows logged at the full frame rate (a median spacing under 0.65 s); its value is that run's last window, the frame at rest after its own transition. S1's value is the median of its fling windows, the first dropped as mixed. Each arm's figure is the median over the five runs.
- **8 passes against 32** (three rounds each): the empty scene 205.1 against 197.8 µs per pass, the shadow 1,155.7 µs at 8 (1,159.8 at 32 on 2026-11-28), the plain quad 684.1 against 401.0. A light frame at 8 passes leaves the GPU less busy and its clock lower, so it reads higher per pass; frames of a millisecond or more read the same at both. Every arm here runs at 8 passes, so each comparison is like with like; the light frames' absolute times are not comparable with the 32-pass reads.

## GPU time per pass (µs; median over 5 runs, with the range)

| Frame | Stage 0b | Stage 1 | Stage 2, depth | Stage 1 against 0b | Stage 2 against stage 1 |
| --- | --- | --- | --- | --- | --- |
| S1 List, flings | 945.3 [723 to 949] | 893.1 [684 to 899] | 683.9 [683 to 687] | −5.5% | −23.4% |
| S2 Card feed: top | 1,531.5 [1,528 to 1,534] | 1,406.0 [1,402 to 1,410] | 732.0 [723 to 737] | −8.2% | −47.9% |
| S3 Stacked sheets: sheet | 1,753.7 [1,752 to 1,758] | 1,589.2 [1,588 to 1,590] | 678.2 [675 to 689] | −9.4% | −57.3% |
| S3 Stacked sheets: dialog | 2,442.2 [2,431 to 2,444] | 2,185.4 [2,184 to 2,189] | 728.3 [727 to 739] | −10.5% | −66.7% |
| S4 Text page: top | 521.7 [520 to 538] | 497.6 [497 to 538] | 499.7 [499 to 514] | −4.6% | +0.4% |
| S5 Form: no focus | 443.5 [439 to 449] | 411.2 [403 to 421] | 345.8 [345 to 365] | −7.3% | −15.9% |
| S6 Small change: at rest | 1,538.9 [1,531 to 1,587] | 1,405.3 [1,403 to 1,408] | 716.0 [705 to 784] | −8.7% | −49.1% |
| S7 Transition: feed | 1,531.8 [1,530 to 1,537] | 1,409.0 [1,401 to 1,410] | 733.9 [726 to 738] | −8.0% | −47.9% |
| S7 Transition: text page | 531.4 [530 to 540] | 508.0 [500 to 581] | 508.2 [500 to 540] | −4.4% | 0.0% |

S2's top, S6 at rest and S7's feed draw the same card feed and read the same, as their modelled costs are the same. The raw windows, with their times, are `raw/2026-11-29-poco-clean-read.tsv` (arm, run, frame, time in seconds of the hour, passes, window median in ns).

## Gate C

The gate (design §9.5): on a stage's target frames the median falls by at least half the modelled saving; on the others it does not rise beyond the run-to-run spread. The modelled savings are the frames' `modelled` lines in `screenshots/reference/scene-set.txt` (S1 and S6: the scene's frames summed).

**Stage 1 against stage 0b alone (targets: every scene): passes on every frame.** Each frame falls by 4.4% to 10.5%; the modelled savings are 0% to 1.5% a frame (S1: 7.5% over its frames), so half of each is 0% to 0.7% (S1 3.7%). In µs: S2's top falls 125.5 against half a modelled saving of 7.7; S3's dialog 256.8 against 7.7; S4's top 24.1 against 0.2. S5 has no modelled saving and falls 7.3%. Stage 1 lowers more than the model prices: the clamped shaders also drop the clip test and `discard` on every fragment (D-PERF-08).

**Stage 2 with depth against stage 1 (targets S1, S2, S3, S7):**

| Target frame | Fall | Half the modelled saving, as a share | Half the modelled saving, in µs | Fall in µs |
| --- | --- | --- | --- | --- |
| S1 List, flings | 23.4% | 35.5% | 71 (the top frame) | 209.2 |
| S2 Card feed: top | 47.9% | 35.4% | 448.1 | 674.0 |
| S3 Stacked sheets: sheet | 57.3% | 42.5% | 604.8 | 911.0 |
| S3 Stacked sheets: dialog | 66.7% | 36.9% | 726.8 | 1,457.1 |
| S7 Transition: feed | 47.9% | 35.4% | 448.1 | 675.1 |

S2, S3 and S7 pass in both readings. S1 passes in µs and not as a share: the List is a light frame, so the pass's fixed cost (the empty pass reads 205 µs at 8 passes) and the lower GPU clock of a light load weigh more in its total, and neither is in the model. Which reading the gate takes is the maintainer's decision at stage 2 task 14. The other frames do not rise beyond their spread (S4 +0.4% with ranges 497 to 538 and 499 to 514; S7's text page 0.0%).

S6 is stage 3's target and is measured on live frames ("Run S6 × 30", sitting 3); here it is one more stage 1 and stage 2 frame.

## Gate D for stage 1 against stage 0b alone

`scripts/measure.sh debug` (it installs the debug APK, flings the List page and returns home), the arms alternating A B A B A B, the lab property `coordinates=1,clamp=0` against `coordinates=1,clamp=1`:

| Run | Arm | PSS settled | GPU settled | UI average over the 10 `frames=120` lines | Render average | `idle_no_frames` |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | stage 0b | 104,496 KB | 80.4 MiB | 822 µs | 487 µs | PASS |
| 1 | stage 1 | 103,853 | 80.5 | 845 | 477 | PASS |
| 2 | stage 0b | 104,305 | 80.4 | 823 | 477 | PASS |
| 2 | stage 1 | 103,637 | 80.5 | 840 | 472 | PASS |
| 3 | stage 0b | 103,989 | 80.4 | 824 | 483 | PASS |
| 3 | stage 1 | 104,777 | 80.5 | 828 | 497 | PASS |

Medians: settled PSS 104,305 KB under stage 0b and 103,853 under stage 1 (−452 KB, −0.44 MiB); settled GPU memory 80.4 and 80.5 MiB (+0.1 MiB); render time 483 and 477 µs. The gate asks settled PSS and GPU memory within 0.5 MiB of the stage before and render record time on S1 no more than +10% or +50 µs: **stage 1 meets both**. UI time reads 823 and 840 µs (+2%); the UI thread runs the same code in both arms (the stage changes the render thread's pipelines only), and both are under the budget's 1,000 µs. The heap counts are the host tests', which pass.

## Values changed and restored

Recorded before the first change: both renderer properties empty, no validation property, the GPU debug settings unset, night mode yes, brightness automatic, screen timeout 600,000 ms, `user_rotation` 0, rotation lock on, stay-awake off, battery 80% on USB, thermal status 0; the gallery installed 2026-11-28 (the release build of `2303e590` with `--allow-screenshots`). Changed: `debug.framebind.renderer` (each arm), `debug.framebind.frame_stats` (`measure.sh`), the installed gallery (`measure.sh` installed the debug APK; the release build was installed again), and `/sdcard/fb-ui.xml` (each `uiautomator` dump, removed after reading). Restored and read back: every value as recorded (brightness automatic at the same level), nothing of ours on `/sdcard` or in `/data/local/tmp`, thermal status 0, the gallery stopped; the gallery installed is the release build of `2303e590` with `--allow-screenshots`.
