# Forge against LLVM, 2026-12-16

The gallery's arm64 Android library on LLVM as shipped (L: LTO, one codegen unit), on LLVM without LTO (L0), and on forge (LTO off). Forge task 6, cut short: what is below is what was measured.

## Build (the Mac, 10 cores, 16 GB; `scripts/build-android.sh release` from an empty target folder)

| | L | L0 | forge 0.2.1 | forge 0.2.2 |
| --- | --- | --- | --- | --- |
| Wall time, s (each run) | 83.5 | 61.0, 51.9 | 28.3, 28.2 | 43.9, 31.7 |
| Peak memory of all compiler processes, GiB | 2.64 | 3.53, 3.44 | 2.49, 2.34 | 2.26, 2.36 |
| APK at `fc93115f`, bytes | 7,768,789 | 7,972,669 | 7,977,597 | 7,976,485 |

Runs with another compiler at work in more than 5% of the samples are left out, so L has one. Memory is the sum of `ps` resident sizes every 0.5 s, so pages that processes share count more than once. An adb install overlapped the first 0.2.2 run. Debug builds and rebuilds after an edit were not measured: other builds disturbed them.

## Phone (Poco X8 Pro, Android 16, wireless debugging; builds of `fc93115f`)

| Gallery, median | L | forge 0.2.1 | forge 0.2.2 |
| --- | --- | --- | --- |
| Page transitions: frame interval, ms | 8.29 | 8.29 | 8.29 |
| Page transitions: CPU a frame, ms | 4.165 | 4.106 | 4.173 |
| List flings: frame interval, ms | 8.29 | 8.29 | not run |
| List flings: CPU a frame, ms | 4.882 | 4.902 | not run |
| Memory at rest, PSS KB (1 run) | 92,557 | not run | 91,199 |
| GPU memory, MiB | 82.4 | not run | 82.4 |

Transitions: 3 runs an arm. Flings: 5 runs on L, 2 valid of 3 on 0.2.1. No difference between the arms is larger than the spread between runs. The Compose twin, in the same runs: 6.3 to 6.7 ms of CPU a frame in transitions, 9.0 to 9.1 in flings.

Not run: the gallery walk and `cargo ndk-test` on a forge build, the iPhone sizes with `-dead_strip`.
