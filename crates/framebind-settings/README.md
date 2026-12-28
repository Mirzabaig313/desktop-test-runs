# framebind-settings

Small settings for Framebind apps: switches, numbers and short texts in one plain file, read when
the app starts and saved in the background.

**Never put a password, a key, a token or any other secret in them.** Everyone who can read the
app's folder can read the file.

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
  The Android host gives the app that folder, and the Linux and Windows hosts give it to an app with
  an app id. The iPhone and Mac hosts give none, and `Settings::open` returns `NoFolders` there:
  use `Settings::open_in`, which takes any folder. On an iPhone that folder has to exist.
- **Strict reading.** A damaged file is refused whole and stays on disk. `Settings::open_empty`
  starts empty, and its first save replaces the file.
- **Whole saves.** A save writes a new file, syncs it and renames it over the old one. A killed
  process leaves the old file or the new one. A failed save is tried twice more.
- **One state for each file,** shared by every open of it in one process.
- **No wait on the UI thread.** A background thread writes the file. `Settings::flush`, on a worker
  thread, returns when the changes are on disk. A change made while the app closes can be lost.
- **For the owner only.** On Unix systems a new folder has mode 0700 and the file 0600. A folder
  that is a link or another user's is refused. On Windows the folder inherits its access list.

## Limits

512 settings, keys of 64 bytes (`a-z0-9._-`), texts of 4,096 bytes, a file of 65,536 bytes. A
change past a limit is refused and the settings stay as they were.

The crate uses `framebind-core` only and forbids `unsafe` code.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which compares the crate's API with a list in the
Framebind repository.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
