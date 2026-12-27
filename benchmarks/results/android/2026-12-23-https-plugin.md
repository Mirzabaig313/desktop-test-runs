# The HTTPS plugin against a direct `HttpsURLConnection` call, over a USB cable (2026-12-23)

`scripts/compare.sh run page:https --apps gallery,compose --variant release`, 10 runs, the two apps taking turns to go first, run twice: once with the working tree's `:host` reply array (the merge plan's task M4, `ReplyArray`, uncommitted; invocation `20261223-a`) and once with the same tree but HEAD's `ReplyBuffer.kt`, the plugin's reply code before M4 (invocation `20261223-b`). Builds: release builds made from a copy of HEAD `8f2c91f93` plus the working tree, with `scripts/build-android.sh release --lab-https-ca <pem>` and the twin's `-Pframebind.labHttpsCa=<pem>` (version `0.1.0-lab-https`), compiled with the `speed` filter; the rows carry the commit `8f2c91f93-dirty`. Phone: the Poco X8 Pro (model `2511FPC34I`), Android 16, HyperOS 4.0, font scale 0.9, display 1268x2756 at density 520, on USB power (41% to 43%), thermal status 0 before every run. Server: a Bun TLS server on the Mac at `127.0.0.1:8443` (`/1mib`, `/32mib`, each body sent with its `Content-Length`), reached through `adb reverse tcp:8443 tcp:8443` over the USB cable (a random 32 MiB `adb push` took 1.0 s, 33.6 MiB/s), with a throwaway P-256 certificate for `localhost` that only these builds trust. Raw rows: [`raw/2026-12-23-compose-page-https.tsv`](raw/2026-12-23-compose-page-https.tsv).

`compare.sh` installs each app from the repository's build folder before each run (its `app_apk`), so each measure build was put there for its run and the earlier APK put back after.

## Results, medians of the 10 runs

The spread is the largest minus the smallest run. A measure reads level when the medians differ by at most the larger spread or the measure's floor.

| Measure | Framebind with M4: median [spread] | Framebind before M4 | Compose (first run; second run) | Reading |
| --- | --- | --- | --- | --- |
| 1 MiB, latency per request (ms) | 47.7 [7.1] | 50.0 [8.1] | 38.3 [3.4]; 39.1 [7.2] | **behind** in both runs |
| 1 MiB, fastest request (ms) | 43.6 [11.9] | 44.7 [7.6] | 34.0 [4.1]; 34.1 [5.6] | information |
| 1 MiB, slowest request (ms) | 93.8 [61.4] | 97.2 [31.8] | 90.3 [12.4]; 92.6 [7.1] | information |
| 32 MiB, latency per request (ms) | 953.8 [24.5] | 959.4 [18.3] | 946.7 [52.5]; 957.2 [26.2] | level in both runs |
| Peak PSS during the 1 MiB requests (MB) | 99.2 [8.3] | 101.6 [6.9] | 89.4 [7.5]; 89.5 [14.4] | behind, then level; the recorded exception of 2026-12-14 |
| Peak PSS during the 32 MiB requests (MB) | 180.7 [96.8] | 125.9 [94.6] | 194.0 [68.6]; 191.4 [51.2] | level in both runs |
| PSS 5 s after the last request (MB) | 110.9 [4.4] | 112.5 [7.4] | 112.1 [74.0]; 147.4 [93.0] | level in both runs |

All 20 runs of each app delivered every request and every byte (10 requests, 1,048,576 and 33,554,432 body bytes).

- **M4 costs nothing measurable.** With and without the reply array, the gallery reads the same within the spreads: 47.7 against 50.0 ms at 1 MiB, 953.8 against 959.4 ms at 32 MiB. The 32 MiB peak memory moves between runs by about 95 MB in both builds, so the two medians tell nothing apart.
- **1 MiB latency: behind, before and after M4.** The gallery takes about 10 ms more per request than the twin, at the median and at the fastest request alike, while at 32 MiB the gap is 2 to 7 ms, inside the spread. Both apps' slowest request is the first, about 90 ms with its full TLS handshake. Reading the call path found no frame, timer or poll wait; the channel costs about 0.1 ms per call. Over wireless debugging on 2026-12-14 the same gap (12%) lay inside the spread; the cable's tight spreads show it. The next section finds where it comes from.
- **1 MiB peak memory:** 9.8 MB higher with M4, 12.1 MB without, both within the exception the maintainer accepted on 2026-12-14 (the gallery's memory on that screen in its first seconds after launch), and half the 20.4 MB of that day.

## Where the 1 MiB gap comes from (hand-tapped runs, the same day)

Later the same day, over the same cable and with the same certificate and server, each app ran 10 requests of 1 MiB by hand: `adb` launched the screen, tapped "Run 1 MiB" once the app had focus, and read the result line once, after the run. No memory sampling and no UI dump ran during the requests. The server logged each request's arrival time and client port. Builds: the measure builds above (with M4), and three variants made in a scratch copy only: the gallery with `HttpsPlugin(setOf(host), 1)` (one plugin thread), and the twin with a 1.5 s wait between the tap and the first timed request.

| 1 MiB, median per request (ms) | Runs |
| --- | --- |
| Gallery, two plugin threads (the default) | 43.8, 53.5, 48.3, 48.4, 48.7, 48.2, 49.3 (traced), 48.1 (traced), 47.7, 51.6, 48.8 |
| Gallery, one plugin thread | 46.5, 46.1, 46.3 |
| Compose twin, timed from the tap | 40.5, 38.8, 39.9, 38.3, 39.1, 36.3 (traced), 39.0 (traced), 38.4 |
| Compose twin, timed from 1.5 s after the tap | 45.2 (traced), 44.0, 43.3 |

- **Connections:** every run of both apps sent its 10 requests on one connection (one client port at the server). The plugin keeps its connection.
- **The harness:** without memory sampling the gap stays, so the sampling is not its cause.
- **The CPU clock.** Perfetto scheduling traces (`sched_switch`, `cpu_frequency`, `cpu_idle`, read with `scripts/lab-energy-cpu.ts`) show the two apps' network threads doing about the same number of cycles (about 230 million in the gallery, about 210 million in the twin), at different clocks: the gallery's two `plugin-bg` threads ran 210 to 215 ms of CPU at 920 to 1,250 MHz, 44 to 66% of it on the 2.2 GHz cores, and the twin's one `twin-https` thread 117 to 120 ms at about 1,800 MHz, all on the 3.2 and 3.4 GHz cores. Every gallery thread runs at nice 0 in the `top-app` cpuset and cpu cgroup. Both apps use about 2 ms of CPU in 6 s at rest on the screen.
- **The twin's tap animation.** On a 50 ms timeline, the twin's render threads (`RenderThread`, the GPU driver's event and completion threads) use 12 to 16 ms of every 50 ms through the whole 1 MiB run and after it: the press ripple of its Material button, which lasts about as long as a 1 MiB run. The gallery draws nothing during its run. Clocks are set per cluster, so the twin's animation keeps the cluster its network thread runs on clocked up. With the timed run started after the ripple, the twin's render threads are idle during the run, its network thread runs at 0.7 to 1.4 GHz, and it reads 43 to 45 ms. At 32 MiB the run lasts about 10 s and the ripple covers a small part of it, which is why the 32 MiB gap is small.
- **What is left, about 4 to 5 ms:** not proven. The gallery's two threads take turns on calls sent one after another, and the build with one thread reads about 2 ms lower, but over 3 runs only, so chance is not ruled out, and no trace of the one-thread build was taken. The gallery's network threads take about 8% more cycles than the twin's; which work that is was not measured.

## Verdict

The reply array (M4) leaves the plugin's numbers as they were. About half of the 1 MiB gap measured by `compare.sh` is the twin's button animation raising the CPU clock during the short run, not the plugin. About 4 to 5 ms per request remain against a twin timed after its ripple; the two threads taking turns are a candidate for about 2 ms of it, not a proven cause. A fair measure starts each app's timed run after its press feedback has ended; the runs of `compare.sh page:https` above did not.

## Timed alike, and a pool that keeps one thread warm (2026-12-26)

The same phone (now Android 17) and `compare.sh run page:https`, with the 1.5 s wait between the tap and the first timed request that both apps have since 2026-12-24. Two gallery builds of that day's tree, equal but for the queue of the plugin's thread pool: the committed one, whose two threads take turns, and one that hands a call to the thread that went idle last, so that calls sent one after another stay on one thread. 8 runs of each, in turns of two (A B B A A B B A), then 4 runs of the twin. USB power, battery at 34 °C throughout. Raw rows: `raw/2026-12-26-page-https-fifo.tsv`, `-lifo.tsv` and `-twin.tsv`; their commit column names the scripts' tree, not the builds'.

| Median per request, ms: median of the runs (standard deviation) | Threads take turns | One thread stays warm | Compose twin |
| --- | --- | --- | --- |
| 1 MiB | 48.8 (6.5) | 46.4 (4.1) | 48.4 (one run of 155.6 beside 45.4 to 49.3) |
| 1 MiB, fastest request | 38.3 (2.8) | 39.5 (4.5) | 40.4 |
| 32 MiB | 971 (37) | 962 (8) | 1,005 (51) |

- **The plugin reads level with the direct call at both sizes.** The 10 ms of 2026-12-23 are gone with the fair start.
- **The warm thread shows no clear gain:** 2.4 ms between the medians at 1 MiB, inside the spread (p about 0.08 by a t-test and 0.13 by ranks), and the fastest requests are equal. The queue was a lock of its own under every plugin, so it is not kept.
- Peak PSS moves between runs by up to 100 MB at 32 MiB in both builds and the twin, and tells nothing apart.
