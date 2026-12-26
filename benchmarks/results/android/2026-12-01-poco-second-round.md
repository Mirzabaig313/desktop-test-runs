# A second round on the Poco X8 Pro: the compositor, slow swipes, and the sheets and transition screens against Compose, 2026-12-01

Cable in. Builds: the gallery's release build of that day (`460bc14c`: the navigator's push settles within half a pixel, the render thread keeps its name, the app's fling-curve choice and the `fling=spline` lab key); the Compose and Flutter twins' release builds of 2026-11-30. Thermal status 0 throughout.

## The compositor composes both apps alike on this phone

`dumpsys SurfaceFlinger` with the gallery on S6 and with the Compose twin on its feed: on this phone every layer on screen is composed by the GPU (`CLIENT`): the app's window, the status and navigation bars and a full-screen `MiuiPaperContrastOverlay`, for both apps. The two apps' layers have the same properties (opaque, `blend=NONE`, `dataspace=V0_SRGB`, `isSecure=true`, no transform). The same transition workload in both apps (ten cycles: tap the first card's "Open", 2 s, Back, 2 s; `surfaceflinger`'s and the app's CPU from `/proc/<pid>/stat`, presented frames from SurfaceFlinger's timestats):

| | Framebind | Compose |
| --- | --- | --- |
| Presented frames | 866 | 850 |
| `surfaceflinger` CPU | 8.88 s (10.3 ms a frame) | 9.25 s (10.9 ms a frame) |
| The app's CPU | **4.40 s** | 6.84 s |

On this phone the compositor costs the same per frame for both apps. The gap the Pixel 8 suggested ([probe 7](2026-12-01-pixel8-frames-and-threads.md): about 8 to 11 ms a gallery frame against an estimated 1.7 ms a Compose frame) rests on an estimated Compose frame count; it needs the twin's presented frames counted on the Pixel.

## One slow swipe of the card feed

`input swipe 634 1653 634 1102 300` on each app's feed, the first card in view 4 s later:

| App | First card in view |
| --- | --- |
| Framebind, default (the phone's `OverScroller`) | Card 3, top at y 161 |
| Framebind, `fling=spline` (the in-tree stock spline) | Card 2, top at y 156 |
| Flutter twin | Card 2, top at y 156 |
| Compose twin (the same afternoon) | Card 2, top at y 156 |

With the stock spline the gallery stops where the Compose and Flutter twins stop; with the phone's own scroller it glides about one card further, as the phone's own lists do ([the afternoon's finding](2026-12-01-poco-feed-vs-compose.md)).

## `page:transition` and `page:sheets`, 3 runs each

`scripts/compare.sh run page:transition --apps gallery,compose --runs 3` and `page:sheets`. Raw: `raw/2026-12-01-compose-page-transition.tsv`, `raw/2026-12-01-compose-page-sheets.tsv`.

| Measure | Compose (median) | Framebind (median) | Verdict |
| --- | --- | --- | --- |
| **Transition**: frames | 859 | 875 | |
| present interval, average | 8.95 ms | 8.47 ms | ahead |
| present interval, p99 | 24.85 ms | 16.57 ms | design differs: rest length |
| missed refreshes | 57 | 18 | design differs: rest length |
| stalls | 0 | 0 | level |
| CPU, % of one core | 15.16% | 9.91% | ahead |
| CPU per frame | 7.101 ms | 4.583 ms | ahead |
| **Sheets**: frames | 1,019 | 22 | |
| time in motion | 8,402 ms | 34 ms | |
| CPU, % of one core | 12.9% | 0.42% | design differs: frames drawn |

- **Transition:** with the navigator's half-pixel settle the gallery draws as many frames as the twin (875 against 859) and is ahead on CPU (a third less) and on smoothness.
- **Sheets:** the gallery's dialog appears and goes without an animation (22 frames for ten opens and ten closes; `crates/framebind-widgets/src/dialog.rs` has no enter or exit motion), while the Compose twin's dialog animates both ways (about 50 frames each). The CPU figure compares no motion with motion and says nothing about efficiency; the missing motion is a native-feel difference from Android's dialogs, recorded here and open.

## Values changed and restored

Recorded: both renderer properties and `debug.vulkan.layers` empty, brightness automatic (67), screen timeout 600,000 ms, rotation locked at 0, airplane mode off, animation scales 1.0, battery saver off, night mode yes, thermal status 0. Changed: the renderer property (`open=s6`, `open=s7`, `open=s2`, `open=s2,fling=spline`, cleared after each), `debug.framebind.frame_stats` (set by `compare.sh`, cleared), SurfaceFlinger's timestats (enabled and cleared for the frame counts; left enabled, as `compare.sh` found them), the installed gallery (now the release build of that day). Read back: every recorded setting as before; the apps stopped; no file of ours in `/data/local/tmp` or `/sdcard`.
