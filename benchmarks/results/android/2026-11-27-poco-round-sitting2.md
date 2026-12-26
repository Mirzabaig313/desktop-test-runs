# Renderer final round, sitting 2 (part a): Poco X8 Pro, 2026-11-26 to 27

The second sitting of the renderer's final test round (`2026-11-22-renderer-stage-0`, "Phone sessions", R3), run in two parts: **part a**, the gates (the identity checks of stages 1 to 3 in both themes, and the replay runs of gate C); **part b**, straight after: "Run S6 × 30", `scripts/measure.sh debug` per stage (gate D), the validation layer's synchronization checks, `hidden_pixels` on S1 and S3, and `identity=self` and `identity=coordinates` in the light theme. Cable in. Build: a release APK of `37eb7d8b` made with `--allow-screenshots`.

## How the lab was driven

The gallery's Lab page lists each scene's frames as buttons; the accessibility bridge exposes each button's name and bounds to `uiautomator dump`, so a helper scrolled the frame list to a named button and tapped it (a focus check before every tap and swipe, AGENTS.md rule 16). A tapped frame fills the surface and runs its frames, then rests; the helper waited 3 s, saved the Framebind log lines with the frame's name, and pressed Back until the Lab list showed again (S3's dialog frame takes one Back for its dialog first). The frames: S1 (top, scrolled), S2 (top, scrolled, scrolled 1 px down), S3 (cards, sheet, dialog), S4 (top, scrolled), S5 (no focus, caret on), S6 (at rest), S7 (feed, text page) and the seven calibration scenes (plain quad, rounded quad, shadow, glyphs, lines, batches, empty), 22 in all; the other Lab frames show one of these pictures on the phone (the stage 0 plan, "The lab page in sitting 2"). The theme was switched with `cmd uimode night no` (the gallery follows the system; the light background was read at 238, 238, 240) and put back to `yes`.

A first attempt produced nothing usable: the helper pressed Back once after S3's dialog frame, which closes the dialog and leaves the scene, so it searched the scene for every later frame. The helper was fixed (Back until the Lab list shows) and the passes were run again; only the fixed runs are reported.

## The identity checks (gate A of each stage)

Each line is one checked frame: the frame drawn two ways and compared byte for byte (`identity …` lines, counts only).

| Check | Property | Theme | Frames | Checks | Failing | Largest `differing` |
| --- | --- | --- | --- | --- | --- | --- |
| the harness itself | `identity=self` | dark | 22 | 1,122 | 0 | 0 |
| stage 1 against stage 0b | `coordinates=1,clamp=1,identity=clamp` | dark | 22 | 1,123 | 0 | 0 |
| stage 1 against stage 0b | same | light | 22 | 1,118 | 0 | 0 |
| stage 2 against stage 1, depth device (697 `order=depth`, 697 `order=runs`, each on all 22 frames) | `coordinates=1,clamp=1,opaque=1,identity=opaque` | dark | 22 | 1,394 | 0 | 0 |
| same | same | light | 22 | 1,404 | 0 | 0 |
| stage 2 in runs against stage 1 (`order=runs` only) | `…,opaque=1,depth=0,identity=opaque` | dark | 22 | 1,149 | 0 | 0 |
| same | same | light | 22 | 1,144 | 0 | 0 |
| stage 3: each partly redrawn frame against the same frame in full (3,494,608 px each) | `partial=1,identity=partial` | dark | 22 | 1,099 | 0 | 0 |
| same | same | light | 22 | 1,087 | 0 | 0 |

No `IdentityUnavailable` (every mode of `identity=opaque` had a verdict), no `IdentityRotation` (the surface allows `TRANSFER_SRC`, so `identity=partial` copied the presented image itself: retention, the LOAD pass and the per-image history checked together), no `IdentityFailed`. **Gate A passes for stages 1, 2 (both orderings) and 3, in both themes.**

## Replay (gate C on the lab)

`replay=32`: each frame of the target scenes drawn 32 more times into an offscreen image and timed with GPU timestamps; a `replay passes=32 frames=20 median_ns=…` line for each 20-frame window. Four arms, alternating (off, stage 1, stage 2 with depth, stage 2 in runs), 5 rounds, the app restarted for each arm; thermal status 0 before and after.

A frame ran about 120 frames, so each run gave several windows, and within a run the time falls as the GPU's clock rises, then settles (for example the plain quad, off: 1,525, 1,013, 1,060, then 394, 407, 410 µs). The settled value of a run is the median of its last three windows; the table gives the median over the 5 runs, with the range. Microseconds per replay pass of the whole frame:

| Frame | Off | Stage 1 | Stage 2, depth | Stage 2, runs | Stage 2 depth against stage 1 | Stage 2 depth against off |
| --- | --- | --- | --- | --- | --- | --- |
| S2 card feed, top | 1,528 [1,524 to 1,536] | 984 [976 to 1,198] | 535 [440 to 554] | 534 [449 to 563] | −46% | −65% |
| S3 stacked sheets, dialog | 2,439 [2,437 to 2,442] | 1,415 (one run) | 491 [487 to 595] | 535 [529 to 580] | −65% | −80% |
| S4 text page, top | 290 [288 to 298] | 239 [208 to 293] | 177 [175 to 178] | 180 [172 to 182] | −26% | −39% |
| S7 transition, feed | 1,002 [1,000 to 1,007] | 893 [891 to 900] | 528 [496 to 530] | 531 [527 to 533] | −41% | −47% |
| Calibration: plain quad | 410 [405 to 416] | 348 [344 to 349] | 210 [184 to 216] | 214 [183 to 235] | −40% | −49% |
| Calibration: rounded quad | 408 [401 to 410] | 347 [331 to 354] | 202 [189 to 249] | 231 [184 to 245] | −42% | −50% |
| Calibration: shadow | 1,068 [1,059 to 1,075] | 974 [962 to 977] | 428 [414 to 492] | 436 [421 to 446] | −56% | −60% |
| Calibration: glyphs | 269 [224 to 293] | 277 [269 to 315] | 185 [183 to 188] | 189 [187 to 191] | −33% | −31% |

Stage 1 against off: from −9% (shadow) to −42% (S3 dialog, one run), and level on glyphs (+3%, inside the ranges). Stage 2 against stage 1: −26% to −65% on every target; runs mode within a few percent of depth mode everywhere except the rounded quad and the dialog (runs 7% to 14% slower). The ranges of off and stage 2 do not overlap on any frame.

**What this does and does not decide.** The plans' gate C compares the measured fall with the modelled one ("the median falls by at least half the modelled saving"), and the modelled saving in time needs the Poco's per-class weights, which stage 0 task 22 fits from replay medians of the calibration scenes against the empty one; the empty scene was not replayed in this part, so the weights and the gate C verdicts wait for part b. The measured falls above are the input. **S3's dialog under stage 1 has one run, not five:** in rounds 1 to 4 its first window came after the helper's 3 s and was not captured; part b repeats it with a longer wait.

## Part b (2026-11-27)

Run straight after part a; the same rules and helpers.

**`hidden_pixels` (stage 2 task 12; `coordinates=1,clamp=1,opaque=1,report=1`, `debug.framebind.frame_stats=1`, depth mode).** S3's dialog frame: `hidden_pixels=4879853` (the host's cost model gives about 4.82 million hidden on that frame: within about 1%); S1, three List flings: `hidden_pixels=3188` each (near zero, inside the host's edge-error bound of 50.7 k px). `occlusion_precise=1`. The expectation of task 12 holds: S3's dialog non-zero, S1 near zero.

**Replay for stage 0 task 22's weights (every switch off) and S3's dialog under stage 1** (`replay=32`, five alternating rounds, a 7 s wait for the dialog; thermal status 0 before and after):

| Frame | Arm | Settled µs per pass (median [range] of 5) |
| --- | --- | --- |
| Calibration: empty | off | 212 [203 to 220] |
| Calibration: lines | off | 255 [223 to 310] |
| Calibration: batches | off | 214 [165 to 243] |
| S3 stacked sheets, dialog | stage 1 | 986 [983 to 990] |

So S3's dialog: 2,439 µs off, 986 with stage 1 (−60%), 491 with stage 2 and depth (−50% against stage 1, −80% against off). The empty scene's 212 µs is the floor of a full-surface pass (the clear and the store); task 22 subtracts it from each calibration scene.

**Gate D: `scripts/measure.sh debug` per stage** (it installs the debug APK and sets `frame_stats=1`; the renderer property set by hand):

| Arm | PSS settled | GPU memory settled | PSS on the List page | GPU on the List page | UI p99 | Render p99 | No frame at rest |
| --- | --- | --- | --- | --- | --- | --- | --- |
| every switch off | 106,476 KB | 80.4 MiB | 107,056 KB | 80.4 MiB | 2,464 µs | 967 µs | pass |
| stage 1 (`coordinates=1,clamp=1`) | 107,163 KB | 80.5 MiB | 105,667 KB | 78.5 MiB | 2,262 µs | 747 µs | pass |
| stage 2, depth (`…,opaque=1`) | 106,364 KB | 80.5 MiB | 109,039 KB | 82.5 MiB | 2,004 µs | 999 µs | pass |

Settled GPU memory with depth is within 0.1 MiB of every switch off and of stage 1 (gate D for depth: within 0.5 MiB): the lazily allocated depth images cost no GPU memory on the Poco. Settled PSS moves by under 0.7 MB between arms. The List fling windows' `ui_avg_us` alternate about 1,000 to 1,090 and 420 to 730 in every arm alike (the stages work on the render thread); with every switch off, half the windows are over AGENTS.md's debug budget of 1,000 µs, and settled PSS (106.5 MB) is 4.5 MB over its 102 MB: both a drift of the gallery since the budget was set, not an effect of a stage, and recorded here.

**The validation layer's synchronization checks** (the debug APK, the same layer as sitting 1 with `debug.vulkan.khronos_validation.validate_sync=true`): `identity=self` (407 checks), `identity=coordinates` (409) and `replay=32` (17 replay lines), each on S2's top frame, S3's dialog, S7's feed and the calibration shadow: **0 validation messages**, `Loaded layer VK_LAYER_KHRONOS_validation` in each run. Limit: at its default verbosity the layer does not print which settings it read, so that it took `validate_sync` is not shown by the log.

**The rest of the identity checks** (the release build, the same 22 frames):

| Check | Theme | Checks | Failing | Failing lines' `max_channel_delta` | Largest `differing_pixels` |
| --- | --- | --- | --- | --- | --- |
| `identity=self` | light | 1,067 | 0 | | 0 |
| `identity=coordinates` (stage 0b against the interpolated coordinates) | light | 1,117 | **422** | 2 (341 checks), 1 (81, over the pixel bound) | 4,604 |
| `identity=coordinates` | dark | 1,109 | **641** | 2 (187), 3 (373), 4 (81) | 2,599 |

**Stage 0b does not meet its bound on the Mali-G720** (`identity::meets_coordinates_bound`: at most `MAX_CHANNEL_DELTA` 1 level in any channel and at most 0.1% of the pixels, 3,494 of 3,494,608). Position coordinates move anti-aliased edge pixels by up to 2 levels (light) and 4 levels (dark) of 255, on up to 0.13% (light) and 0.07% (dark) of the surface; 7 of the 22 frames pass in both themes (S2 scrolled and scrolled 1 px down, S3's dialog in dark and sheet in light, the rounded quad, and others), and the frames with rounded cards, the form, the spinner and the shadow fail. This is the input of stage 0 task 21 ("stage 0b made the default"); stages 1 to 3 build on stage 0b and are byte-equal to it (`identity=clamp`, `identity=opaque`), so whether stage 0b's difference is accepted (a bound of 4 levels on 0.1% of the pixels, for example) is a decision for the maintainer, not a defect of stages 1 to 3. Sitting 1's screenshots showed the same kind of difference on the Home page's rounded buttons.

**"Run S6 × 30" (stage 3's gate C on live frames): the run measured nothing, a defect.** Two runs (partial redraw off, then on) each counted 300 spinner steps, and each logged `SequenceDamagePixels` 0 and no GPU lines, also with partial redraw on; no `frames=` or `report` line was logged in 37 s with `frame_stats=1`. Stopped after two runs. Root cause, from the host's code: the statistics line and the frame report are written only on a frame the host marks as drawn anyway (`frame_due`), which it sets from the previous frame's `wants_next`; a spinner's frames are paced by the app's deadline and want no next frame, so every spinner frame finds `frame_due` false and resets the statistics: no report reaches the app, and the sequence has no sample. The host tests of the sequence fed reports to the app directly and could not see it. Fixed in the host the same day, with a failing test first, a review and one fix round (D-RENDER-13, "Reports on frames a ticker paces": a frame that calls a sleeping ticker counts as drawn anyway, through the new `App::ticker_wake_due`, which the maintainer approved); gate C for stage 3 on live frames has not been read again since.

## Release library size

`libframebind_gallery_android.so` (arm64-v8a, release, `37eb7d8b`): 5,490,880 bytes; the APK (`--allow-screenshots`) 5,593,533 bytes.

## Values changed and restored

Recorded before the first change: `debug.framebind.renderer` and `debug.framebind.frame_stats` empty; night mode yes (`ui_night_mode` 2); the GPU debug settings unset; brightness automatic; screen timeout 600,000 ms; `user_rotation` 0; stay-awake off; no `khronos_validation` property; thermal status 0. Changed: the renderer property, night mode (the light passes), the installed gallery (the release build of `37eb7d8b` with `--allow-screenshots`, replacing sitting 1's debug build), and `/sdcard/fb-ui.xml` (each `uiautomator` dump, removed after each read). Restored at the end and read back: both properties empty, night mode yes, the GPU debug settings unset, timeout, rotation and stay-awake as recorded, no file of ours on `/sdcard`, thermal status 0. The gallery stays the release build of `37eb7d8b` (`--allow-screenshots`, a local test build).

Part b changed, besides the above: `debug.framebind.frame_stats` (set to 1 by hand and by `measure.sh`), the installed gallery (the debug build for `measure.sh` and the synchronization run, then the release build again), the validation layer in the debug gallery's data folder (pushed through `/data/local/tmp`, removed there at once), the GPU debug settings and `debug.vulkan.khronos_validation.validate_sync`. Restored at the end and read back: every property empty (`validate_sync` included), the GPU debug settings unset, the layer gone from the app folder, `/data/local/tmp` the same five entries, nothing of ours on `/sdcard`, night mode yes, timeout, rotation and stay-awake as recorded, thermal status 0; the gallery installed is the release build of `37eb7d8b` with `--allow-screenshots`.
