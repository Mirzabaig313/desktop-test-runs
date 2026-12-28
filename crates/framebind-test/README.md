# framebind-test

The test harness for apps, widgets and plugins built on Framebind, a Rust GPU UI framework.

Add it under `[dev-dependencies]`, never `[dependencies]`: it carries a fixture font and test
code that an app does not need.

## What it holds

- `TestApp`: an app with a fake clock and a font. It draws frames, waits until the app is at rest,
  and finds what the app shows by reading its accessibility tree.
- Taps, drags, long presses, wheel steps and trackpad scrolls in dp.
- `assert_steady` and `assert_at_rest`, which check that an unchanged screen does no work and asks
  for no further frame.
- `heap`, an opt-in allocator that counts heap operations, and `free_spy`, one that finds secrets
  freed without a wipe.
- `plugin`, checks for a plugin crate and a driver for its platform half.
- `images`, a fake image decoder and fake assets.
- `wire_vectors`, a reader for a plugin's file of example messages.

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
