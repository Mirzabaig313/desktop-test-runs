# The plugins' desktop halves beside direct calls, Linux, 2026-12-26

The HTTPS half beside libcurl called directly in the same program, the desktop gallery's start with and without that half, and the connectivity half's answer beside the portal's own. Release builds. How to run it: [benchmarks/README.md](../../README.md).

**In short:** time and CPU time are level in every case with a named length, and at 1 MiB with none, but for the time of one run. Memory read behind in one case that matters: a response that names no length cost the half up to twice the body at its peak, and the process kept that memory after. That is changed: the process keeps nothing of it, and a body of 32 MiB peaks 0.1 to 0.5 MiB above the direct call. Two things stay behind, a body of 8 MiB still peaks at twice its size, and one of 32 MiB takes 13 to 15 ms longer and 12 to 15 ms more CPU time ([after the change](#a-response-that-names-no-length-after-the-change)). The half also brings libcurl into the app at every start: 8.4 MiB more resident memory, 1.3 MiB of it private, and no measurable time.

"Behind" and "ahead" mean that the median of the differences, turn by turn, is larger than the spread; the spread is the larger distance between the quartiles of the two sides. All else is "level".

## The HTTPS half and libcurl's easy interface

Both sides send a `GET` to a TLS server on the machine's loopback, taking turns, and who goes first changes each turn. Each side has 20 requests after 4 to warm up. Both use the same `libcurl.so.4`, HTTPS only, no redirects, TLS 1.2 or later, the server's certificate as the one root, and libcurl's own choice of HTTP version. Each request runs on a new thread. Status, kept headers and every byte of the body were checked for each request and were equal.

"New connection" makes and closes a client for each request, and that is in the time. "Kept connection" uses one client for all.

| Case | Side | Time, median | p95 | Range | Spread | CPU time, median | Median difference: time, CPU | Reads |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 MiB, new connection | half | 3.06 ms | 5.97 | 1.94 to 8.26 | 1.53 | 2.13 ms | -0.10, +0.10 ms | level, level |
| | direct | 3.06 | 6.77 | 1.75 to 7.85 | 2.19 | 2.17 | | |
| 1 MiB, kept connection | half | 1.13 | 3.05 | 0.71 to 3.22 | 0.62 | 0.54 | +0.05, +0.03 | level, level |
| | direct | 1.03 | 2.65 | 0.58 to 4.80 | 0.70 | 0.47 | | |
| 32 MiB, new connection | half | 34.52 | 41.60 | 31.70 to 46.62 | 3.34 | 26.05 | +0.59, +0.18 | level, level |
| | direct | 35.37 | 39.79 | 30.06 to 43.73 | 3.78 | 26.13 | | |
| 32 MiB, kept connection | half | 34.85 | 77.25 | 32.63 to 80.52 | 1.81 | 26.32 | -0.72, +0.46 | level, level |
| | direct | 35.73 | 61.02 | 32.42 to 83.83 | 3.38 | 25.86 | | |
| 1 MiB, HTTP/2, kept, no length named | half | 5.10 | 9.41 | 1.47 to 9.84 | 3.35 | 1.38 | +0.38, +0.33 | level, level |
| | direct | 4.42 | 9.42 | 1.77 to 27.67 | 2.45 | 1.07 | | |
| 32 MiB, HTTP/2, kept, no length named | half | 79.04 | 143.57 | 52.31 to 166.24 | 51.55 | 37.75 | -6.49, +1.05 | level, level |
| | direct | 88.52 | 145.92 | 50.62 to 153.00 | 49.66 | 38.99 | | |

A second run of 20 and a run of 200 requests a side read level in every case too. In the run of 200 the median differences in time were +0.09 ms (1 MiB, new), +0.01 ms (1 MiB, kept), +0.40 ms (32 MiB, new) and -0.46 ms (32 MiB, kept); over HTTP/2 +0.37 ms (1 MiB) and -6.18 ms (32 MiB). The HTTP/2 times spread too far to show a small difference.

An earlier form of the program kept both answers until both sides were done, and read the half behind by 0.47 ms of CPU time on 1 MiB with a new connection. With answers of 1 byte the two were level, and with glibc's allocator held to fixed limits the difference was 0.02 ms. The program now frees each answer before the next request.

## Memory of one side alone

Each run is a process of its own with one kept connection and 5 requests, 5 runs a side. MiB of resident memory, medians.

| Case | Side | Before | Peak | After | Difference: before, peak, after | Reads |
| --- | --- | --- | --- | --- | --- | --- |
| 1 MiB | half | 14.66 | 15.66 | 15.66 | +0.27, +0.27, +0.27 | behind |
| | direct | 14.43 | 15.43 | 15.43 | | |
| 32 MiB | half | 14.70 | 46.31 | 14.71 | +0.26, +0.10, +0.26 | behind; the peak level |
| | direct | 14.39 | 46.15 | 14.39 | | |
| 1 MiB, HTTP/2, no length named | half | 14.72 | 16.71 | 16.71 | +0.30, +1.29, +1.29 | behind |
| | direct | 14.46 | 15.49 | 15.49 | | |
| 32 MiB, HTTP/2, no length named | half | 14.79 | 78.25 | 46.79 | +0.31, +32.07, +32.21 | **behind** |
| | direct | 14.50 | 46.31 | 14.62 | | |

In the second run the 32 MiB peak with a length named read +0.30 MiB, behind its spread of 0.23.

**Why a response with no length cost more, before the change.** The half's reply buffer started at the length the response names. With none it doubled as the body arrived: it made a new buffer, copied, and overwrote the old one with zeros, because a plain `Vec` that grows can leave a copy of the body in freed memory. The old and the new buffer were there at once. The direct call's `Vec` grows without that promise, and the system moves its pages in place of copying them.

- The direct call made to grow in the same way peaked at 109.8 MiB and kept 46.3 MiB after.
- What stays after is freed memory that glibc keeps for the thread's next use. With glibc told to give every block over 128 KiB back to the system (`MALLOC_MMAP_THRESHOLD_=131072`), the half held 14.9 MiB after, and its median peak was 46.7 MiB; at least two runs in five still reached about 78 MiB.
- One run in five of the half peaked at about 110 MiB, in each of the two runs. The direct call that grows the same way reads 110 MiB in the median, so the growth can account for it; which buffers were there at once in that run was not traced.

**Why every row starts about 0.3 MiB higher.** At its load the half asks libcurl for its version (`curl_version_info`), and libcurl asks each library under it. After the load alone the half's process is 358 KiB larger than one that loads and initialises libcurl by hand (446 KiB in the second run). When the direct side asks for the version too, the difference is 22 KiB with a spread of 116 KiB. The half needs the answer, since it uses no libcurl older than 7.54.0. It does not grow with the requests.

## A response that names no length, after the change

`ReplyWriter` now keeps a body with no named length in pieces of 64 KiB and moves them into one buffer of the reply's length at the end, the newest piece first; each piece is overwritten with zeros and freed once it is copied. A body with a named length is built in one buffer, as before.

The program has two more cases: a chunked body over HTTP/1.1 (`/big?n=..&chunked=1`), and 8 MiB in the memory cases. The numbers below are of one session: the program built with the old writer and with the new one ran in turns, old, new, old, new, each with 20 requests a side and case, and 5 processes a side for memory. Each cell has the medians of the two runs.

Resident memory, MiB:

| Case, no length named | Peak: half before | Half after | Direct | Kept: half before | Half after | Direct | After the change reads |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 MiB, HTTP/1.1 | 16.71, 16.79 | 16.52, 16.52 | 15.46 to 15.55 | 16.71, 16.79 | 14.93, 14.96 | 15.46 to 15.55 | peak behind by 1.0, kept ahead |
| 8 MiB, HTTP/1.1 | 30.75, 30.76 | 30.58, 30.48 | 22.37 to 22.55 | 30.75, 30.76 | 14.95, 14.86 | 22.37 to 22.55 | peak **behind** by 8, kept ahead by 7.6 |
| 32 MiB, HTTP/1.1 | 78.37, 78.40 | 46.78, 46.67 | 46.25 to 46.36 | 46.75, 46.71 | 14.93, 14.77 | 14.48 to 14.58 | behind by 0.3 to 0.5 |
| 1 MiB, HTTP/2 | 16.84, 16.82 | 16.79, 16.72 | 15.60 to 15.70 | 16.84, 16.82 | 15.08, 15.02 | 15.60 to 15.70 | peak behind by 1.0, kept ahead |
| 8 MiB, HTTP/2 | 30.89, 30.74 | 30.70, 30.70 | 22.58 to 22.66 | 30.89, 30.74 | 15.07, 14.95 | 22.58 to 22.66 | peak **behind** by 8, kept ahead by 7.6 |
| 32 MiB, HTTP/2 | 78.53, 78.53 | 46.68, 46.85 | 46.48 to 46.56 | 46.79, 46.77 | 14.96, 15.01 | 14.65 to 14.79 | peak level, kept behind by 0.3 |

About 0.3 MiB of each number is the half's start, as above. The control, bodies with a named length, did not move: at 32 MiB the half peaked at 46.61 and 46.51 before, 46.63 and 46.45 after.

Time and CPU time, ms, the median difference (half less direct) with the spread in brackets:

| Case, no length named | Time before | Time after | CPU time before | CPU time after | After the change reads |
| --- | --- | --- | --- | --- | --- |
| 1 MiB, HTTP/1.1 | +0.31 (1.12), +0.20 (3.99) | +0.36 (0.62), +0.40 (0.30) | +0.27 (0.46), +0.07 (1.01) | -0.01 (0.73), +0.40 (0.48) | level, but for one time |
| 32 MiB, HTTP/1.1 | +13.84 (6.16), +18.95 (7.26) | +15.28 (2.50), +13.90 (3.13) | +18.38 (2.48), +20.91 (2.02) | +15.23 (3.03), +14.77 (2.98) | **behind** |
| 1 MiB, HTTP/2 | +0.61 (2.11), +0.88 (1.55) | +1.45 (2.58), -0.19 (1.16) | +0.22 (0.74), +0.12 (0.86) | +0.03 (0.65), +0.07 (0.12) | level |
| 32 MiB, HTTP/2 | -9.40 (25.10), -4.89 (14.14) | +14.06 (11.66), +13.32 (18.33) | +2.97 (7.15), +3.72 (6.25) | +14.31 (4.29), +12.48 (5.10) | time behind in one run of two, CPU time **behind**; both were level |

Every case with a named length read level in time and CPU time in all four runs.

With an app's own allocator on both sides the 32 MiB difference below is level, and huge pages for large blocks have since made both faster: [large blocks on Linux](2026-12-26-large-blocks.md).

What stays open:

- **The peak of a body under 32 MiB.** Once a process has freed a block that glibc had mapped by itself, glibc takes later blocks up to that size from its heaps. The reply then lies in the heap above the pieces, and the heap gives memory back from its end only, so the freed pieces stay until the reply is freed too. A block over 32 MiB is always mapped by itself, which is why the largest body does not show this. The first such request of a process does not show it either: in processes of one request, 8 MiB peaked at 22.6 to 22.7 MiB and 17 MiB at 31.5 (direct: 22.1 to 22.3, and 31.2 to 31.3); with five requests, 17 MiB peaked at 48.5.
- **The time and the CPU time of a large body.** A program with the writer's steps alone, 32 MiB in pieces of 64 KiB, took 22 ms and 16,359 page faults: the pieces' pages and the reply's come fresh from the system for each request, because the last ones went back. With 8 MiB in pieces of 256 KiB, which glibc kept, it took about 1 ms and no page fault, and the process kept 18 MiB. Memory that goes back costs this, in time as in CPU time: the move into one buffer runs after the last byte came. It depends on what the process freed before. In a later session with a 17 MiB case ahead of the 32 MiB one, 32 MiB over HTTP/2 read level again (time -0.68 and -4.00 ms, CPU time +0.80 and -0.92 ms), and over HTTP/1.1 it stayed behind (time +13.69 and +14.47 ms, CPU time +14.73 and +12.39 ms).
- **Moving the pieces early was tried and not kept.** Once the body passed half of its cap, the pieces went into a buffer of the cap's size and the rest was appended there. At 32 MiB over HTTP/1.1 the difference in time fell from +14 to +1 ms, but the half itself was only 2 to 4 ms faster; the rest is the direct call, which was 9 to 10 ms slower beside it. A body of 17 MiB in a process of one request peaked at 46.3 MiB in place of 31.5, because whoever holds the reply overwrites the whole buffer, and over HTTP/2 it took 7.5 ms more CPU time than the direct call, where the kept design read level.
- Other sizes of a piece were no better: 256 KiB and 1 MiB took the same time for 32 MiB and peaked 0.6 and 2.8 MiB higher, and pieces of 120 KiB peaked at 66 MiB.

One run of the program takes 20 to 25 s on this machine. That is enough for memory, whose five processes a side lie within 0.6 MiB (one run of the old writer excepted), and for the 32 MiB CPU times. The 1 MiB times and the HTTP/2 times spread too far to show a difference under about 1 ms and 15 ms; `FRAMEBIND_DIRECT_REQUESTS=200` narrows them.

The same machine as below, with commit `eb1656c9d` and the change on it.

## Loading libcurl

A process of its own for each load, 20 a side: making the first half, and `dlopen` with `curl_global_init` by hand.

| Measure | Half | Direct | Difference | Reads |
| --- | --- | --- | --- | --- |
| Time, median (p95) | 4.85 ms (7.17) | 4.93 ms (6.90) | -0.03 ms, spread 1.90 | level |
| Resident memory added, median | 8,922 KiB | 8,552 KiB | +358 KiB, spread 48 | behind, as above |

## The desktop gallery's start

Two builds with the same flags; the second has the feature `lab-https`, which registers the half. 20 starts each in turns after 2 to warm up, under headless weston at 60 Hz, drawn by the processor (Mesa's lavapipe). Memory is read 3 s after the first frame.

| Measure | With the half: median, p95, range | Without: median, p95, range | Difference | Reads |
| --- | --- | --- | --- | --- |
| First frame handed to the compositor | 103.3 ms, 114.5, 93.5 to 115.0 | 100.3 ms, 117.4, 87.8 to 138.7 | +3.9 ms, spread 16.1 | level |
| First frame presented | 111.4 ms, 136.1, 110.8 to 136.8 | 112.5 ms, 139.6, 110.6 to 150.9 | -0.7 ms, spread 1.9 | level |
| Resident memory at rest | 113.1 MiB, 113.4, 112.5 to 113.8 | 104.8 MiB, 105.2, 104.2 to 105.4 | +8.4 MiB, spread 0.4 | higher |
| Of it private to the process | 32.9 MiB, 33.2, 32.5 to 33.3 | 31.6 MiB, 32.0, 31.1 to 32.0 | +1.3 MiB, spread 0.4 | higher |
| Shared pages counted in part (PSS) | 88.7 MiB, 89.2, 88.1 to 90.2 | 82.5 MiB, 83.0, 82.1 to 83.2 | +6.2 MiB, spread 0.4 | higher |

- The memory is libcurl's and that of the libraries it links: loading it by hand adds 8.4 MiB (8,552 KiB) with no half at all.
- "Presented" is the compositor's answer to the first frame, from the compositor's own log. It comes on a 16.7 ms beat, so it hides a difference of a few ms; loading libcurl takes about 5 ms.
- Both sides ran with libwayland's message log on. The times are for the comparison, not the start time of an app in use.

## The connectivity half

On a private bus with a portal the test serves, each of the 14 answers a portal can give that does not contradict itself (available and metered or not, connectivity 1 to 4) was read three ways: `GetStatus` called directly, a call of the half, and the half's watch after a `changed` signal. All 14 agreed. No real portal ran, and no time was taken.

## Machine and versions

A shared virtual machine: 8 AMD EPYC processors, 16 GB, Debian 13, Linux 6.18.60, x86-64. The one-minute load was 0.09 to 0.56 before each case; the later cases of the run of 200 had 0.8 to 1.1, which was the run's own. Other machines on the same host are not visible from it, and the times moved between runs (the direct call's 1 MiB with a new connection took 1.8 ms in an earlier run and 3.1 to 4.4 ms in these).

libcurl 8.14.1 (Debian `8.14.1-2+deb13u5`) with OpenSSL 3.5.7 and nghttp2 1.64.0, Rust 1.100.1, Bun 1.4.4 for the server, weston 14.0.2, Mesa 25.0.7. The framework is commit `dfb3e430c`.

## The HTTPS half and WinHTTP on Windows

The same program on GitHub's machines (Windows Server 2022 and 2025, two runs each), and one run in a container of Windows 10 20H2 on the Server 2022 machine. The direct side is WinHTTP called synchronously on a kept connection. HTTP/1.1, a TLS server on the machine's loopback. Windows counts CPU time in steps of 15.6 ms, too coarse for 1 MiB.

The half used to make a connection for each request on every Windows without two options of newer ones, so that WinHTTP cannot send a write a second time on a kept connection. It now keeps a `GET`'s connection from Windows 10 2004 and Windows Server 2022 on, and sends each write through a session apart.

| 1 MiB, median time, ms | Half before | Half after | Direct beside it, after | After reads |
| --- | --- | --- | --- | --- |
| Windows Server 2025 | 1.87 to 2.00 | 1.66, 1.68 | 1.75, 1.77 | level |
| Windows Server 2022 | 7.22 to 7.44 | 1.79, 1.85 | 2.28, 2.37 | ahead by 0.5 |
| Windows 10 20H2, one run | 4.10 | 3.10 | 3.82 | level |

At 32 MiB the half read ahead by 14 and 15 ms on Server 2022 and level on Server 2025 in these runs. A last run, with one more change (a write that failed closes its session), read level or ahead at 1 and 8 MiB; at 32 MiB one of its four runs read behind, by 4.8 ms of about 52, and three level or ahead. Peak memory with a named length is within 0.15 MiB either way.

Windows 10 1809 to 1909 and Windows Server 2019 share connections between sessions, so there the half still makes a connection for each request: one round trip for TCP and one or two for TLS 1.2 before each request. The time was not taken there.

## Built, not measured

- **The connectivity half on Windows, and on Linux with a real desktop's portal.** The Linux machine has no desktop session.
- **The desktop file dialogs.** They need a person at a desktop, and there is no native twin page for Windows or Linux.
- **Live updates on the desktop.** A notification server and a person have to show them, and there is no native twin page.
- **A response with no length on Windows, and after the change on Apple systems.** The writer is the same code; their allocators are not glibc.
- **HTTP/2 with a length named, a request with a body, a real network, and a libcurl other than 8.14.1.**
