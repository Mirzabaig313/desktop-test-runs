# The dialog's motion against the platform's: Poco X8 Pro, 2026-12-03

Task 9 of the scale-transform plan: the gallery's dialog (fade plus 0.9 to 1.0 growth, 200 ms, `3f2e98d4` to `71aaab63`) against the Compose twin's dialog on the Poco, cable in. Builds: the gallery's release build of 2026-12-03 (`71aaab63`), the Compose twin's release build of 2026-11-30 with its Sheets page. Thermal status 0 throughout.

## By eye

Three opens and closes in each app, dark mode: the maintainer judged them close, with small differences. The card shadows (feed, dark and light mode): no difference the maintainer could see.

## `page:sheets`, 3 runs each

`scripts/compare.sh run page:sheets --apps gallery,compose --runs 3` (a first attempt stopped when the phone left USB during run 2). Raw: `raw/2026-12-03-compose-page-sheets.tsv`.

| Measure | Compose (median) | Framebind (median) | Verdict |
| --- | --- | --- | --- |
| Frames | 1,020 | 459 | |
| Bursts | 10 | 20 | |
| Time in motion | 8,418 ms | 3,787 ms | |
| CPU per frame | 4.704 ms | 3.786 ms | ahead |
| CPU, % of one core | 11.76% | 4.22% | design differs: frames drawn |
| Present interval, p99 | 8.43 ms | 16.61 ms | design differs: clock differs |
| Stalls | 0 | 0 | design differs: clock differs |

**These rows do not compare the two dialogs' motion.** The Compose twin's `Dialog` is a window of its own, and Android animates its enter and exit as a window animation: the system moves and fades the window's layer, and the app draws no frame for it. `compare.sh` counts the frames of the app's own layer, so the twin's 1,020 frames and 10 bursts are its main window's (the buttons' ripples), not the dialog's. The gallery's 20 bursts are its 10 opens and 10 closes, each about 190 ms.

## The platform's dialog motion, from a SurfaceFlinger layers trace

A Perfetto trace (`android.surfaceflinger.layers`, `MODE_ACTIVE`, 6 s) of one open and close of the twin's dialog, read from the layer snapshots (`LayerProto`: `position` 11, `color` 20, `transform` 23, `flags` 22; field numbers from Perfetto's copy of AOSP's `surfaceflinger_layers.proto`). The motion is applied to an "animation-leash of window_animation" layer above the dialog's window.

| | Enter | Exit |
| --- | --- | --- |
| Duration | about 230 ms (232.5 ms first to last snapshot, ±8 ms) | about 147 ms (149.9 ms, ±8 ms) |
| Motion | slides up 65 px (about 20 dp at 3.25 px/dp) to its place | slides a further 32.5 px (about 10 dp) up |
| Alpha | 0 → 1 | 1 → 0 |
| Scale | 1.0 throughout (the transform is the identity in every snapshot) | 1.0 throughout |
| Curve (best fit) | cubic-bezier(0.2, 0, 0, 1), rms 0.0025 | cubic-bezier(0.3, 0, 1, 1), rms 0.0039 |

Alpha and the slide share one progress value (they differ by at most 0.0002). No dim layer changes: the twin draws its own scrim inside the dialog's window (its window dim is 0), so the scrim fades with the window. **On this phone (HyperOS 3, Android 16) the platform's dialog slides up and fades; it does not scale.** The gallery's dialog grows from 0.9 and fades over 200 ms, the values of AOSP's `dialog_enter.xml` and `dialog_exit.xml`.

## Why they differ: the gallery copied the wrong resource

The Android 16 platform resources (`platforms/android-36/android.jar`, read with `aapt2 dump resources` and `aapt2 dump xmltree`) show two dialog animation styles:

| Style | Used by | Enter | Exit |
| --- | --- | --- | --- |
| `Animation.Dialog` | the pre-Material themes only (`Theme`, `Theme.Holo`) | `dialog_enter`: scale 0.9 to 1.0 (`decelerate_quint`) and alpha 0 to 1 (`decelerate_cubic`), 220 and 150 ms | `dialog_exit`: the reverse |
| `Animation.Material.Dialog` (and `Animation.DeviceDefault.Dialog`, its child with no items of its own) | every Material and DeviceDefault dialog theme | `popup_enter_material`: alpha 0 to 1 and a slide from 20 dp below (`popup_enter_animation_from_y_delta`), 220 ms (`config_activityDefaultDur`), `@interpolator/standard` = cubic-bezier(0.2, 0, 0, 1) | `popup_exit_material`: alpha 1 to 0 and a slide 10 dp up (`popup_exit_animation_to_y_delta`, printed by `aapt2` as `16777206dp`, that is 2^24 - 10), 150 ms (`config_activityShortDur`), `@interpolator/standard_accelerate` = cubic-bezier(0.3, 0, 1, 1) |

The trace above matches `Animation.Material.Dialog` in every value: 20 dp and 10 dp, 230 ± 8 and 147 ± 8 ms against 220 and 150, and the same two curves. So HyperOS does not change the dialog's motion here; the gallery's dialog followed the pre-Material style. The Compose twin's dialog window takes its animation style from the app theme (`Theme.ComposeTwin`, parent `Theme.DeviceDefault.DayNight`; Compose's `DialogWindowTheme` sets no animation). On 2026-12-03 the maintainer approved switching the gallery's dialog to the Material motion and renaming `Dialog::fade(bool)` to `Dialog::animated(bool)`. The platform's motion on other makers' phones (Samsung, OnePlus) is not read here.

## After the switch to the Material motion

Build: the gallery's release build of that day from the uncommitted switch (commit field `13c16bd4-dirty`: slide plus fade, 220 and 150 ms, as the table above; `Dialog::animated`), against the same Compose twin build.

By eye (dark mode, the gallery then the twin): the maintainer saw the gallery's dialog close by sliding further up and fading out; the twin's platform dialog closes the same way, and the maintainer decided to keep Android's close (2026-12-03).

`scripts/compare.sh run page:sheets --apps gallery,compose --runs 3` (the rows appended to `raw/2026-12-03-compose-page-sheets.tsv`, commit field `13c16bd4-dirty`):

| Measure | Compose (median) | Framebind (median) | Verdict |
| --- | --- | --- | --- |
| Frames | 1,018 | 428 | |
| Bursts | 10 | 20 | |
| Time in motion | 8,435 ms | 3,473 ms | |
| CPU per frame | 4.980 ms | 4.142 ms | ahead |
| CPU, % of one core | 12.63% | 4.20% | design differs: frames drawn |
| Present interval, p99 | 8.44 ms | 16.61 ms | design differs: clock differs |
| Stalls | 0 | 0 | design differs: clock differs |

As before, the twin's rows count its main window's frames, not its dialog's (the system animates the dialog's window). The gallery's 20 bursts are its 10 opens (220 ms) and 10 closes (150 ms). Values changed: the installed gallery, `debug.framebind.frame_stats` (set to 1 by `compare.sh`, which does not restore it; cleared by hand), SurfaceFlinger's timestats (left enabled, as found). Read back: every recorded setting as before except the automatic brightness level (58, then 64).

## Values changed and restored

Recorded: both renderer properties and `debug.vulkan.layers` empty, brightness automatic (60), screen timeout 600,000 ms, rotation locked at 0, airplane mode off, animation scales 1.0, battery saver off, night mode yes, thermal status 0. Changed: the renderer property (`open=s2`, `open=s3`, cleared after each; left at `report=0,open=s3` by the run the USB drop stopped, then cleared), night mode (no for the light-mode look, yes again after), `debug.framebind.frame_stats` (set by `compare.sh`, cleared), SurfaceFlinger's timestats (left enabled, as `compare.sh` found them), the installed gallery (the release build of that day), a trace file in `/data/misc/perfetto-traces/` (removed). Read back: every recorded setting as before except the automatic brightness level (60 then 65, set by the phone's light sensor); the apps stopped; no file of ours on the phone.
