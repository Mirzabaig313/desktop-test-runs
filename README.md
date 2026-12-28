# Framebind

**A cross-platform UI framework in memory-safe Rust, built on security, efficiency and native feel.**

You write the screens once, and Framebind draws them itself on the GPU, on Android, iPhone, Mac, Linux and Windows.

- **Security.** Made for apps that hold secrets, and on by default. All memory the app frees is overwritten with zeros. A password that is shown hides itself again when you leave the field. When the app goes to the background, what it drew is wiped as well: the text layouts, the glyph atlases with their letter shapes, and the drawing buffers and pictures on the GPU. The memory of a password is locked in RAM, so that it is not swapped to disk. A copied password leaves the clipboard after 60 seconds, and Android blocks screenshots. Each system allows a different part of this: [what holds where, and what no framework can protect](docs/security.md#what-each-system-has).
- **Memory safety.** No `unsafe` code in the core, the text engine, layout and widgets.
- **Efficiency.** Level with native apps or ahead in processor time, RAM and power, wherever we measured it. A scrolled list takes less than half the processor time of the same list in a native app ([numbers](benchmarks/README.md)). An app at rest draws nothing.
- **Native feel.** It follows the system's dark mode and reduced motion, and uses its keyboard, clipboard and screen reader (not yet on Linux).

![The home screen of the Framebind gallery on an Android phone, in the Soft look and in the Glass look, each in the light and the dark theme](docs/images/gallery.png)

The gallery, our sample app, in the two looks that come with Framebind, each light and dark.

Framebind draws with Metal on Apple systems, Direct3D 11 on Windows and Vulkan on Android and Linux. Version 0.1.0 is the first public one: before 1.0 a minor version may change the API ([changelog](CHANGELOG.md)).

## What an app looks like

A counter: the app's name, a number and a button.

```rust
use framebind_core::{Align, Justify, LiveRegion, View, signal};
use framebind_widgets::{ColorRole, SPACE, TypeRole, button, column, text};

pub fn app() -> impl View {
    let count = signal(0_u32);
    column((
        text("Counter").style(TypeRole::Display),
        text(move || count.get().to_string())
            .style(TypeRole::Number)
            .name("Count") // what a screen reader calls the number
            .live(LiveRegion::Polite), // and it reads each new value
        button("Add one").on_tap(move || count.update(|n| *n = n.saturating_add(1))),
    ))
    .align(Align::Center)
    .justify(Justify::Center)
    .gap(SPACE.l)
    .safe_area()
    .background(ColorRole::Background)
}
```

`app` runs once. When `count` changes, only the text that reads it is updated.

## Your first app

Install these first:

| For | You need |
| --- | --- |
| Every app | [Rust](https://rustup.rs) and a linker: `xcode-select --install` on a Mac, `sudo apt install gcc` on Linux, [Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) with "Desktop development with C++" on Windows |
| Android | JDK 17 or later, the Android SDK with accepted licences, and a phone with Android 11 or later or an `x86_64` emulator |
| iPhone and Mac | a Mac with Apple silicon and Xcode 26 or later |
| Linux | a Wayland desktop and a Vulkan driver |
| Windows | Windows 10 version 1809 or later |

Then make an app:

```sh
rustup toolchain install 1.101.0
cargo +1.101.0 install framebind-cli --version 0.1.0 --locked
framebind create notes
cd notes
framebind doctor --fix
```

`create` writes the counter above as an app for all five systems. `doctor --fix` checks your machine, asks once and installs what it can; it installs no linker, driver or system package.

| Command | What it runs |
| --- | --- |
| `framebind run` | The app on the connected Android phone |
| `framebind run mac` | The app on this Mac |
| `framebind run ios-sim` | The app in the iOS Simulator you have open |
| `framebind run linux`, `framebind run windows` | The app on this computer |
| `cargo test -p notes` | The app's tests, with no phone |

A real iPhone needs a [signing identity and a profile](docs/guides/apple-signing-and-distribution.md). `framebind build linux release` and `build windows release` make an archive to give away, each on its own system; the programs are not signed and there is no installer ([more](docs/guides/building-an-app.md#19-an-app-for-linux-and-windows)).

## What works where

Framebind runs on all five systems. Touch or mouse, text input, clipboard, pictures and dark mode work on each.

| System | From | Good to know |
| --- | --- | --- |
| Android | 11 | Screen reader and hardware keyboard |
| iPhone | iOS 16 | VoiceOver and sharing |
| Mac | macOS 14, Apple silicon | A native window and menu bar, VoiceOver |
| Windows | 10, version 1809 | Pen, touchpad and screen readers |
| Linux | Wayland | Follows the desktop's settings. **No screen reader and no X11 yet** |

Plugins for every system: HTTPS, connectivity, file picker, notifications and a secure store for small secrets.

The full list: [what works where](docs/platforms.md).

## Before you choose it

- **The numbers above** come from Android phones, against Jetpack Compose. A list took [3.96 ms of processor time a frame against 9.22 ms](benchmarks/results/android/2026-12-26-poco-lists.md). The gallery was built with the forge compiler; your app is built with LLVM.
- **It starts later** than the Compose app ([293 ms against 213 ms](benchmarks/results/android/2026-12-08-poco-session.md)), **and is larger** ([10.34 MB against 5.40 MB](benchmarks/results/android/2026-12-26-app-size.md)).
- **Not there yet:** right-to-left text, centred or justified paragraphs, your own fonts, tools for translation, web views, maps and other native views, a camera plugin, hot reload. [What's planned](docs/planned.md).
- **Not planned:** a web version.
- **Android and Linux** need Vulkan.
- **No app** built with it is in a store yet.

## Where to go on

- **Read an app:** [Notes](examples/notes/README.md), a small one for all five systems, with a password in the system's secure store
- **Build an app:** [the guide](docs/guides/building-an-app.md), then [testing](docs/guides/testing.md)
- **Missing a widget or a plugin?** [Build it in your own app](docs/guides/extending.md), or [write a plugin](docs/guides/writing-a-plugin.md)
- **Judge the framework:** [security](docs/security.md), [architecture](docs/architecture.md), [benchmarks](benchmarks/README.md)
- **Work on Framebind:** [contributing](CONTRIBUTING.md), [setup and checks](docs/guides/working-on-the-framework.md), and [`AGENTS.md`](AGENTS.md) for coding agents
- **Everything else:** [all documents](docs/README.md), [published packages](PACKAGES.md), [code of conduct](CODE_OF_CONDUCT.md), [reporting a security problem](SECURITY.md)

## Licence

Framebind is licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. The bundled Lucide icons are under the ISC licence, some of them under MIT ([their licence](crates/framebind-widgets/assets/lucide/LICENSE)). The Android accessibility adapter in `vendor/accesskit_android` is a fork of AccessKit's, under `(MIT OR Apache-2.0) AND BSD-3-Clause`.
