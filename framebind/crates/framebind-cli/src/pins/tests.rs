use super::{
    AGP_VERSION, ANDROID_TARGETS, APPLE_TARGETS, BUILD_TOOLS_VERSION, CARGO_NDK_VERSION,
    FRAMEWORK_VERSION, GRADLE_SHA256, GRADLE_VERSION, JDK_MAJOR, MIN_SDK, NDK_VERSION,
    PLATFORM_LEVEL, RUST_VERSION, version_text,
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

/// The Apple targets the Apple rows check are listed in the framework's `rust-toolchain.toml`,
/// which builds them, except the Mac's own, which joins that file with the Mac build. Like the
/// other drift tests this reads the repository, so it runs there only.
#[test]
fn apple_targets_are_in_the_toolchain_file() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rust-toolchain.toml");
    let text = std::fs::read_to_string(&file)
        .unwrap_or_else(|error| panic!("rust-toolchain.toml: cannot be read: {error}"));
    let live: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let start = live
        .find("targets = [")
        .expect("rust-toolchain.toml: no `targets = [` list");
    let list = &live[start..];
    let listed = &list[..list.find(']').expect("the targets list ends")];
    // The exemption goes when the Mac build adds `aarch64-apple-darwin` to the file.
    for target in APPLE_TARGETS
        .into_iter()
        .filter(|target| *target != "aarch64-apple-darwin")
    {
        assert!(
            listed.contains(&format!("\"{target}\"")),
            "rust-toolchain.toml: targets lacks {target}"
        );
    }
}
