# The HTTPS plugin against the Compose twin's direct call: the Poco, 2026-12-12

Why: rule 17 and section 5 of the HTTPS plugin's plan: the gallery sends each request through the plugin (Rust `Https::send`, the channel, the Kotlin half's `HttpsURLConnection`, the reply back into a Rust `Response`); the Compose twin's HTTPS page makes the same request with a direct `HttpsURLConnection` call into a `ByteArray`.

`scripts/compare.sh run page:https --apps gallery,compose --variant release`, 10 runs, the two apps taking turns to go first (invocation `20261212-a`). Builds: release builds of both apps from a clean checkout of `827569a9`, made with `scripts/build-android.sh release --lab-https-ca <pem>` and the twin's `-Pframebind.labHttpsCa=<pem>` (version `0.1.0-lab-https`), compiled with the `speed` filter. The rows carry the commit `827569a9-dirty`: the `compare.sh` of the run held the two fixes of 2026-12-12 (each button's place read just before its tap; the device check split at the tab), and the APKs were built before them from the clean checkout. Phone: the Poco X8 Pro (model `2511FPC34I`), Android 16, HyperOS 3.0, font scale 0.9, display 1268x2756 at density 520, dark mode on, on battery (74% to 71%), thermal status 0 before every run. Server: a Bun TLS server on the Mac at `127.0.0.1:8443` (`/1mib`, `/32mib`, each body sent with its `Content-Length`), reached through `adb reverse tcp:8443 tcp:8443` over wireless debugging, with a throwaway P-256 certificate for `localhost` that only these builds trust. Each app sends 10 requests per size, one after another; a row's latency is the median of its 10. Raw rows: [`raw/2026-12-12-compose-page-https.tsv`](raw/2026-12-12-compose-page-https.tsv).

## Results, medians of the 10 runs

The spread is the largest minus the smallest run. A measure reads level when the medians differ by at most the larger spread or the measure's floor.

| Measure | Framebind: median [spread] | Compose: median [spread] | Reading |
| --- | --- | --- | --- |
| 1 MiB, latency per request (ms) | 164.9 [159.6] | 149.0 [86.3] | level |
| 1 MiB, fastest request (ms) | 121.6 [57.0] | 119.2 [48.6] | information |
| 1 MiB, slowest request (ms) | 503.7 [1,951.1] | 416.9 [558.9] | information |
| 32 MiB, latency per request (ms) | 3,435.7 [1,687.8] | 3,230.0 [920.1] | level |
| 32 MiB, fastest request (ms) | 2,688.9 [1,045.2] | 2,577.2 [964.6] | information |
| 32 MiB, slowest request (ms) | 5,542.8 [7,374.4] | 5,376.4 [1,579.5] | information |
| Peak PSS during the 1 MiB requests (MB) | 124.6 [11.1] | 106.1 [12.3] | **behind** |
| Peak PSS during the 32 MiB requests (MB) | 168.3 [53.5] | 198.7 [67.4] | level |
| PSS 5 s after the last request (MB) | 95.4 [41.0] | 101.3 [76.2] | level |
| GPU memory 5 s after (MB) | 84.3 [0] | 84.3 [2.2] | level (the twin draws with HWUI) |

All 10 runs of each app delivered every request and every byte (10 requests, 1,048,576 and 33,554,432 body bytes).

- **Latency: level** at both sizes. The gallery's medians are 11% (1 MiB) and 6% higher (32 MiB), and its fastest requests 2% and 4% higher; each difference is a fraction of the run-to-run spread, which over the wireless tunnel is about as large as the 1 MiB median itself. "Level" means no difference shows above that noise; a cable or a server on the phone would give a tighter reading.
- **Peak memory at 32 MiB: level**, with the gallery 30 MB lower by medians. Section 5 of the plan counts one or two more full copies of the body in the plugin than in the direct call (Kotlin's buffer and Rust's `Vec`); the sampled peak does not show them. `dumpsys meminfo` takes a few hundred milliseconds per sample, so a copy that lives shorter than that can fall between samples in both apps, and the twin's `readBytes()` grows a `ByteArrayOutputStream` and copies it out at the end, its old arrays left for the collector.
- **Peak memory at 1 MiB: behind** by 18.5 MB. The reading is the gallery's memory on that screen in its first seconds after launch, not the request: the 1 MiB requests run first after a fresh launch, and with no request at all the gallery on the same screen reads the same. A separate run of 3 launches per app, no tap, 10 samples after 3 s (2026-12-12): the gallery peaked at 123.4, 128.6 and 125.0 MB, the twin at 94.4, 109.8 and 91.4 MB. During its 1 MiB requests the gallery's peak median is 124.6 MB, inside its no-request range; the twin's is 106.1 MB, above two of its three no-request peaks. Why the gallery reads higher there is not shown, since the run read total PSS only; it is consistent with Android charging a window's swapchain images to the app until each has been presented once (AGENTS.md, "Memory just after launch reads higher than settled"), as the HTTPS lab screen rests after its first frame. The 32 MiB requests, later in the same launch, read lower than the twin's.

## Each run

| Run | First | Framebind 1 MiB (ms) | Compose 1 MiB (ms) | Framebind 32 MiB (ms) | Compose 32 MiB (ms) | Framebind peak 1 MiB / 32 MiB (MB) | Compose peak 1 MiB / 32 MiB (MB) | Framebind after (MB) | Compose after (MB) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Framebind | 123.6 | 150.0 | 3,338.2 | 3,351.8 | 122.2 / 167.3 | 105.0 / 199.0 | 126.0 | 100.6 |
| 2 | Compose | 128.8 | 156.9 | 2,540.6 | 3,160.5 | 126.5 / 177.7 | 106.0 / 194.8 | 97.0 | 96.9 |
| 3 | Framebind | 164.2 | 175.2 | 3,478.0 | 2,665.1 | 124.3 / 169.2 | 96.0 / 213.8 | 127.0 | 91.5 |
| 4 | Compose | 155.9 | 148.1 | 3,125.5 | 3,176.3 | 124.8 / 170.5 | 103.1 / 237.5 | 128.3 | 99.7 |
| 5 | Framebind | 127.3 | 136.1 | 3,408.3 | 2,938.6 | 126.4 / 170.8 | 107.4 / 215.5 | 128.7 | 167.7 |
| 6 | Compose | 189.9 | 200.0 | 3,423.9 | 3,458.0 | 119.1 / 141.9 | 107.4 / 198.4 | 89.3 | 162.5 |
| 7 | Framebind | 283.2 | 118.3 | 3,522.7 | 3,008.4 | 127.7 / 153.0 | 108.3 / 220.3 | 93.8 | 102.0 |
| 8 | Compose | 165.6 | 118.2 | 3,447.5 | 3,283.6 | 126.7 / 164.2 | 102.8 / 170.1 | 89.4 | 162.3 |
| 9 | Framebind | 186.7 | 165.6 | 3,514.0 | 3,335.1 | 122.6 / 154.4 | 106.2 / 196.1 | 93.6 | 100.7 |
| 10 | Compose | 175.2 | 113.8 | 4,228.3 | 3,585.2 | 116.6 / 195.4 | 106.7 / 195.8 | 87.6 | 157.5 |

## Verdict

Latency reads level at both sizes, which section 5 requires. Peak memory reads level at 32 MiB and behind at 1 MiB, and the 1 MiB reading is the gallery's launch-window memory (the same with no request), not the plugin's copies, so the exception the maintainer accepted for the plugin's extra copies (question Q6) does not cover it as written. The maintainer accepted it on 2026-12-14 as a recorded exception for the gallery's memory on this screen in its first seconds after launch, and kept the exception for the extra copies with its chunked-reply item ([D-PLUGIN-20](../../../docs/decisions.md#d-plugin-20)), so rule 17 records no open defect for the plugin on this phone.

## How the run got here

Six attempts stopped before this one: the server on the Mac was stopped by a signal and restarted; a second UI dump collided with the script's; the script once found no layer for the gallery (the cause was not found, and it did not happen again); the 1 MiB result line wrapped onto three lines and moved "Run 32 MiB" down 140 px, so the tap read before the run missed it (fixed in `compare.sh`, tested in `compare-test.sh`); the wireless link dropped in run 4 (the run moved to another link, which `compare.sh` refused until its device check split `adb devices` at the tab); and the `adb reverse` rule of the dropped link was still listed but led nowhere. No row of a stopped attempt is in the raw file.

## Not run, and open

- The iOS half of rule 17: it comes with the plugin's Apple half (task N15, after 0.1.0).
- A wired run, or a server on the phone, for a tighter latency reading than the wireless tunnel gives.
