# Energy on a Pixel 8 through Firebase Test Lab: Framebind against Compose and Flutter, and stage 2 off against on, 2026-11-30

The first power reading of the gallery by part (GPU, CPU, memory, display), from the Pixel 8's power rails, after the Poco's charge counter could not resolve one ([2026-11-30](2026-11-30-poco-battery-opaque-short.md)). Run by `scripts/lab-energy.sh --probe 3 --run` ([probe 2](2026-11-30-pixel8-testlab-probe2.md) found the routes). Device: `shiba` (Pixel 8), Android 16, SDK 36, a user build, in Test Lab. Test Lab run, test time 1,223 s (an earlier run ran the same arms and recorded no trace: perfetto may not read a config file in `/data/local/tmp`, so the config now goes on its stdin, as in probe 2).

**Correction, 2026-12-04:** the gallery's arms in this run ran with the frame report on (`report` unset; the probes set only `open=`, and the gallery turns its report on itself), so the gallery's numbers here include the report's cost, which is not measured; the twins paid nothing for it. The old numbers below are not rewritten. The words "the frame report off" below are wrong.

## Method

- Apps, all release builds: **G**, the gallery at its defaults (stages 0b, 1 and 2 on, the frame report off), built from `00f2c30e`; **G0**, the same APK with `debug.framebind.renderer=opaque=0` (stage 2 off); **C**, the Compose twin (`dev.framebind.composetwin`); **F**, the Flutter twin (`dev.framebind.fluttertwin`, Flutter 3.50.1, built 2026-11-30).
- Order G, G0, C, F, F, C, G0, G, twice: 16 arms, 4 per app.
- Each arm: a plain `am force-stop` of the three apps, the lab property set and read back, the app started with `Context.startActivity`, the Home page's "List" found in the accessibility tree and tapped, then a 60 s window of 20 flings, one every 3 s, each `compare.sh`'s List fling (half width, 75% to 25% of the height in 100 ms), sent with `UiAutomation.injectInputEvent` on a connection made with `FLAG_DONT_USE_ACCESSIBILITY`, so no app builds an accessibility tree during the window. Screen brightness pinned to manual 128 for the run (the device's manual 10 restored after).
- Power: a Perfetto trace of the 24 power rails (`android.power`, `collect_power_rails`, about one sample a second per rail) around each window; each rail's energy counter is read at the window's start and end, linear between samples, and divided by the window. GPU is the two G3D rails, CPU the four CPU rails, memory the DDR and MIF rails, display the two display rails. "App parts" below is their sum; the 24 rails together also hold the modem, Wi-Fi and other rails that no app here drives.
- Android's own per-app estimate: `dumpsys batterystats --reset` before each window and `--checkin` after it, the app's `pwi` line (mAh for the window).
- Every arm: 200 of 200 input events accepted, the window 60.0 s, thermal status 0 before and after, the app's uid found, the list scrolled. Per-arm numbers: `raw/2026-11-30-pixel8-energy-ab-report.txt` (the output of `bun scripts/lab-energy-report.ts`).

## Results

Median over each app's 4 arms, in mW, with the smallest and largest arm:

| Part | G (Framebind) | G0 (stage 2 off) | C (Compose) | F (Flutter) |
| --- | --- | --- | --- | --- |
| GPU | **9.3** (7.6 to 9.8) | 12.6 (12.2 to 13.6) | 14.1 (13.7 to 15.1) | 15.3 (14.7 to 16.0) |
| CPU | **259.3** (258.1 to 331.0) | 263.7 (260.2 to 319.5) | 315.8 (309.6 to 417.4) | 307.2 (304.2 to 310.8) |
| Memory | **107.2** (105.5 to 119.0) | 109.1 (108.4 to 114.0) | 116.1 (114.7 to 134.3) | 118.9 (117.7 to 119.5) |
| Display | 201.2 | 200.6 | 199.6 | 197.5 |
| App parts | **576.8** (575.2 to 656.8) | 586.3 (582.8 to 645.6) | 646.0 (637.4 to 766.0) | 639.1 (637.2 to 640.3) |
| All 24 rails | 1,319.2 | 1,263.8 | 1,441.4 | 1,329.1 |
| Android's per-app estimate (mAh per 60 s window) | **0.082** (0.080 to 0.083) | 0.091 (0.090 to 0.094) | 0.188 (0.185 to 0.191) | 0.168 (0.165 to 0.171) |

Rows scrolled per window: G and G0 247 to 250, C 258 to 264, F 586 to 619. The same input scrolls the Flutter twin about 2.4 times as far (its fling physics), so F builds more rows per second than the others; G and C scroll the same distance.

## What it shows

- **GPU:** Framebind's GPU rails read 34% lower than Compose's and 39% lower than Flutter's, beyond the spread of every app. Stage 2 lowers the gallery's GPU power by 26% (12.6 to 9.3 mW, beyond both spreads): the first energy reading of stage 2. On this list the GPU is a small part of the power: about 9 to 15 mW against about 260 to 320 mW of CPU.
- **App parts:** Framebind 576.8 mW against Compose 646.0 (-10.7%) and Flutter 639.1 (-9.7%). By the report's rule (a difference inside the larger spread is no verdict) the CPU, memory and app-parts differences read "inside the spread", because the run's first three arms (G, G0 and C of round 1) read higher CPU, 331, 320 and 417 mW, than every later arm (318 mW or less); the cause was not checked. Without those three arms the apps do not overlap: G 575.2 to 578.3, C 637.4 to 647.4, F 637.2 to 640.3 mW.
- **All 24 rails:** inside the spread for every pair; they include the modem (about 330 mW) and Wi-Fi rails, which move with the network, not the app.
- **Android's per-app estimate** puts Framebind at 0.082 mAh a minute of flinging against Compose 0.188 (-57%) and Flutter 0.168 (-51%), each app's four arms within 0.006 mAh of each other; stage 2 lowers it by 10%. The estimate covers the app's own process; the rails also carry the system's share of the same work (the compositor, input), which is about the same for every app, so the per-app gap is wider than the rails' gap.
- Stage 2's gate E (design §9.5, reported, not required) has its first reading here, on a Pixel 8 rather than the Poco: GPU power falls 26%, app parts 1.6% (586.3 to 576.8 mW), no part rises.

## Values changed and restored

Test Lab's device: brightness mode manual, level 10 at the start; pinned to manual 128 for the run and restored; the renderer property empty at the end (read back). The traces were copied out of `/data/misc/perfetto-traces` and removed there by the probe.
