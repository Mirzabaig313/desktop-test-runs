# Framebind

Framebind is a UI framework in Rust for apps on Android, iPhone, Mac, Linux and Windows: you write the screens once, and it draws them itself on the GPU.

![The home screen of the Framebind gallery on an Android phone, in the Soft look and in the Glass look, each in the light and the dark theme](docs/images/gallery.png)

The gallery app on an Android phone: one app in the two looks that come with Framebind, each light and dark.

It draws with Metal on Apple systems, with Direct3D 11 on Windows, where Vulkan stands in for it, and with Vulkan on Android and Linux. A thin host connects it to each system: Kotlin on Android, Swift on Apple systems, Rust on Linux and Windows. This is its first public version, 0.1.0. Before 1.0 a minor version may change the API ([`CHANGELOG.md`](CHANGELOG.md)).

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

`app` runs once. `count` is a signal: when it changes, only the text that reads it is updated. Nothing else is rebuilt, and an app in which nothing moves draws no frames.

## Your first app

What you install yourself:

| For | You need |
| --- | --- |
| Every app | A linker, then Rust through [rustup](https://rustup.rs). The linker is in Xcode's command line tools on a Mac (`xcode-select --install`), in a C compiler on Linux (`sudo apt install gcc`), and in Microsoft's C++ build tools on Windows ([Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) with "Desktop development with C++") |
| Android, built on a Mac, Linux or Windows | JDK 17 or later; the Android SDK with its command-line tools and accepted licences; a phone with Android 11 or later and USB debugging on, or an `x86_64` emulator |
| iPhone and Mac | a Mac with Apple silicon and Xcode 26 or later |
| Linux, built on Linux | a Wayland desktop and a Vulkan driver, to run the app |
| Windows, built on Windows | Windows 10 version 1809 or later, to run the app |

Then install the `framebind` tool and make an app. `cargo install` needs the linker, so install that first:

```sh
rustup toolchain install 1.101.0
cargo +1.101.0 install framebind-cli --version 0.1.0 --locked
framebind create notes
cd notes
framebind doctor --fix
```

`create` writes an app with the counter above for Android, the iPhone, the Mac, Linux and Windows; `--platforms linux,windows` writes only those two parts. `doctor` checks your machine and prints the fix for each thing that is missing. With `--fix` it asks once, then installs what it can: Rust targets, `cargo-ndk`, the Android NDK and other SDK packages. It installs no linker, driver or system package.

Run it:

| Command | What it does |
| --- | --- |
| `framebind run` | Builds the app, installs it on the connected Android phone, starts it and follows its log |
| `framebind run mac` | Builds and starts it on this Mac |
| `framebind run ios-sim` | Builds and starts it in the iOS Simulator you have open (tested with stand-ins for Apple's tools only) |
| `framebind run linux` | Builds and starts it on this Linux machine, in a Wayland session |
| `framebind run windows` | Builds and starts it on this Windows machine (run on GitHub's Windows Server only, not yet on a developer's own PC) |
| `cargo test -p notes` | Runs its tests, with no phone |

Running on a real iPhone needs a signing identity and a provisioning profile: [Signing and distributing an Apple app](docs/guides/apple-signing-and-distribution.md).

`framebind build linux release` and `framebind build windows release` make a folder and an archive to give away. Each works on its own system only: a Mac builds neither. The programs are not signed, so Windows warns before it starts one, and there is no installer. How it works, and what was never tried: [Building an app, section 1.9](docs/guides/building-an-app.md#19-an-app-for-linux-and-windows).

## What works where

As of 2026-12-27:

| Platform | What works | What is open |
| --- | --- | --- |
| Android 11 or later | Touch, text input, clipboard, the system's settings, a hardware keyboard, screen reader labels and actions. Measured on a phone against native apps | Accessibility is covered by automated tests; nobody has walked through an app with TalkBack. A mouse wheel does nothing |
| iPhone, iOS 16 or later | Touch, text input, clipboard, VoiceOver, links, sharing | Run on two real iPhones by scripted tests only. VoiceOver was not checked on an iPhone. Not measured. Installing on an iPhone with `framebind run ios` was never tried on a device |
| Mac, macOS 14 or later, Apple silicon | A native AppKit app: window, menu bar, pointer, keyboard, text input, clipboard, VoiceOver | Run on one Mac. Not measured against a native app. Notarisation is untested |
| Linux, Wayland desktops | Window, mouse, touch, keyboard, text input, clipboard, system settings, pictures (PNG, JPEG, WebP, a still GIF) | **No screen reader support.** No HEIF or AVIF pictures. No X11. Nothing keeps the window out of screenshots, and on GNOME a revealed password cannot be copied, because GNOME keeps every clip. Run only with a test display and a software graphics driver, never on a real desktop or a real graphics card. Not measured |
| Windows 10 version 1809 or later | Window, mouse, pen, touch, touchpad, keyboard, text input, clipboard, system settings, screen readers through UI Automation, pictures as on Linux | Screen reader support passes scripted tests; nobody has tried it with Narrator. Text input for input methods, such as those for Chinese and Japanese, is built and passes scripted tests; nobody has typed with a real one. The limits of pictures are Linux's, and the Glass look draws solid surfaces in place of glass. Apps ran on GitHub's Windows Server and its Windows 11 on Arm only, and the `framebind` tool on Windows Server only: never on a PC with Windows 10 or 11, a real graphics card or a real touchpad. Not measured |

There is no web version, and none is planned. Every detail: [`docs/status.md`](docs/status.md#platforms).

## What it is good for, and what not yet

**Good for:**

- **Apps that show secrets.** Password fields are masked and their text is wiped from memory. Memory the app frees is zeroed. Android blocks screenshots of the app unless you allow them, and Windows is asked to keep its window out of screen captures. The [security page](docs/security.md) lists each protection and what the framework cannot protect. The iPhone, the Mac and Linux have no way to block screenshots. What holds on which system is in [one table](docs/security.md#what-each-system-has).
- **Apps that should be light on the processor.** On one phone (120 Hz, Android 17, release builds) a scrolled list of the gallery, the sample app, took 3.96 ms of processor time a frame, and a matching list in Jetpack Compose 9.22 ms ([the measurement](benchmarks/results/android/2026-12-26-poco-lists.md)). The gallery was built with the forge compiler; an app you make is built with LLVM, whose speed was not measured here. The gallery is worse in size: its APK was 11.47 MB in that run, and [10.34 MB](benchmarks/results/android/2026-12-26-app-size.md) after a change of the same day, against 5.40 MB.
- **Code you can test without a device.** Tests tap buttons and read the screen as a screen reader does, with `cargo test`.

**Not yet:**

- No right-to-left text or layout, no centred or justified paragraphs, no fonts of your own.
- No tools for translating an app.
- No web views, maps or other native views inside a screen, and no camera plugin.
- No hot reload.
- On Android and Linux no drawing without Vulkan.
- No app built with it is in a store.

What is missing and when it is planned: [`docs/roadmap.md`](docs/roadmap.md). You can build a missing widget or plugin in your own app: [When something is missing](docs/guides/extending.md).

## Where to go on

- **Build an app:** [Building an app](docs/guides/building-an-app.md), then [Testing](docs/guides/testing.md).
- **Reach a feature of the phone or computer:** [Writing a plugin](docs/guides/writing-a-plugin.md). Plugins for HTTPS, connectivity, picking a file, [notifications](docs/guides/building-an-app.md#notifications) and a [secure store for small secrets](docs/guides/building-an-app.md#secrets) exist. The secure store cannot keep other programs of the user out on Linux and Windows, and works on a Mac only in an app signed with a provisioning profile. [How far each one is](docs/framework.md).
- **Judge the framework:** [`docs/framework.md`](docs/framework.md), and [`docs/decisions.md`](docs/decisions.md) for the reasons.
- **Work on Framebind itself:** [Working on the framework](docs/guides/working-on-the-framework.md) for the setup, the gallery, the checks and the measuring. Coding agents start with [`AGENTS.md`](AGENTS.md).
- Guides and reference: [`docs/`](docs/README.md). The published crates and artifacts: [`PACKAGES.md`](PACKAGES.md). How to contribute: [`CONTRIBUTING.md`](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md). How to report a security problem: [`SECURITY.md`](SECURITY.md).

## Licence

Framebind is licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. The bundled Lucide icons are under the ISC licence, some of them under MIT ([their licence](crates/framebind-widgets/assets/lucide/LICENSE)). The Android accessibility adapter in `vendor/accesskit_android` is a fork of AccessKit's, under `(MIT OR Apache-2.0) AND BSD-3-Clause`.
