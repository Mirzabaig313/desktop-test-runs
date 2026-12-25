# framebind-cli

The `framebind` tool of Framebind, a Rust GPU UI framework. It creates, checks, builds and runs a
Framebind app by running the developer's own tools (cargo, rustup, Gradle, adb, and on a Mac the
Apple tools). It keeps no log file and sends nothing anywhere except through the tools it runs.

```sh
cargo install framebind-cli --version <version> --locked
framebind --help
```

## Commands

- `framebind doctor [--fix] [--offline]`: checks the machine and, inside an app's folder, the
  app. `--fix` installs the Rust toolchain and targets and the Android pieces it can, after one
  confirmation. It never accepts a licence and never installs a JDK.
- `framebind create <folder>`: writes a new app from the tool's own templates.
- `framebind build` and `framebind run`: build and run the app for Android, and for iOS, the iOS
  Simulator and the Mac on a Mac.
- `framebind add`: adds a plugin to the app.

The tool depends on no other `framebind-*` crate and none depends on it, and it has no
third-party dependency. A generated app carries the Gradle wrapper (the JAR, `gradlew` and
`gradlew.bat`) and the Swift shell it needs.

## Repository-only tests

The package leaves out `tests/pins.rs` and `tests/template.rs`, which read files from the rest of
the Framebind repository. They run there.

## Licence

The code is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your
option. The Gradle wrapper in the app template (the JAR, `gradlew` and `gradlew.bat`) is
Gradle's, under the Apache License, Version 2.0 only.
