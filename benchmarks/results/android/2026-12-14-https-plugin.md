# The HTTPS plugin with two calls at once, against the Compose twin's direct call: the Poco, 2026-12-14

Why: task N17 of the HTTPS plugin's plan changed the Kotlin half from one call at a time to two by default (1 to 8), after the measure of [2026-12-12](2026-12-12-https-plugin.md). Rule 17's measure sends one call at a time, so it runs again to show the change costs that path nothing (N17's step 3).

`scripts/compare.sh run page:https --apps gallery,compose --variant release`, 10 runs, the two apps taking turns to go first (invocation `20261214-a`). Builds: release builds of both apps from a clean checkout of `219ec01a`, which holds N17 (`cd564acb`), made with `scripts/build-android.sh release --lab-https-ca <pem>` and the twin's `-Pframebind.labHttpsCa=<pem>` (version `0.1.0-lab-https`), compiled with the `speed` filter; the rows carry the commit `219ec01a`. The final review's fixes (`6202fd4e`) came after these builds: their code is a check of the path's segments before a request is encoded and a guarded `detach()`, neither a step of a request's network path. Phone: the Poco X8 Pro (model `2511FPC34I`), Android 16, HyperOS 3.0, font scale 0.9, display 1268x2756 at density 520, dark mode on, on the charger (29% to 33%), thermal status 0 before every run. Server: a Bun TLS server on the Mac at `127.0.0.1:8443` (`/1mib`, `/32mib`, each body sent with its `Content-Length`), reached through `adb reverse tcp:8443 tcp:8443` over wireless debugging, with a throwaway P-256 certificate for `localhost` that only these builds trust. Raw rows: [`raw/2026-12-14-compose-page-https.tsv`](raw/2026-12-14-compose-page-https.tsv).

## Results, medians of the 10 runs

The spread is the largest minus the smallest run. A measure reads level when the medians differ by at most the larger spread or the measure's floor.

| Measure | Framebind: median [spread] | Compose: median [spread] | Reading |
| --- | --- | --- | --- |
| 1 MiB, latency per request (ms) | 81.6 [25.3] | 73.0 [259.6] | level |
| 1 MiB, fastest request (ms) | 65.6 [23.5] | 60.9 [106.6] | information |
| 1 MiB, slowest request (ms) | 175.7 [84.8] | 175.0 [1,097.8] | information |
| 32 MiB, latency per request (ms) | 1,785.0 [577.7] | 1,890.3 [1,074.7] | level |
| 32 MiB, fastest request (ms) | 1,626.0 [476.1] | 1,671.2 [762.0] | information |
| 32 MiB, slowest request (ms) | 3,240.3 [3,827.9] | 3,502.1 [4,702.4] | information |
| Peak PSS during the 1 MiB requests (MB) | 127.0 [25.9] | 106.6 [16.3] | level |
| Peak PSS during the 32 MiB requests (MB) | 171.5 [25.0] | 197.6 [47.8] | level |
| PSS 5 s after the last request (MB) | 121.5 [36.3] | 99.2 [77.8] | level |
| GPU memory 5 s after (MB) | 84.3 [0] | 84.3 [2.4] | level (the twin draws with HWUI) |

All 10 runs of each app delivered every request and every byte (10 requests, 1,048,576 and 33,554,432 body bytes); the server answered 200 of each size.

- **Latency: level** at both sizes. At 1 MiB the gallery's median is 12% higher and its fastest request 8% higher, inside the spread; at 32 MiB the gallery reads lower, by 6% at the median and 3% at the fastest request. Both apps read faster than on 2026-12-12 at both sizes, so the two days compare only within each run, not across them (the wireless link differs from day to day).
- **Peak memory: level** at both sizes. At 32 MiB the gallery reads 26 MB lower. At 1 MiB the gallery reads 20.4 MB higher, inside this run's larger spread (25.9 MB); it is the same reading as on 2026-12-12, the gallery's memory on that screen in its first seconds after launch, which the maintainer accepted as a recorded exception on 2026-12-14.
- **After the run: level.** The gallery's settled reading is higher in six runs of ten and the twin's in four; the gallery's readings (90.5 to 126.8 MB) lie inside the twin's range (85.8 to 163.6 MB).

## Each run

| Run | First | Framebind 1 MiB (ms) | Compose 1 MiB (ms) | Framebind 32 MiB (ms) | Compose 32 MiB (ms) | Framebind peak 1 MiB / 32 MiB (MB) | Compose peak 1 MiB / 32 MiB (MB) | Framebind after (MB) | Compose after (MB) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Framebind | 69.6 | 60.8 | 1,669.4 | 1,927.5 | 118.5 / 173.9 | 107.7 / 217.1 | 120.9 | 95.2 |
| 2 | Compose | 94.9 | 73.6 | 2,247.0 | 2,342.7 | 128.0 / 163.6 | 106.6 / 212.1 | 120.2 | 97.0 |
| 3 | Framebind | 91.5 | 64.8 | 1,719.0 | 2,673.9 | 131.0 / 176.1 | 106.5 / 180.0 | 90.5 | 163.6 |
| 4 | Compose | 71.5 | 93.0 | 2,024.6 | 2,232.3 | 118.0 / 175.4 | 106.3 / 194.4 | 121.6 | 96.8 |
| 5 | Framebind | 79.2 | 320.3 | 1,746.0 | 2,510.7 | 118.2 / 168.9 | 98.9 / 205.1 | 121.3 | 147.8 |
| 6 | Compose | 70.1 | 79.3 | 2,094.0 | 1,853.1 | 143.9 / 163.6 | 92.0 / 200.8 | 125.6 | 85.8 |
| 7 | Framebind | 70.5 | 71.7 | 2,186.8 | 1,599.2 | 133.6 / 169.1 | 107.4 / 169.3 | 126.8 | 163.3 |
| 8 | Compose | 84.0 | 75.0 | 1,689.6 | 1,721.8 | 126.1 / 168.3 | 98.1 / 207.7 | 93.0 | 90.8 |
| 9 | Framebind | 90.2 | 63.3 | 1,824.1 | 1,692.0 | 132.4 / 182.4 | 107.4 / 177.7 | 126.7 | 162.3 |
| 10 | Compose | 83.9 | 72.5 | 1,720.2 | 1,704.6 | 124.7 / 188.6 | 108.3 / 181.2 | 122.3 | 101.3 |

## Verdict

Every judged measure reads level, so two calls at once by default costs the one-call path nothing measurable on this phone, and N17's step 3 is done.

## Not run, and open

- Two calls at once on the phone (a stalled lookup beside a second call): covered by the JVM tests of N17; on the phone it needs a second allowed host in the measure build.
- The iOS half of rule 17: it comes with the plugin's Apple half (task N15, after 0.1.0).
