# The card feed against Compose, and the render thread's name: Poco X8 Pro, 2026-12-01

A short phone round (cable in): the first run of the heavy-screen scenario `page:feed` (S2, the card feed) against the Compose twin's Feed page, and a check of the gallery's threads after the Pixel 8's `Thread-2` ([probe 4](2026-11-30-pixel8-cpu-breakdown.md)). Builds: the gallery's release build of 2026-11-30 (`fdde581d`, stages 0b, 1 and 2 at their defaults) and debug build of that day; the Compose twin's release build of 2026-11-30 with its Feed page. Thermal status 0 throughout.

## `page:feed`, 3 runs each

`scripts/compare.sh run page:feed --apps gallery,compose --runs 3` (ten feed swipes per run, 60% to 40% of the height in 300 ms, up and down in turn; the gallery with the frame report off). Raw: `raw/2026-12-01-compose-page-feed.tsv`.

| Measure | Compose (median) | Framebind (median) | Verdict |
| --- | --- | --- | --- |
| Frames drawn | 658 | 2,251 | |
| Time in motion | 6,686 ms | 19,528 ms | |
| Present interval, average | 8.6 ms | 8.29 ms | ahead |
| Present interval, p99 | 16.62 ms | 8.43 ms | design differs: input pacing |
| Missed refreshes | 16 | 1 | design differs: input pacing |
| Stalls | 0 | 0 | level |
| CPU per frame | 9.088 ms | 5.614 ms | ahead |
| CPU, % of one core over the window | 14.76% | 30.97% | design differs: frames drawn |

**The same swipe keeps the gallery's feed moving about three times as long.** One swipe of each app, read with a UI dump 4 s later: the gallery moved from cards 1 to 4 on screen to cards 3 to 6 (card 3's top at y 165), the Compose twin to cards 2 to 5 (card 2's top at y 156), so the gallery's feed travels about one card further, roughly 1.8 times the distance. Per swipe the gallery is in motion about 2.0 s and the twin about 0.7 s. Each of the gallery's frames costs less CPU, but it draws 3.4 times as many, so over the window it uses about twice the CPU. On the List's fast flings (75% to 25% of the height in 100 ms) the two travel the same distance (on the Pixel 8, 250 against 262 rows), so the difference is in slower flings.

**Cause (host investigation, the same afternoon):** not a defect in the gallery. The gallery asks the platform's own `OverScroller` to run the fling (`FlingCurve::Host`, [D-ANIM-06](../../../docs/decisions.md#d-anim-06)) and passes it the true release speed (a 551 px, 300 ms swipe asks for 565.13 dp/s, 1,836.7 px/s, under 0.1% off); every dp and px conversion on the way is right. The Poco's `OverScroller` runs the maker's tuned curve, whose distance grows about linearly with speed and ends in a long slow tail (the 2026-11-16 probe: 1,965 dp, finished after 2.74 s), while the Compose twin's `LazyColumn` runs Compose's own spline, the stock Android formula, which stops a slow fling sooner (for 1,840 px/s at 520 dpi: about 235 px over 0.37 s). The two curves cross near 4,000 dp/s, which is why fast flings travel alike. The platform-views twin's `ListView`, which uses the same `OverScroller`, flings within 1.4% of the gallery on this phone ([2026-11-17](2026-11-17-platform-fling.md)). So on this phone the gallery flings as the platform's own lists do and the Compose twin does not; the cost is about three times the frames per slow fling. Which fling the gallery follows is the maintainer's choice (D-ANIM-06 chose the platform scroller); the Poco's own `OverScroller` at 565 dp/s (its distance and duration) is not yet read on the phone. Tests: `crates/framebind-gallery/src/tests/feed_fling.rs` (the true release speed, the in-tree spline against `OverScroller`'s formula, a host fling ending at the host's `Finished` report).

## The gallery's threads

The gallery, debug and release builds, the List page flung three to five times, threads read from `/proc/<pid>/task/*`: the UI thread (Android's main thread) and `framebind-render` are the busiest threads (debug build: 237 and 143 ticks), as the architecture states. No thread named `Thread-2` exists on the Poco. The Pixel 8's `Thread-2` (1,995 ms in probe 4) comes from that phone or from the way the probe starts the app (with an accessibility connection); a sched trace with the `task/task_newtask` and `task/task_rename` events on the Pixel names it.

## Values changed and restored

Recorded: both renderer properties and `debug.vulkan.layers` empty, brightness automatic (65), screen timeout 600,000 ms, rotation locked at 0, airplane mode off, animation scales 1.0, battery saver off, night mode yes, battery 50% on USB, thermal status 0. Changed: the renderer property (`open=s2` for the swipe check, cleared after), `debug.framebind.frame_stats` (set by `compare.sh`, cleared), the installed gallery (now the release build of 2026-11-30; it was an earlier release build of 2026-11-30) and both twins (now the builds with their Feed, Sheets and Transition pages). SurfaceFlinger's timestats are left enabled: `compare.sh` found data in them before the run. Read back: every recorded setting as before; the apps stopped; no file of ours in `/data/local/tmp` or `/sdcard`.
