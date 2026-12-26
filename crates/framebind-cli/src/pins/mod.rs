//! The versions the tool pins, and the text `framebind --version` prints.
//!
//! Each pin also lives in a file of the framework, named in its doc; `tests/pins.rs` reads
//! each of those files and fails naming the one that differs.

/// The Rust toolchain: `channel` in `rust-toolchain.toml`.
pub(crate) const RUST_VERSION: &str = "1.101.0";

/// The Android targets of the Rust toolchain, each in `targets` of `rust-toolchain.toml`.
pub(crate) const ANDROID_TARGETS: [&str; 2] = ["aarch64-linux-android", "x86_64-linux-android"];

/// The Rust targets `doctor` checks on a Mac for the iPhone, the iOS Simulator and the Mac app.
/// `rust-toolchain.toml` lists the first two; `aarch64-apple-darwin` is the host's own on an
/// Apple silicon Mac and joins that file with the Mac build. `--version` does not print them.
pub(crate) const APPLE_TARGETS: [&str; 3] = [
    "aarch64-apple-ios",
    "aarch64-apple-ios-sim",
    "aarch64-apple-darwin",
];

/// The part of [`APPLE_TARGETS`] an app that builds for the iPhone needs.
pub(crate) const IOS_TARGETS: [&str; 2] = ["aarch64-apple-ios", "aarch64-apple-ios-sim"];

/// The part of [`APPLE_TARGETS`] an app that builds for the Mac needs.
pub(crate) const MAC_TARGETS: [&str; 1] = ["aarch64-apple-darwin"];

/// The Apple targets of an app that builds for the iPhone (`ios`), the Mac (`mac`) or both.
pub(crate) fn apple_targets(ios: bool, mac: bool) -> Vec<&'static str> {
    let mut targets = Vec::new();
    if ios {
        targets.extend(IOS_TARGETS);
    }
    if mac {
        targets.extend(MAC_TARGETS);
    }
    targets
}

/// The Rust targets a Linux app is built for: a desktop app is built on the system and the
/// processor it is for, so the toolchain's own triple is one of these.
pub(crate) const LINUX_TARGETS: [&str; 2] =
    ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];

/// The libraries a Linux app may name in its dynamic section: glibc's C and maths libraries, the GCC
/// unwinder Rust's standard library links, and the dynamic loader of each target. The host loads
/// every other one itself. The list of `scripts/build-desktop.sh` (`allowed_libraries`).
pub(crate) const LINUX_LIBRARIES: [&str; 5] = [
    "libc.so.6",
    "libm.so.6",
    "libgcc_s.so.1",
    "ld-linux-aarch64.so.1",
    "ld-linux-x86-64.so.2",
];

/// The Rust targets a Windows app is built for, one for each processor: a desktop app is built on
/// the processor it is for.
pub(crate) const WINDOWS_TARGETS: [&str; 2] = ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"];

/// The DLLs a Windows app names without a warning, in lowercase, each a part of Windows 10 version 1809.
/// Another one warns, and fails the build when the PC that builds has it not in `System32`. What the host
/// loads as the app runs (`vulkan-1.dll`, `dcomp.dll`) is not here.
///
/// The first fourteen are what the program of a new app imports, debug and release, read from one built
/// for x86_64 with LLVM's linker on 2026-12-26. The next four are those of Framebind's own plugins
/// (HTTPS, connectivity, the file picker, Live Updates), the last two those of Rust's standard library
/// that such an app does not reach (sockets, the home folder); these six come from the sources.
///
/// A change that brings a Direct3D 11 backend adds `d3d11.dll` and `dxgi.dll` here, if the program
/// then imports them.
pub(crate) const WINDOWS_SYSTEM_DLLS: [&str; 20] = [
    "advapi32.dll",
    "api-ms-win-core-synch-l1-2-0.dll",
    "api-ms-win-core-winrt-l1-1-0.dll",
    "bcryptprimitives.dll",
    "combase.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "gdi32.dll",
    "kernel32.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "user32.dll",
    "wtsapi32.dll",
    "crypt32.dll",
    "iphlpapi.dll",
    "shell32.dll",
    "winhttp.dll",
    "userenv.dll",
    "ws2_32.dll",
];

/// The most bytes of a window title, and of a label of any platform: the constant of this name in
/// `framebind-host`, which the desktop hosts check a title with.
pub(crate) const MAX_WINDOW_TITLE_BYTES: usize = 50;

/// The most bytes of an app id: the constant of this name in `framebind-host`.
pub(crate) const MAX_APP_ID_BYTES: usize = 247;

/// The Android NDK: `FramebindAppPlugin.NDK_VERSION` in `android/build-logic`, which the Gradle
/// plugin requires exactly.
pub(crate) const NDK_VERSION: &str = "30.0.16248370";

/// cargo-ndk: the install hint of `Executables.cargoNdk` in `android/build-logic`.
pub(crate) const CARGO_NDK_VERSION: &str = "4.1.2";

/// The SDK build-tools whose `zipalign` checks the APK: the `zipalign=` line of
/// `scripts/build-android.sh`.
pub(crate) const BUILD_TOOLS_VERSION: &str = "36.0.0";

/// The SDK platform apps compile against: `compileSdk` in `android/host/build.gradle.kts`.
pub(crate) const PLATFORM_LEVEL: u32 = 36;

/// The lowest Android API level an app runs on: `minSdk` in `android/host/build.gradle.kts`.
pub(crate) const MIN_SDK: u32 = 30;

/// The JDK major version Gradle and the Android Gradle plugin run on.
pub(crate) const JDK_MAJOR: u32 = 17;

/// The Gradle wrapper's Gradle: `distributionUrl` in
/// `android/gradle/wrapper/gradle-wrapper.properties`.
pub(crate) const GRADLE_VERSION: &str = "9.9.0";

/// The SHA-256 of that Gradle distribution: `distributionSha256Sum` in the same file.
pub(crate) const GRADLE_SHA256: &str =
    "0b00b0ffe07c4d4789c12d4935a44a7057d55774b7540bd4a3f76f336deb177a";

/// The Android Gradle plugin: its dependency line in `android/build-logic/build.gradle.kts`.
pub(crate) const AGP_VERSION: &str = "9.5.1";

/// The Framebind version of this tool, and of the crates, the host and the Gradle plugin it
/// drives: `[workspace.package] version` in `Cargo.toml`, which
/// `android/gradle/publishing.gradle.kts` also reads.
pub(crate) const FRAMEWORK_VERSION: &str = env!("CARGO_PKG_VERSION");

/// What `framebind --version` prints: the tool's version, then one `<label> <value>` line per
/// pin. `tests/pins.rs` reads the lines by their labels.
pub(crate) fn version_text() -> String {
    let targets = ANDROID_TARGETS.join(" ");
    format!(
        "framebind {FRAMEWORK_VERSION}\n\
         rust {RUST_VERSION}\n\
         rust-targets {targets}\n\
         ndk {NDK_VERSION}\n\
         cargo-ndk {CARGO_NDK_VERSION}\n\
         build-tools {BUILD_TOOLS_VERSION}\n\
         platform {PLATFORM_LEVEL}\n\
         min-sdk {MIN_SDK}\n\
         jdk {JDK_MAJOR}\n\
         gradle {GRADLE_VERSION}\n\
         gradle-sha256 {GRADLE_SHA256}\n\
         android-gradle-plugin {AGP_VERSION}\n"
    )
}

#[cfg(test)]
mod tests;
