# framebind-widget-pack-example test fixtures

`framebind-text` ships no font, so a widget crate's tests bring their own. This crate's tests use
the one below, kept here so the crate needs nothing from inside another crate's folders.

## MPLUS1p-Latin.ttf

M+ 1p Regular (Copyright 2016 The M+ Project Authors), subset to Basic Latin, Latin-1 and
general punctuation with `hb-subset --unicodes="20-7E,A0-FF,2010-2027,2030-205E"`. The same
file as `crates/framebind-text/tests/fixtures/MPLUS1p-Latin.ttf`
(sha256 `fafc439540c062629cc8376cce9f8b8d83ebead0b53aec2f576f3fe93d668b71`, 35,016 bytes).
Licensed under the SIL Open Font License 1.1: see `OFL.txt`, which travels with the font.
