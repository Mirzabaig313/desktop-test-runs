# Renderer final round, sitting 3 (and sitting 2's open items): Poco X8 Pro, 2026-11-27

The third sitting of the renderer's final test round (`2026-11-22-renderer-stage-0`, "Phone sessions"), with the two items sitting 2 left open: "Run S6 × 30" again after the host fix of `eaa63b65`, and the calibration scenes' areas for stage 0 task 22. Cable in. Build: a release APK of `eaa63b65` made with `--allow-screenshots` (the host fix for reports on frames a ticker paces). The purge on a real driver is not run: part S tasks 7 and 8 are not built (each blocked on an open question of that plan).

## "Run S6 × 30" again: stage 3's gate C on live frames

The lab page's sequence (S6's spinner, ten steps, 30 times, 300 frames at the spinner's own deadlines), partial redraw off against on (`partial=1`), five alternating runs each, the app restarted for each; thermal status 0 before and after. Each run's numbers are of the frame reports that arrived during it (about 37 a run, one a second).

| Run | Off: GPU median | Off: p90 | On: GPU median | On: p90 | On: `damage_pixels` (sum) |
| --- | --- | --- | --- | --- | --- |
| 1 | 5,596,077 ns | 5,628,846 | 124,308 | 132,385 | 219,024 |
| 2 | 5,607,385 | 5,640,923 | 128,000 | 135,923 | 212,940 |
| 3 | 5,604,539 | 6,088,846 | 124,000 | 143,385 | 212,940 |
| 4 | 5,618,769 | 5,655,616 | 126,385 | 132,692 | 212,940 |
| 5 | 5,616,693 | 5,644,231 | 127,615 | 132,538 | 212,940 |
| median | **5.61 ms** | 5.64 ms | **0.126 ms** | 0.133 ms | 212,940 |

With partial redraw on, a spinner step costs the GPU **97.8% less** (median 5.61 ms against 0.126 ms; the ranges do not overlap): each frame redraws about 5,800 pixels (the damage sum over about 37 samples) of the surface's 3,494,608. The gate asks the median to fall by at least half the modelled saving; the modelled saving of a frame that redraws 0.17% of the surface is above 99%, and the measured fall is 97.8%. Every run counted all 300 steps (`SequenceFrames`). With partial redraw off, `damage_pixels` is 0, as it is not measured. The off arm's 5.6 ms is a full-surface frame drawn 8 times a second, with the GPU at the low clock a light load keeps (the same scene under replay, the GPU kept busy, takes far less).

## The calibration scenes on the phone (stage 0 task 22's areas)

Each calibration scene of the lab page shown on the whole surface with `report=1`; the numbers are the scene's own report, read from the Lab page after Back (its first two lines hold the last report the app received). A logged `report …` line cannot carry them: a calibration scene runs 20 frames (about 0.17 s), and the host logs a report once for each second of drawing.

| Scene | Instances | Batches | Draws | Overdraw | `gpu` (one frame, the clock not held) |
| --- | --- | --- | --- | --- | --- |
| plain quad, full surface | 1 | 1 | 1 | 1.00 | 1.38 ms |
| rounded quad, full surface | 1 | 1 | 1 | 1.00 | 1.38 ms |
| shadow, full surface | 1 | 1 | 1 | 1.00 | 4.30 ms |
| glyphs, full surface | 2,296 | 1 | 1 | 0.38 | 0.60 ms |
| lines, full surface | 78 | 1 | 1 | 0.08 | 0.61 ms |
| batches, full surface | 200 | **1** | **1** | 0.00 | 0.15 ms |
| empty, full surface | 0 | 0 | 0 | 0.00 | 0.06 ms |

The full-surface quads and the shadow cover the surface (3,494,608 px), as on the host. The glyph scene's area is 0.38 of the surface to two decimals (the phone draws it with the system font, so the host's figure for it is not the phone's). **The batches scene draws one batch and one draw on the phone**: it was made to give task 22 the cost of a draw (`draw_weight`), and as built it cannot; an open point for task 22. Sitting 2's replay medians (every switch off, settled, µs per pass) go with these: empty 212, plain quad 410, rounded quad 408, shadow 1,068, glyphs 269, lines 255, batches 214.

## The zeroing allocator's cost (part S task 3, `ZeroOnFree`)

Two saved release APKs (arm64-v8a): `gallery-A-zeroing-on-c7f1da00.apk` (every freed byte zeroed, the default since D-SEC-09) and `gallery-B-zeroing-off-c4fed027.apk` (the opt-out), each installed in turn by `scripts/measure.sh release` (the APK placed at the gallery's release build path, today's build put back afterwards and checked byte-equal), A B A B; thermal status 0 after.

| Arm | Run | PSS settled | PSS animating | PSS on the List page | GPU settled | UI p99 | Render p99 | UI average per fling window | APK |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| zeroing on | 1 | 85,117 KB | 80,586 KB | 85,534 KB | 80.4 MiB | 2,379 µs | 1,304 µs | 525 to 959 µs | 5,121,481 B |
| zeroing off | 1 | 84,169 KB | 77,332 KB | 84,531 KB | 80.4 MiB | 1,948 µs | 808 µs | 542 to 885 µs | 5,023,073 B |
| zeroing on | 2 | 84,500 KB | 80,574 KB | 85,062 KB | 80.4 MiB | 2,078 µs | 628 µs | 567 to 905 µs | |
| zeroing off | 2 | 83,258 KB | 78,617 KB | 83,761 KB | 80.4 MiB | 2,127 µs | 653 µs | 574 to 888 µs | |

Zeroing on costs about **1.1 MB of settled PSS** (the means of the two runs: 84,809 against 83,714 KB) and about 2.6 MB while animating, and no measurable UI or render time: the fling windows' averages and the p99s overlap. GPU memory is the same. The APK of the zeroing build is 98 KB larger; the two builds are of different commits, so that difference is not the allocator's alone. Every run passed `idle_no_frames`.

## Against the Flutter twin (List page; battery)

`scripts/compare.sh run page:list --apps gallery,flutter` (5 runs each) and `run battery --apps gallery,flutter` (3 runs each): the gallery's release build of `eaa63b65` with `--allow-screenshots` and every renderer switch off, against the saved Flutter release APK (`e2700525`, arm64-v8a); release against release, `cmd package compile -m speed` on both, font scale 0.9, 1268 × 2756 at 120 Hz.

| Measure (List page, flings) | Flutter (median) | Framebind (median) | Verdict |
| --- | --- | --- | --- |
| average present interval | 8.29 ms | 8.29 ms | level |
| stalls | 10 | 0 | ahead |
| CPU per frame drawn | 8.196 ms | 5.548 ms | ahead |
| CPU (% of one core over the window) | 35.71 | 43.82 | design differs: frames drawn (Framebind's fling moves for 26.8 s, Flutter's for 14.4 s) |
| frames dropped (SurfaceFlinger timestats) | 0 | 0 | |
| pressed window: missed vsyncs | 145 | 0 | ahead |
| pressed window: stalls | 2 | 0 | ahead |

| Measure (battery window, List flings) | Flutter (median) | Framebind (median) | Verdict |
| --- | --- | --- | --- |
| batterystats per app (the CPU part on this phone) | 7.6 mAh (spread 0.1) | 7.0 mAh (spread 1) | level |
| thermal status after | 0 | 0 | |

The raw rows are `raw/2026-11-27-poco-round-s3-flutter-list.tsv` and `…-flutter-battery.tsv`; the summaries above are `compare.sh summarise`'s.

## Against the Compose twin (battery), every stage off and every stage on

`scripts/compare.sh run battery --apps gallery,compose`, 3 runs each, first with every renderer switch off and then with `coordinates=1,clamp=1,opaque=1,partial=1`: the gallery's release build of `eaa63b65` against the Compose twin's release build of 2026-11-25 (`compare.sh` installed it), 2-minute List windows, the charging state faked off and put back.

| Arm | Compose (median) | Framebind (median) | Framebind runs | Verdict | Thermal after |
| --- | --- | --- | --- | --- | --- |
| every stage off | 7.6 mAh (spread 0.12) | 8 mAh (spread 1) | 8, 7, 8 | level | 0 |
| every stage on | 7.6 mAh (spread 0) | 8 mAh (spread 1) | 7, 8, 8 | level | 0 |

Level in both arms. On the Poco batterystats' per-app figure is the CPU part only, at a resolution of 1 mAh for the gallery, so it cannot show what the stages change (GPU work); the whole-phone measure is the battery A/B on battery power (sittings 4 and 5). Raw rows: `raw/2026-11-27-poco-round-s3-compose-battery-off.tsv` and `…-on.tsv`.

## Values changed and restored

Recorded before the first change: both renderer properties empty, no validation property, the GPU debug settings unset, night mode yes, brightness automatic, screen timeout 600,000 ms, `user_rotation` 0, stay-awake off, battery 50% on USB, thermal status 0; the gallery installed 2026-11-27 (sitting 2's build), the Compose twin 2026-11-20, the Flutter twin 2026-11-20. Changed: the renderer property and `debug.framebind.frame_stats` (the S6 runs, the calibration reads, `measure.sh`, the Compose arm with every stage on), the installed gallery (`eaa63b65`, then the two saved zeroing APKs, then `eaa63b65` again by `compare.sh`), the Compose twin (reinstalled by `compare.sh` with its 2026-11-25 build), the apps' compilation (`cmd package compile -m speed`, part of `compare.sh`'s method), the charging state (faked off by `compare.sh` for each battery window and reset), and `/sdcard/fb-ui.xml` (each `uiautomator` dump, removed after reading). Restored at the end and read back: both properties empty, no validation property, the GPU debug settings unset, night mode yes, timeout, rotation and stay-awake as recorded, the charging state real (USB powered, 65%), nothing of ours on `/sdcard` or in `/data/local/tmp`, thermal status 0, the three apps stopped. The gallery installed is the release build of `eaa63b65` with `--allow-screenshots`.
