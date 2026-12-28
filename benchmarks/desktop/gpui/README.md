# The dashboard in GPUI

The app of [`../SPEC.md`](../SPEC.md) in [GPUI](https://github.com/zed-industries/gpui) (Apache-2.0): `gpui` and `gpui_platform` 0.3.0 from crates.io.

- **Build:** `cargo build --release` on macOS with the full Xcode; `rust-toolchain.toml` picks Rust 1.100.0, as GPUI's repository does. `lto` and `codegen-units` are those of GPUI's workspace; symbols are stripped.
- **Run:** `target/release/dashboard --rows 1000 --run scroll`; without `--run` the window stays open.
- **Test:** `cargo test`. Pictures without a window: `DASHBOARD_PICTURES=<folder> cargo test pictures`.
- **From GPUI:** `div`, `uniform_list` for the table, and its scroll handle.
- **By hand, because GPUI ships no widgets:** the sidebar, button, cards and table rows as styled `div`s, and the bars as 24 boxes.
- **Taken over:** `src/text_input.rs` is the text field of GPUI's example `input.rs` (Copyright Zed Industries, Inc., Apache-2.0). The file says what was changed.
