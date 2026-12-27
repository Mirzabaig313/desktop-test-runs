# framebind-settings

Never put a password, a key, a token or any other secret in these settings: the file is plain to
everyone who can read the app's folder.

Small settings for Framebind apps: switches, numbers and short texts in one file, read when the app
starts and saved in the background.

```rust
use framebind_settings::{Settings, SettingsError};

// In the root's build: the first screen already has the user's choice.
let settings = match Settings::open("app") {
    // The file is damaged: start again. It stays as it is until the first save.
    Err(SettingsError::Corrupt) => Settings::open_empty("app"),
    opened => opened,
}
.ok(); // The app starts without settings on every other error.
let dark = settings.as_ref().and_then(|s| s.bool("dark")).unwrap_or(false);

// In a handler: changed at once, saved in the background.
if let Some(settings) = &settings {
    let _ = settings.set_bool("dark", !dark);
}
```

## What it does

- **One file for each name,** `framebind-settings/<name>.settings` in the app's `no_backup` folder.
  The host gives the app that folder. The Android host does, and the Linux and Windows hosts do for an
  app with an app id (on Windows run on Server 2022, Server 2025 and a Windows 11 on Arm, 2026-12-28);
  where a host gives none,
  `Settings::open` answers `NoFolders`. `Settings::open_in` takes any folder.
- **Strict reading.** A damaged file is refused whole and stays on disk. `Settings::open_empty`
  starts again, and its first save replaces the file.
- **Whole saves.** A save writes a new file, syncs it and renames it over the old one. A process
  that is killed leaves the old file or the new one. A save that fails is tried twice more.
- **One state for each file.** Every open of a file in one process shares its settings.
- **No wait on the UI thread.** The thread `framebind-settings` writes, and ends when nothing is
  left to save. `Settings::flush`, on a worker thread, returns when the changes are on disk. A
  change made while the app closes can be lost.
- **For the owner only.** On Unix systems a new folder has mode 0700 and the file 0600, and a folder
  that is a link or another user's is refused. On Windows the folder's inherited access list holds.

## Limits

512 settings, keys of 64 bytes (`a-z0-9._-`), texts of 4,096 bytes, a file of 65,536 bytes. A
change past a limit is refused and the settings stay as they were.

The crate uses `framebind-core` only and forbids `unsafe` code.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which compares the crate with a record in the
Framebind repository.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
