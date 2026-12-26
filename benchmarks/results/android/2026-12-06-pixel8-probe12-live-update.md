# The Live Updates plugin against the Compose twin: Pixel 8 through Firebase Test Lab, probe 12, 2026-12-06

Why: rule 17 and design §12 of the Live Updates plugin: both apps' live updates are drawn by the system, so the comparison measures what each app does to feed it. Probe 10 (2026-12-06, two runs) showed what the Test Lab Pixel's user build allows: binder transactions with the process list, `system_server`'s `enqueueNotificationWithTag` server slice, and scheduling; not input events, and not the app's own AIDL slice. So the tap's time is a trace marker the test writes right before it injects the tap.

`scripts/lab-energy.sh --probe 12` (`b3666517`), Test Lab run, 2 test cases passed, `--no-record-video`. Device: `shiba` (Pixel 8), Android 16, SDK 36. Builds: the gallery's release build of `5d47402e`'s tree (no Live Updates code changed since `b4179a49`), the Compose twin's release build of `b4179a49`. Two arms, gallery then twin: the permission held before the arm in both (`permission_before=1`), one rehearsal with accessibility on, then accessibility off and 20 rounds, each round its own trace: tap Start, then Advance 3.5 s later; Start replaces the update the round before left running, in both apps. After the rounds Start and Advance were found where the rehearsal found them (`start_moved=0`, `advance_moved=0`) in both arms. Output `raw/2026-12-06-pixel8-probe12-live-update-report.txt`.

## Results, 20 rounds each

The tap's time is the test's trace marker in all 20 rounds of each arm (the clock stamp, kept as a fallback, reads within 0.5 ms of it). A post counts when a binder reply to the app follows `system_server`'s `enqueueNotificationWithTag` slice.

| Measure | Framebind: median (90th percentile) [range] | Compose: median (90th percentile) [range] | Reading |
| --- | --- | --- | --- |
| 1. Start, tap to post (ms) | **91.4** (96.5) [75.2 to 106.0] | 95.0 (100.5) [81.1 to 103.9] | level |
| 2. Advance, tap to post (ms) | **86.3** (90.9) [76.5 to 101.4] | 84.8 (90.9) [73.7 to 102.1] | level |
| 3. Start, CPU of the app's threads, tap to 1 s after the post (ms) | **26.1** (34.3) [9.3 to 41.1] | 32.1 (35.2) [27.0 to 38.3] | ahead |
| 3. Advance, the same (ms) | **19.2** (24.7) [10.4 to 30.2] | 32.3 (34.9) [24.3 to 36.5] | ahead |
| 4. Start, calls into the notification service | 5 (5) | 5 (5) | level |
| 4. Advance, the same | 2 (2) | 2 (2) | level |
| 4. Of them `enqueueNotificationWithTag` | 1 a post | 1 a post | level |
| 5. The plugin's Kotlin, dex code bytes (`scripts/live-update-size.ts`) | 9,854 (43 classes) | 9,638 (the page's 35 classes) | level |

- **Tap to post: level.** Start reads 3.6 ms less in the gallery by medians and Advance 1.5 ms more; each inside the other's range, the 90th percentiles 96.5 against 100.5 and 90.9 against 90.9 ms.
- **CPU: ahead,** by 6.0 ms on Start (−19%) and 13.1 ms on Advance (−41%) by medians; the gallery's 90th percentile is below the twin's median on Advance. The window holds Start's end of the update left running before it, in both apps.
- **Calls: level,** five calls into the notification service on Start and two on Advance in both apps, one of them the post; which methods the others are is not broken down here.
- **Size: level** on the Kotlin side, 216 bytes more in the gallery (R8 decides what stays, so the figure is an estimate). The plugin's Rust share is not measurable on the stripped release library (`strip = true`); a library with symbols is a second build.

## Verdict

Level or ahead on every measure design §12 names, on the Test Lab Pixel 8. No measure reads behind, so rule 17 records no open defect for the plugin on this device.

## Not run, and open

- The measure on the Poco (task 9).
- The plugin's Rust share of the library.
- The iOS half of rule 17: there is no iOS host.
