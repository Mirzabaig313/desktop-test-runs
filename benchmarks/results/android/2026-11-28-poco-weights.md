# The Poco's weights (renderer stage 0 task 22): Poco X8 Pro, 2026-11-28

The weights of the modelled cost `Σ area(class) × weight(class) + draws × draw_weight` (design §9.1) on the Poco X8 Pro, from the calibration scenes under replay, with stage 1 and stage 2 arms on the empty, plain-quad and glyph scenes and on stage 1's target frames. Cable in. Build: a release APK of `2303e590` made with `--allow-screenshots` (stage 0b on by default; the batches scene that alternates a 1 px quad and a 1 px line). The `vulkan=` line: `vulkan=1.3 gpu=Mali-G720_MC8 driver=0xc401000 depth=0 occlusion_precise=1`. Thermal status 0 before and after.

## Method

- Each frame shown on the whole surface from the Lab page under replay (`replay=32`) for 10 s (S3's dialog 12 s), its `replay passes=32 frames=20 median_ns=…` lines kept. Three arms, each in a fresh app start, in turn, five rounds: the default config (`replay=32`: stage 0b on), stage 1 (`clamp=1,replay=32`) and stage 2 with depth (`clamp=1,opaque=1,replay=32`).
- **Which windows are the scene's.** Replay times every frame the app draws, the Lab page's own frames too, and a line is logged for each 20 frames. The helper scrolls the Lab list to each frame's button, and those scroll frames log windows about 0.8 s apart at about 1.05 ms per pass (the Lab list's cost). A scene's windows are the ones logged after the last pause of 1.5 s or more in its log (the `uiautomator` read before the tap), about 0.2 to 0.45 s apart. The first of them mixes frames from before the tap with the scene's, so it is dropped when there are two or more; a run's value is the median of the rest.
- **A correction made the same day.** The first analysis read the slow windows as the GPU clock ramping up and kept every window within 1.5 times the smallest. That rule drops the Lab's windows only for a scene much cheaper than the Lab list; for the shadow scene (about 1.16 ms) it kept them, and its weight came out 0.2667 in place of 0.2875. Commit `96467290` holds the first weights; the next commit holds these.
- **Weights from in-run differences.** Each run reads its own level (the empty scene read 145.6 to 217.4 µs over the five default runs), so each weight is the median over the runs of (scene − empty, both from the same app start), less one draw, over the class's area. The areas: the plain quad, the rounded quad and the shadow cover the surface (3,494,608 px²; overdraw 1.00 on the phone and on the host); the glyph scene is 0.38 of the surface on the phone (1,327,951 px², ±17,473 from the Lab page's two decimals; the system font replaces the host's fixture font); the line scene is 285,122.4 px² (78 lines, the host's figure at the Poco's configuration; the phone shows 78 instances and overdraw 0.08); the batches scene is 400 draws over 950 px².
- **The counts.** A calibration scene draws its 20 frames in about 0.2 s and the host logs a `report …` line once for each second of drawing, so the report pass's 5 logged lines belong to the Lab page's own list. The counts are read from the Lab page after Back (`report=1`): glyphs 2,296 instances, 1 batch, 1 draw, overdraw 0.38; lines 78, 1, 1, 0.08; **batches 400, 400, 400, 0.00** (the new scene draws 400 batches on the phone); empty 0, 0, 0, 0.00.
- A first check (two runs each, plain quad and empty, stage 0b on against `coordinates=0`): the scene's windows read the plain quad at about 380 to 450 µs and the empty scene at 146 to 211 µs, on and off alike; stage 0b moves neither.

## The scenes' replay times (µs per pass; median over the 5 runs, with the range)

| Frame | Default (stage 0b) | Stage 1 (`clamp=1`) | Stage 2, depth |
| --- | --- | --- | --- |
| empty | 153.6 [145.6 to 217.4] | 148.8 [147.1 to 160.5] | 146.0 [140.1 to 203.7] |
| plain quad | 393.2 [390.2 to 402.7] | 341.0 [333.9 to 354.5] | 212.9 [197.7 to 214.9] |
| rounded quad | 403.8 [400.3 to 408.3] | | |
| shadow | 1,159.8 [1,063.6 to 1,161.0] | | |
| glyphs | 194.7 [191.4 to 253.9] | 186.8 [180.2 to 283.6] | 186.4 [179.9 to 190.9] |
| lines | 199.5 [197.0 to 283.2] | | |
| batches | 305.6 [293.0 to 364.8] | | |
| S4 Text page: top | 185.4 [182.7 to 277.9] | 182.8 [174.3 to 235.6] | |

The shadow scene logged one window after the tap in runs 1, 2 and 4 (1,158, 1,161 and 1,063 µs); runs 3 and 5 logged two, and their second windows read 1,159 and 1,160. Run 4's single window is the one mixed with the Lab's frames; the median holds the four clean ones.

**Not used: S2's top frame, S3's dialog and S7's feed.** Each logged one window after the tap in every run (S7: in four of five), and that window mixes frames from before the tap with the scene's. S2 read 1,536 µs under stage 0b and 991 under stage 1, S3's dialog 2,438 and 1,415 (2 runs), S7 1,008 to 1,534 and 880 to 1,408; these are not the scenes' own costs. Sitting 2's replay of these frames used the same helper with a 3 s wait, so its values carry the same doubt. The read of 2026-11-29 gives several windows of each frame alone, at 8 passes ([2026-11-29-poco-clean-read.md](2026-11-29-poco-clean-read.md)). The raw windows are `raw/2026-11-28-poco-weights-replay.tsv` (arm, run, frame, window median in ns); the times of the windows are not in the file.

## The weights

| Class | Weight | Range over the 5 runs | Source |
| --- | --- | --- | --- |
| draw | 375.5 ns per draw | 368.0 to 385.9 | batches − empty, its 950 px² taken off, over 400 draws |
| `blended_plain` | 0.06842 ns per px² | 0.05281 to 0.07119 | plain quad − empty − one draw, over the surface |
| `rounded` | 0.07153 | 0.05274 to 0.07378 | rounded quad, as the plain quad |
| `shadow` | 0.28753 | 0.26258 to 0.28886 | shadow, as the plain quad |
| `glyph` | 0.03423 | −0.01991 to 0.07405 | glyphs, over 1,327,951 px² |
| `line` | 0.17897 | −0.06721 to 0.45325 | lines, over 285,122.4 px² |
| `opaque_flat` | 0.01638 | 0.00209 to 0.02070 | plain quad − empty under stage 2 with depth, one draw off, over the surface (the quad is one interior over every pixel) |
| `color_glyph` | 0.03423 | bound | the glyph weight: design §9.1 counts grey and colour glyphs as one class, and no calibration scene draws colour glyphs |
| `outside_clip` | 0.06842 | bound | the plain weight, an upper bound: every fragment shader with a clip test (`quad.wgsl`, `quad_position.wgsl`, `shadow_position.wgsl`, `glyph.wgsl`, `line.wgsl`) tests the clip first and discards, so a fragment outside its clip runs no more of its shader than a plain-quad fragment and writes nothing |
| `hidden` | 0 | bound | a fragment the depth test rejects is not shaded; 0 is the lower bound |

The two bounds are chosen against the gates: a higher `outside_clip` weight gives stage 1 a larger modelled saving, and a `hidden` weight of 0 gives stage 2 the largest, so gate C ("the median falls by at least half the modelled saving") is stricter with each. The table reproduces each calibration scene's own (scene − empty), since each weight is fitted from its own scene; that is a check of the arithmetic, not of the model.

The glyph and line weights are the least certain: their scenes add 45 to 52 µs to an empty pass of about 150 µs, and in run 3 the empty pass read 217.4 µs, which makes both differences negative in that run. The medians over the five runs are used.

## The model on a frame the fit did not use

S4's top frame: modelled 25.9 µs (its `modelled` line under `0b` in `screenshots/reference/scene-set.txt`: the host's areas with the fixture font, at the Poco's configuration) against 31.8 µs measured (185.4 less the empty pass's 153.6): the model gives 81% of it. It is the only scene-set frame of this read with windows of the scene alone.

## What else the runs show

- **The fixed cost per pass does not move with the config.** The empty scene reads 153.6 µs (default), 148.8 (stage 1) and 146.0 (stage 2 with depth); the ranges overlap.
- **Stage 1 lowers the cost per pixel of scenes with no area outside the clip.** The plain quad less the empty scene: 239.5 µs by default, 192.4 under stage 1 (medians of the in-run differences); glyphs 45.8 against 36.8. The clamped shaders have no clip test and no `discard`. The model has one weight per class for every config, so it does not price this, and stage 1's modelled saving is lower than its measured one.
- **An opaque interior under depth costs about a quarter of a blended plain pixel** (0.0164 against 0.0684 ns per px²): the full-surface plain quad under stage 2 with depth adds 57.6 µs to the empty pass, against 239.5 µs under stage 0b.
- **Stage 1 against stage 0b alone**, on the frames with windows of the scene alone: S4's top frame level (185.4 against 182.8 µs, ranges overlapping), the plain quad −13% (393.2 against 341.0), the glyphs −4% (194.7 against 186.8).

## Values changed and restored

Recorded before the first change: both renderer properties empty, no validation property, the GPU debug settings unset, night mode yes, brightness automatic, screen timeout 600,000 ms, `user_rotation` 0, rotation lock on, stay-awake off, battery 64% on USB, thermal status 0; the gallery installed 2026-11-27 (the release build of `eaa63b65`). Changed: the installed gallery (the release build of `2303e590` with `--allow-screenshots`), `debug.framebind.renderer` (each arm), `debug.framebind.frame_stats` (the report pass), and `/sdcard/fb-ui.xml` (each `uiautomator` dump, removed after reading). Restored and read back: both properties empty, no validation property, the GPU debug settings unset, night mode, timeout, rotation and stay-awake as recorded, brightness automatic (its level follows the room's light: 88 before, 107 after), nothing of ours on `/sdcard` or in `/data/local/tmp`, thermal status 0, the gallery stopped. The gallery installed is the release build of `2303e590` with `--allow-screenshots`.
