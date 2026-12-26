# Large blocks on Linux: huge pages, and glibc's mmap threshold, 2026-12-26

Two changes for apps on Linux, each measured in a real app: huge pages for large blocks in `ZeroOnFree` (kept, from 8 MiB on), and glibc's mmap threshold fixed at the app's start (measured and not kept). The decision is [D-MEM-07](../../../docs/decisions.md#d-mem-07).

**In short:** with huge pages a body of 32 MiB takes an app 21 to 41 % less time and 30 to 41 % less CPU time. The CPU times differ by more than the spread in every case, the times in two of four. The gallery's start, its memory and an answer of 1 MiB do not change by more than the spread; one of 8 MiB is level in a second, longer run. It costs 2.2 MiB more at the peak of a 32 MiB body with no named length, and 18.7 KB in the gallery's binary. A fixed threshold gives back what a freed block of 8 MiB held, and costs more in every value that was timed than the rule allows.

The spread is the distance between the quartiles, in brackets. Release builds, before and after in turns, in one session.

## Huge pages, the HTTPS half in an app

The program of [the plugin halves](2026-12-26-plugin-halves.md), `requests`, with `FRAMEBIND_DIRECT_AS_IN_AN_APP=1`, so its global allocator is an app's. Three rounds of 20 requests a side and case; each cell is the middle of the three medians. "No framework" is the direct libcurl call with the system's allocator and no wipe, from the same session.

| Case, a kept connection but for the first row | Time before, ms | Time after | CPU time before, ms | CPU time after | No framework: time, CPU time |
| --- | --- | --- | --- | --- | --- |
| 32 MiB, new connection | 31.75 (2.51) | 25.18 (5.52) | 24.77 (1.14) | 17.16 (1.82) | 35.47, 27.95 |
| 32 MiB | 30.74 (1.57) | 23.55 (9.30) | 23.41 (2.27) | 13.92 (2.97) | 30.11, 23.25 |
| 32 MiB, HTTP/1.1, no length named | 41.19 (6.35) | 29.77 (9.11) | 36.32 (9.67) | 25.34 (8.80) | 30.38, 29.11 |
| 32 MiB, HTTP/2, no length named | 66.73 (27.37) | 39.48 (16.45) | 32.85 (7.72) | 21.34 (6.84) | 52.20, 33.53 |
| 8 MiB | 5.31 (1.46) | 7.50 (0.86) | 2.34 (2.83) | 3.75 (0.20) | 6.26, 3.39 |
| 8 MiB, HTTP/1.1, no length named | 8.94 (4.61) | 7.57 (0.52) | 6.12 (4.24) | 4.71 (2.17) | 6.93, 6.41 |
| 8 MiB, HTTP/2, no length named | 11.82 (4.18) | 10.82 (2.04) | 5.49 (1.85) | 5.30 (2.18) | 13.24, 6.43 |
| 1 MiB | 0.92 (0.41) | 0.84 (0.43) | 0.55 (0.49) | 0.54 (0.40) | 1.08, 0.81 |
| 1 MiB, HTTP/1.1, no length named | 1.28 (0.65) | 1.29 (0.47) | 0.67 (0.39) | 0.58 (0.51) | 1.05, 0.89 |

The 8 MiB row with a named length reads slower because its three rounds jump between about 5 and about 7.5 ms on both sides. Four rounds a side of 60 requests settled it: 7.32 to 8.07 ms before and 6.61 to 7.67 after, with 3.32 to 3.69 and 3.00 to 3.61 ms of CPU time, level. In the same run the CPU time of 32 MiB fell from 27 to 15 ms (named), from 38 to 27 ms (HTTP/1.1, no length named) and from 33 to 25 ms (HTTP/2).

**The gap to the direct call is one of allocators.** With no length named, 32 MiB over HTTP/1.1 takes the half 11.1 to 12.9 ms longer than the direct call when both have the system's allocator (three rounds, all behind). With an app's allocator on both sides the difference is 0.8 to 3.5 ms before the change and 1.2 to 2.9 ms after, all level: an app that calls libcurl from Rust itself pays the same wipes and copies.

Resident memory, MiB, medians of 5 processes of 5 requests:

| Case | Peak before | Peak after | Kept before | Kept after |
| --- | --- | --- | --- | --- |
| 1 MiB | 15.83 (0.07) | 15.89 (0.11) | 15.83 (0.07) | 15.89 (0.11) |
| 8 MiB | 22.87 (0.04) | 22.88 (0.02) | 22.87 (0.04) | 22.88 (0.02) |
| 32 MiB | 46.67 (0.05) | 46.69 (0.05) | 14.93 (0.02) | 14.82 (0.06) |
| 8 MiB, HTTP/1.1, no length named | 30.67 (0.17) | 30.60 (0.09) | not changed | |
| 32 MiB, HTTP/1.1, no length named | 46.87 (0.17) | 49.07 (0.17) | not changed | |
| 32 MiB, HTTP/2, no length named | 46.99 (0.10) | 49.11 (0.17) | not changed | |

The 2.2 MiB are one huge page of the reply, which is there whole when the first of the collected pieces is copied into it.

## Huge pages, the desktop gallery

"The same again" is a copy of the old binary, so it shows what the machine alone does. 8 starts a side under headless weston, 1.3 s at rest. The tour is 9 starts under weston in an Xvfb window: the Images page from the sidebar, 15 steps of the wheel, and Home again.

| Measure | Before | The same again | After |
| --- | --- | --- | --- |
| Home, first frame, ms | 95.8 (11.5) | 100.8 (9.3) | 98.7 (11.3) |
| Home, resident at rest, MiB | 104.40 (0.20) | 104.38 (0.57) | 104.28 (0.16) |
| `open=images`, first frame, ms | 81.2 (6.9) | 82.3 (7.1) | 84.8 (15.1) |
| `open=images`, resident at rest, MiB | 102.94 (0.21) | 102.61 (0.53) | 103.05 (0.53) |
| Tour, resident on Images, MiB | 114.55 (0.44) | 114.61 (0.32) | 114.62 (0.18) |
| Tour, resident back on Home, MiB | 114.78 (0.28) | 114.75 (0.38) | 114.86 (0.31) |
| Tour, CPU time, ms | 730 (40) | 760 (60) | 740 (50) |

All level, and none of the gallery's memory was a huge page: its largest block was 1 MiB. **The Images page shows no photo on Linux**, since the Linux host has no picture decoder, so no decoding was measured.

## Why from 8 MiB

- A block written in part holds a whole huge page for each place written. In a zeroed block of 4 MiB with 256 KiB written and then one byte in the next huge page, the process held 0.5 MiB with small pages and 2.3 MiB with huge ones. The text atlas is such a block, and its largest is 4 MiB.
- The first write to a huge page took 0.06 ms in the mean of 240 and 2.07 ms at most (a small page: 0.001 and 0.005 ms). Nothing in the framework makes a block of 8 MiB or more in a frame.
- Where a kernel is short of whole huge pages, the first write can also wait while it joins small ones (`defrag`). That was not measured.

## The mmap threshold, not kept

`mallopt(M_MMAP_THRESHOLD, 1 MiB)` at the start of the Linux host, tested and built, then removed. glibc raises its threshold when a mapped block is freed; a fixed one keeps mapping large blocks, and each goes back when it is freed. An app's allocator on both sides, the half, and the rounds of one session:

| Case | glibc's own threshold | Fixed at 1 MiB |
| --- | --- | --- |
| 8 MiB, no length named, HTTP/1.1: peak | 30.53 MiB (0.19) | 22.84 (0.11) |
| 8 MiB with its length: kept after | 22.75 MiB (0.05) | 14.76 (0.10) |
| 1 MiB, HTTP/2: CPU time, three rounds of 80 | 0.97, 1.05, 1.28 ms | 1.69, 1.48, 1.74 |
| 8 MiB, no length named, HTTP/1.1: CPU time, three rounds of 80 | 5.25, 5.54, 5.75 ms (2.2 to 3.1) | 9.52, 8.81, 9.54 (1.6 to 2.0) |
| 8 MiB with its length, new connection: CPU time, three rounds of 80 | 5.20, 5.66, 5.57 ms (0.7 to 0.8) | 6.45, 6.62, 6.94 (0.7 to 1.0) |
| Gallery, home at rest | 104.74 MiB (0.27) | 104.02 (0.42) |
| Gallery after the tour | 115.21 MiB (0.15) | 115.76 (0.32) |
| Page faults in the tour | 16,357 (951) | 19,506 (829) |

The CPU rows of three rounds have huge pages on both sides. Memory that goes back is asked for again at the next block, and each page of it costs a fault.

Other values, set with `MALLOC_MMAP_THRESHOLD_`: the gallery starts with three blocks of 1 MiB, the text atlas among them. With 256 and 512 KiB they are mapped as with 1 MiB, and the home page rested 1.1 and 0.5 MiB lower; smaller answers then pay the faults too, which was not timed. With 2 and 4 MiB they come from a heap, and the home page rested 0.7 and 0.5 MiB higher (spread 0.4). With 2 MiB the tour ended 1.5 MiB higher (0.2), and 1 MiB answers cost no less than with a threshold of 1 MiB. Raising glibc's trim threshold to 4 MiB with it took that cost away and left the gallery 1.2 to 1.6 MiB higher.

So a body of 8 MiB with no named length can still peak at twice its size, and the process keeps 8 MiB after a body of 8 MiB with a named length. The first is an accepted exception ([D-MEM-07](../../../docs/decisions.md#d-mem-07)).

## Machine

A shared virtual machine: 8 AMD EPYC processors, 16 GB, Debian 13, Linux 6.18.60, x86-64, glibc 2.41, huge pages on `madvise` (`enabled` and `defrag`). The load before a case was 0.3 to 1.4. libcurl, weston and Mesa as in [the plugin halves](2026-12-26-plugin-halves.md). Huge pages: commit `88c3841e9` with the change on it. The threshold: an earlier session the same day, on commit `ba56f253b` with the HTTPS plugin's changes that were committed after it.

Not measured: arm64, a kernel set to `always` or `never`, a machine short of memory, and a graphics card's driver, whose own blocks come from the same `malloc`.
