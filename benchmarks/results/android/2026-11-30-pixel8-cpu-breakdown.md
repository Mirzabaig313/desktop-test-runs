# Where the CPU power goes: Pixel 8 through Firebase Test Lab, probe 4, 2026-11-30

The first split of the CPU power by thread, core and frequency, after [probe 3](2026-11-30-pixel8-energy-ab.md) showed the CPU at about 45% of the gallery's power and the GPU under 2%. Run by `scripts/lab-energy.sh --probe 4 --run`. Device: `shiba` (Pixel 8), Android 16, SDK 36, a user build. Test Lab run, test time 1,337 s. APKs: the gallery's release build of that day (`00f2c30e`, stages 0b, 1 and 2 at their defaults, the frame report off), the Compose twin and the Flutter twin with their card-feed pages (built 2026-11-30).

**Correction, 2026-12-04:** the gallery's arms in this run ran with the frame report on (`report` unset; the probes set only `open=`, and the gallery turns its report on itself), so the gallery's numbers here include the report's cost, which is not measured; the twins paid nothing for it. The old numbers below are not rewritten. The words "the frame report off" below are wrong.

## Method

- 14 arms, two passes, the second the first backwards: **floor** (the probe's own empty activity, no input), **G** (gallery, List flings as probe 3), **GF** (gallery card feed, `open=s2`, stage 2 on), **C** (Compose, List flings), **F** (Flutter, List flings), **GF0** (card feed with `opaque=0`, stage 2 off), **rest** (the gallery's List page, no input). 60 s windows; the List flings as probe 3 (20, 75% to 25% of the height in 100 ms); the feed flings 60% to 40% of the height in 300 ms, up and down in turn (the feed ends each window where it started, so its first card reads "Card 1" before and after). Every arm: thermal status 0 before and after, every input event accepted.
- Power: the rails trace of probe 3. CPU: `/proc/<pid>/task/*/stat` of the app, `surfaceflinger` and `system_server`, `/proc/stat` and each cpufreq policy's `time_in_state`, just before and just after the window; and a Perfetto `sched_switch`, `cpu_frequency` and `cpu_idle` trace.
- Read by `bun scripts/lab-energy-cpu-report.ts`; its output is `raw/2026-11-30-pixel8-cpu-breakdown-report.txt`.

## Results

Rail power over the window, median of 2 arms, in mW:

| | G (Framebind) | C (Compose) | F (Flutter) | GF (feed) | GF0 (feed, stage 2 off) | rest (List, still) |
| --- | --- | --- | --- | --- | --- | --- |
| GPU | **11.2** | 16.4 | 17.8 | 14.7 | 33.8 | 2.0 |
| CPU | **234.1** | 275.1 | 267.6 | 219.7 | 225.5 | 181.8 |
| Memory | **97.7** | 104.3 | 105.4 | 90.5 | 92.2 | 77.8 |
| Display | 199.3 | 197.7 | 195.1 | 206.8 | 206.5 | 194.9 |
| Android's per-app estimate (mAh per 60 s) | **0.091** | 0.200 | 0.180 | 0.083 | 0.158 | 0.0004 |

Every G against C and G against F difference of GPU, CPU and memory is beyond both spreads (each app's two arms within 11 mW of each other), and agrees with probe 3 (GPU -32% and -37%, CPU -15% and -13%).

**CPU over the still List page** (the rest arm, 181.8 mW, the phone's own background work with the gallery shown): flinging adds 52.3 mW for Framebind, 93.3 for Compose and 85.8 for Flutter.

**CPU time over the 60 s window, from `/proc`** (median of 2 arms):

| Process | G (Framebind) | C (Compose) | F (Flutter) |
| --- | --- | --- | --- |
| The app | **5,470 ms** | 8,535 ms | 9,500 ms |
| its main thread | 2,245 (the UI) | 4,085 | 4,660 |
| its next threads | `Thread-2` 1,995; `mali-event-hand` 490; `framebind-rende` 105 | `RenderThread` 1,620; `Jit thread pool` 1,270 | `1.raster` 3,000; `mali-event-hand` 645 |
| `surfaceflinger` | **7,865 ms** | 8,330 ms | 10,385 ms |
| `system_server` | 11,280 ms | 10,835 ms | 10,070 ms |

**Which cores, from the sched trace** (the part of the window the trace holds; ms on the little, mid and big cores, time-weighted average frequency):

| Thread | little | mid | big | MHz |
| --- | --- | --- | --- | --- |
| G `Thread-2` | 1,151 | 112 | 1 | 915 |
| C `RenderThread` | 3 | 774 | 46 | 1,610 |
| F `1.raster` | 0 | 822 | 604 | 1,135 |

**The card feed:** stage 2 lowers its GPU power from 33.8 to 14.7 mW (-56%); without stage 2 the feed's GPU power is three times the List's (33.8 against 11.2 mW), with it 1.3 times (14.7). Its CPU does not change beyond the spread (219.7 against 225.5 mW).

## What it shows

- Framebind's app process uses 36% less CPU time than Compose's and 42% less than Flutter's for the same flings, and the compositor (`surfaceflinger`) works less for it too (7.9 against 8.3 and 10.4 s).
- Its second busiest thread runs on the little cores at about 915 MHz; Compose's `RenderThread` runs on the mid cores at about 1,610 MHz and Flutter's `1.raster` on the mid and big cores. Energy per ms is far lower on a little core at a low clock, which is a large part of the CPU-rail gap.
- Where Framebind's own CPU time goes: the UI thread (Android's main thread) 2,245 ms, `Thread-2` 1,995 ms, the GPU driver's event thread 490 ms. Which code `Thread-2` runs is not known from this run: the render thread names itself `framebind-render` (`framebind-rende` in `/proc`, 105 ms), and no framework code names a thread `Thread-2`. Identifying it is the first step of the CPU work.
- `system_server` (about 11 s in every arm, `CachedAppOptimizer` and `ConnectivityService` the largest) is the phone's own background work, the same for every app.

## Limits of this run

- Two arms per app, not four as in probe 3.
- The floor arms are not a usable floor: their display rail read 267 and 1,425 mW and their CPU 248 and 176 mW (the empty activity's look and the run's first minutes). The rest arm is the baseline used above.
- The sched trace's 16 MB buffer held 31 to 40 s of each fling window (all 60 s at rest), so its per-core times cover part of the window; the `/proc` times cover all of it.
- The report's sched table leaves out each process's main thread (its thread id equals the process id); the `/proc` table has them.
