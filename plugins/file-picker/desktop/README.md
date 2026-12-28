# framebind-plugin-file-picker-desktop

The file picker plugin's platform half for desktop systems, over the system's own file dialog: the
desktop portal's `org.freedesktop.portal.FileChooser` on Linux and the common item dialog
(`IFileOpenDialog`) on Windows. It answers the Rust half `framebind-plugin-file-picker`.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-file-picker` and on this crate, and its `app!` line
registers one `FilePickerHalf`:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_file_picker_desktop::FilePickerHalf;
    AppConfig::new(root).platform_half(FilePickerHalf::new())
});
```

The half needs no permission and no prompt. On other systems the crate builds, and its half answers
every call as with no half (`PluginError::Missing`).

## What it does on Linux

- **Shows the portal's dialog,** which runs in the portal's process. It is not attached to the app's
  window, which stays usable while it shows. Its title is `Open File`, in English.
- **Offers the types asked for** as one filter, named by the types themselves (`application/pdf,
  image/*`). With `*/*`, or no type, there is no filter. The user can still pick another file, so
  look at the type in the reply.
- **Reads one file in place.** A file over 32 MiB is refused, by its size before it is read and by
  its bytes while it is. The check is made on the open file: a folder, a pipe, a socket or a device
  is refused at once, whatever took the file's place since the pick. A link leads to its file.
- **Names the file** by its own name, with U+FFFD for what is not UTF-8.
- **Finds the type** by the name, in the system's list `/usr/share/mime/globs2` (the first 1 MiB). A
  name that is not in it, that several types claim (`.ogg`), or that only a pattern such as
  `readme*` covers, is `application/octet-stream`.
- **Closes the dialog on a cancel** and on the host's close.

One pick runs at a time. Another is answered code 4 (busy).

## What it does on Windows

- **Shows the common item dialog** in the app's process, over the app's window. **The app's window
  takes no input until the dialog closes.** With no window of the app's the dialog stands alone. Its
  title is Windows' own.
- **Offers the types asked for** as one filter of the extensions that the registry has for them,
  named by the types themselves. With `*/*`, no type, or a type the registry has no extension for,
  it offers every file. The user can still type another name, so look at the type in the reply.
- **Reads one file in place.** The opened file's handle says whether it is a regular file and how
  large it is. One over 32 MiB is refused before it is read. A path that is not on a drive or a
  network share (a pipe, a device) is not opened.
- **Names the file** by its own name, with U+FFFD for an unpaired surrogate. A file with a long path
  or a name such as `NUL` opens too.
- **Finds the type** by the extension's `Content Type` in the registry, else
  `application/octet-stream`.
- **Leaves the dialog open on a cancel,** until the user closes it or the program ends. Other picks
  are answered busy meanwhile. What the user picks in it is not opened.

The dialog loads the shell extensions the user installed into the app's process, as in every program
that shows it. Their code can read what the app has in memory.

## When there is no file

| Answer | When |
| --- | --- |
| `PluginError::Missing` | Linux: there is no session bus on a Unix socket, no portal, one that cannot be started, or a portal with no file dialog. Windows: it has no such dialog |
| code 2 (unreadable) | Linux: the portal refuses, leaves the bus, gives no answer to a step in time (25 s to show the dialog, 2,000 ms for each other step), or answers with anything but one local file. Windows: a call of the dialog fails, other code put the pick's thread in another COM apartment, or the path names no file on a drive or a share. Both: the file is not a regular one, or cannot be opened or read |
| closed | The user closed the dialog. Linux: also when the portal says that the dialog ended in another way, which GTK's portal says for the window's close button |

The user has no deadline.

## What it cannot do

- A cancel cannot end a read that stalls in the kernel, as in a network folder that went away. Other
  picks are answered busy until the system gives up.
- On Linux, after a cancel the next pick is answered busy until the portal closed the dialog, or for
  2,000 ms with a portal that does not answer. A cancel before the dialog is there waits up to
  2,000 ms more for it.
- On Linux the half trusts the portal: the program that owns the name
  `org.freedesktop.portal.Desktop` on the session bus can name any file that the app can read, its
  own `/proc/self` included.
- This crate's copies of the path and the name are wiped, and the bytes are read once, into the
  reply's own buffer. The portal's message as `zbus` holds it, the path as `std` hands it to Linux,
  what the Windows dialog keeps in the app's process, and the system's page cache are not wiped.
- On Windows the dialog and the app's window share their input: an app that blocks its UI thread for
  long blocks the dialog too.

## What others see and keep

The half itself sends nothing anywhere, writes no copy of the file and logs nothing.

**Linux.** The portal sees on the session bus that the app asked for a file, and for which types. In
a sandbox the portal itself keeps the app's access to a picked file across sessions. The half does
not use it.

**Windows** keeps these itself, and the half cannot turn them off:

- **The picked file's path,** in the user's registry, in the list of files chosen in file dialogs
  (`HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\OpenSavePidlMRU`), which
  Microsoft does not document. The half sets `FOS_DONTADDTORECENT`, which keeps the file out of the
  recent documents. Whether it keeps it out of this list too is not known. An app that picks a
  secret file, such as recovery codes, should tell its user.
- **The dialog's state** for the program's next one, such as its last folder.
- **A file from the web.** The user can type a web address as the file's name. Windows then
  downloads the file and stores it before the half sees its path. The half reads that copy and does
  not remove it.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
