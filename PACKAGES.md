# Packages

The parts of Framebind 0.1.0 that are made to be published, all with that one version number.
This list is made from the manifests. A crate, plugin or example that is not here is not published.

## Crates (crates.io)

| Name | What it is | Folder |
| --- | --- | --- |
| `framebind-accesskit-android` | A fork of AccessKit's Android adapter (accesskit_android 0.10.0) with the fixes Framebind needs: list positions, hints, values, errors, states and data-sensitive nodes for TalkBack. | [`vendor/accesskit_android`](vendor/accesskit_android/) |
| `framebind-android` | The Android host of Framebind: the JNI entry points and the UI-thread host that run a Framebind app in an Android activity. | [`crates/framebind-android`](crates/framebind-android/) |
| `framebind-apple` | The Apple host of Framebind: the C functions the Swift shell calls to run a Framebind app on the iPhone and the Mac. | [`crates/framebind-apple`](crates/framebind-apple/) |
| `framebind-cli` | The framebind tool: creates, checks, builds and runs a Framebind app by running the developer's own tools. | [`crates/framebind-cli`](crates/framebind-cli/) |
| `framebind-core` | The core of Framebind: a fine-grained reactive runtime and the element tree with layout, paint, hit testing, input and accessibility. | [`crates/framebind-core`](crates/framebind-core/) |
| `framebind-desktop` | The desktop facade of Framebind: a one-line app! macro makes an app for Windows and Linux, over the two host crates. | [`crates/framebind-desktop`](crates/framebind-desktop/) |
| `framebind-host` | The host code every Framebind platform shares: the app's config, the UI-thread host, the render thread, the plugin queue and the memory and font helpers the platform hosts use. | [`crates/framebind-host`](crates/framebind-host/) |
| `framebind-image-decoder` | The picture decoder of Framebind's Linux and Windows hosts, in Rust. | [`crates/framebind-image-decoder`](crates/framebind-image-decoder/) |
| `framebind-layout` | A flexbox-subset layout engine for Framebind: flex layout in logical pixels, following the CSS Flexible Box Layout length-resolution order. | [`crates/framebind-layout`](crates/framebind-layout/) |
| `framebind-linux` | The Linux host of Framebind: runs a Framebind app in a Wayland window. | [`crates/framebind-linux`](crates/framebind-linux/) |
| `framebind-look-glass` | The Glass look for Framebind: the colours, type scale and control sizes of Apple's design language, as a theme an app installs. | [`crates/framebind-look-glass`](crates/framebind-look-glass/) |
| `framebind-motion` | Motion helpers for Framebind: animated show and hide, cross-fade and animated size, built on the core's animation. | [`crates/framebind-motion`](crates/framebind-motion/) |
| `framebind-notice-center` | The one place that talks to an Apple app's notification center and owns its delegate, for the platform halves of Framebind's plugins. | [`crates/framebind-notice-center`](crates/framebind-notice-center/) |
| `framebind-plugin-connectivity` | Network state for Framebind apps: whether the device is online, whether the network is metered, and its kind. | [`plugins/connectivity/rust`](plugins/connectivity/rust/) |
| `framebind-plugin-connectivity-apple` | The connectivity plugin's platform half for Apple systems, for Framebind apps. | [`plugins/connectivity/apple`](plugins/connectivity/apple/) |
| `framebind-plugin-connectivity-desktop` | The connectivity plugin's platform half for desktop systems, for Framebind apps. | [`plugins/connectivity/desktop`](plugins/connectivity/desktop/) |
| `framebind-plugin-file-picker` | A file picker for Framebind apps: the user chooses one file and the app gets its bytes, name and type. | [`plugins/file-picker/rust`](plugins/file-picker/rust/) |
| `framebind-plugin-file-picker-apple` | The file picker plugin's platform half for Apple systems, for Framebind apps. | [`plugins/file-picker/apple`](plugins/file-picker/apple/) |
| `framebind-plugin-file-picker-desktop` | The file picker plugin's platform half for desktop systems, for Framebind apps. | [`plugins/file-picker/desktop`](plugins/file-picker/desktop/) |
| `framebind-plugin-https` | A hardened HTTPS client plugin for Framebind apps: HTTPS only, allowed hosts, no redirects, a deadline, a body cap and cancellation. | [`plugins/https/rust`](plugins/https/rust/) |
| `framebind-plugin-https-apple` | The HTTPS plugin's platform half for Apple systems, in Rust over NSURLSession, for Framebind apps. | [`plugins/https/apple`](plugins/https/apple/) |
| `framebind-plugin-https-desktop` | The HTTPS plugin's platform half for Linux and Windows, over the system's libcurl and WinHTTP, for Framebind apps. | [`plugins/https/desktop`](plugins/https/desktop/) |
| `framebind-plugin-notifications` | Local notifications for Framebind apps: post, replace, schedule and remove them, and learn which one the user tapped. For Android, iPhone, Mac, Linux and Windows. | [`plugins/notifications/rust`](plugins/notifications/rust/) |
| `framebind-plugin-notifications-apple` | The notifications plugin's platform half for Apple systems, for Framebind apps. | [`plugins/notifications/apple`](plugins/notifications/apple/) |
| `framebind-plugin-notifications-desktop` | The notifications plugin's platform half for Linux, over the desktop portal, and Windows, as toasts, for Framebind apps. | [`plugins/notifications/desktop`](plugins/notifications/desktop/) |
| `framebind-plugin-secure-store` | Keeps a Framebind app's small secrets in the platform's secure store, at a strength the app names. | [`plugins/secure-store/rust`](plugins/secure-store/rust/) |
| `framebind-plugin-secure-store-apple` | The secure store plugin's platform half for Apple systems, over the data protection keychain, for Framebind apps. | [`plugins/secure-store/apple`](plugins/secure-store/apple/) |
| `framebind-plugin-secure-store-desktop` | The secure store plugin's platform half for desktop systems, over the user's keyring on Linux and DPAPI on Windows, for Framebind apps. | [`plugins/secure-store/desktop`](plugins/secure-store/desktop/) |
| `framebind-portal` | The session-bus connection to the Linux desktop portal that Framebind's plugin halves and its Linux host share. | [`crates/framebind-portal`](crates/framebind-portal/) |
| `framebind-render` | The renderer of Framebind: the scene display list, the GPU instance types, the Vulkan backend, on Apple targets the Metal backend and on Windows the Direct3D 11 backend. | [`crates/framebind-render`](crates/framebind-render/) |
| `framebind-settings` | Small app settings for Framebind in one plain file, saved in the background. Never for secrets. | [`crates/framebind-settings`](crates/framebind-settings/) |
| `framebind-test` | The test harness for Framebind apps, widgets and plugins: a test app with a fake clock and a fixture font, read through the accessibility tree. | [`crates/framebind-test`](crates/framebind-test/) |
| `framebind-text` | Text for Framebind: font loading, shaping, line breaking, rasterising and the glyph atlas. | [`crates/framebind-text`](crates/framebind-text/) |
| `framebind-widgets` | The theme tokens and basic widgets of Framebind: text, buttons, fields, scroll view, virtual list, dialogs and the bundled icons. | [`crates/framebind-widgets`](crates/framebind-widgets/) |
| `framebind-windows` | The Windows host of Framebind: runs a Framebind app in a Win32 window. | [`crates/framebind-windows`](crates/framebind-windows/) |

## Gradle plugin (Gradle Plugin Portal)

| Name | What it is | Folder |
| --- | --- | --- |
| `dev.framebind.app` | Builds a Framebind app's Rust library for Android with cargo-ndk, packages it into the app, and checks the app's manifest, permissions, plugins and native library before the APK is built. | [`android/build-logic`](android/build-logic/) |

## Android libraries (Maven Central)

| Name | What it is | Folder |
| --- | --- | --- |
| `dev.framebind:host` | The Android host of Framebind, a Rust UI framework drawn on the GPU: the activity, the JNI bridge, the content view, the keyboard connection and the plugin bridge an app's Rust library runs in. | [`android/host`](android/host/) |
| `dev.framebind:plugin-connectivity` | The connectivity plugin of Framebind, a Rust UI framework drawn on the GPU: the Android half that reports whether the device is online, whether the network is metered and its kind, for the crate framebind-plugin-connectivity. | [`plugins/connectivity/android`](plugins/connectivity/android/) |
| `dev.framebind:plugin-file-picker` | The file picker plugin of Framebind, a Rust UI framework drawn on the GPU: the Android half that shows the system's document picker and reads the one file the user picks, for the crate framebind-plugin-file-picker. | [`plugins/file-picker/android`](plugins/file-picker/android/) |
| `dev.framebind:plugin-https` | The HTTPS plugin of Framebind, a Rust UI framework drawn on the GPU: the Android half that sends an app's HTTPS requests to its allowed hosts over the platform's TLS stack, for the crate framebind-plugin-https. | [`plugins/https/android`](plugins/https/android/) |
| `dev.framebind:plugin-notifications` | The notifications plugin of Framebind, a Rust UI framework drawn on the GPU: the Android half that posts, schedules and removes an app's notifications and tells which one was tapped, for the crate framebind-plugin-notifications. | [`plugins/notifications/android`](plugins/notifications/android/) |
| `dev.framebind:plugin-secure-store` | The secure store plugin of Framebind, a Rust UI framework drawn on the GPU: the Android half that keeps an app's small secrets in files encrypted under a key of the Android Keystore, for the crate framebind-plugin-secure-store. | [`plugins/secure-store/android`](plugins/secure-store/android/) |
