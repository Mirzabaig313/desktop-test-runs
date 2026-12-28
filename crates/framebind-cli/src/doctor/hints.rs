//! The fix lines of the report, one function per problem. None holds a path or a value the tool
//! read.
//!
//! `sdkmanager` needs no `--sdk_root`: it installs into the SDK it belongs to.

use crate::pins::{
    CARGO_NDK_VERSION, FRAMEWORK_VERSION, LINUX_TARGETS, RUST_VERSION, WINDOWS_TARGETS,
};
use crate::system::Os;
use crate::tools::windows::Processor;

pub(super) fn rustup(os: Os) -> String {
    match os {
        Os::Windows => {
            "Install Rust with rustup-init.exe from https://rustup.rs, then open a new terminal"
        }
        Os::MacOs | Os::Linux => "Install Rust from https://rustup.rs, then open a new terminal",
    }
    .to_owned()
}

/// The toolchain `channel` is not installed.
pub(super) fn toolchain(channel: &str) -> String {
    format!("rustup toolchain install {channel}")
}

/// The app's `rust-toolchain.toml` names no channel the tool can read.
pub(super) fn toolchain_file() -> String {
    format!("Set channel = \"{RUST_VERSION}\" in the app's rust-toolchain.toml")
}

/// The app's toolchain is not installed.
pub(super) fn app_toolchain() -> String {
    format!(
        "Install the toolchain the app's rust-toolchain.toml names, or set channel = \
         \"{RUST_VERSION}\" in it"
    )
}

/// The app's toolchain lacks `targets`.
pub(super) fn app_targets(targets: &[&str]) -> String {
    format!(
        "rustup target add --toolchain <that toolchain> {}, with the toolchain the app's \
         rust-toolchain.toml names",
        targets.join(" ")
    )
}

/// The toolchain `channel` lacks `targets`.
pub(super) fn targets(channel: &str, targets: &[&str]) -> String {
    format!(
        "rustup target add --toolchain {channel} {}",
        targets.join(" ")
    )
}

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

/// cargo-ndk is missing, or has another version.
pub(super) fn cargo_ndk() -> String {
    format!("cargo install cargo-ndk --version {CARGO_NDK_VERSION} --locked")
}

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

/// `ANDROID_HOME` names no SDK.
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

/// `sdk.dir` in the app's `local.properties` is wrong.
pub(super) const fn sdk_dir() -> &'static str {
    "Set sdk.dir in the local.properties of the folder app.android.project names to the SDK's \
     absolute folder, or remove the line to use ANDROID_HOME"
}

/// `sdkmanager` is missing.
pub(super) fn command_line_tools() -> String {
    "Install the Android SDK Command-line Tools (Android Studio's SDK Manager, or the \
     command-line tools zip)"
        .to_owned()
}

/// SDK packages are missing, or have another revision.
pub(super) fn packages(packages: &[&str]) -> String {
    let quoted: Vec<String> = packages.iter().map(|name| format!("\"{name}\"")).collect();
    format!("sdkmanager {}", quoted.join(" "))
}

/// The SDK licences are not accepted.
pub(super) fn licences() -> String {
    "sdkmanager --licenses".to_owned()
}

pub(super) fn device_unauthorized() -> String {
    "Allow USB debugging on the device".to_owned()
}

/// The template does not run on the device.
pub(super) fn device() -> String {
    "Connect a phone with USB debugging on, or start an x86_64 emulator image of API 30 or \
     later"
        .to_owned()
}

/// `cargo pkgid` failed.
pub(super) fn cargo_fetch() -> String {
    "cargo fetch, run in the folder app.rust.workspace names; framebind-android must be a \
     dependency there"
        .to_owned()
}

pub(super) fn tool_version(version: &str) -> String {
    format!("cargo install framebind-cli --version {version} --locked")
}

/// The crate and the plugin line name different versions.
pub(super) fn one_version() -> String {
    format!(
        "Give framebind-android and the plugin line in the build.gradle.kts of \
         app.android.project one version: {FRAMEWORK_VERSION}, this tool's"
    )
}

/// The Gradle root has no plugin line.
pub(super) fn plugin_line() -> String {
    format!(
        "Add id(\"dev.framebind.app\") version \"{FRAMEWORK_VERSION}\" to the plugins block of \
         the build.gradle.kts in the folder app.android.project names"
    )
}

pub(super) fn manifest() -> String {
    "Edit framebind-app.properties as the line above says".to_owned()
}

pub(super) fn apple_settings() -> String {
    "Edit framebind-apple.properties as the line above says".to_owned()
}

pub(super) fn desktop_settings() -> &'static str {
    "Edit framebind-desktop.properties as the line above says"
}

/// The toolchain's own triple is not one a Linux app is built for.
pub(super) fn linux_target() -> String {
    format!(
        "Use a rustup toolchain whose host is {}",
        LINUX_TARGETS.join(" or ")
    )
}

/// There is no `cc` on `PATH`. The package names for Fedora and Arch are not checked.
pub(super) fn c_compiler() -> &'static str {
    "Install a C compiler: sudo apt install gcc, or sudo dnf install gcc, or sudo pacman -S gcc"
}

pub(super) fn wayland_session() -> &'static str {
    "Log in to a Wayland session (GNOME and KDE offer one at the login screen)"
}

/// `packages` are Debian's names.
pub(super) fn linux_packages(packages: &[&str]) -> String {
    format!(
        "sudo apt install {} (the names of Debian and Ubuntu)",
        packages.join(" ")
    )
}

pub(super) fn vulkan_driver() -> &'static str {
    "Install your GPU's Vulkan driver (Mesa: mesa-vulkan-drivers)"
}

pub(super) fn linux_fonts() -> &'static str {
    "Install fonts: sudo apt install fonts-noto-core"
}

/// This Windows is older than the oldest an app runs on.
pub(super) fn windows_version() -> String {
    format!("{FRAMEWORK_VERSION} apps need Windows 10 version 1809 or newer")
}

/// The toolchain is for a processor no Windows app is built for.
pub(super) fn windows_target() -> String {
    format!(
        "Use a rustup toolchain whose host is {}",
        WINDOWS_TARGETS.join(" or ")
    )
}

/// The workload brings the tools for x64. Those for ARM64 are a separate component.
pub(super) fn cpp_build_tools(processor: Processor) -> &'static str {
    match processor {
        Processor::X64 => {
            "Install Visual Studio Build Tools with Desktop development with C++ \
             (https://visualstudio.microsoft.com/downloads/), then open a new terminal"
        }
        Processor::Arm64 => {
            "Install Visual Studio Build Tools with Desktop development with C++ and the MSVC \
             Build Tools for ARM64/ARM64EC (https://visualstudio.microsoft.com/downloads/), then \
             open a new terminal"
        }
    }
}

/// There is no Windows SDK an app can be linked with.
pub(super) fn windows_sdk() -> &'static str {
    "Install Visual Studio Build Tools with Desktop development with C++ and the Windows SDK \
     selected (https://visualstudio.microsoft.com/downloads/), then open a new terminal"
}

/// rustc links with an SDK that lacks the libraries for this processor.
pub(super) fn windows_sdk_libraries() -> &'static str {
    "Add the libraries for this processor to the newest Windows SDK with its installer, or remove \
     that version"
}

pub(super) fn wrapper_mode() -> String {
    "chmod +x gradlew, run in the folder app.android.project names".to_owned()
}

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

pub(super) fn xcode() -> &'static str {
    "Install Xcode from the App Store, then run Xcode once"
}

pub(super) fn developer_dir() -> &'static str {
    "Set DEVELOPER_DIR to the Developer folder inside Xcode (Xcode.app/Contents/Developer), or \
     unset it"
}

/// `xcrun` does not find one of Xcode's tools.
pub(super) fn xcode_components() -> &'static str {
    "Run Xcode once to install its components"
}

/// `missing` holds SDK names of `xcrun --sdk`.
pub(super) fn apple_platforms(missing: &[&str]) -> String {
    let ios = missing
        .iter()
        .any(|sdk| matches!(*sdk, "iphoneos" | "iphonesimulator"));
    let mac = missing.contains(&"macosx");
    match (ios, mac) {
        (true, true) => "Add the iOS and macOS platforms in Xcode's settings",
        (false, true) => "Add the macOS platform in Xcode's settings",
        _ => "Add the iOS platform in Xcode's settings",
    }
    .to_owned()
}

pub(super) fn signing_identity() -> &'static str {
    "Sign in with your Apple ID in Xcode's Accounts settings"
}

pub(super) fn simulator_runtime() -> &'static str {
    "Add an iOS Simulator runtime in Xcode's settings"
}
