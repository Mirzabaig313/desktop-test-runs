# Release baselines (2026-11-19)

R-DX-7 part one, plan task 8: the gallery against the native twin, release build against release build, Home and List pages, on the test phone.

The baseline is **set b** (below): one gallery build, one twin build, one script version, interleaved runs (A B, then B A). Earlier partial sets are listed at the end, kept apart, and give no verdict here.

## Set b: builds and script

| | Gallery | Native twin |
| --- | --- | --- |
| APK SHA-256 (first 12) | `a8f78d4495a3`, 4,971,881 bytes | `f403a4e14a53`, 82,978 bytes |
| Built | 2026-11-19, `scripts/build-android.sh release` (arm64-v8a) | 2026-11-19, `assembleRelease` with R8 |
| Toolchain | Rust 1.100.0 (the library carries `rustc/0ef1bc386059`, the 1.100.0 commit) | AGP 9.5.1, R8 |
| Source | HEAD `1207ef26` (the Rust 1.100.0 commit) or its working tree, with uncommitted changes (the Gradle plugin of milestone 2.5 part A and others); the exact tree is not recorded | HEAD plus the twin's autofill fix (`FieldEditText.getAutofillType()` returns none; the activity root excludes its views from autofill) |
| Signing | debug key | debug key |
| Permissions (`aapt2 dump permissions`) | package line only | package line only |

Script: `scripts/compare.sh` at SHA-256 prefix `9dd4a04bdbb5` (changed last). Every set b run used a copy of that file, which kept the same hash before and after each run. The installed APKs on the phone matched both hashes after each run. During the background run, another build replaced the gallery APK in the build folder (`6bb70435f589`). The phone kept `a8f78d` throughout, so the background rows are from `a8f78d`.

Raw rows (23 columns, with the OS build):

- [`raw/2026-11-19-b-launch-not-compiled-gallery-a8f78d-twin-f403a4.tsv`](raw/2026-11-19-b-launch-not-compiled-gallery-a8f78d-twin-f403a4.tsv): 10 runs a side
- [`raw/2026-11-19-b-launch-gallery-a8f78d-twin-f403a4.tsv`](raw/2026-11-19-b-launch-gallery-a8f78d-twin-f403a4.tsv): 10 runs a side
- [`raw/2026-11-19-b-settled-gallery-a8f78d-twin-f403a4.tsv`](raw/2026-11-19-b-settled-gallery-a8f78d-twin-f403a4.tsv): 5 runs a side
- [`raw/2026-11-19-b-page-list-gallery-a8f78d-twin-f403a4.tsv`](raw/2026-11-19-b-page-list-gallery-a8f78d-twin-f403a4.tsv): 5 runs a side
- [`raw/2026-11-19-b-rest-gallery-a8f78d-twin-f403a4.tsv`](raw/2026-11-19-b-rest-gallery-a8f78d-twin-f403a4.tsv): **1 run a side**, so it gives no verdict. An earlier rest set failed in its third measured window: `/proc/<pid>/stat` of the twin was not readable and adb lost the phone. Its 1 run is not kept. The kept set was stopped after its first pair.
- [`raw/2026-11-19-b-background-gallery-a8f78d-twin-f403a4.tsv`](raw/2026-11-19-b-background-gallery-a8f78d-twin-f403a4.tsv): **3 runs a side**, shortened to fit a 10-minute measuring block
- [`raw/2026-11-19-size-gallery-a8f78d-twin-f403a4.tsv`](raw/2026-11-19-size-gallery-a8f78d-twin-f403a4.tsv): APK size

## Conditions (set b, every row)

| | |
| --- | --- |
| Phone | Poco X8 Pro (2511FPC34I), Android 16 (SDK 36), HyperOS 3.0, 1268 × 2756, density 520 |
| OS build | Android 16 |
| Thermal status before each run | 0 in every row |
| Battery | 55% to 61%, on USB power |
| Brightness | automatic (mode 1). Value 55 to 57 for the first sets, 75 for rest and background. Accepted by the maintainer, not fixed |
| Refresh rate | `peak_refresh_rate` 120. Frames in the List windows presented at 120.7 Hz in both apps (`render_hz`). Timestats show 120/120 and 60/60 rates in both |
| Compile filter | `verify` for the not-compiled launch set. `speed` (`cmd package compile -m speed -f`) for every other set |
| Font scale | 0.9 (the phone's setting) |
| Night mode | on |
| Accessibility | as recorded per row |

## Results, set b

Verdicts are `compare.sh summarise`'s (spec §7.2). The script writes "design differs" where a fairness row makes a level verdict unsafe. This page lists every measure where the gallery reads worse as **behind**, whatever the script's note.

### Cold start (`am start -W`, TotalTime, median of 10)

| | Native twin | Gallery | Verdict |
| --- | --- | --- | --- |
| After install, not compiled | 216 ms (spread 53) | 263 ms (spread 82) | level (inside the spread); gallery +47 ms |
| Compiled `speed` | 222 ms (spread 49) | 259 ms (spread 52) | level (inside the spread); gallery +37 ms |

### Memory just after launch (compiled set, median of 10)

| | Native twin | Gallery | Verdict |
| --- | --- | --- | --- |
| PSS | 96,543 KB | 109,833 KB | behind, +13,290 KB (+13.8%) |
| EGL mtrack | 53,896 KB | 60,926 KB | behind, +7,030 KB |
| GL mtrack | 9,740 KB | 12,372 KB | behind, +2,632 KB |
| GPU memory | 36.97 MiB | 80.73 MiB | behind, +43.8 MiB |

Hardware acceleration differs (README fairness table): the twin draws through HWUI, the gallery through its own Vulkan surface.

### Settled (Home after List and three flings, median of 5)

| | Native twin | Gallery | Verdict |
| --- | --- | --- | --- |
| PSS | 75,846 KB | 76,064 KB | level |
| EGL mtrack | 23,433 KB | 23,433 KB | level |
| GL mtrack | 12,288 KB | 14,116 KB | behind, +1,828 KB |
| GPU memory | 80.65 MiB (84,570,112 B) | 82.44 MiB (86,441,984 B) | behind, +1.79 MiB (+2.2%) |
| Native heap | 15,458 KB | 14,253 KB | (no verdict) |
| Java heap | 6,524 KB | 2,236 KB | (no verdict) |

### List page, 10 flings in 40 s (median of 5)

| | Native twin | Gallery | Verdict |
| --- | --- | --- | --- |
| Frames presented | 3,233 | 3,203 | |
| Present interval, average | 8.29 ms | 8.29 ms | level |
| Present interval, P99 | 8.44 ms | 8.42 ms | level (script: design differs, rest length) |
| Worst frame (present interval max) | 8.60 ms (runs: 8.69, 8.55, 8.67, 8.60, 8.55) | 24.73 ms (runs: 8.57, 24.73, 16.49, 24.81, 24.80) | **behind**, +16.1 ms |
| Missed vsyncs | 0 (all runs 0) | 2 (runs: 0, 2, 1, 2, 2) | **behind**, +2 |
| Missed refreshes | 0 | 1 (runs: 0, 1, 1, 1, 1) | **behind**, +1 |
| Slow frame at a burst start | 0 | 1 (runs: 0, 1, 0, 1, 1) | **behind** |
| Stalls | 0 | 0 | level |
| Timestats dropped frames | 0 | 0 | level |
| CPU per presented frame | 8.007 ms | 5.713 ms | ahead |
| CPU, % of one core | 63.8 | 45.1 | ahead (script: design differs, frames drawn) |
| Gallery host lines (`frames=`): `ui_avg_us` / `ui_p99_us` / `render_p99_us` | | 684 / 3,108 / 1,348 µs | |

In 4 of 5 runs the gallery shows one slow frame of 16.5 to 24.8 ms (one or two missed vsyncs) at the start of a fling burst. The twin shows none. By AGENTS.md rule 17 this is an open defect.

Second window (tap Row 3, swipe Row 4 right; median of 5): the gallery reads ahead on average present interval (8.29 against 9.26 ms) and CPU per frame (6.44 against 8.72 ms). The twin's P99 of 49.7 ms comes from its pressed-state frames ("pressed state differs").

### Rest and background

| | Native twin | Gallery | Verdict |
| --- | --- | --- | --- |
| Rest, 60 s on Home after settling: frames, CPU ticks (1 run) | 0 frames, 0 ticks | 0 frames, 1 tick | no verdict (1 run) |
| Rest PSS, GPU memory (1 run) | 77,335 KB, 84,508,672 B | 79,555 KB, 86,441,984 B | no verdict (1 run) |
| Background (Home key, 30 s): frames, CPU (median of 3) | 0, 0 | 0, 0 | level |
| Background PSS (median of 3) | 51,863 KB | 40,256 KB | ahead |
| Background GPU memory | 11,292,672 B | no row (the gallery frees its surface) | |

### APK size (arm64-v8a)

| | Native twin | Gallery | Verdict |
| --- | --- | --- | --- |
| Total | 82,978 B | 4,971,881 B | behind |
| Native library | 0 | 4,869,232 B | behind |
| Dex | 61,948 B | 71,680 B | behind, +9,732 B |
| Resources | 1,865 B | 1,653 B | level |

## D-SEC-08 cost line (glyph staging wipe)

The baseline for the cost line is this build's List fling: P99 8.42 ms, worst frame 24.7 ms (median of 5), with the slow frame at a fling burst start in 4 of 5 runs. A page that uploads many glyphs makes those burst-start frames. The script does not tag which frames follow a glyph upload, so the line is the window's P99 and worst frame. A font-scale change is a system setting, and its variant is not run.

## Budget (`measure.sh release`)

No reading. `measure.sh release` installed the APK in the build folder, which another build had replaced (`6bb70435f589`). That build crashes at start: `IllegalStateException: the channel framebind.demo is reserved for the framework's own plugins` in `MainActivity` start-up. The script stopped at its focus check. `a8f78d` was reinstalled from a saved copy. The budget lines in AGENTS.md step 11 are debug-based.

## Earlier partial sets (no verdict, kept apart)

| Set | Gallery | Twin | Script | Rows | Why apart |
| --- | --- | --- | --- | --- | --- |
| a1 | `882dcbd33fcb` (built, Rust 1.99.0, HEAD `87cde343` plus the Gradle plugin work) | `34059da7b39c` | 22-column version | [`raw/2026-11-19-launch-not-compiled-gallery-882dcb.tsv`](raw/2026-11-19-launch-not-compiled-gallery-882dcb.tsv), 10 runs a side; [`raw/2026-11-19-size-gallery-882dcb-twin-34059d.tsv`](raw/2026-11-19-size-gallery-882dcb-twin-34059d.tsv) | the gallery APK was overwritten and exists nowhere |
| a2 | `a8f78d4495a3` | `34059da7b39c` | 22-column version, before the edit | [`raw/2026-11-19-settled-gallery-a8f78d-twin-34059d.tsv`](raw/2026-11-19-settled-gallery-a8f78d-twin-34059d.tsv), 5 runs a side | twin build differs from set b |

Discarded and not in `raw/`: the compiled launch set (the gallery APK was rewritten 13 s after the run hashed it, so its build is unknown); the List page set (stopped: the gallery APK had changed, and the script was edited during it); the not-compiled launch set (the script was edited during it); the two rest sets beyond their first pair.

Set a1 (not compiled, median of 10): twin TotalTime 232.5 ms, gallery 258.5 ms. Set a2 (settled, median of 5): PSS twin 79,741 KB, gallery 79,228 KB; GPU memory twin 84,566,016 B, gallery 86,433,792 B.

## Not measured

- Rest with 5 runs a side.
- Background with 5 runs a side.
- `measure.sh release`: it needs a gallery build that starts.
- The Fields page comparison (`page:fields`): `compare.sh` installs the APK from the build folder, and that build crashes at start.

## Set c, 2026-11-20, gallery `a76001120156` (stopped)

Gallery `a76001120156` (commit `f306d25e`, Rust 1.100.0), twin `f403a4e14a53`, `compare.sh` hash `76322316f15f`. Raw rows: [`raw/2026-11-20-c-page-list-1-gallery-a76001-twin-f403a4.tsv`](raw/2026-11-20-c-page-list-1-gallery-a76001-twin-f403a4.tsv). No verdict: the set has 1 complete run a side.

The List set (3 runs planned) stopped in run 2: another window took the focus, and the script stopped before sending input. Run 1, both apps: the gallery presented 3,201 frames, P99 8.42 ms, worst 24.80 ms, 3 missed vsyncs, 1 slow frame at a burst start, 0 stalls. The twin presented 3,234 frames, P99 8.43 ms, worst 8.55 ms, 0 missed vsyncs. The twin's run 2 first window (3,046 frames, worst 8.58 ms) ended near the stop and is not used.

The raw rows hold window totals only (`slow_at_burst_start`, `missed_vsyncs`, `input_paced`). They hold no per-interval times against the gesture's Down and Up, so the fling-start hypothesis cannot be decided from them.

### Set c, continued (session 7, 2026-11-20)

Same builds and script as above. Conditions: thermal status 0 before every run; battery 56% to 60%, on USB power; brightness automatic, value 26 to 38; compile filter `speed`; font scale 0.9. The single List run of session 6 is a labelled extra and is not part of these sets.

Raw rows:

- [`raw/2026-11-20-c-page-list-a-gallery-a76001-twin-f403a4.tsv`](raw/2026-11-20-c-page-list-a-gallery-a76001-twin-f403a4.tsv) (runs 1 to 3)
- [`raw/2026-11-20-c-page-list-b-gallery-a76001-twin-f403a4.tsv`](raw/2026-11-20-c-page-list-b-gallery-a76001-twin-f403a4.tsv) (runs 4 and 5, a second invocation, interleaved as the first)
- [`raw/2026-11-20-c-settled-gallery-a76001-twin-f403a4.tsv`](raw/2026-11-20-c-settled-gallery-a76001-twin-f403a4.tsv) (5 runs a side)
- [`raw/2026-11-20-c-launch-gallery-a76001-twin-f403a4.tsv`](raw/2026-11-20-c-launch-gallery-a76001-twin-f403a4.tsv) (10 runs a side, compiled `speed`)

| Measure (median) | Twin `f403a4` | Gallery `a76001` | Verdict |
| --- | --- | --- | --- |
| Cold start, compiled, 10 runs | 205.5 ms (spread 41) | 252 ms (spread 30) | **behind**, +46.5 ms |
| PSS just after launch | 103,932 KB | 118,058 KB | **behind**, +14,126 KB |
| GPU memory just after launch | 36.97 MiB | 80.73 MiB | **behind**, +43.8 MiB |
| Settled PSS, 5 runs | 75,651 KB | 77,825 KB | **behind**, +2,174 KB |
| Settled EGL mtrack | 23,433 KB | 23,433 KB | level |
| Settled GL mtrack | 12,284 KB | 14,116 KB | **behind**, +1,832 KB |
| Settled GPU memory | 80.65 MiB | 82.44 MiB | **behind**, +1.79 MiB |
| List: frames presented, 5 runs | 3,230 | 3,199 | |
| List: present interval average | 8.29 ms | 8.29 ms | level |
| List: P99 | 8.42 ms | 8.42 ms | level |
| List: worst frame | 8.59 ms (runs: 8.55, 8.56, 8.59, 24.89, 24.97) | 24.84 ms (runs: 24.76 to 24.90) | **behind**, +16.3 ms |
| List: missed vsyncs | 0 (runs: 0, 0, 0, 2, 2) | 2 (runs: 2, 2, 2, 4, 4) | **behind**, +2 |
| List: missed refreshes | 0 | 1 | **behind**, +1 |
| List: slow frame at a burst start | 0 (2 of 5 runs have one) | 1 (every run has 1 or 2) | **behind** |
| List: stalls, dropped frames | 0, 0 | 0, 0 | level |
| List: CPU per presented frame | 7.29 ms | 5.41 ms | ahead |

The twin shows the same 25 ms burst-start frame in 2 of 5 runs; the gallery shows it in 5 of 5, twice in 2 runs.

Not run in set c: rest, background, the not-compiled launch, `measure.sh release`, `page:fields`, and the Compose sets (time).

### Set c: Fields page and the budget line (session 12, 2026-11-20)

Fields page, gallery `a76001` against twin `f403a4`, 5 runs a side (3 + 2): [`raw/2026-11-20-c-page-fields-a-gallery-a76001-twin-f403a4.tsv`](raw/2026-11-20-c-page-fields-a-gallery-a76001-twin-f403a4.tsv), [`raw/2026-11-20-c-page-fields-b-gallery-a76001-twin-f403a4.tsv`](raw/2026-11-20-c-page-fields-b-gallery-a76001-twin-f403a4.tsv). The window types into Name, Email (Enter), Password (Enter) and Note. Both pages draw on their own while a caret blinks (`self_paced`), so the gaps between caret frames count as stalls (26 against 25) and missed vsyncs (about 1,550 in both). Those two rows get no verdict.

| Measure (median of 5) | Twin | Gallery | Verdict |
| --- | --- | --- | --- |
| Frames presented | 134 | 100 | (fewer frames for the same input) |
| Present interval P99 | 174.02 ms (41.45 to 182.28) | 57.97 ms (49.69 to 207.33) | ahead |
| Worst frame interval | 182.28 ms | 57.97 ms | ahead |
| CPU ticks over the window | 134 | 82 | ahead |
| CPU, % of one core | 5.32 | 3.23 | ahead |
| CPU per presented frame | 10.15 ms | 8.11 ms | ahead |
| Dropped frames (timestats) | 0 | 0 | level |

Budget line, `scripts/measure.sh release` (gallery `a76001`): every `frames=` line reads `frames=120`. `ui_avg_us` over the 10 lines runs 463 to 897 (median 599), under 1,000. `SUMMARY release: ui_p99_us=2100 render_p99_us=661 pss_animating_kb=78323 pss_idle_kb=86456 egl_mtrack_idle_kb=23433 gl_mtrack_idle_kb=14112 gpu_idle_mib=82.4 pss_settled_kb=85292 gpu_settled_mib=82.4 apk_bytes=5009601 idle_no_frames=PASS`. Settled PSS reads 85,292 KB (83.3 MB) and GPU memory 82.4 MiB. The budget in AGENTS.md step 11 is debug-based (102 MB PSS, 82 MB GPU): this release reading is 18.7 MB under it on PSS and 0.4 MiB over 82 MiB on GPU memory.

Not run in set c: background and rest against the twin.

## Set d, 2026-11-21, gallery 694aeb

Gallery `694aebf8a66d` (HEAD `7872bc12`, Rust 1.100.0) against twin `f403a4e14a53`. `compare.sh` with the battery-saver rule (hash `05a58fce60c6`). Set d ran between 43% and 46% battery while charging, with battery saver off (`low_power` 0) and thermal status 0 before every run. Brightness automatic, compile filter `speed`, font scale 0.9. The battery level is recorded with every row (43% to 44% for settled, 44% to 45% for the List runs).

Raw rows: [`raw/2026-11-21-d-settled-gallery-694aeb-twin-f403a4.tsv`](raw/2026-11-21-d-settled-gallery-694aeb-twin-f403a4.tsv) (5 runs a side), [`raw/2026-11-21-d-page-list-a-gallery-694aeb-twin-f403a4.tsv`](raw/2026-11-21-d-page-list-a-gallery-694aeb-twin-f403a4.tsv) (2 runs a side: adb lost the phone for a moment in run 3, `error: --latency poll failed`).

**Fix 2, staging buffer (settled, median of 5):**

| Measure | Set c gallery `a76001` | Set d gallery `694aeb` | Set d twin | Gallery against twin, set d |
| --- | --- | --- | --- | --- |
| GPU memory | 82.44 MiB | 80.43 MiB (84,336,640 B) | 80.65 MiB | level (gallery 0.22 MiB less) |
| GL mtrack | 14,116 KB | 12,060 KB | 12,284 KB | level |
| PSS | 77,825 KB | 75,169 KB | 75,220 KB | level |

The fix moved settled GPU memory down by 2.01 MiB and GL mtrack by 2,056 KB. The gallery now reads level with the twin on all three rows (set c: behind on GPU memory and GL mtrack).

**Fix 1, fling from the finger-up's event time (List, 2 runs a side, no verdict):**

| Measure | Set c gallery (5 runs) | Set d gallery (2 runs) | Set d twin (2 runs) |
| --- | --- | --- | --- |
| Slow frame at a burst start | 5 of 5 runs (two in 2 runs) | 1 of 2 runs | 1 of 2 runs |
| Worst frame | 24.84 ms | 8.65, 24.81 ms | 8.59, 24.86 ms |
| Missed vsyncs | 2 (2 to 4) | 0, 2 | 0, 2 |
| P99 | 8.42 ms | 8.43 ms | 8.42, 8.46 ms |

In set d the gallery and the twin each show one 25 ms burst-start frame in one of their two runs: the same count. Two runs are not a verdict. The full 5-run List set is open.
