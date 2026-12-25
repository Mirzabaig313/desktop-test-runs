//! The versions the tool pins, and the text `framebind --version` prints.
//!
//! Each pin also lives in a file of the framework, named in its doc; `tests/pins.rs` reads
//! each of those files and fails naming the one that differs.

/// The Rust toolchain: `channel` in `rust-toolchain.toml`.
pub(crate) const RUST_VERSION: &str = "1.100.1";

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
