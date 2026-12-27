//! The table of the template's files: where each is written, which platforms need it, and the
//! file inside `templates/` that holds it. Every file under `templates/` is in the table
//! (`tests/apple.rs` reads the folder), so a file added to the folder and not listed fails there.

use crate::project::platforms::Platforms;

/// The platforms that write a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Needs {
    /// Every app.
    Always,
    /// An app that builds for Android.
    Android,
    /// An app that builds for the iPhone or the Mac: the Apple crate and what both share.
    Apple,
    /// An app that builds for the iPhone.
    Ios,
    /// An app that builds for the Mac.
    Mac,
    /// An app that builds for Linux or Windows: the desktop crate and its settings.
    Desktop,
    /// An app that builds for Linux.
    Linux,
    /// An app that builds for Windows.
    Windows,
}

impl Needs {
    /// Whether an app with `platforms` gets the file.
    pub(super) const fn applies(self, platforms: Platforms) -> bool {
        match self {
            Self::Always => true,
            Self::Android => platforms.android,
            Self::Apple => platforms.apple(),
            Self::Ios => platforms.ios,
            Self::Mac => platforms.mac,
            Self::Desktop => platforms.desktop(),
            Self::Linux => platforms.linux,
            Self::Windows => platforms.windows,
        }
    }
}

/// What a template file holds.
#[derive(Debug, Clone, Copy)]
pub(super) enum Contents {
    /// Text with placeholders and platform blocks, written with the line endings it is stored
    /// with.
    Text(&'static str),
    /// Bytes written as they are: the Gradle wrapper's files and the Apple shell, which never
    /// pass through `fill`, so a copy of the framework's own stays byte for byte (a `{{` in
    /// Swift is code, not a placeholder).
    Bytes(&'static [u8]),
}

/// One file of the template.
#[derive(Debug, Clone, Copy)]
pub(super) struct TemplateFile {
    /// Where it is written in the app, with `/` between the parts on every system; a part may
    /// hold placeholders, and a part that is exactly `{{id_path}}` stands for one folder per
    /// name of the id.
    pub(super) path: &'static str,
    /// Its place inside `templates/`.
    pub(super) source: &'static str,
    pub(super) needs: Needs,
    pub(super) contents: Contents,
    /// Whether it gets the executable bits on macOS and Linux.
    pub(super) executable: bool,
}

macro_rules! text {
    ($needs:expr, $path:literal, $source:literal) => {
        TemplateFile {
            path: $path,
            source: $source,
            needs: $needs,
            contents: Contents::Text(include_str!(concat!("templates/", $source))),
            executable: false,
        }
    };
}

macro_rules! bytes {
    ($needs:expr, $executable:literal, $path:expr, $source:expr) => {
        TemplateFile {
            path: $path,
            source: $source,
            needs: $needs,
            contents: Contents::Bytes(include_bytes!(concat!("templates/", $source))),
            executable: $executable,
        }
    };
}

/// A file of the Apple shell's copy: written under the same path inside the app.
macro_rules! shell {
    ($needs:expr, $relative:literal) => {
        bytes!(
            $needs,
            false,
            concat!("apple/FramebindHost/", $relative),
            concat!("apple/FramebindHost/", $relative)
        )
    };
}

/// The template's files, in the order they are written.
pub(super) const FILES: &[TemplateFile] = &[
    text!(Needs::Always, "Cargo.toml", "Cargo.toml.in"),
    text!(Needs::Always, "rust-toolchain.toml", "rust-toolchain.toml"),
    text!(
        Needs::Android,
        "framebind-app.properties",
        "framebind-app.properties"
    ),
    text!(
        Needs::Apple,
        "framebind-apple.properties",
        "framebind-apple.properties"
    ),
    text!(
        Needs::Desktop,
        "framebind-desktop.properties",
        "framebind-desktop.properties"
    ),
    text!(Needs::Always, "README.md", "README.md"),
    text!(Needs::Always, ".gitignore", "gitignore"),
    text!(Needs::Always, ".gitattributes", "gitattributes"),
    text!(
        Needs::Always,
        "crates/{{crate}}/Cargo.toml",
        "crates/app/Cargo.toml.in"
    ),
    text!(
        Needs::Always,
        "crates/{{crate}}/src/lib.rs",
        "crates/app/src/lib.rs"
    ),
    text!(
        Needs::Always,
        "crates/{{crate}}/src/tests.rs",
        "crates/app/src/tests.rs"
    ),
    text!(
        Needs::Android,
        "crates/{{crate}}-android/Cargo.toml",
        "crates/app-android/Cargo.toml.in"
    ),
    text!(
        Needs::Android,
        "crates/{{crate}}-android/src/lib.rs",
        "crates/app-android/src/lib.rs"
    ),
    text!(
        Needs::Android,
        "crates/{{crate}}-android/build.rs",
        "crates/app-android/build.rs"
    ),
    text!(
        Needs::Android,
        "android/settings.gradle.kts",
        "android/settings.gradle.kts"
    ),
    text!(
        Needs::Android,
        "android/build.gradle.kts",
        "android/build.gradle.kts"
    ),
    text!(
        Needs::Android,
        "android/gradle.properties",
        "android/gradle.properties"
    ),
    bytes!(Needs::Android, true, "android/gradlew", "android/gradlew"),
    bytes!(
        Needs::Android,
        false,
        "android/gradlew.bat",
        "android/gradlew.bat"
    ),
    bytes!(
        Needs::Android,
        false,
        "android/gradle/wrapper/gradle-wrapper.jar",
        "android/gradle/wrapper/gradle-wrapper.jar"
    ),
    bytes!(
        Needs::Android,
        false,
        "android/gradle/wrapper/gradle-wrapper.properties",
        "android/gradle/wrapper/gradle-wrapper.properties"
    ),
    text!(
        Needs::Android,
        "android/app/build.gradle.kts",
        "android/app/build.gradle.kts"
    ),
    text!(
        Needs::Android,
        "android/app/proguard-rules.pro",
        "android/app/proguard-rules.pro"
    ),
    text!(
        Needs::Android,
        "android/app/src/main/AndroidManifest.xml",
        "android/app/src/main/AndroidManifest.xml"
    ),
    text!(
        Needs::Android,
        "android/app/src/main/res/values/strings.xml",
        "android/app/src/main/res/values/strings.xml"
    ),
    text!(
        Needs::Android,
        "android/app/src/main/res/values/themes.xml",
        "android/app/src/main/res/values/themes.xml"
    ),
    text!(
        Needs::Android,
        "android/app/src/main/res/xml/data_extraction_rules.xml",
        "android/app/src/main/res/xml/data_extraction_rules.xml"
    ),
    text!(
        Needs::Android,
        "android/app/src/main/java/{{id_path}}/MainActivity.kt",
        "android/app/src/main/java/MainActivity.kt"
    ),
    text!(
        Needs::Android,
        "android/app/src/main/java/{{id_path}}/FramebindPlugins.kt",
        "android/app/src/main/java/FramebindPlugins.kt"
    ),
    text!(
        Needs::Apple,
        "crates/{{crate}}-apple/Cargo.toml",
        "crates/app-apple/Cargo.toml.in"
    ),
    text!(
        Needs::Apple,
        "crates/{{crate}}-apple/src/lib.rs",
        "crates/app-apple/src/lib.rs"
    ),
    text!(
        Needs::Desktop,
        "crates/{{crate}}-desktop/Cargo.toml",
        "crates/app-desktop/Cargo.toml.in"
    ),
    text!(
        Needs::Desktop,
        "crates/{{crate}}-desktop/framebind-app.toml",
        "crates/app-desktop/framebind-app.toml"
    ),
    text!(
        Needs::Desktop,
        "crates/{{crate}}-desktop/src/main.rs",
        "crates/app-desktop/src/main.rs"
    ),
    text!(
        Needs::Linux,
        "crates/{{crate}}-desktop/icon.svg",
        "crates/app-desktop/icon.svg"
    ),
    text!(
        Needs::Windows,
        "crates/{{crate}}-desktop/build.rs",
        "crates/app-desktop/build.rs"
    ),
    text!(Needs::Windows, ".cargo/config.toml", "cargo/config.toml"),
    text!(
        Needs::Ios,
        "apple/App/iOS/AppDelegate.swift",
        "apple/App/iOS/AppDelegate.swift"
    ),
    text!(
        Needs::Ios,
        "apple/App/iOS/SceneDelegate.swift",
        "apple/App/iOS/SceneDelegate.swift"
    ),
    text!(
        Needs::Ios,
        "apple/App/iOS/Info.plist",
        "apple/App/iOS/Info.plist"
    ),
    text!(
        Needs::Mac,
        "apple/App/macOS/AppDelegate.swift",
        "apple/App/macOS/AppDelegate.swift"
    ),
    text!(
        Needs::Mac,
        "apple/App/macOS/Info.plist",
        "apple/App/macOS/Info.plist"
    ),
    text!(
        Needs::Apple,
        "apple/App/PrivacyInfo.xcprivacy",
        "apple/App/PrivacyInfo.xcprivacy"
    ),
    text!(
        Needs::Apple,
        "apple/App/Assets.xcassets/Contents.json",
        "apple/App/Assets.xcassets/Contents.json"
    ),
    text!(
        Needs::Apple,
        "apple/App/Assets.xcassets/AppIcon.appiconset/Contents.json",
        "apple/App/Assets.xcassets/AppIcon.appiconset/Contents.json"
    ),
    shell!(
        Needs::Apple,
        "Sources/FramebindHost/Common/FontDiscovery.swift"
    ),
    shell!(
        Needs::Apple,
        "Sources/FramebindHost/Common/AccessibilityHook.swift"
    ),
    shell!(Needs::Apple, "Sources/FramebindHost/Common/HostLog.swift"),
    shell!(Needs::Apple, "Sources/FramebindHost/Common/LinkRule.swift"),
    shell!(
        Needs::Apple,
        "Sources/FramebindHost/Common/HostSession.swift"
    ),
    shell!(
        Needs::Apple,
        "Sources/FramebindHost/Common/LabArgument.swift"
    ),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/BackGesture.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/CaptureWatch.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/Clipboard.swift"),
    shell!(
        Needs::Ios,
        "Sources/FramebindHost/iOS/DisplaySettings.swift"
    ),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/FrameDriver.swift"),
    shell!(
        Needs::Ios,
        "Sources/FramebindHost/iOS/HostSceneDelegate.swift"
    ),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/HostView.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/KeyInputView.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/KeyPresses.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/MetalView.swift"),
    shell!(
        Needs::Ios,
        "Sources/FramebindHost/iOS/PlatformActions.swift"
    ),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/PointerInput.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/PrivacyCover.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/RequestDrain.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/ScrollInput.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/TextPositions.swift"),
    shell!(Needs::Ios, "Sources/FramebindHost/iOS/TouchInput.swift"),
    shell!(
        Needs::Mac,
        "Sources/FramebindHost/macOS/AssistiveTechnology.swift"
    ),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/Clipboard.swift"),
    shell!(
        Needs::Mac,
        "Sources/FramebindHost/macOS/DisplaySettings.swift"
    ),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/FrameDriver.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/HostApp.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/HostView.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/HostWindow.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/KeyPresses.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/MainMenu.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/MenuActions.swift"),
    shell!(
        Needs::Mac,
        "Sources/FramebindHost/macOS/PlatformActions.swift"
    ),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/PointerInput.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/RequestDrain.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/ScrollInput.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/SecureInput.swift"),
    shell!(Needs::Mac, "Sources/FramebindHost/macOS/ShareMenu.swift"),
    shell!(
        Needs::Mac,
        "Sources/FramebindHost/macOS/TextInputView.swift"
    ),
    shell!(
        Needs::Apple,
        "Sources/FramebindHostFFI/include/framebind_host.h"
    ),
    shell!(
        Needs::Apple,
        "Sources/FramebindHostFFI/include/module.modulemap"
    ),
    shell!(Needs::Apple, "VERSION"),
];
