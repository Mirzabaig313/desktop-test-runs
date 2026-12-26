# The compositor's work per presented frame, three apps: Pixel 8 through Firebase Test Lab, probe 8, 2026-12-02

The question left open by [probe 7](2026-12-01-pixel8-frames-and-threads.md): does SurfaceFlinger spend more per presented frame on the gallery's frames than on the twins'? Probe 7 estimated the twins' frame counts; probe 8 counts them. `scripts/lab-energy.sh --probe 8`, started with `--async`: Test Lab run. Device: `shiba` (Pixel 8), Android 16, SDK 36, a user build. Builds: the gallery's release build of 2026-12-02 (`4e90a187`: the dialog's fade, the tighter card shadow and the straight-edge shadow shader, the navigator's half-pixel settle, the render thread's name), the Compose and Flutter twins' release builds of 2026-11-30. 12 arms of 40 s: the feed swipes and the transition cycle of [probe 5](2026-12-01-pixel8-heavy-and-resting-screens.md), each app and screen twice. Per arm: SurfaceFlinger's timestats for the app's own layer, `/proc` CPU of the app and `surfaceflinger`, and a whole `dumpsys SurfaceFlinger` (the HWC composition type). Output `raw/2026-12-02-pixel8-probe8-report.txt`.

**Correction, 2026-12-04:** the gallery's arms in this run ran with the frame report on (`report` unset; the probes set only `open=`, and the gallery turns its report on itself), so the gallery's numbers here include the report's cost, which is not measured; the twins paid nothing for it. The old numbers below are not rewritten.

## Results

Median of 2 arms:

| App and screen | Presented frames a second | `surfaceflinger` ms per frame | `RenderEngine` ms | The app's CPU ms per frame | Composition |
| --- | --- | --- | --- | --- | --- |
| Framebind, feed | 13.7 | 8.83 | 440 | **4.42** | DEVICE |
| Compose, feed | 11.8 | 9.54 | 435 | 8.63 | DEVICE |
| Flutter, feed | 13.7 | 7.36 | 380 | 5.22 | DEVICE |
| Framebind, transition | 11.3 | 8.00 | 390 | 4.44 | DEVICE |
| Compose, transition | 1.4 | 20.60 | 185 | 20.86 | DEVICE |
| Flutter, transition | 1.8 | 18.17 | 225 | 12.02 | DEVICE |

- **On this phone every app's layer is composed by the display hardware (`DEVICE`)**, the gallery's included.
- **The feed, where all three apps move on every swipe:** the compositor spends about the same per frame on each app's frames (8.8, 9.5 and 7.4 ms); the gallery's app CPU per frame is the lowest (4.42 ms against 8.63 and 5.22). Probe 7's reading that the compositor spends several times as much on a gallery frame rested on an estimated twin frame count and does not hold where the frames are counted.
- **The transition: the twins drew almost nothing.** Ten pushes and pops gave the Compose twin 58 presented frames and the Flutter twin 73 in 40 s (about 3 a cycle), against the gallery's 451; on the Poco the same cycle draws 859 frames in the Compose twin ([2026-12-01](2026-12-01-poco-second-round.md)). The probe's checks passed in every arm (the "Open" button found, a dry open and Back left "Card 1" on screen), so the pages were pushed and popped, but without motion. The likely cause is that the Test Lab phone runs with Android's animations turned off (animator duration scale 0), which Compose and Flutter follow and the gallery's navigator does not read: not checked, since no probe records the scales. **The transition arms of probes 5 and 8 therefore do not compare the apps' transitions**, and the next probe records the three animation scales and sets them to 1 for the run.

## Rerun with animations on (a Test Lab run)

The probes now record the phone's three animation scales and set them to 1 for the run (`1df0ef5f`). **The Test Lab Pixel 8 runs with all three at 0** (window, transition and animator: Android's animations off); the probe set them to 1 and put them back to 0 after (read back). Same builds and workloads as above. Output `raw/2026-12-02-pixel8-probe8b-report.txt`.

Median of 2 arms:

| App and screen | Presented a second | `surfaceflinger` ms per frame | The app's CPU ms per frame | GPU mW | CPU mW | memory mW | all rails mW |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Framebind, transition | 11.3 | 7.88 | **4.27** | 11.1 | **211.7** | **83.3** | **1,241.9** |
| Compose, transition | 11.7 | 7.77 | 6.96 | 9.2 | 260.6 | 88.5 | 1,346.1 |
| Flutter, transition | 15.0 | 7.81 | 4.83 | 14.3 | 245.6 | 92.8 | 1,308.4 |
| Framebind, feed | 13.4 | 9.70 | **4.08** | 13.1 | 324.8 (409.0 and 240.5) | 104.7 | 1,356.0 |
| Compose, feed | 11.9 | 10.19 | 7.85 | 11.2 | 247.0 | 88.9 | 1,285.2 |
| Flutter, feed | 13.8 | 7.46 | 4.97 | 13.5 | 230.9 | 85.9 | 1,267.0 |

- **Transitions, now compared:** the three apps present about as many frames and the compositor spends the same per frame on each (7.8 to 7.9 ms); the gallery's app CPU per frame is the lowest (39% under Compose, 12% under Flutter) and its CPU rails read 19% under Compose and 14% under Flutter. The gallery is ahead on transitions.
- **The feed with the tighter card shadow (`4e90a187`):** the gallery's GPU rails read 13.1 mW against Compose 11.2 and Flutter 13.5 (probe 5, before the change and with the phone's animations off: gallery 14.0, Compose 7.2). Its CPU rails' first arm, the first of the run, read 409.0 mW as the first arms of probes 3 to 5 did; its second 240.5 against Compose's 237.8 and 256.2.
- **Probes 3 to 8 before this rerun ran with Android's animations off.** The gallery's motion (its flings, the navigator) does not read the setting, so its arms animated; the twins' animated transitions did not (probes 5 and 8), and whether the twins' fling motion followed the setting is not recorded (their List flings scrolled as far as the gallery's in probe 3).

