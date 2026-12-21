//! What an Apple build refuses before it runs a tool: the OS, the app, its settings and
//! platforms, the shell's stamp, the app's path, the tools and the names the plist gives.

use std::path::Path;

use super::steps::{find, ios_steps, mac_steps, with_answer};
use super::{APP, Mac, PROPERTIES, options, path};
use crate::arguments::Platform;
use crate::exit::Outcome;
use crate::system::{Os, System};

const PLATFORMS: [Platform; 3] = [Platform::Ios, Platform::IosSim, Platform::Mac];

/// The failure of a build that must be refused, with the exit code and the sentence.
fn refused(mac: &Mac, platform: Platform) -> (Outcome, String) {
    let (outcome, console) = mac.build(&options(platform), false);
    let failure = outcome.expect_err("the build is refused");
    assert_eq!(console.out(), "", "nothing is printed before a refusal");
    (failure.outcome(), failure.to_string())
}

fn set_properties(mac: &mut Mac, text: &str) {
    mac.fake.file(
        &path(&format!("{APP}/framebind-apple.properties")),
        text.as_bytes(),
    );
}

#[test]
fn off_a_mac_every_route_exits_two() {
    for os in [Os::Linux, Os::Windows] {
        let mac = Mac::on(os);
        for platform in PLATFORMS {
            let (outcome, sentence) = refused(&mac, platform);
            assert_eq!(outcome, Outcome::Setup, "{os:?} {platform:?}");
            assert_eq!(
                sentence,
                "Apple builds need a Mac with Xcode; framebind doctor shows what is missing"
            );
        }
        assert!(mac.ran().is_empty(), "{os:?}: a tool ran");
    }
}

#[test]
fn outside_an_app_the_build_says_how() {
    let mut mac = Mac::new();
    mac.fake.current_folder("/elsewhere");
    let (outcome, sentence) = refused(&mac, Platform::Mac);
    assert_eq!(outcome, Outcome::Setup);
    assert!(sentence.starts_with("no framebind-apple.properties in this folder or above"));
    assert!(mac.ran().is_empty());
}

#[test]
fn an_android_only_app_has_no_apple_build() {
    let mut mac = Mac::new();
    mac.fake
        .remove(&path(&format!("{APP}/framebind-apple.properties")));
    mac.fake.file(
        &path(&format!("{APP}/framebind-app.properties")),
        b"app.android.id = a.b\n",
    );
    let (outcome, sentence) = refused(&mac, Platform::Ios);
    assert_eq!(outcome, Outcome::Setup);
    assert!(sentence.starts_with("framebind-apple.properties is not in this app's folder"));
}

#[test]
fn an_unlisted_platform_is_refused() {
    let mut mac = Mac::new();
    set_properties(&mut mac, &PROPERTIES.replace("ios,mac", "mac"));
    for platform in [Platform::Ios, Platform::IosSim] {
        let (outcome, sentence) = refused(&mac, platform);
        assert_eq!(outcome, Outcome::Setup);
        assert_eq!(
            sentence,
            "apple.platforms in framebind-apple.properties has no ios; add it to build for it"
        );
    }
    set_properties(&mut mac, &PROPERTIES.replace("ios,mac", "ios"));
    let (_, sentence) = refused(&mac, Platform::Mac);
    assert_eq!(
        sentence,
        "apple.platforms in framebind-apple.properties has no mac; add it to build for it"
    );
}

#[test]
fn a_malformed_setting_is_refused_unquoted() {
    let cases = [
        (
            "apple.id = com.example.my_SECRETMARK",
            "apple.id in framebind-apple.properties is not a bundle identifier",
        ),
        (
            "apple.name = <SECRETMARK>",
            "apple.name in framebind-apple.properties is not 1 to 50",
        ),
        (
            "apple.team = secretmark",
            "apple.team in framebind-apple.properties is not empty and not a team id",
        ),
        (
            "apple.crate = SECRET MARK",
            "apple.crate in framebind-apple.properties is not a Cargo package name",
        ),
        (
            "apple.platforms = android",
            "apple.platforms in framebind-apple.properties is not ios, mac or ios,mac",
        ),
        (
            "apple.secretmark = 1",
            "line 6 of framebind-apple.properties holds a key this tool does not know",
        ),
    ];
    for (line, start) in cases {
        let key = line.split(" = ").next().expect("a key");
        let mut text: String = PROPERTIES
            .lines()
            .filter(|each| !each.starts_with(key))
            .map(|each| format!("{each}\n"))
            .collect();
        text.push_str(line);
        text.push('\n');
        let mut mac = Mac::new();
        set_properties(&mut mac, &text);
        let (outcome, sentence) = refused(&mac, Platform::Ios);
        assert_eq!(outcome, Outcome::Setup, "{line}");
        assert!(sentence.starts_with(start), "{line}: {sentence}");
        assert!(
            !sentence.to_lowercase().contains("secretmark"),
            "{sentence}"
        );
        assert!(mac.ran().is_empty(), "{line}: a tool ran");
    }
}

#[test]
fn a_missing_setting_names_file_and_key() {
    let mut mac = Mac::new();
    let without_id: String = PROPERTIES
        .lines()
        .filter(|each| !each.starts_with("apple.id"))
        .map(|each| format!("{each}\n"))
        .collect();
    set_properties(&mut mac, &without_id);
    let (_, sentence) = refused(&mac, Platform::Ios);
    assert_eq!(
        sentence,
        "framebind-apple.properties has no apple.id; add it"
    );
}

#[test]
fn another_shell_version_names_its_install_line() {
    for stamp in ["0.0.9\n", "9.9.9", "0.0.9\r\n"] {
        let mut mac = Mac::new();
        mac.fake.file(
            &path(&format!("{APP}/apple/FramebindHost/VERSION")),
            stamp.as_bytes(),
        );
        for platform in PLATFORMS {
            let (outcome, sentence) = refused(&mac, platform);
            assert_eq!(outcome, Outcome::Setup);
            let found = stamp.trim();
            assert_eq!(
                sentence,
                format!(
                    "the shell in apple/FramebindHost is Framebind {found}; this tool is {}: \
                     install the matching tool with cargo install framebind-cli --version \
                     {found} --locked",
                    crate::pins::FRAMEWORK_VERSION
                )
            );
        }
        assert!(mac.ran().is_empty());
    }
}

#[test]
fn a_stamp_that_is_no_version_is_refused() {
    let mut mac = Mac::new();
    mac.fake.file(
        &path(&format!("{APP}/apple/FramebindHost/VERSION")),
        b"SECRETMARK; rm -rf\n",
    );
    let (outcome, sentence) = refused(&mac, Platform::Ios);
    assert_eq!(outcome, Outcome::Setup);
    assert!(sentence.starts_with("apple/FramebindHost/VERSION holds no version"));
    assert!(!sentence.contains("SECRETMARK"));
}

#[test]
fn a_missing_stamp_is_refused() {
    let mut mac = Mac::new();
    mac.fake
        .remove(&path(&format!("{APP}/apple/FramebindHost/VERSION")));
    let (outcome, sentence) = refused(&mac, Platform::Mac);
    assert_eq!(outcome, Outcome::Setup);
    assert!(sentence.starts_with("apple/FramebindHost/VERSION cannot be read"));
}

#[test]
fn an_app_path_with_a_quote_is_refused() {
    for bad in ["/a\"b", "/a\\b", "/a\nb"] {
        let failure = super::super::check_app_path(Path::new(bad)).expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::Setup);
        assert!(
            failure
                .to_string()
                .contains("quote, a backslash or a line break")
        );
    }
    assert!(super::super::check_app_path(Path::new("/work/my app")).is_ok());
}

#[test]
fn a_missing_tool_is_named_first() {
    for (tool, platform) in [
        ("zip", Platform::Ios),
        ("ditto", Platform::IosSim),
        ("strings", Platform::Ios),
        ("nm", Platform::Mac),
        ("codesign", Platform::Mac),
        ("xcrun", Platform::Ios),
    ] {
        let mut mac = Mac::new();
        mac.fake.remove(&path(&format!("/usr/bin/{tool}")));
        let (outcome, sentence) = refused(&mac, platform);
        assert_eq!(outcome, Outcome::Setup, "{tool}");
        assert_eq!(
            sentence,
            format!("{tool} is not on PATH; framebind doctor shows what an Apple build needs")
        );
        assert!(mac.ran().is_empty(), "{tool}: a tool ran");
    }
    let mut mac = Mac::new();
    mac.fake.remove(&path("/usr/libexec/PlistBuddy"));
    assert_eq!(
        refused(&mac, Platform::Mac).1,
        "PlistBuddy is not on PATH; framebind doctor shows what an Apple build needs"
    );
    let mut mac = Mac::new();
    mac.fake.remove(&path("/cargo/bin/cargo"));
    assert_eq!(
        refused(&mac, Platform::Mac).1,
        "cargo is not on PATH; framebind doctor shows what an Apple build needs"
    );
}

#[test]
fn a_mac_build_needs_no_zip() {
    let mut mac = Mac::new();
    for tool in ["zip", "ditto", "strings"] {
        mac.fake.remove(&path(&format!("/usr/bin/{tool}")));
    }
    mac.install(&mac_steps(false));
    assert_eq!(mac.build(&options(Platform::Mac), false).0, Ok(()));
}

#[test]
fn a_bad_executable_name_is_refused_early() {
    for bad in ["../evil", "a/b", "", ".hidden", "bad name", "x\u{e9}"] {
        let steps = ios_steps(false);
        let named = find(&steps, "plutil", &["-extract", "CFBundleExecutable"])
            .clone()
            .out(&format!("{bad}\n"));
        let mut mac = Mac::new();
        mac.install(&with_answer(&steps, named));
        let stale = path("/work/hello/target/apple/ios/stale.txt");
        mac.fake.file(&stale, b"old");
        let (outcome, sentence) = refused(&mac, Platform::Ios);
        assert_eq!(outcome, Outcome::Setup, "{bad:?}");
        assert!(
            sentence.contains("CFBundleExecutable") || sentence.contains("readable"),
            "{sentence}"
        );
        assert!(mac.fake.exists(&stale), "{bad:?}: the folder was cleared");
        assert_eq!(mac.ran().len(), 1, "{bad:?}");
    }
}

#[test]
fn a_plist_with_no_executable_key_is_refused() {
    let steps = mac_steps(false);
    let none = find(&steps, "plutil", &["-extract"]).clone().fails();
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, none));
    let (outcome, sentence) = refused(&mac, Platform::Mac);
    assert_eq!(outcome, Outcome::Setup);
    assert_eq!(
        sentence,
        "apple/App/macOS/Info.plist has no readable CFBundleExecutable; add the key"
    );
}

#[test]
fn a_bad_header_is_refused() {
    let header = path(&format!(
        "{APP}/apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h"
    ));
    let steps = ios_steps(false);
    let mut mac = Mac::new();
    mac.install(&steps);
    mac.fake.remove(&header);
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("no header");
    assert_eq!(failure.outcome(), Outcome::Setup);
    let mut mac = Mac::new();
    mac.install(&steps);
    mac.fake.file(&header, b"// nothing here\n");
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("no function");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        "the header declares no framebind_host_ function"
    );
}

#[test]
fn an_app_with_no_swift_files_is_refused() {
    let mut mac = Mac::new();
    mac.install(&ios_steps(false));
    let shell = format!("{APP}/apple");
    mac.fake
        .remove(&path(&format!("{shell}/App/iOS/AppDelegate.swift")));
    mac.fake
        .remove(&path(&format!("{shell}/App/iOS/SceneDelegate.swift")));
    mac.fake.remove(&path(&format!(
        "{shell}/FramebindHost/Sources/FramebindHost"
    )));
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("no Swift");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "the app's apple folder holds no Swift file"
    );
}

#[test]
fn the_android_half_is_never_read() {
    let manifest = path(&format!("{APP}/framebind-app.properties"));
    for text in [
        "app.android.id = ???\napp.android.id = again\nline \\\n",
        "app.rust.workspace = ../elsewhere\napp.android.project = nowhere\n",
    ] {
        let mut mac = Mac::new();
        mac.fake.file(&manifest, text.as_bytes());
        mac.install(&ios_steps(false));
        assert_eq!(mac.build(&options(Platform::Ios), false).0, Ok(()));
        assert!(
            mac.fake.reads().iter().all(|file| file != &manifest),
            "the Android file was read"
        );
        let cargo = mac
            .fake
            .invocations()
            .into_iter()
            .find(|each| each.program().ends_with("cargo"))
            .expect("cargo ran");
        assert_eq!(cargo.folder(), Path::new(APP));
    }
}

#[test]
fn a_build_runs_below_the_app_folder() {
    let mut mac = Mac::new();
    mac.fake.current_folder(&format!("{APP}/crates/hello"));
    mac.install(&mac_steps(false));
    assert_eq!(mac.build(&options(Platform::Mac), false).0, Ok(()));
    assert!(
        mac.ran()
            .iter()
            .all(|line| !line.contains("/crates/hello/"))
    );
}

#[test]
fn an_ad_hoc_build_runs_no_security() {
    let mut mac = Mac::new();
    mac.install(&ios_steps(false));
    assert_eq!(mac.build(&options(Platform::Ios), true).0, Ok(()));
    assert!(
        mac.fake
            .invocations()
            .iter()
            .all(|each| !each.program().ends_with("security"))
    );
}
