# The gallery at the new renderer defaults against the Compose and Flutter twins: Poco X8 Pro, 2026-11-29

The gallery with stages 0b and 1 on by default (the release build of `c0438635` with `--allow-screenshots`, the renderer property empty) against the Compose twin (release, 2026-11-25) and the Flutter twin (release `e2700525`, arm64-v8a), with `scripts/compare.sh` (release against release, `cmd package compile -m speed` on each, font scale 0.9, 1268 × 2756 at 120 Hz, the same scripted input, the focus checked before every input). Five runs each; thermal status 0 before and after. The raw rows say `c0438635-dirty`: the APK was built from `c0438635` before other work changed the working tree, and `compare.sh` reads the tree's state when it writes a row. Raw: `raw/2026-11-29-defaults-{compose,flutter}-{list,settled}.tsv`; the tables are `compare.sh summarise`'s.

The first Compose List run stopped before its first input: another window had the focus, and `compare.sh` refused to send input; its partial rows were deleted and the scenario ran again.

## List flings (`page:list`)

| Measure | Compose | Framebind | Verdict | Flutter | Framebind | Verdict |
| --- | --- | --- | --- | --- | --- | --- |
| average present interval | 8.33 ms | 8.29 ms | level | 8.29 ms | 8.29 ms | level |
| stalls | 0 | 0 | level | 10 | 0 | ahead |
| CPU per frame drawn | 8.433 ms | 5.686 ms | ahead | 8.246 ms | 5.736 ms | ahead |
| CPU (% of one core over the window) | 41.99 | 45.13 | design differs: frames drawn | 35.93 | 45.52 | design differs: frames drawn |
| frames dropped (SurfaceFlinger timestats) | 0 | 0 | | 0 | 0 | |
| pressed window: missed vsyncs | 1 | 0 | design differs: input pacing | 145 | 0 | design differs: input pacing |
| pressed window: stalls | 0 | 0 | level | 2 | 0 | ahead |

The gallery's fling moves for about 26.8 s and the twins' for 16.9 s (Compose) and 14.4 s (Flutter), so the gallery draws more frames in the window: CPU per frame drawn is the like-for-like measure.

## Settled memory (`settled`)

| Measure | Compose | Framebind | Verdict | Flutter | Framebind | Verdict |
| --- | --- | --- | --- | --- | --- | --- |
| PSS | 88,698 KB (spread 23,166) | 78,478 KB | level | 160,018 KB | 77,468 KB | ahead |
| GPU memory | 84,705,280 B | 84,389,888 B | level | 124,395,520 B | 84,389,888 B | ahead |
| native heap | 14,021 KB | 14,813 KB | | 27,828 KB | 14,789 KB | |
| Java heap | 6,836 KB | 2,252 KB | | 5,244 KB | 1,732 KB | |

Compose's settled PSS spreads by 23 MB over its runs, so the 10 MB difference reads as level.

## Against the earlier reads

Sitting 3 (2026-11-27, every renderer stage off, the build of `eaa63b65`) read the List against Flutter at 5.548 ms of CPU per frame drawn for the gallery and 8.196 for Flutter; with stages 0b and 1 on it reads 5.736 and 8.246. Stages 0b and 1 change the GPU's work, not the UI thread's; the gallery's figure is within about 3% of the earlier one, on a different day and build. GPU time, where the stages act, is in [2026-11-29-poco-clean-read.md](2026-11-29-poco-clean-read.md); the twins' GPU time is not read by `compare.sh`.

## Values changed and restored

The renderer property stayed empty. `compare.sh` installed the gallery's release build of `c0438635`, compiled the apps with `-m speed`, enabled SurfaceFlinger timestats for the run (it left them enabled, as they held data before the run), set `debug.framebind.frame_stats` to 1 (put back to empty by hand and read back), and force-stopped the apps at the end. Afterwards the release build of the working tree that holds the `open=s6` key was installed for the key's check on the phone; it is the gallery left installed. Every other value read back as recorded before.
