//! The versions the tool pins, and the text of `framebind --version`.
//!
//! `tests/pins.rs` compares each pin with the framework's file named beside it.

/// `channel` in `rust-toolchain.toml`.
pub(crate) const RUST_VERSION: &str = "1.101.0";

/// In `targets` of `rust-toolchain.toml`.
pub(crate) const ANDROID_TARGETS: [&str; 2] = ["aarch64-linux-android", "x86_64-linux-android"];

/// The iPhone, the iOS Simulator and the Mac.
pub(crate) const APPLE_TARGETS: [&str; 3] = [
    "aarch64-apple-ios",
    "aarch64-apple-ios-sim",
    "aarch64-apple-darwin",
];

pub(crate) const IOS_TARGETS: [&str; 2] = ["aarch64-apple-ios", "aarch64-apple-ios-sim"];

pub(crate) const MAC_TARGETS: [&str; 1] = ["aarch64-apple-darwin"];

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

/// A Linux app is built on the processor it is for, so these are host targets too.
pub(crate) const LINUX_TARGETS: [&str; 2] =
    ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];

/// The libraries a Linux app may link: glibc, the GCC unwinder and the dynamic loaders. The host
/// opens every other library at run time. Same list as `allowed_libraries` in
/// `scripts/build-desktop.sh`.
pub(crate) const LINUX_LIBRARIES: [&str; 5] = [
    "libc.so.6",
    "libm.so.6",
    "libgcc_s.so.1",
    "ld-linux-aarch64.so.1",
    "ld-linux-x86-64.so.2",
];

pub(crate) const WINDOWS_TARGETS: [&str; 2] = ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"];

/// The DLLs a Windows app may import without a warning, in lowercase. All are part of Windows 10
/// version 1809. DLLs the host opens at run time are not listed.
///
/// The first nineteen are the imports of a new app. The next three belong to Framebind's own plugins,
/// the last two to parts of Rust's standard library that a new app does not use.
pub(crate) const WINDOWS_SYSTEM_DLLS: [&str; 24] = [
    "advapi32.dll",
    "api-ms-win-core-synch-l1-2-0.dll",
    "api-ms-win-core-winrt-l1-1-0.dll",
    "bcryptprimitives.dll",
    "combase.dll",
    "d3d11.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxgi.dll",
    "gdi32.dll",
    "imm32.dll",
    "kernel32.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "shell32.dll",
    "uiautomationcore.dll",
    "user32.dll",
    "wtsapi32.dll",
    "crypt32.dll",
    "iphlpapi.dll",
    "winhttp.dll",
    "userenv.dll",
    "ws2_32.dll",
];

/// `MAX_WINDOW_TITLE_BYTES` of `framebind-host`. Labels of every platform have the same limit.
pub(crate) const MAX_WINDOW_TITLE_BYTES: usize = 50;

/// `MAX_APP_ID_BYTES` of `framebind-host`.
pub(crate) const MAX_APP_ID_BYTES: usize = 247;

/// `MAX_ASSET_PATH_BYTES` of `framebind-core`.
pub(crate) const MAX_ASSET_PATH_BYTES: usize = 1_024;

/// `FramebindAppPlugin.NDK_VERSION` in `android/build-logic`. The Gradle plugin takes no other
/// version.
pub(crate) const NDK_VERSION: &str = "30.0.16248370";

/// The version in the install hint of `Executables.cargoNdk` in `android/build-logic`.
pub(crate) const CARGO_NDK_VERSION: &str = "4.1.2";

/// The build-tools whose `zipalign` checks the APK: the `zipalign=` line of
/// `scripts/build-android.sh`.
pub(crate) const BUILD_TOOLS_VERSION: &str = "36.0.0";

/// `compileSdk` in `android/host/build.gradle.kts`.
pub(crate) const PLATFORM_LEVEL: u32 = 36;

/// `minSdk` in `android/host/build.gradle.kts`.
pub(crate) const MIN_SDK: u32 = 30;

/// The JDK Gradle and the Android Gradle plugin run on.
pub(crate) const JDK_MAJOR: u32 = 17;

/// `distributionUrl` in `android/gradle/wrapper/gradle-wrapper.properties`.
pub(crate) const GRADLE_VERSION: &str = "9.9.0";

/// `distributionSha256Sum` in the same file.
pub(crate) const GRADLE_SHA256: &str =
    "0b00b0ffe07c4d4789c12d4935a44a7057d55774b7540bd4a3f76f336deb177a";

/// The Android Gradle plugin, a dependency of `android/build-logic/build.gradle.kts`.
pub(crate) const AGP_VERSION: &str = "9.5.1";

/// `[workspace.package] version`. The tool, the crates, the host and the Gradle plugin share it.
pub(crate) const FRAMEWORK_VERSION: &str = env!("CARGO_PKG_VERSION");

/// `framebind --version`: one `<label> <value>` line per pin after the tool's own.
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
