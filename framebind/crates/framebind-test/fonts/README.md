# framebind-test fixture font

`framebind-test` carries the font below so a test of an app, a widget or a plugin needs no font
file of its own. The crate reads it with `include_bytes!` from `src/font.rs`, and the path stays
inside this crate's folder so `cargo package` includes it.

## MPLUS1p-Latin.ttf

M+ 1p Regular (Copyright 2016 The M+ Project Authors), subset to Basic Latin, Latin-1 and
general punctuation with `hb-subset --unicodes="20-7E,A0-FF,2010-2027,2030-205E"`. The same
file as `crates/framebind-text/tests/fixtures/MPLUS1p-Latin.ttf` and
`examples/widget-pack/tests/fixtures/MPLUS1p-Latin.ttf`
(sha256 `fafc439540c062629cc8376cce9f8b8d83ebead0b53aec2f576f3fe93d668b71`, 35,016 bytes).
Licensed under the SIL Open Font License 1.1: see `OFL.txt` (4,389 bytes), which travels with
the font.

The font covers Latin only. Text in another script shapes to missing glyphs; a test of such
text passes its own `TextPainter` in `TestAppConfig::painter`.
