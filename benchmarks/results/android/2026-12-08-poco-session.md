# Live Updates screenshots, the background clipboard clear, the first frames of a push and a pop, and part S task 19's first measures: Poco X8 Pro, 2026-12-08

A phone session; the second half ran over wireless debugging. Thermal status 0 before every run. Battery 66% at the start and 59% at the end, not charging (`powered=none`) for every measured run. Device: Poco X8 Pro, Android 16, SDK 36, HyperOS 3.0.

Builds, release, compiled `speed` by `compare.sh`:

- the gallery, APK `6620c06a06f6`: the working tree with the clipboard fix and the 1% step below, both committed afterwards in `e8b94341`; kept outside the repository as `gallery-release-clipfix.apk`. The screenshots used `27e73c7eaedc` (the same tree before the clipboard fix);
- the Compose twin, APK `9fefc9402394`: the tree with the 1% step (`compose-release-autostep1.apk`).

The `commit` column of the raw files is the repository's HEAD at the time of each run (it moved during the session as other commits landed), not the build's.

## 1. Live Updates, task 9's screenshots

Plan `2026-12-03-live-updates-plugin`, task 9. "Advance every second" stepped 10% a second, so a bar filled in 10 s, too fast to see move or to photograph. At the maintainer's request it now steps 1% (`AUTO_STEP`, in both apps; `e8b94341`).

Six screenshots, three of each app: the status chip with the Super Island on Home (at 9% and 7%), the notification shade, and the lock screen in the hidden mode. Both apps' live updates are drawn by the system and look the same in each place. The screenshots are not in the repository.

## 2. The clipboard clear in the background (part S, G4)

- **The defect.** The maintainer copied a test password in the gallery, went Home, waited past the 60 s clear, and pasted it in another app: it pasted. HyperOS gives `WRITE_CLIPBOARD` the uid mode `foreground` (read with `appops`), so a `clearPrimaryClip` from an app in the background is refused without an error.
- **The fix** (`e8b94341`, `ClipClearPolicy.kt`, 27 tests in `ClipClearPolicyTest`). After a blind clear of a stamped clip, the host keeps the clip pending and clears it at the app's next return to the front if it is still the app's clip. Recorded in `docs/security.md`, D-SEC-13 (dated line) and the host contract ("Limit: a phone that refuses background clipboard writes").
- **Checked on the phone with the fixed build.** The clear was refused at 60 s in the background; at the app's return the clip was cleared; the maintainer then pasted in the other app and nothing was pasted.
- **What stays.** While the app is away, the clip stays on this phone until it returns, for any app: the system refuses the write, not the framework. A clip copied before the app's process ended stays until another clip replaces it.

## 3. The first frames of a push and a pop

Plan `2026-12-08-first-frame-latency` (M1 to M3). `scripts/compare.sh run page:transition`, ten pushes and ten pops a run. The count is `slow_at_burst_start` (a burst's first intervals longer than 1.5 periods), summed over the runs, push and pop split, from `raw/2026-12-08-compose-page-transition-bursts.txt`.

| Set | Panel | Runs | Gallery push | Compose push | Gallery pop | Compose pop |
| --- | --- | --- | --- | --- | --- | --- |
| M1 | as found: 60 Hz at rest, 120 Hz in motion | 3 | 19 (8, 7, 4) | 7 (3, 3, 1) | 13 (3, 6, 4) | 1 (0, 0, 1) |
| M2 | 120 Hz chosen in Settings by the maintainer; not held at rest (below) | 3 | 7 (3, 1, 3) | 9 (6, 2, 1) | 15 (4, 8, 3) | 0 (0, 0, 0) |
| M3, under a Perfetto trace | Custom 120 Hz; not held at rest (below) | 1 | 9 | 1 | 0 | 1 |

- **The panel was not held at 120 Hz.** In the M3 trace, SurfaceFlinger's active mode reads 60 Hz at the input of 17 of 20 gallery bursts and 18 of 20 twin bursts, and each of those bursts starts with the touch boost's switch from 60 Hz to 120 Hz. M2's files hold the 25 ms intervals that switch makes, so M2's panel likely rested at 60 Hz too. M1 against M2 therefore does not isolate the panel's switch, and the three sets show no effect of the setting.
- **What the trace shows** (the plan's section "M3, read"; reader `scripts/first-frame-trace.ts`). Two causes of the gallery's 9 late push starts in M3:
  - **Early presents, the gallery only (4 of 9).** 16 of 80 gallery push frames were shown one refresh before the time SurfaceFlinger gave their vsync, and the run of early frames ends with a 16.6 ms interval. The twin had none. SurfaceFlinger's frame timeline holds no frames for the gallery's layer: its Vulkan buffers carry no vsync id or wanted present time. By where its long intervals fall (frames 4 to 9), this is likely most of the gallery's late pop starts in M1 and M2.
  - **The mode switch, both apps (5 of 9).** When the 120 Hz period is confirmed, SurfaceFlinger moves the app's next vsync about 5 ms later, and the app's next callback comes 22 ms after the first. The twin's slower first frame often hides that gap. One run, so the counts do not show a difference between the apps.
- **Ruled out in M3:** slow or small cores, slow first frames, frames that send nothing, and the GPU clock.
- One set (`20261208-a`) ran with the panel capped at 60 Hz by mistake: restoring `miui_refresh_rate` to its recorded value 60 with `settings put` capped the panel. Every interval in it is a 60 Hz period, so it counts nothing and is not used.
- HyperOS ignored `settings put system min_refresh_rate 120.0`, so the maintainer set the rate by hand.

## 4. Part S task 19, the native comparison (first measures)

Plan `2026-11-19-m25-s-security-hardening`, task 19, step 2. The gallery has `ZeroOnFree` (task 2) and the background wipe (tasks 7 and 8). Three runs a side, interleaved, the panel at Custom 120 Hz. Raw files `raw/2026-12-08-compose-launch.tsv`, `-settled.tsv`, `-page-list.tsv` and `-background.tsv`; the summaries are `scripts/compare.sh summarise <file>`.

| Gate | Measure (median of 3) | Compose | Gallery | Reading |
| --- | --- | --- | --- | --- |
| G3 | Cold start, `TotalTime` | 213 ms (runs 277, 213, 197) | 293 ms (394, 288, 293) | **behind**, +80 ms: every gallery run is slower than every twin run. `compare.sh` reads "level" only because the spreads are wide |
| G3 | PSS just after launch | 84,108 KB | 116,037 KB | behind; the known accounting effect: Android charges the swapchain images to the app until each has been shown once (`docs/status.md`) |
| G3 | Settled PSS | 85,706 KB | 80,212 KB | **ahead**, 5.5 MB less |
| G3 | Settled GPU memory | 84,639,744 B | 84,418,560 B | level |
| G3 | List, ten flings: present interval average | 8.36 ms | 8.30 ms | level |
| G3 | List: CPU per presented frame | 8.52 ms | 5.22 ms | **ahead** |
| G3 | List: stalls, dropped frames | 0, 0 | 0, 0 | level |
| G3 | List: the gallery's `ui_avg_us` (host report) | — | 630 µs (`ui_p99_us` 2,982) | under the 1,000 µs budget; the twin has no such report |
| G1, G5 | Background PSS, 10 s after Home | 59,297 KB | 41,281 KB | **ahead**, 18 MB less |
| G1, G5 | Frames in the background, 30 s | 0 | 0 | level |
| G4 | The clip after time away | stays until the app returns (the system refuses the write) | cleared at the return | see section 2 |

- **Cold start reads behind,** as in November's 10-run sets (+46.5 ms on 2026-11-20, against the twin's 205.5 ms and the gallery's 252 ms then). Today's gap is larger: the twin's median moved by 7.5 ms and the gallery's by 41 ms. Three runs cannot say whether `ZeroOnFree` or something else since November added that time. A 10-run launch set, and one with `ZeroOnFree` replaced by the system allocator, would.
- **The List's flings differ by design:** the gallery's fling runs longer (`motion_ms` 26,802 against 16,893), so it presents more frames (3,203 against 2,023), and the twin's rest gaps are longer. The rows that depend on that (P99, missed vsyncs, CPU as % of one core) are marked "design differs" by `compare.sh` and not read here.

**Not run:**

- **G1 and G5's first frame after return,** on List and Fields, against the twin's. `compare.sh` has no scenario for it, and the Compose twin has no Fields page.
- **The background purge's time on its own.**
- **G7,** a tap through an overlay: no overlay app on the phone.
- **Step 1,** the twin's clipboard page and overlay page.
- **Step 2b,** the panic marker check in logcat.

So task 19 is not done.

## Values changed and restored

Recorded before the session: the renderer property, `debug.framebind.frame_stats` and `debug.vulkan.layers` empty; animation scales 1.0; screen timeout 600,000 ms; `min_refresh_rate` unset, `peak_refresh_rate` 120, `miui_refresh_rate` 60.

Changed:

- the installed gallery and Compose twin (the builds above);
- the renderer property during the runs (cleared by `compare.sh` after each);
- the gallery's clipboard (a test password, cleared by the fixed build);
- the refresh rate.

Read back: every recorded value as before except the refresh rate. The maintainer chose to keep the rate at Custom 120 Hz (`miui_refresh_rate` 120); the M3 trace shows that this setting still lets the panel fall to 60 Hz between bursts. Neither app was running, and no live update was left. The Perfetto traces were pulled off the phone and deleted from it. They are kept outside the repository: 357 MB at 120 Hz and 236 MB for the 60 Hz set.
