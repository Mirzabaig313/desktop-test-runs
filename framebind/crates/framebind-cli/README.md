# framebind-cli

The `framebind` tool of Framebind, a Rust GPU UI framework. It creates, checks, builds and runs a
Framebind app by running the developer's own tools (cargo, rustup, Gradle, adb, and on a Mac the
Apple tools). It keeps no log file and sends nothing anywhere except through the tools it runs.

```sh
cargo install framebind-cli --version <version> --locked
framebind --help
```

`cargo install` links a program, so it needs a linker: Xcode's command line tools on a Mac, a C
compiler such as gcc on Linux, and Microsoft's C++ build tools on Windows (Visual Studio Build
Tools with "Desktop development with C++"). Install that first.

## Commands

- `framebind doctor [--fix] [--offline]`: checks the machine and, inside an app's folder, the
  app. `--fix` installs the Rust toolchain and targets and the Android pieces it can, after one
  confirmation. It never accepts a licence and never installs a JDK, a system package, a driver or
  Microsoft's build tools. No file of the app decides which program the checks run.
- `framebind create <folder>`: writes a new app from the tool's own templates, for Android, iOS, the
  Mac, Linux and Windows, or for those `--platforms` names.
- `framebind build` and `framebind run`: build and run the app for Android, for iOS, the iOS
  Simulator and the Mac on a Mac, for Linux on Linux and for Windows on Windows. A release for
  Linux or Windows is a folder and an archive of it, with no signature and no installer.
- `framebind add`: adds a Rust package or a plugin to the app.

The Windows commands ran on GitHub's Windows Server only, not yet on a developer's own PC.
Linux apps need Wayland: X11 is not supported.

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
