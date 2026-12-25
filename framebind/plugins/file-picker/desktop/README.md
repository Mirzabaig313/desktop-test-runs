# framebind-plugin-file-picker-desktop

The file picker plugin's platform half for desktop systems, in Rust: on Linux over the desktop
portal's `org.freedesktop.portal.FileChooser`, on Windows over the common item dialog
(`IFileOpenDialog`), each the system's own file dialog. It is the twin of the Android half, the
Kotlin class `dev.framebind.plugin.filepicker.FilePickerPlugin`, and answers the Rust half
`framebind-plugin-file-picker` on the same channel and wire.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-file-picker` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `FilePickerHalf`:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_file_picker_desktop::FilePickerHalf;
    AppConfig::new(root).platform_half(FilePickerHalf::new())
});
```

The half needs no permission and no prompt. On other systems the crate builds, so an app crate that
registers the half compiles there; its half answers every call as with no half
(`PluginError::Missing`).

## What it does on Linux

- **Shows the portal's dialog,** which runs in the portal's process. It is not attached to the app's
  window: the app stays usable while it shows. Its title is `Open File`, in English.
- **Offers the types asked for** as one filter, named by the types themselves (`application/pdf,
  image/*`). With `*/*`, or no type, there is no filter. The user can still pick another file; the
  type in the reply says what came.
- **Reads one file in place,** on the pick's thread. A file over 32 MiB is refused, by its size
  before it is read and by its bytes while it is. The file is looked at once it is open: a folder, a
  pipe, a socket or a device is refused at once, whatever took the file's place since the pick. A
  link leads to its file, as for any app.
- **Names the file** by its own name, with U+FFFD for what is not UTF-8. Such a file opens too.
- **Tells the type** by the name, from the system's list `/usr/share/mime/globs2` (the first 1 MiB),
  read anew by each pick. A name that is not in it, or that several types claim (`.ogg`), is
  `application/octet-stream`; so is one that only a pattern such as `readme*` covers.
- **Closes the dialog on a cancel** and on the host's close.

One pick runs at a time; another is answered code 4 (busy).

## What it does on Windows

- **Shows the common item dialog** in the app's process, over the app's window. **The app's window
  takes no input until the dialog closes,** where the Linux dialog leaves the app usable. Its title
  is Windows' own. With no window of the app's the dialog stands alone.
- **Offers the types asked for** as one filter of the extensions that the registry has for them,
  named by the types themselves. With `*/*`, no type, or a type the registry has no extension for,
  it offers every file. The user can still type another name; the type in the reply says what came.
- **Reads one file in place,** on the pick's thread. The opened file's handle says whether it is a
  regular file and how large it is; one over 32 MiB is refused before it is read. A path that is
  not on a drive or a network share (a pipe, a device) is not opened.
- **Names the file** by its own name, with U+FFFD for an unpaired surrogate. Such a file opens too,
  and so does one with a long path or a name such as `NUL`.
- **Tells the type** by the extension's `Content Type` in the registry, else
  `application/octet-stream`.
- **Leaves the dialog on a cancel,** as Android does, until the user closes it or the program ends.
  Other picks are answered busy meanwhile. What the user picks in it is not opened.

The dialog loads the shell extensions the user installed into the app's process, as in every program
that shows it. Their code can read what the app has in memory.

## When there is no file

| Answer | When |
| --- | --- |
| `PluginError::Missing` | Linux: there is no session bus on a Unix socket, no portal, one that cannot be started, or a portal with no file dialog. Windows: it has no such dialog |
| code 2 (unreadable) | Linux: the portal refuses, leaves the bus, gives no answer to a step within its bound (25 s to show the dialog, which can start the portal, 2,000 ms for each other step), or answers with anything but one local file. Windows: a call of the dialog fails, other code put the pick's thread in another COM apartment, or the path names no file on a drive or a share. Both: the file is not a regular one, or cannot be opened or read |
| closed | The user closed the dialog. Linux: also when the portal says that the dialog ended in another way, which GTK's portal says for the window's close button |

The user has no deadline.

## When it runs

A pick holds one of the half's two `framebind-plugin` threads until the user is done. On Windows
that thread is a single-threaded COM apartment while the dialog shows, and leaves it before the file
is read. On Linux the pick has one connection to the session bus while the dialog shows. The thread
ends that connection before the pick is answered. Between two picks the half holds nothing. `zbus`
starts no executor thread; `async-io`'s reactor thread is one per process, which the Linux host
starts too.

## What it cannot do

- The half does not end a read that stalls in the kernel, as in a network folder that went away:
  other picks are answered busy until the system gives that read up.
- On Linux, after a cancel the next pick is answered busy until the portal closed the dialog, or for
  2,000 ms with a portal that does not answer; a cancel before the dialog is there waits up to 2,000
  ms more for it.
- On Linux the half trusts the portal: the program that has the name
  `org.freedesktop.portal.Desktop` on the session bus can name any file that the app can read, its
  own `/proc/self` included.
- The bytes are read once, into the reply's own buffer, and this crate's copies of the path and the
  name are wiped. The portal's message as `zbus` holds it, the path as `std` hands it to Linux, what
  the Windows dialog keeps in the app's process, and the system's page cache are not.
- On Windows the dialog and the app's window share their input: an app that holds its UI thread for
  long holds the dialog too.

## What others see and keep

The half itself sends nothing anywhere, writes no copy of the file and logs nothing.

**Linux.** The portal sees on the session bus that the app asked for a file, and for which types. In
a sandbox the portal itself keeps the app's access to a picked file across sessions; the half does
not use it.

**Windows** keeps these itself, and the half cannot turn them off:

- **The picked file's path,** in the user's registry, in the list of files chosen in file dialogs
  (`HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\OpenSavePidlMRU`). People who
  examine Windows describe this list; Microsoft does not. The half sets `FOS_DONTADDTORECENT`, which
  Microsoft promises to keep the file out of the recent documents. Whether it keeps it out of this
  list too is not known. An app that picks a secret file, such as recovery codes, tells its user.
- **The dialog's state** for the program's next one, such as its last folder.
- **A file from the web.** The user can type a web address as the file's name. Windows then
  downloads the file and stores it before the half sees its path. The half reads that copy and does
  not remove it.

## Tests

`cargo test -p framebind-plugin-file-picker-desktop` runs the rules of a URI, of the type list, of a
Windows path, of the filter and of each ending of the Windows dialog (over a fake one) on every
host, and on Linux the read of real files in a temporary folder and the half against no bus and one
that never answers. The tests that serve a portal need `dbus-daemon`, `setpriv` (util-linux) and
`python3`, and are ignored by default:

```sh
cargo test -p framebind-plugin-file-picker-desktop --lib -- --include-ignored
```

The tests that call Windows are ignored by default too. The first line shows nothing. The second
prints how long the look through the registry takes, which a pick with a type does before its dialog
comes. The third shows the real dialog twice, for a person who chooses a `.txt` file in one and
closes the other:

```sh
cargo test -p framebind-plugin-file-picker-desktop --lib -- --include-ignored --skip by_hand
cargo test --release -p framebind-plugin-file-picker-desktop --test filter_time -- --ignored --nocapture
cargo test -p framebind-plugin-file-picker-desktop --lib -- --ignored by_hand --test-threads=1
```

No test shows a real dialog on Linux.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there. The unit tests on Linux include
`crates/framebind-portal/tests/fixture/mod.rs`, the private bus they share with the other halves,
which is not in the package either.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
