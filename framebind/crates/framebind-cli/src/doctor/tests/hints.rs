//! The fix lines whose text differs per operating system.

use crate::doctor::hints;
use crate::system::Os;
use crate::tools::windows::Processor;

#[test]
fn windows_sdk_hint_uses_setx() {
    assert_eq!(
        hints::sdk(Os::Windows),
        "Install the SDK with Android Studio, then setx ANDROID_HOME \
         \"C:\\Users\\<you>\\AppData\\Local\\Android\\Sdk\" (its default folder) and open a new \
         terminal"
    );
}

#[test]
fn linux_sdk_hint_names_home_android_sdk() {
    assert_eq!(
        hints::sdk(Os::Linux),
        "Install the SDK with Android Studio, then export \
         ANDROID_HOME=\"$HOME/Android/Sdk\" (its default folder)"
    );
}

#[test]
fn macos_sdk_hint_names_library_android_sdk() {
    assert_eq!(
        hints::sdk(Os::MacOs),
        "Install the SDK with Android Studio, then export \
         ANDROID_HOME=\"$HOME/Library/Android/sdk\" (its default folder)"
    );
}

#[test]
fn macos_jdk_hint_uses_brew() {
    assert_eq!(
        hints::jdk(Os::MacOs),
        "brew install openjdk@17, then export JAVA_HOME=\"$(brew --prefix \
         openjdk@17)/libexec/openjdk.jdk/Contents/Home\"; or set JAVA_HOME to Android \
         Studio's bundled JBR folder"
    );
}

#[test]
fn linux_jdk_hint_names_the_distribution_package() {
    assert_eq!(
        hints::jdk(Os::Linux),
        "Install your distribution's OpenJDK 17 package (openjdk-17-jdk on Debian and \
         Ubuntu), or set JAVA_HOME to Android Studio's bundled JBR folder"
    );
}

#[test]
fn windows_jdk_hint_uses_setx() {
    assert_eq!(
        hints::jdk(Os::Windows),
        "Set JAVA_HOME to Android Studio's bundled JBR folder or another JDK 17: setx \
         JAVA_HOME \"<JDK folder>\", then open a new terminal"
    );
}

#[test]
fn unix_rustup_hint_names_rustup_rs() {
    for os in [Os::MacOs, Os::Linux] {
        assert_eq!(
            hints::rustup(os),
            "Install Rust from https://rustup.rs, then open a new terminal"
        );
    }
}

#[test]
fn windows_rustup_hint_names_rustup_init() {
    assert_eq!(
        hints::rustup(Os::Windows),
        "Install Rust with rustup-init.exe from https://rustup.rs, then open a new terminal"
    );
}

#[test]
fn the_cargo_hint_names_each_os_folder() {
    for os in [Os::MacOs, Os::Linux] {
        assert_eq!(
            hints::cargo(os),
            "cargo is not in PATH or ~/.cargo/bin: open a new terminal after installing Rust"
        );
    }
    assert_eq!(
        hints::cargo(Os::Windows),
        "cargo.exe is not in PATH or %USERPROFILE%\\.cargo\\bin: open a new terminal after \
         installing Rust"
    );
}

#[test]
fn sdkmanager_lines_take_no_sdk_root() {
    assert_eq!(
        hints::packages(&["platform-tools", "ndk;30.0.16248370"]),
        "sdkmanager \"platform-tools\" \"ndk;30.0.16248370\""
    );
    assert_eq!(hints::licences(), "sdkmanager --licenses");
}

#[test]
fn the_missing_wrapper_hint_differs_on_windows() {
    for os in [Os::MacOs, Os::Linux] {
        assert_eq!(
            hints::wrapper_missing(os),
            "Copy gradlew and gradle/wrapper/ from an app made with framebind create into \
             the folder app.android.project names"
        );
    }
    assert_eq!(
        hints::wrapper_missing(Os::Windows),
        "Copy gradlew.bat and gradle\\wrapper\\ from an app made with framebind create into \
         the folder app.android.project names"
    );
}

#[test]
fn every_hint_is_ascii() {
    for os in Os::ALL {
        for line in [
            hints::rustup(os),
            hints::cargo(os),
            hints::jdk(os),
            hints::sdk(os),
            hints::wrapper_missing(os),
            hints::licences(),
            hints::linux_target(),
            hints::c_compiler().to_owned(),
            hints::wayland_session().to_owned(),
            hints::linux_packages(&["libvulkan1"]),
            hints::vulkan_driver().to_owned(),
            hints::linux_fonts().to_owned(),
            hints::windows_version(),
            hints::windows_target(),
            hints::cpp_build_tools(Processor::X64).to_owned(),
            hints::cpp_build_tools(Processor::Arm64).to_owned(),
            hints::windows_sdk().to_owned(),
            hints::windows_sdk_libraries().to_owned(),
        ] {
            assert!(line.is_ascii(), "{os:?}: {line}");
        }
    }
}
