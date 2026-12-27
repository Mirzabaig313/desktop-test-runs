# The late frame at a fling's start, 2026-12-27

While a finger is down, a frame now runs right after the moves of its vsync ([D-PERF-11](../../../docs/decisions.md#d-perf-11), update of 2026-12-27). On the test phone every vsync that delivered a move also drew it, and no late frame came.

**Setting.** Poco 2511FPC34I (Mali-G720, 120 Hz), Android 17, on a cable, release builds, font scale 0.9, ten scripted flings in 40 s (`scripts/compare.sh run page:list` and `page:glass`, `--apps gallery`).

## The trace: the proof

One Perfetto trace of ten flings on the Glass List with the fix, read by `scripts/first-frame-trace.ts`, against the two traces of the same day that found the cause (Glass and Soft, ten flings each).

| | Before | With the fix |
| --- | --- | --- |
| Vsyncs of the drags that delivered a move | 150 | 64 |
| Of those, drawn in the same vsync | 11 | 64 |
| Late frames (24.8 to 24.9 ms) | 4 in 20 flings | 0 in 10 flings |
| Longest interval in the frames read (the first 8 of each fling) | 24.95 ms | 16.80 ms |

## The A/B

Two rounds of ten flings for each page and build, in the order before, fix, fix, before. Values by round.

| Page | Build | `slow_at_burst_start` | `input_paced` | Frames | CPU per frame, ms | Longest interval, ms |
| --- | --- | --- | --- | --- | --- | --- |
| Soft List | before | 0, 0 | 15, 20 | 3208, 3221 | 3.76, 3.83 | 16.57, 8.63 |
| Soft List | fix | 0, 0 | 25, 20 | 3233, 3216 | 3.66, 3.87 | 8.57, 8.71 |
| Glass List | before | 3, 0 | 22, 26 | 3198, 3218 | 4.48, 4.43 | 24.90, 8.63 |
| Glass List | fix | 0, 0 | 19, 25 | 3212, 3213 | 4.31, 4.35 | 8.58, 8.63 |

- **Twenty flings a page and build are few.** Without the fix three of the four runs had no late frame either, so the zeros alone prove nothing. The trace does.
- **CPU per frame is level:** 4.33 against 4.45 ms on the Glass List, 3.76 against 3.80 ms on the Soft one (means of the two rounds).
- **`input_paced` did not fall,** though a lower count was expected. It counts the intervals of two refreshes during a drag. They come from refreshes without a move: in the four late flings of the earlier traces 16 pairs of moves lay two refreshes apart; in 10 of them Android's `Choreographer` ran between the two and delivered no move, and in 6 it did not run at all. A move drawn one vsync late moves such an interval and does not remove it. The fix makes a move show sooner; it does not make more frames.

**The builds.** "Before" is `096e36058`. The fix is this change on `26c07bf1a`, nine commits later. Its first round ran the build before the review and its second round and the trace the reviewed one (SHA-256 `b400f289…`), because the build was replaced while the run went on. The two differ in how a touch's action reaches the scheduling and in one object no longer made for each call. The column `commit` of the raw rows names the working tree of the run, not the build; the end of the column `invocation` is the start of the build's hash: `27be945ccc62` before, `7fdae7399af5` and `b400f289b688` the fix.

**Not measured:** energy, a phone at 60 Hz, Android 13 to 16, a Compose run beside it.

Raw rows: [`raw/2026-12-27-fling-start-page-list.tsv`](raw/2026-12-27-fling-start-page-list.tsv), [`raw/2026-12-27-fling-start-page-glass.tsv`](raw/2026-12-27-fling-start-page-glass.tsv), in the order of the table's builds.
