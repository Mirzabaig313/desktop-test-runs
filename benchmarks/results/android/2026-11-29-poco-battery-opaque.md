# Battery A/B on battery power, renderer stage 2 off against on (sitting 4): Poco X8 Pro, 2026-11-29

Gate E of renderer stage 2 (design §9.4 and §9.5; stage 2 plan, session Q2c): the gallery at its defaults (stages 0b and 1) against the same build with the opaque path on (`opaque=1`, depth mode), with `scripts/battery-ab.sh run gallery/gallery:opaque=1 12` (one round, A B B A, 12-minute arms, a List fling every 3 s, the cable out). Build: the release APK of `68ea80b9`'s tree with `--allow-screenshots`. Brightness set to manual at the level the automatic setting held (25) for the run and put back to automatic after; screen timeout 600,000 ms; battery saver off; thermal status 0 throughout. **Airplane mode was off, and the phone's radio was busy for part of the second half.**

## The charge counter (the step check)

A probe read `dumpsys battery` every 10 s for 5 minutes. The phone stayed on USB power for all of it (the cable came out only at the end), so the readings show charging, not use: the counter rose from 4,258,000 to 4,295,000 µAh, in steps of 6,000 to 11,000 µAh about once a minute. A second probe was stopped before any reading on battery. On this phone `/sys/class/power_supply/battery/current_now` is refused to the shell user (permission denied), so the battery current is not a fallback. The counter's step on battery is not read yet; on charge it moves about once a minute in steps of about 10 mAh, which is the resolution the arms below have.

## The run

| Step | Arm | Renderer | mAh | Duration | Flings | Level | Voltage |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | A | defaults | 59.0 | 720 s | 211 | 79 → 78% | 4,238 → 4,196 mV |
| 2 | B | `opaque=1` | 60.0 | 721 s | 211 | 78 → 77% | 4,196 → 4,183 mV |
| 3 | B | `opaque=1` | 102.0 | 721 s | 212 | 77 → 75% | 4,183 → 4,157 mV |
| 4 | A | defaults | 87.0 | 720 s | 211 | 75 → 74% | 4,157 → 4,143 mV |

`battery-ab.sh report`: arm A median 73.0 mAh (spread 28.0), arm B median 81.0 mAh (spread 42.0); B minus A +8.0 mAh: **no verdict** (the difference is within the spread). Every row is valid. Raw: `raw/2026-11-29-battery-ab-opaque.tsv` with `-saved.txt` and `-state.txt`.

## What it shows

The second half of the run used about 50% more charge in both arms (87 and 102 mAh against 59 and 60), while the radio was busy; the A B B A order cancels a steady drift, not a jump of this size. In each adjacent pair B read higher (+1 and +15 mAh), which neither shows a rise nor rules one out. By the gate's rule ("a rise beyond the spread blocks the default") stage 2 is not blocked, but this run does not resolve the question: gate E for stage 2 needs a run with airplane mode on and more rounds (for example `--rounds 3`) or longer arms. The comparison against the Compose twin at the new defaults (P2) was not run.

## Values changed and restored

Recorded: both renderer properties empty, night mode yes, brightness automatic (level 25), screen timeout 600,000 ms, rotation 0 with the lock on, stay-awake off, battery saver off, battery 79% on USB, thermal status 0; nothing of ours in `/data/local/tmp`. Changed: brightness to manual at 25 (automatic again), the probe file `/data/local/tmp/framebind-battery-ab-probe.txt` (removed), and the run's own files and the renderer property (restored by the run: `restored=prop:ok apps:stopped`; `pull` removed its files). Read back: every value as recorded, battery 74% on USB, thermal status 0.
