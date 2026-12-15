use super::{
    AGP_VERSION, ANDROID_TARGETS, BUILD_TOOLS_VERSION, CARGO_NDK_VERSION, FRAMEWORK_VERSION,
    GRADLE_SHA256, GRADLE_VERSION, JDK_MAJOR, MIN_SDK, NDK_VERSION, PLATFORM_LEVEL, RUST_VERSION,
    version_text,
};

#[test]
fn version_text_names_every_pin() {
    let expected = [
        format!("framebind {FRAMEWORK_VERSION}"),
        format!("rust {RUST_VERSION}"),
        format!("rust-targets {}", ANDROID_TARGETS.join(" ")),
        format!("ndk {NDK_VERSION}"),
        format!("cargo-ndk {CARGO_NDK_VERSION}"),
        format!("build-tools {BUILD_TOOLS_VERSION}"),
        format!("platform {PLATFORM_LEVEL}"),
        format!("min-sdk {MIN_SDK}"),
        format!("jdk {JDK_MAJOR}"),
        format!("gradle {GRADLE_VERSION}"),
        format!("gradle-sha256 {GRADLE_SHA256}"),
        format!("android-gradle-plugin {AGP_VERSION}"),
    ];
    let text = version_text();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines, expected, "one line per pin, in this order");
    assert!(text.ends_with('\n'));
}

#[test]
fn the_pins_are_printable_ascii() {
    assert!(
        version_text()
            .bytes()
            .all(|byte| byte == b'\n' || (b' '..=b'~').contains(&byte))
    );
}
