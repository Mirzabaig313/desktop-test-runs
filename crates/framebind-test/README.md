# framebind-test

The test harness for apps, widgets and plugins built on Framebind, a Rust GPU UI framework.

Add it under `[dev-dependencies]`, never `[dependencies]`: it carries a fixture font and test
code that an app does not need.

## What it holds

- `TestApp`: owns one `App`, a fake clock and a font. It draws frames, settles with a bound and
  finds what an app shows by reading its accessibility tree.
- Taps, drags, long presses, wheel steps and trackpad scrolls in dp.
- `assert_steady` and `assert_at_rest`, which check that a frame at rest allocates nothing and
  asks for no further frame.
- An opt-in counting allocator (`heap`) and an opt-in allocator that counts blocks freed holding
  a marker text (`free_spy`).
- Fake image ports.

The crate uses `framebind-core`, `framebind-text`, `accesskit` and `accesskit_consumer` only.

## Fixture font

`fonts/MPLUS1p-Latin.ttf` is a Latin subset of M+ 1p, under the SIL Open Font License 1.1
(`fonts/OFL.txt`). It is not part of the crate's code licence. An app that runs `cargo deny`
meets OFL-1.1 through this dev-dependency: its `deny.toml` allows OFL-1.1 for `framebind-test`,
or leaves dev-dependencies out of the licence check.

## Repository-only tests

The package leaves out the integration tests that read files outside this crate (the public-API
record and the full test font). They run in the Framebind repository.

## Licence

The code is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your
option.
