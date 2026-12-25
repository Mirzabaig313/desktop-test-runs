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

## MPLUS1p-Regular.ttf

M+ 1p Regular in full: Latin, Japanese and symbols. The tests of every framework crate read
this one copy; it is not in a published package. Licence: `OFL.txt`.

- 1,758,688 bytes, sha256 `2f294ad496432b1608f070d310e3aa2adcf1de4af429f4901df97ec4bd361ed1`

## MPLUS1p-Latin.ttf

See `test_support` in `src/lib.rs`. Licence: `OFL.txt`.

## MPLUS1p-Latin-COLRv0.ttf

`MPLUS1p-Latin.ttf` with a `COLR` version 0 table and a `CPAL` added: "O" is four overlapping
layers ("O" in blue at alpha 128, "g" in opaque green, "@" in red at alpha 160, "W" in the
text foreground) and "I" one layer of "I" in opaque green. It is made by
`colr_v0_fixture_bytes` in `src/layout/tests.rs`, and `colr_v0_fixture_is_its_builders_output`
checks that the file is that function's output (`UPDATE_COLR_V0_FIXTURE=1` writes it again).
`framebind-test`'s `color_heap.rs` and the `colr` fuzz target read it. Licence: `OFL.txt`, as
the font it is made from (it names no Reserved Font Name).

- sha256: `fc23e332f7d6915dc88680e5a42b4ff55c4e0feea568e8f1d9cf8b4aa6e1d874` (35,124 bytes)

## MPLUS1p-Latin-CBDT.ttf

`MPLUS1p-Latin.ttf` with `CBLC` and `CBDT` tables added: one strike at 32 ppem in which "I"
and "O" are the same red disc of 32 by 32 px (image format 17, its top 28 px above the
baseline), an RGBA PNG filtered with Paeth and compressed in one block with Huffman codes of
its own. It is made by `strike_fixture_bytes` in `src/layout/tests.rs` with the test PNG
writer (`src/raster/png/tests/encode.rs`), and `strike_fixtures_are_their_builders_output` checks
that the file is that function's output (`UPDATE_STRIKE_FIXTURE=1` writes it again).
`framebind-test`'s `color_heap.rs` reads it. Licence: `OFL.txt`, as the font it is made from.

- sha256: `a3a794a47dd4b96241c4d0e5096342e3a2d7e715552e1589d9d484412b48dcae` (35,812 bytes)

## MPLUS1p-Latin-sbix.ttf

`MPLUS1p-Latin.ttf` with an `sbix` table added, one strike at 32 ppem in which "I" and "O" are
the red disc of `MPLUS1p-Latin-CBDT.ttf` with an origin offset of 0, and its `name` table
replaced by one record that names the family "Apple Color Emoji", so the `sbix` placement rule
for that font applies (the font is the Latin fixture, not Apple's). It is made by
`sbix_fixture_bytes` in `src/layout/tests.rs`, and `strike_fixtures_are_their_builders_output`
checks that the file is that function's output (`UPDATE_STRIKE_FIXTURE=1` writes it again).
`framebind-test`'s `color_heap.rs` reads it. Licence: `OFL.txt`, as the font it is made from.

- sha256: `2ecec0ba73e8a7a689bf57883782a0591c16ab313657b712153a43116c0da4e6` (36,488 bytes)

## noto-png/

Three PNGs taken whole from the `CBDT` strikes of Google's Noto Color Emoji, for the PNG
decoder's tests and the `strike_png` fuzz target's seeds: `flag-palette8.png` (glyph 208 of
`NotoColorEmoji-flagsonly.ttf`, the largest of its 8-bit palette flags, 7,227 bytes),
`flag-palette4.png` (glyph 9 of the same font, the smallest of its 4-bit palette flags, 187
bytes) and `emoji-rgba.png` (glyph 490 of `NotoColorEmoji.ttf`, its one RGBA PNG, 395 bytes),
each 136 by 128 px. Licensed under the SIL Open Font License 1.1: see `OFL-NotoColorEmoji.txt`.

- Source: `https://raw.githubusercontent.com/googlefonts/noto-emoji/v2026-09-24-unicode18_0/2D/fonts/NotoColorEmoji-flagsonly.ttf`
  (sha256 `6d3b266ee9631119cd6fea9eea7ea2226874a441532e18908c5b839322f3c5dd`) and
  `.../2D/fonts/NotoColorEmoji.ttf` (sha256 `15671215ab769fdc7162a045d56fd7d7e477c51b04e6b3c761d914d8fdd6cc44`)
- sha256: `flag-palette8.png` `95e2072d003eefb9fa851cc9874fd66e98a36c1ed761f7529b9eea10369e1f89`,
  `flag-palette4.png` `8760d4f6bd7604a4edc93b7e9f21e528261774b391a6eb453e7798d9baa42193`,
  `emoji-rgba.png` `9eda25d3642963bf26ef94c11f693fd92ee0558494e0a0645ba58fd5d3ce2699`
