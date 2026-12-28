# framebind-windows

The Windows host of Framebind, a Rust GPU UI framework, over `framebind-host`. An app reaches it
through `framebind_desktop::app!`, whose `fn main` calls `run` on Windows.

`run` installs the panic hook and the log sink, starts the app's config, opens the app's Win32
window and runs it until it closes. The window's title is the app's title, else the program's file
name. The host draws with Direct3D 11, else with Vulkan. It reads the system's settings, and its
fonts through DirectWrite, times frames by the compositor's clock, takes text input through the Text
Services Framework, handles the clipboard and serves screen readers through UI Automation. It asks
Windows to keep the window out of captures.

The process gets the app's id, which notifications and the taskbar go by. An app with one gets its
own folders in the user's local app data; Windows finds that place through the program's variable
`USERPROFILE`, so whoever starts the program chooses it. Picture files (PNG, JPEG, WebP, the first
frame of a GIF) are decoded with the feature `pictures`, which `framebind-desktop` turns on.

Not there: HEIF and AVIF pictures, and glass on Direct3D 11, where the Glass look draws solid
surfaces. The host ran on GitHub's Windows Server and its Windows 11 on Arm only, with software
graphics drivers, no real input method and no screen reader.

The crate builds on every target, so its pure parts are tested on any machine; only the OS calls
are `cfg(target_os = "windows")`.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
