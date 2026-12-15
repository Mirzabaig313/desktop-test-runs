# framebind-text test fixtures

## NotoColorEmoji-COLRv1-subset.ttf

A subset of Google's Noto Color Emoji in its COLRv1 build (vector paint graphs: `COLR`
version 1 with a `CPAL`, no bitmaps), for the COLRv1 rasteriser tests. Licensed under the SIL
Open Font License 1.1: see `OFL-NotoColorEmoji.txt` (the `LICENSE` file next to the font in
the source repository).

- Source: `https://raw.githubusercontent.com/googlefonts/noto-emoji/v2026-09-24-unicode18_0/2D/fonts/Noto-COLRv1.ttf`
  (repository `googlefonts/noto-emoji`, release tag `v2026-09-24-unicode18_0`)
- Source sha256: `b8e25ea68db82f9e4d0aee921f4420be2be39887bd5c893a2ad98710531f9d0c` (5,038,236 bytes)
- Licence sha256: `6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2`
- Subset with fontTools 4.68.0:

  ```sh
  pyftsubset Noto-COLRv1.ttf \
    --unicodes=U+1F600,U+1F44D,U+1F3FD,U+2764,U+FE0F,U+1F389,U+1F680,U+1F468,U+200D,U+1F469,U+1F467,U+0031,U+20E3,U+1F308,U+1F525 \
    --layout-features='*' \
    --output-file=NotoColorEmoji-COLRv1-subset.ttf
  ```

- Result sha256: `c0f0b46e14d71444cc13e8a63edfc6512aef0fd2ea831b9ea0bf4c3bbbe6d54c` (32,348 bytes)

The code points are those of 😀, 👍, 👍🏽, ❤️, 🎉, 🚀, 👨‍👩‍👧, the keycap 1️⃣, 🌈 and 🔥.
`--layout-features='*'` keeps the `GSUB` ligatures, so the skin-tone, ZWJ and keycap
sequences still shape to one glyph each (the layout closure also keeps a few other sequences
made of the same code points, such as 👨‍👩‍👧‍👧). The `COLR` table keeps its `ClipList`; the
base glyphs' own `glyf` outlines are empty, as in the full font.

## MPLUS1p-Latin.ttf

See `test_support` in `src/lib.rs`. Licence: `OFL.txt`.

## fonts.xml

Written for these tests; see the comment at its top.
