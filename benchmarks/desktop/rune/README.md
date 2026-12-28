# The dashboard in Rune

The app of [`../SPEC.md`](../SPEC.md) in [Rune](https://github.com/anomalyco/rune) (MIT) with the components of `rune-kit`, pinned to the `dev` revision `e63df0ba87b88cdaeef2bdb9182fdeec8bc96f8a` of 2026-12-28, as Rune's README asks.

- **Build:** `cargo build --release` on macOS with Xcode; `rust-toolchain.toml` picks Rune's Rust 1.99.1. The release profile is the one of Rune's own workspace.
- **Run:** `target/release/dashboard --rows 1000 --run scroll`; without `--run` the window stays open.
- **Test:** `cargo test`. A picture without a window: `cargo run -- --snap out.png --settle --size 1200x800`.
- **From the kit:** the sidebar, search field, button, cards, bar chart and table.
- **By hand:** only the rows of `--table all`, because the kit's table always builds just the rows near the window. They sit under the kit's own header, as its documentation shows. Rune puts off the layout of rows that are out of sight there too.
