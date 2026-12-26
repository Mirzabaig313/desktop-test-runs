# Battery A/B on battery power, renderer stage 2 off against on, short arms: Poco X8 Pro, 2026-11-30

The second battery run of renderer stage 2 (gate E), after [sitting 4](2026-11-29-poco-battery-opaque.md) gave no verdict. Each run was limited to about 20 minutes on battery, so the arms were 5 minutes: `scripts/battery-ab.sh run gallery/gallery:opaque=1 5` (one round, A B B A, a List fling every 3 s). Build: the release build of `af40d521` with `--allow-screenshots`. **Airplane mode on, Wi-Fi off.** Brightness set to manual at the level the automatic setting held (22) and put back to automatic after; screen timeout 600,000 ms; battery saver off; thermal status 0 throughout.

| Step | Arm | Renderer | mAh | Duration | Flings | Level | Voltage |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | A | defaults (stages 0b and 1) | 9.0 | 300 s | 88 | 79 → 79% | 4,246 → 4,241 mV |
| 2 | B | `opaque=1` | 41.0 | 301 s | 88 | 79 → 78% | 4,241 → 4,232 mV |
| 3 | B | `opaque=1` | 18.0 | 301 s | 88 | 78 → 78% | 4,232 → 4,227 mV |
| 4 | A | defaults | 35.0 | 300 s | 88 | 78 → 77% | 4,227 → 4,222 mV |

`battery-ab.sh report`: arm A median 22.0 mAh (spread 26.0), arm B median 29.5 mAh (spread 23.0); B minus A +7.5 mAh: no verdict. Raw: `raw/2026-11-30-battery-ab-opaque-run1.tsv` with `-saved.txt` and `-state.txt`.

## What it shows

The same arm read 9 and 35 mAh over 5 minutes of the same work: the phone's charge counter reports use in chunks too coarse for 5-minute arms (the whole run used 103 mAh, about 5 mAh a minute, so an arm uses about 26 mAh, near the size of one of the counter's steps on charge, 6 to 11 mAh). With the two battery runs of 2026-11-29 and 2026-11-30, the maintainer decided on 2026-11-30 that gate E (reported, not required by design §9.5) is not measurable on this phone's charge counter within a run of reasonable length, and that stage 2 becomes the default on gates A to D. A run with long arms (for example overnight, 20-minute arms, three rounds) stays possible and blocks nothing.

## Values changed and restored

Recorded: both renderer properties empty, night mode yes, brightness automatic (level 22), screen timeout 600,000 ms, rotation 0, battery saver off, airplane mode on, Wi-Fi off, battery 80% on USB, thermal status 0. Changed: brightness to manual at 22 (automatic again), the run's own files and the renderer property (restored by the run: `restored=prop:ok apps:stopped`; `pull` removed its files). Read back: brightness automatic, renderer property empty, battery 77%, thermal status 0, nothing of ours in `/data/local/tmp`.
