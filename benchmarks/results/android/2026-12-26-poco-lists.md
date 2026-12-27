# The lists against Jetpack Compose on the test phone, 2026-12-26

Task E4-16 of the lists plan. Framebind's list screens use less than half the processor time of Compose's for each frame and miss no refresh, in every screen where the two can be compared. The maintainer looked at all four new screens on the phone and found that they feel normal.

**Setting.** Poco 2511FPC34I (120 Hz), Android 17, on a cable, release builds at `0c536fac`, font scale 0.9. The gallery was built with the forge compiler; an app you make is built with LLVM, whose speed was not measured here. `scripts/compare.sh run page:<screen> --apps gallery,compose`: ten scripted flings in 40 s, the two apps in turn. A round counts when both runs of its pair are valid. Median of the valid rounds.

| Screen | Valid rounds | CPU per frame, Compose | CPU per frame, Framebind | Verdict | Missed refreshes, Compose | Framebind | Verdict |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Mixed heights | 3 of 3 | 8.33 ms | 3.92 ms | ahead | 10 | 0 | design differs: input pacing |
| Grid | 3 of 5 | 8.21 ms | 3.84 ms | ahead | 13 | 0 | ahead |
| Sections (sticky headers) | 3 of 3 | 8.37 ms | 3.83 ms | ahead | 11 | 0 | design differs: input pacing |
| Pull to refresh | 3 of 3 | 7.76 ms | 4.60 ms | design differs: stepped against every frame | 2 | 113 | design differs: stepped against every frame |
| List (fixed rows) | 3 of 5 | 9.22 ms | 3.96 ms | ahead | 13 | 0 | design differs: rest length |

- **No stall** on any screen, for either app. The average interval is level on the four scrolled screens (8.31 ms against 8.36 or 8.37 ms).
- **Processor load** over the 40 s: 30 to 32 % of a core against 41 to 47 %, though Framebind draws about 60 % more frames. Its lists glide as the phone's own lists do ([D-ANIM-06](../../../docs/decisions.md)), 2.7 s after a fling; Compose's own curve ends after 1.7 s.
- **Pull to refresh** has no verdict. While a refresh runs, Framebind's spinner moves in steps and Material's draws every frame, so Framebind shows fewer frames by design: 11 % of a core against 46 %. The maintainer accepted it as done without a speed verdict on 2026-12-26, an exception to rule 17.
- **The List page did not get slower.** 3.96 ms per frame against 5.22 ms on 2026-12-08. The two sittings ran on different Android versions (16 then, 17 now), so the gain is not the lists' work alone.

**The script.** Android 17 prints no rows for unused places of its frame record. `compare.sh` took that for a full record and threw out every Compose run; it now looks at the number of rows too, with a test. Rounds left out here (two for the Grid, two for the List) had a real gap in Compose's record.

**Size.** The gallery's release APK for one phone is 11.47 MB (11,474,071 bytes, library 8.44 MB), the Compose app 5.40 MB. The plan's figure on 2026-11-15 was 4.84 MB. The budget of 5 MB is passed; where the size comes from is a task of its own.

**Not measured:** the frame time in a debug build that R-CORE-14's line asks for (`measure.sh debug`), memory, energy, and any other phone. The List runs used a build with symbol names in the library, of the same code.

Raw rows: [`raw/`](raw/), `2026-12-26-compose-page-*.tsv`.
