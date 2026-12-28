# The dashboard in Framebind 0.1.0

Made with `framebind create` and changed to use the Framebind of this checkout. `crates/dashboard` holds the app; the two other crates start it on a system.

| On | Build, in this folder |
| --- | --- |
| Mac, once | `ln -s ../../../../crates/framebind-cli/src/create/templates/apple/FramebindHost apple/FramebindHost` |
| Mac | `cargo run --manifest-path ../../../Cargo.toml -p framebind-cli -- build mac release` |
| Linux | the same with `build linux release` |
| Any, the tests | `cargo test -p dashboard` |

By hand, for lack of an option or a widget: boxes of a set size (`boxes.rs`), the table's columns, the chart (a canvas) and the size of the Mac window (`AppDelegate.swift`).
A list holds at most 262,144 rows of this height, so with 1,000,000 orders the table shows the first 262,144.
