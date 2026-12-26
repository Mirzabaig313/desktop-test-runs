# Pixel 6, after fixes 1 and 3 of the GPU energy defect (2026-11-22)

One session on the Pixel 6 (`oriole`, Android 17, Mali-G78, build `CP3A.261005.002.A1`), release builds, the same battery scenario as on 2026-11-21 ([`2026-11-21-pixel-6.md`](2026-11-21-pixel-6.md)): one minute of List flings and one minute at rest per window, three windows per set. The phone is restored and the test apps are removed (`phone-restore.sh --uninstall`, read back: stay-awake 0, frame statistics 0, no test app, thermal status 0).

## What is measured

- Gallery `0fee20eb397f`, built from the working tree of 2026-11-22 on top of `1baf34ef`: fix 1 (a clear-coloured quad over nothing is dropped, D-RENDER-12) and fix 3 (the swipe row owns its backing, D-VIEW-10), with the part S work of the same day in the tree (the `ZeroOnFree` type, not installed; sensitive layouts wipe themselves; `Scene::wipe`, not called).
- Compose twin, the release build of 2026-11-20.
- Thermal status 1 before the first gallery set, 0 after every window. Battery 64% to 82% on AC power.

## Method and its limits

`compare.sh run battery` reads batterystats before and after each window and never resets it. After each set the app's UID line and the "Global" GPU line are read from `dumpsys batterystats --charged`.

- The UID line of an app installed in this session holds only this session's use, so its `GPU=` value is the app's GPU estimate for its windows.
- The global GPU line holds a day of use (53.0 mAh at the start) and prints three digits, so a difference of it is good to 0.1 mAh only.
- On 2026-11-21 the Compose twin's UID line had no GPU part; in this session it has one. The reason is not known.
- The parts are batterystats' estimates, not readings of a power sensor (`IPowerStats` fails with `FAILED_TRANSACTION` on this phone).
- Each number is one set of three windows. The two gallery sets differ by 0.25 mAh, so the spread of a set is of that size.

## Results

| Set (three windows) | UID GPU | per window | UID CPU | Global GPU difference |
| --- | ---: | ---: | ---: | ---: |
| Gallery, first set | 0.453 mAh | 0.151 | 0.502 mAh | not read before the set |
| Compose | 0.421 mAh | 0.140 | 0.720 mAh | 0.7 mAh (53.0 to 53.7) |
| Gallery, second set | 0.70 mAh (1.15 less 0.453) | 0.232 | 0.497 mAh | 0.8 mAh (53.7 to 54.5) |

For comparison, one window on 2026-11-21 before the fixes: gallery UID GPU 0.803 mAh (global 0.820), Compose global 0.200, Flutter global 0.126.

- The gallery's GPU estimate per window falls from 0.80 mAh to 0.15 and 0.23 mAh: 71% to 81% lower.
- Against Compose in the same session the gallery reads 0.15 and 0.23 against 0.14 by the UID lines, and 0.8 against 0.7 by the global line. The gallery is level to about 1.6 times Compose, where it was four to six times. With this spread the session does not show which. The defect stays open (rule 17) until a measure reads level or ahead, or the maintainer accepts it.
- The gallery's CPU estimate is lower than Compose's in both sets: 0.50 against 0.72 mAh.
- `battery_mah` (the battery gauge's difference per window) reads 3.06, 3.32, 3.40 and 3.5, 3.5, 3.4 for the gallery and 3.33, 3.40, 3.42 for Compose: level.

## At rest

`compare.sh run rest`, the gallery on its Home page for 60 s: 0 frames, 0 CPU ticks, no frame-rate vote from its layer. PSS 74.1 MB. This confirms on a phone that the gallery draws no frame at rest; the investigation of 2026-11-21 had it only from the host test.

## Facts read from the phone (no change made)

- `pm list features`: `android.hardware.strongbox_keystore=300`, `android.hardware.hardware_keystore=400`, `android.hardware.keystore.app_attest_key`.
- `cmd gpu vkjson`, saved as [`raw/2026-11-22-pixel6-vkjson.json`](raw/2026-11-22-pixel6-vkjson.json): 169 extension names; `protectedMemory` 1; `VK_KHR_incremental_present`, `VK_EXT_swapchain_maintenance1`, `VK_GOOGLE_display_timing`, `VK_EXT_host_image_copy`, `VK_KHR_dynamic_rendering` and `VK_EXT_load_store_op_none` are listed.

## Second session, cut short (one set each)

Gallery `23c2de6752ed` (a later build of the same day: fixes 1 and 3, with `app!` installing the `ZeroOnFree` allocator) and the Compose twin, three windows each, the gallery first. The session was stopped during the gallery's second set and the phone restored; that set's rows are deleted.

| Set (three windows) | UID GPU | UID CPU | Global GPU | `battery_mah` per window |
| --- | ---: | ---: | ---: | --- |
| Gallery `23c2de` | 0.217 mAh | 0.155 mAh | 0.231 | 4.2, 4.56, 4.61 |
| Compose | 0.185 mAh | 0.217 mAh | 0.195 | 4.46, 4.55, 4.54 |

These rows are not comparable with the first session's and are weak evidence at most:
- The "since charged" period of batterystats started again during this session (the global GPU line reads 54.9 before the gallery's set, 0.231 after it and 0.195 after Compose's), so each line covers an unknown part of its set.
- `battery_mah` per window is about 1 mAh higher for both apps than in the first session; the reason is not known (the battery was at 83% to 89% on AC power).

What they show, with those limits: the gallery's GPU estimate is close to Compose's (0.22 against 0.19) and its CPU estimate is lower (0.16 against 0.22) with the zeroing allocator installed. No cost of the allocator can be read from these rows.

## Not done in this session

The maintainer decided on 2026-11-23 that the next Pixel session runs after renderer stages 1 to 3 are built; the items below wait for it.

- The List page against Flutter on this phone.
- A Flutter battery set on the same day.
- More sets, which the spread above calls for before "level" is claimed.

Raw rows: `raw/2026-11-22-pixel6-gallery-battery-after-fixes.tsv`, `raw/2026-11-22-pixel6-compose-battery.tsv`, `raw/2026-11-22-pixel6-gallery-battery-after-fixes-b.tsv`, `raw/2026-11-22-pixel6-gallery-rest.tsv`.
