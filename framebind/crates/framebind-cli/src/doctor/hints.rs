//! The fix line printed under each `fail` row, one function per row, for the [`Os`] the tool
//! runs on. A line names files, keys, tools and versions; it never holds a path the tool found
//! or a value it read. An `sdkmanager` line takes no `--sdk_root`: the `sdkmanager` in the
//! SDK's `cmdline-tools/latest/bin` installs into its own SDK.

use crate::pins::{CARGO_NDK_VERSION, FRAMEWORK_VERSION, RUST_VERSION};
use crate::system::Os;

/// Rust's installer is missing.
pub(super) fn rustup(os: Os) -> String {
    match os {
        Os::Windows => {
            "Install Rust with rustup-init.exe from https://rustup.rs, then open a new terminal"
        }
        Os::MacOs | Os::Linux => "Install Rust from https://rustup.rs, then open a new terminal",
    }
    .to_owned()
}

/// The Rust toolchain `channel` is not installed.
pub(super) fn toolchain(channel: &str) -> String {
    format!("rustup toolchain install {channel}")
}

/// The app's `rust-toolchain.toml` names no channel the tool reads as a Rust version.
pub(super) fn toolchain_file() -> String {
    format!("Set channel = \"{RUST_VERSION}\" in the app's rust-toolchain.toml")
}

/// The toolchain the app's `rust-toolchain.toml` names is not installed; its name is not
/// printed.
pub(super) fn app_toolchain() -> String {
    format!(
        "Install the toolchain the app's rust-toolchain.toml names, or set channel = \
         \"{RUST_VERSION}\" in it"
    )
}

/// The Android `targets` of the toolchain the app's `rust-toolchain.toml` names are missing.
pub(super) fn app_targets(targets: &[&str]) -> String {
    format!(
        "rustup target add --toolchain <that toolchain> {}, with the toolchain the app's \
         rust-toolchain.toml names",
        targets.join(" ")
    )
}

/// The Android `targets` of toolchain `channel` are missing.
pub(super) fn targets(channel: &str, targets: &[&str]) -> String {
    format!(
        "rustup target add --toolchain {channel} {}",
        targets.join(" ")
    )
}

/// `cargo` is not where the Gradle plugin looks.
pub(super) fn cargo(os: Os) -> String {
    match os {
        Os::Windows => {
            "cargo.exe is not in PATH or %USERPROFILE%\\.cargo\\bin: open a new terminal after \
             installing Rust"
        }
        Os::MacOs | Os::Linux => {
            "cargo is not in PATH or ~/.cargo/bin: open a new terminal after installing Rust"
        }
    }
    .to_owned()
}

/// cargo-ndk is missing beside cargo or of another version.
pub(super) fn cargo_ndk() -> String {
    format!("cargo install cargo-ndk --version {CARGO_NDK_VERSION} --locked")
}

/// No JDK 17 or later.
pub(super) fn jdk(os: Os) -> String {
    match os {
        Os::MacOs => {
            "brew install openjdk@17, then export JAVA_HOME=\"$(brew --prefix \
             openjdk@17)/libexec/openjdk.jdk/Contents/Home\"; or set JAVA_HOME to Android \
             Studio's bundled JBR folder"
        }
        Os::Linux => {
            "Install your distribution's OpenJDK 17 package (openjdk-17-jdk on Debian and \
             Ubuntu), or set JAVA_HOME to Android Studio's bundled JBR folder"
        }
        Os::Windows => {
            "Set JAVA_HOME to Android Studio's bundled JBR folder or another JDK 17: setx \
             JAVA_HOME \"<JDK folder>\", then open a new terminal"
        }
    }
    .to_owned()
}

/// No SDK folder from `ANDROID_HOME`: the default folder of Android Studio on `os`, and the
/// line that sets the variable.
pub(super) fn sdk(os: Os) -> String {
    match os {
        Os::MacOs => {
            "Install the SDK with Android Studio, then export \
             ANDROID_HOME=\"$HOME/Library/Android/sdk\" (its default folder)"
        }
        Os::Linux => {
            "Install the SDK with Android Studio, then export \
             ANDROID_HOME=\"$HOME/Android/Sdk\" (its default folder)"
        }
        Os::Windows => {
            "Install the SDK with Android Studio, then setx ANDROID_HOME \
             \"C:\\Users\\<you>\\AppData\\Local\\Android\\Sdk\" (its default folder) and open a new \
             terminal"
        }
    }
    .to_owned()
}

/// `sdk.dir` in the app's `local.properties` is the fault.
pub(super) const fn sdk_dir() -> &'static str {
    "Set sdk.dir in the local.properties of the folder app.android.project names to the SDK's \
     absolute folder, or remove the line to use ANDROID_HOME"
}

/// The SDK's command-line tools are missing and a fix line needs `sdkmanager`.
pub(super) fn command_line_tools() -> String {
    "Install the Android SDK Command-line Tools (Android Studio's SDK Manager, or the \
     command-line tools zip)"
        .to_owned()
}

/// The SDK `packages` (`sdkmanager`'s names, such as `ndk;30.0.16248370`) are missing or of
/// another revision.
pub(super) fn packages(packages: &[&str]) -> String {
    let quoted: Vec<String> = packages.iter().map(|name| format!("\"{name}\"")).collect();
    format!("sdkmanager {}", quoted.join(" "))
}

/// The SDK licences are not accepted; the developer reads and accepts them.
pub(super) fn licences() -> String {
    "sdkmanager --licenses".to_owned()
}

/// A device waits for the developer to allow USB debugging.
pub(super) fn device_unauthorized() -> String {
    "Allow USB debugging on the device".to_owned()
}

/// A device's ABI or API level is one the template does not run on.
pub(super) fn device() -> String {
    "Connect a phone with USB debugging on, or start an x86_64 emulator image of API 30 or \
     later"
        .to_owned()
}

/// `cargo pkgid` failed: no lock, crates not fetched, or no `framebind-android` dependency.
pub(super) fn cargo_fetch() -> String {
    "cargo fetch, run in the folder app.rust.workspace names; framebind-android must be a \
     dependency there"
        .to_owned()
}

/// The app is of Framebind `version`, another than this tool's.
pub(super) fn tool_version(version: &str) -> String {
    format!("cargo install framebind-cli --version {version} --locked")
}

/// The app's crate and plugin line name different versions.
pub(super) fn one_version() -> String {
    format!(
        "Give framebind-android and the plugin line in the build.gradle.kts of \
         app.android.project one version: {FRAMEWORK_VERSION}, this tool's"
    )
}

/// The Gradle root has no plugin line the tool reads.
pub(super) fn plugin_line() -> String {
    format!(
        "Add id(\"dev.framebind.app\") version \"{FRAMEWORK_VERSION}\" to the plugins block of \
         the build.gradle.kts in the folder app.android.project names"
    )
}

/// The manifest's four keys cannot be read; the row names the line or the key.
pub(super) fn manifest() -> String {
    "Edit framebind-app.properties as the line above says".to_owned()
}

/// `gradlew` is there without the executable bit (macOS and Linux).
pub(super) fn wrapper_mode() -> String {
    "chmod +x gradlew, run in the folder app.android.project names".to_owned()
}

/// The Gradle wrapper is missing.
pub(super) fn wrapper_missing(os: Os) -> String {
    match os {
        Os::Windows => {
            "Copy gradlew.bat and gradle\\wrapper\\ from an app made with framebind create \
             into the folder app.android.project names"
        }
        Os::MacOs | Os::Linux => {
            "Copy gradlew and gradle/wrapper/ from an app made with framebind create into the \
             folder app.android.project names"
        }
    }
    .to_owned()
}
