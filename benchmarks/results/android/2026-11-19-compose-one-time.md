# Comparison with Jetpack Compose (2026-11-19 and 2026-11-20)

This page began as a one-time comparison on 2026-11-19. On 2026-11-20 the maintainer made the Compose twin the standing native comparison on Android (D-TEST-09); the file keeps its name. The platform-views twin is a frozen reference ([`2026-11-19-release-baselines.md`](2026-11-19-release-baselines.md), set b). Every number here is from one phone, in one sitting.

## Builds

| | Gallery | Compose app |
| --- | --- | --- |
| Package | `dev.framebind.gallery` 0.1.0 | `dev.framebind.composetwin` 0.1.0 |
| APK SHA-256 (first 12) | `1f440b1a0d5a`, 4,984,425 bytes | `1e514fc2ac6d`, 1,692,947 bytes |
| Build | release, Rust 1.100.0, commit `bbe28e7e`, nothing uncommitted in the crates | release, R8, Compose BOM 2026.06.01 (Compose 1.11.4, Material 3 1.4.0), debug-signed |

Script: `scripts/compare.sh` at commit `b35b0c14` (SHA-256 prefix `76322316f15f`, the same before and after every run). The gallery build here differs from set b's (`a8f78d`). So the gallery is compared with Compose only inside this set. The twin's set b numbers appear beside them as context only.

## Conditions (every row)

| | |
| --- | --- |
| Phone | Poco X8 Pro (2511FPC34I), Android 16 |
| Thermal status before each run | 0 |
| Battery | 73% to 75%, on USB power; battery temperature 35.3 to 38.2 C across the session |
| Brightness | automatic (mode 1), value 57 |
| Refresh rate | `peak_refresh_rate` 120 |
| Compile filter | not-compiled launch set: gallery `verify`, Compose `speed-profile` (the Compose APK ships a baseline profile, which the phone applies at install). Every other set: `speed` |
| Font scale | 0.9 |

Raw rows in `raw/`:

- [`2026-11-19-compose-size.tsv`](raw/2026-11-19-compose-size.tsv)
- [`2026-11-19-compose-launch-not-compiled.tsv`](raw/2026-11-19-compose-launch-not-compiled.tsv) (10 runs a side)
- [`2026-11-19-compose-launch.tsv`](raw/2026-11-19-compose-launch.tsv) (10 runs a side)
- [`2026-11-19-compose-settled.tsv`](raw/2026-11-19-compose-settled.tsv) (5 runs a side)
- [`2026-11-19-compose-page-list.tsv`](raw/2026-11-19-compose-page-list.tsv) (1 run a side, stopped; see below)

## Results

Verdicts are the gallery against Compose, from `compare.sh summarise`'s rule (spec §7.2).

| Measure | Twin, set b (context) | Compose | Gallery `1f440b` | Gallery against Compose |
| --- | --- | --- | --- | --- |
| Cold start, after install, median of 10 | 216 ms (`verify`) | 204.5 ms (`speed-profile`) | 274.5 ms (`verify`) | level (inside the spread: 214 and 157), gallery +70 ms |
| Cold start, compiled `speed`, median of 10 | 222 ms | 216.5 ms | 261 ms | **behind**, +44.5 ms (spreads 42 and 36) |
| PSS just after launch (compiled) | 96,543 KB | 84,161 KB | 115,062 KB | **behind**, +30,901 KB |
| GPU memory just after launch | 36.97 MiB | 78.70 MiB | 80.73 MiB | **behind**, +2.04 MiB |
| Settled PSS, median of 5 | 75,846 KB | 108,905 KB | 81,177 KB | **ahead**, 27,728 KB less |
| Settled GPU memory | 80.65 MiB | 80.71 MiB | 82.43 MiB | **behind**, +1.72 MiB |
| Settled GL mtrack | 12,288 KB | 12,352 KB | 14,112 KB | **behind**, +1,760 KB |
| List fling, P99 frame interval | 8.44 ms | 8.46 ms (1 run) | 8.41 ms (1 run) | no verdict (1 run) |
| List fling, worst frame | 8.60 ms | 25.05 ms (1 run) | 24.87 ms (1 run) | no verdict (1 run) |
| List fling, missed vsyncs / stalls | 0 / 0 | 12 / 0 (1 run) | 2 / 0 (1 run) | no verdict (1 run) |
| List fling, CPU per presented frame | 8.01 ms | 8.27 ms (1 run) | 5.13 ms (1 run) | no verdict (1 run) |
| Rest, background | see set b | not run | not run | |
| APK total | 82,978 B | 1,692,947 B | 4,984,425 B | **behind**, +3,291,478 B |
| APK native library | 0 | 10,096 B | 4,881,776 B | behind |
| APK dex | 61,948 B | 1,546,128 B | 72,940 B | ahead |
| APK resources | 1,865 B | 71,493 B | 1,653 B | ahead |

Notes that touch the numbers:

- **Run 1 of a set carries the profile installer.** Compose's `profileinstaller` writes its profile 5 to 6 s after the first frame of the first launch after an install. Compose's run 1 of the not-compiled set is 406 ms; its other nine runs are 192 to 249 ms. The medians include run 1.
- **Settled PSS in Compose** reads 86,422 KB in run 1 and 106,856 to 109,247 KB in runs 2 to 5. Its Java heap median is 28,604 KB, against the gallery's 2,216 KB.
- **Fling physics differ.** Compose uses its own decay (`splineBasedDecay`), not the phone's `OverScroller` that the gallery and the twin use. The same swipe can travel a different distance and run a different time. In the one List run, the motion lasted 16.9 s in Compose against 26.8 s in the gallery, and Compose presented 2,028 frames against the gallery's 3,200. The script records frames and motion time, not distance. So the List frame rows compare different amounts of motion.
- **Hardware acceleration differs.** Compose draws through Android's renderer, as the twin does; the gallery uses its own Vulkan surface. The launch memory rows carry that note.

## The List page set: stopped

The List set stopped at Compose's first run with `error: no control labelled 'Row 3' on screen`. A dump of the Compose app shows why. After Back and a new open of the List page, the list keeps its scroll position. The first visible rows are "Row 40" to "Row 49", not "Row 1" onward, so the second window (tap Row 3, swipe Row 4) finds no Row 3. The labels themselves work: rows are `android.widget.Button` nodes with `content-desc="Row N"`, and "List" on Home is found. The fix belongs in the Compose app (the List page's scroll state outlives the page), not in the script. Fixed in the app on 2026-11-20: Back from List drops the List page's saved state (`PageStates`, test `PageStatesTest`), so List opens at the top each time; release APK SHA-256 `feb86e90ea0f95a97776204692052402c6514121f4ab1d40c9bd1ac8a141f646`. Not run on the phone, so this file's numbers are unchanged. The first window of run 1 completed for both apps and is in the raw file. Rest and background were not run within the 30-minute session.

## List and background, 2026-11-20 (session 8)

Gallery `a76001120156` (commit `f306d25e`, Rust 1.100.0) against Compose `feb86e90ea0f` (its List opens at the top; a probe run first confirmed the script finds "Row 3"). This gallery build differs from the `1f440b` set above, so these rows stand on their own. Script hash `76322316f15f`. Conditions: thermal status 0 before every run, battery 62% to 67% on USB power, brightness automatic (value 38), compile filter `speed`, font scale 0.9. Each set ran as two invocations (3 runs, then 2), interleaved.

Raw rows: [`raw/2026-11-20-compose-page-list-a.tsv`](raw/2026-11-20-compose-page-list-a.tsv), [`raw/2026-11-20-compose-page-list-b.tsv`](raw/2026-11-20-compose-page-list-b.tsv), [`raw/2026-11-20-compose-background-a.tsv`](raw/2026-11-20-compose-background-a.tsv), [`raw/2026-11-20-compose-background-b.tsv`](raw/2026-11-20-compose-background-b.tsv).

| Measure (median of 5) | Compose | Gallery `a76001` | Gallery against Compose |
| --- | --- | --- | --- |
| List: frames presented, motion time | 2,019 frames in 16.92 s | 3,204 frames in 26.82 s | different motion (see below) |
| List: present interval average | 8.35 ms | 8.29 ms | level |
| List: P99 | 8.51 ms (8.47 to 8.54) | 8.41 ms (8.39 to 8.42) | ahead, 0.10 ms less |
| List: worst frame | 25.08 ms (24.87 to 82.92) | 24.79 ms (8.58 to 24.82) | level |
| List: missed vsyncs | 15 (14 to 21) | 2 (0 to 2) | ahead, 13 fewer |
| List: slow frame at a burst start | 1 (every run) | 1 (4 of 5 runs) | level |
| List: stalls, dropped frames | 0, 0 | 0, 0 | level |
| List: CPU per presented frame | 8.40 ms | 5.61 ms | ahead, 2.79 ms less |
| List: CPU, % of one core | 41.7 | 44.4 | behind, +2.7 points, over 59% more frames and 58% more motion time |
| List, second window (tap, swipe): P99 | 8.48 ms (2 runs at 16.6) | 8.42 ms | ahead |
| Background: frames, CPU ticks | 0, 0 | 0, 0 | level |
| Background: PSS | 55,919 KB | 38,323 KB | ahead, 17,596 KB less |
| Background: GPU memory | 11,292,672 B | no row (the surface is freed) | |

Compose's own fling decay moves the same swipe for a shorter time: its window has 16.9 s of motion against the gallery's 26.8 s. The frame-time rows compare frames presented during motion, not the same motion. The script records frames and motion time, not distance. Rest was not run.
