# The first draw of new glyphs, 2026-12-23

How long the UI thread takes to draw a text whose glyphs it has never drawn: the text code before the font move (the parent of `49c700fc`: ttf-parser, rustybuzz, swash) against the text code of `cd90e8c2` (read-fonts, harfrust, the framework's own fill, `COLR` painter and PNG decoder, and a budget of work for each glyph).

**What was run.** A release program of about 40 lines over `framebind-text`, started from the shell. It is not an app: it draws one text in one frame on its own, with no window, no GPU and no other work, so its numbers are the cost of the text code alone and say nothing about a frame of an app. It is not a comparison with a native twin (rule 17) either. Every run opens the font anew, lays the text out 22 font sizes wide and draws it twice. The numbers are medians of 15 runs of the first draw, in ms. The two builds ran one after the other.

**Phone.** The test phone, Android 17, 120 Hz (a frame is 8.3 ms). Fonts: the phone's own `Roboto-Regular.ttf`, `NotoSansCJK-Regular.ttc` and `NotoColorEmoji.ttf`.

| Text | Size, px | Before | `cd90e8c2` |
| --- | --- | --- | --- |
| 95 Latin letters | 17 | 0.47 | 0.28 |
| | 34 | 0.60 | 0.39 |
| | 51 | 0.69 | 0.51 |
| 300 different kanji | 17 | refused | 2.49 |
| | 34 | refused | 3.56 |
| | 51 | refused | 4.52 |
| 800 different kanji | 17 | refused | 7.49 |
| | 34 | refused | 10.42 |
| | 51 | refused | 18.00 |
| 300 different Korean syllables | 17 | refused | 2.01 |
| | 34 | refused | 2.67 |
| | 51 | refused | 3.36 |
| 40 emoji | 17 | 1.63 | 1.41 |
| | 34 | 3.53 | 2.82 |
| | 51 | 6.59 | 4.92 |
| 80 emoji | 17 | 4.10 | 3.50 |
| | 34 | 7.47 | 5.55 |
| | 51 | 17.10 | 11.74 |

- **Refused:** the old code did not open the phone's `NotoSansCJK-Regular.ttc`, a variable `CFF2` font, so it has no time to compare.
- **Every text that both draw is faster now:** Latin takes 60 to 74% of the time before, and emoji 69 to 86%.
- **Three texts pass a 120 Hz frame by themselves:** 800 kanji at 34 and 51 px, and 80 emoji at 51 px.
- **Layout** took at most 0.39 ms and drawing the same text again at most 0.07 ms (`cd90e8c2`; of the fastest first draw of the 15 runs).

**What follows from it.** The same texts take about 2.7 times as long here as on an Apple M4. A frame of an app draws new glyphs only up to a budget since the same day ([D-TEXT-13](../../../docs/decisions.md#d-text-13)): 1,500,000 units of counted work, about 4 ms at this ratio, and 8,000,000, about 22 ms, in a frame in which all of the window's text is new. Neither build above has it, and the budget was not run on the phone: its gallery page, the same page in the twins and their measures are open.
